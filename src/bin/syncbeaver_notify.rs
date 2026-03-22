//! This is the `syncbeaver_notify` binary, which is responsible for watching a directory for
//! changes and outputting events to stdout in a binary format understood by SyncBeaver. It is
//! intended to be spawned on the remote host via SSH by SyncBeaver itself. This utility cannot be
//! used interactively.

use std::{io::IsTerminal, os::fd::AsRawFd, path::Path, process::ExitCode};

use anyhow::{Context, Error, Result, bail};
use clap::Parser;
use env_logger::Env;
use syncbeaver::{
    driver::{self, Accumulator, notify::PROTOCOL_VERSION},
    filter::FilterChain,
    watcher::{WatchEvent, do_watching},
};
use tokio::{
    io::{AsyncWriteExt, stdin, stdout},
    sync::mpsc::Receiver,
    task::JoinSet,
};

/// SyncBeaver inotify utility
///
/// This is an internal helper utility for SyncBeaver that recursively watches a directory for
/// changes.
/// It is intended to be spawned on the remote host via SSH by SyncBeaver itself.
/// It outputs file change events to stdout in a binary format understood by SyncBeaver.
/// This utility cannot be used interactively
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {}

// We return ExitCode here so we can control error formatting our self.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    env_logger::init_from_env(Env::default().default_filter_or("info"));
    Args::parse();

    let args = match read_args().await {
        Ok(a) => a,
        Err(error) => {
            log::error!("failed to exchange arguments: {:#}", error);
            return ExitCode::FAILURE;
        }
    };
    let filters = match FilterChain::new(&args.filters) {
        Ok(filters) => filters,
        Err(error) => {
            log::error!("{:#}", error);
            return ExitCode::FAILURE;
        }
    };

    let mut join_set = JoinSet::new();
    let (sender, receiver) = tokio::sync::mpsc::channel(1024);

    // Task for watching the directory for changes.
    join_set.spawn(async move {
        do_watching(Path::new(&args.dir), &filters, &sender)
            .await
            .context("inotify watching failed")
    });
    // Task for outputting events received from the watcher to stdout.
    join_set.spawn(async move { output_loop(receiver).await.context("output loop failed") });
    join_set.spawn_blocking(|| {
        monitor_stdout();
        bail!("listener on STDOUT has closed its pipe end");
    });

    while let Some(result) = join_set.join_next().await {
        if let Err(error) = result.map_err(Error::from).and_then(|i| i) {
            if still_listening(false) {
                // When the listener closed its pipe end, fail silently to avoid spamming EPIPE
                // errors.
                log::warn!("{:#}", error);
            }
            join_set.shutdown().await;
        }
    }

    // Any reason to terminate should result in an error code even due to a EPIPE.
    ExitCode::FAILURE
}

/// Read arguments from stdin and validate them
async fn read_args() -> Result<driver::notify::Args> {
    // Only std’s stdout implements IsTerminal.
    if std::io::stdout().is_terminal() {
        bail!("refusing to write to terminal; this program is not meant for interactive use");
    }

    let mut out = stdout();
    out.write_all(&PROTOCOL_VERSION.to_le_bytes())
        .await
        .context(WRITING_FAILED)?;
    out.flush().await.context(WRITING_FAILED)?;

    let mut acc = Accumulator::new(stdin());
    acc.next().await
}

/// Output events received from the watcher to stdout
async fn output_loop(mut receiver: Receiver<WatchEvent>) -> Result<()> {
    let mut out = stdout();
    while let Some(event) = receiver.recv().await {
        let event = postcard::to_stdvec(&event).context("event serialization failed")?;
        out.write_all(&event).await.context(WRITING_FAILED)?;
        out.flush().await.context(WRITING_FAILED)?;
    }
    Ok(())
}

const WRITING_FAILED: &str = "writing to stdout failed";

/// Returns when the listener on STDOUT has closed its end of the pipe
///
/// This is a blocking function that should be run in a separate thread.
fn monitor_stdout() {
    assert!(!still_listening(true));
}

/// Check if STDOUT is still writable
///
/// This is used to detect if the listener has closed its end of the pipe.
fn still_listening(block: bool) -> bool {
    let mut fd = libc::pollfd {
        fd: stdout().as_raw_fd(),
        events: 0,
        revents: 0,
    };
    let timeout = if block { -1 } else { 0 };
    // There does not seem to be a way to perform this check via the Tokio runtime.
    // AsyncFd has no interface to just wait for EPOLLERR.
    if unsafe { libc::poll(&mut fd, 1, timeout) } == -1 {
        // Ignore poll errors, assume STDOUT is still listened to.
        log::error!("poll failed: {}", std::io::Error::last_os_error());
        true
    } else {
        fd.revents == 0
    }
}
