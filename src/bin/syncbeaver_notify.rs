use std::{
    io::{Write, stdout},
    path::Path,
};

use clap::Parser;
use syncbeaver::watcher::{WatchEvent, do_watching};
use tokio::spawn;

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
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1024);

    spawn(async move {
        let error = do_watching(Path::new(&args.dir), &sender).await;
        eprintln!("inotify watching failed: {}", error);
        // Dropping the sender will close the channel and thus terminate the receiver loop and the
        // whole process.
    });

    let mut out = stdout();
    while let Some(event) = receiver.recv().await {
        match event {
            WatchEvent::Path(path) => {
                out.write_all(b"1").unwrap();
                out.write_all(path.to_str().unwrap().as_bytes()).unwrap()
            }
            WatchEvent::Discontinuity => out.write_all(b"2").unwrap(),
        }

        out.write_all(&[0]).unwrap();
        out.flush().unwrap();
    }
}
