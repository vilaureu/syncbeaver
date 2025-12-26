mod args;
mod spy;
mod sync;

use clap::Parser;
use std::{path::Path, pin::pin};
use syncbeaver::watcher::Watcher;
use tokio::task::JoinSet;

use crate::{
    args::{Args, Direction},
    spy::create_spy,
    sync::Syncer,
};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();

    let mut join_set = JoinSet::new();
    if matches!(args.dir, Direction::To | Direction::Both) {
        let watcher = Watcher::new(Path::new(&args.local));

        let mut syncer = Syncer::new(args.local.clone(), args.remote.clone(), &args.filter_to);
        join_set.spawn(async move {
            syncer.sync_loop(watcher).await;
        });
    }
    if matches!(args.dir, Direction::From | Direction::Both) {
        let spy = create_spy(Path::new(&args.remote));

        let mut syncer = Syncer::new(args.remote.clone(), args.local.clone(), &args.filter_from);
        join_set.spawn(async move { syncer.sync_loop(pin!(spy)).await });
    }

    join_set.join_next().await.unwrap().unwrap();
}
