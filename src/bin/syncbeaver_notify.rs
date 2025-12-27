use std::{
    io::{Write, stdout},
    path::Path,
};

use clap::Parser;
use syncbeaver::watcher::Watcher;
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

    let mut watcher = Watcher::new(Path::new(&args.dir)).unwrap();
    spawn(async move { watcher.do_watching(&sender).await.unwrap() });

    let mut out = stdout();
    while let Some(path) = receiver.recv().await {
        out.write_all(path.to_str().unwrap().as_bytes()).unwrap();
        out.write_all(&[0]).unwrap();
        out.flush().unwrap();
    }
}
