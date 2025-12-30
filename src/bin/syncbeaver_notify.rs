use std::{io::Write, path::Path};

use clap::Parser;
use syncbeaver::watcher::{WatchEvent, do_watching};
use tokio::{
    io::{AsyncWriteExt, stdout},
    spawn,
    sync::mpsc::Receiver,
};

/// TODO
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Directory to watch
    dir: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();
    let (sender, receiver) = tokio::sync::mpsc::channel(1024);

    spawn(async move {
        let error = do_watching(Path::new(&args.dir), &sender).await;
        eprintln!("inotify watching failed: {}", error);
        // Dropping the sender will close the channel and thus terminate the receiver loop and the
        // whole process.
    });

    output_loop(receiver).await;
}

async fn output_loop(mut receiver: Receiver<WatchEvent>) {
    let mut out = stdout();
    while let Some(event) = receiver.recv().await {
        match event {
            WatchEvent::Path(path) => {
                out.write_all(b"1").await.unwrap();
                out.write_all(path.to_str().unwrap().as_bytes())
                    .await
                    .unwrap()
            }
            WatchEvent::Discontinuity => out.write_all(b"2").await.unwrap(),
        }

        out.write_all(&[0]).await.unwrap();
        out.flush().await.unwrap();
    }
}
