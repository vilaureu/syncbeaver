mod spy;
mod sync;

use clap::{Parser, ValueEnum};
use std::{path::Path, pin::pin};
use syncbeaver::watcher::Watcher;
use tokio::spawn;

use crate::{spy::create_spy, sync::Syncer};

/// Keep two directories continuously in sync
///
/// In its simple form, the program synchronizes a local directory to a remote directory
/// continuously using rsync and inotify.
///
/// The program can also spawn a remote watching process to synchronize remote changes back
/// to the local directory.
/// This requires the filter rules for both directions to specify non-overlapping sets of files;
/// else, files might get synced to and from endlessly.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Synchronization direction
    dir: Direction,

    /// Local path
    local: String,

    /// Destination path
    remote: String,

    /// Filter rules (local -> remote) to pass to rsync
    #[arg(long, short = 't')]
    filter_to: Vec<String>,

    /// Filter rules (remote -> local) to pass to rsync
    #[arg(long, short = 'f')]
    filter_from: Vec<String>,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Direction {
    /// Synchronize from local to remote
    To,
    /// Synchronize from remote to local
    From,
    /// Synchronize in both directions
    Both,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();

    assert_eq!(args.local.chars().last(), Some('/'));
    assert_eq!(args.remote.chars().last(), Some('/'));

    let mut handles = Vec::new();
    if matches!(args.dir, Direction::To | Direction::Both) {
        let watcher = Watcher::new(Path::new(&args.local));

        let mut syncer = Syncer::new(args.local.clone(), args.remote.clone(), &args.filter_to);
        handles.push(spawn(async move {
            syncer.sync_loop(watcher).await;
        }));
    }
    if matches!(args.dir, Direction::From | Direction::Both) {
        let spy = create_spy(Path::new(&args.remote));

        let mut syncer = Syncer::new(args.remote.clone(), args.local.clone(), &args.filter_from);
        handles.push(spawn(async move { syncer.sync_loop(pin!(spy)).await }));
    }

    for handle in handles {
        handle.await.unwrap();
    }
}
