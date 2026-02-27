use std::{io::IsTerminal, path::Path, process::ExitCode};

use anyhow::{Context, Result, bail};
use clap::Parser;
use syncbeaver::{
    driver::{self, Accumulator, PROTOCOL_VERSION},
    filter::FilterChain,
    watcher::{WatchEvent, do_watching},
};
use tokio::{
    io::{AsyncWriteExt, stdin, stdout},
    spawn,
    sync::mpsc::Receiver,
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
    Args::parse();

    let args = match read_args().await {
        Ok(a) => a,
        Err(error) => {
            eprintln!("failed to exchange arguments: {:#}", error);
            return ExitCode::FAILURE;
        }
    };
    let filters = match FilterChain::new(&args.filters) {
        Ok(filters) => filters,
        Err(error) => {
            eprintln!("{:#}", error);
            return ExitCode::FAILURE;
        }
    };

    let (sender, receiver) = tokio::sync::mpsc::channel(1024);

    let watcher = spawn(async move {
        let error = do_watching(Path::new(&args.dir), &filters, &sender).await;
        eprintln!("inotify watching failed: {:#}", error);
        // Dropping the sender will close the channel and thus terminate the receiver loop and the
        // whole process.
    });

    if let Err(error) = output_loop(receiver).await {
        eprintln!("output loop failed: {:#}", error);
    }

    if let Err(error) = watcher.await {
        eprintln!("watcher task failed: {:#}", error);
    }

    // We currently do not have any way of gracefully terminating.
    ExitCode::FAILURE
}

/// Read arguments from stdin and validate them
async fn read_args() -> Result<driver::Args> {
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
