use std::{
    ffi::OsString,
    io::{Write, stdout},
    os::unix::ffi::OsStrExt,
    path::Path,
};

use clap::Parser;
use syncbeaver::watcher::Watcher;
use tokio_stream::StreamExt;

/// TODO
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Directory to watch
    dir: OsString,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();

    let mut watcher = Watcher::default();
    watcher.add(Path::new(&args.dir));

    let mut out = stdout();
    while let Some(path) = watcher.next().await {
        let path = path.strip_prefix(&args.dir).unwrap();
        out.write_all(path.as_os_str().as_bytes()).unwrap();
        out.write_all(&[0]).unwrap();
        out.flush().unwrap();
    }
}
