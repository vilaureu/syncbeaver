use std::{path::Path, process::ExitCode};

use anyhow::{Context, Result};
use clap::Parser;
use syncbeaver::{
    filter::FilterChain,
    watcher::{WatchEvent, do_watching},
};
use tokio::{
    io::{AsyncWriteExt, stdout},
    spawn,
    sync::mpsc::Receiver,
};

/// SyncBeaver inotify utility
///
/// This is an internal helper utility for SyncBeaver that recursively watches a directory for changes.
/// It is intended to be spawned on the remote host via SSH by SyncBeaver itself.
/// It outputs file change events to stdout in a binary format understood by SyncBeaver.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Directory to watch
    dir: String,
    // Filter rules to exclude directories from watching
    filters: Vec<String>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = Args::parse();
    let filters = match FilterChain::new(&args.filters) {
        Ok(filters) => filters,
        Err(error) => {
            eprintln!("{:?}", error);
            return ExitCode::FAILURE;
        }
    };

    let (sender, receiver) = tokio::sync::mpsc::channel(1024);

    let watcher = spawn(async move {
        let error = do_watching(Path::new(&args.dir), &filters, &sender).await;
        eprintln!("inotify watching failed: {:?}", error);
        // Dropping the sender will close the channel and thus terminate the receiver loop and the
        // whole process.
    });

    if let Err(error) = output_loop(receiver).await {
        eprintln!("output loop failed: {:?}", error);
    }

    if let Err(error) = watcher.await {
        eprintln!("watcher task failed: {}", error);
    }

    // We currently do not have any way of gracefully terminating.
    ExitCode::FAILURE
}

async fn output_loop(mut receiver: Receiver<WatchEvent>) -> Result<()> {
    const WRITING_FAILED: &str = "writing to stdout failed";

    let mut out = stdout();
    while let Some(event) = receiver.recv().await {
        match event {
            WatchEvent::Path(path) => {
                out.write_all(b"1").await.context(WRITING_FAILED)?;
                out.write_all(
                    path.to_str()
                        .with_context(|| {
                            format!(
                                "cannot handle non-unicode path '{}'",
                                path.to_string_lossy()
                            )
                        })?
                        .as_bytes(),
                )
                .await
                .context(WRITING_FAILED)?
            }
            WatchEvent::Discontinuity => out.write_all(b"2").await.context(WRITING_FAILED)?,
        }

        out.write_all(&[0]).await.context(WRITING_FAILED)?;
        out.flush().await.context(WRITING_FAILED)?;
    }
    Ok(())
}
