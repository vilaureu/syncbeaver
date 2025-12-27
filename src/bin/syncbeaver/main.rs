mod args;
mod spy;
mod sync;

use clap::Parser;
use std::path::Path;
use syncbeaver::watcher::Watcher;
use tokio::task::JoinSet;

use crate::{
    args::{Args, Direction},
    spy::do_spy,
    sync::Syncer,
};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();

    let mut join_set = JoinSet::new();
    if matches!(args.dir, Direction::To | Direction::Both) {
        let (sender, receiver) = tokio::sync::mpsc::channel(1024);

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut watcher = Watcher::new(Path::new(&cloned_args.local)).unwrap();
            watcher.do_watching(&sender).await.unwrap();
        });

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut syncer = Syncer::new(
                cloned_args.local.clone(),
                cloned_args.remote.clone(),
                &cloned_args.filter_to,
            );
            syncer.sync_loop(receiver).await;
        });
    }
    if matches!(args.dir, Direction::From | Direction::Both) {
        let (sender, receiver) = tokio::sync::mpsc::channel(1024);

        let cloned_args = args.clone();
        join_set.spawn(async move {
            do_spy(Path::new(&cloned_args.remote), sender).await;
        });

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut syncer = Syncer::new(
                cloned_args.remote.clone(),
                cloned_args.local.clone(),
                &cloned_args.filter_from,
            );
            syncer.sync_loop(receiver).await
        });
    }

    join_set.join_next().await.unwrap().unwrap();
}
