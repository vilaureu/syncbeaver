mod sync;

use clap::Parser;
use std::{ffi::OsString, path::Path};
use syncbeaver::watcher::Watcher;

use crate::sync::Syncer;

/// TODO
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Source path
    src: OsString,

    /// Destination path
    dest: OsString,

    /// Filter rules to pass to rsync
    #[arg(long, short)]
    filter: Vec<String>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();

    assert_eq!(args.src.as_encoded_bytes().last(), Some(&b'/'));

    let mut watcher = Watcher::default();
    watcher.add(Path::new(&args.src));

    let mut syncer = Syncer::new(args.src.clone(), args.dest.clone(), &args.filter);
    syncer.sync_loop(watcher).await;
}
