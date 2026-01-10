mod args;
mod spy;
mod sync;

use anyhow::{Result, anyhow};
use clap::Parser;
use std::{
    convert::Infallible,
    path::Path,
    time::{Duration, Instant},
};
use syncbeaver::filter::FilterChain;
use syncbeaver::watcher::{WatchEvent, do_watching};
use tokio::{task::JoinSet, time::sleep};

use crate::{
    args::{Args, Direction},
    spy::do_spy,
    sync::do_syncing,
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<Infallible> {
    let args = Args::parse();

    let filters_to = FilterChain::new(&args.filter_to)?;

    let mut join_set = JoinSet::new();
    if matches!(args.dir, Direction::To | Direction::Both) {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1024);

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut backoff = Backoff::new();
            loop {
                let error = do_watching(Path::new(&cloned_args.local), &filters_to, &sender).await;
                eprintln!("local inotify watching failed: {:#}", error);
                backoff.wait().await;
            }
        });

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut backoff = Backoff::new();
            // Wait for the watcher to be ready before syncing.
            if let Some(event) = receiver.recv().await {
                assert!(matches!(event, WatchEvent::Discontinuity));
            }
            loop {
                let error = do_syncing(
                    "to",
                    cloned_args.local.clone(),
                    cloned_args.remote.clone(),
                    &cloned_args.filter_to,
                    &mut receiver,
                )
                .await;
                eprintln!("syncing to remote failed: {:#}", error);
                backoff.wait().await;
            }
        });
    }

    if matches!(args.dir, Direction::From | Direction::Both) {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1024);

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut backoff = Backoff::new();
            loop {
                let Err(error) =
                    do_spy(&cloned_args.remote, &cloned_args.filter_from, &sender).await;
                eprintln!("remote inotify watching failed: {:#}", error);
                backoff.wait().await;
            }
        });

        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut backoff = Backoff::new();
            loop {
                // Wait for the watcher to be ready before syncing.
                if let Some(event) = receiver.recv().await {
                    assert!(matches!(event, WatchEvent::Discontinuity));
                }
                let error = do_syncing(
                    "from",
                    cloned_args.remote.clone(),
                    cloned_args.local.clone(),
                    &cloned_args.filter_from,
                    &mut receiver,
                )
                .await;
                eprintln!("syncing from remote failed: {:#}", error);
                backoff.wait().await;
            }
        });
    }

    match join_set.join_next().await.unwrap() {
        Err(e) => Err(anyhow!("some task failed: {:#}", e)),
    }
}

struct Backoff {
    current: Duration,
    last: Option<Instant>,
}

impl Backoff {
    const INITIAL_DELAY: Duration = Duration::from_millis(200);
    const PRINT_DELAY: Duration = Duration::from_secs(5);
    const MAXIMUM_DELAY: Duration = Duration::from_mins(1);

    fn new() -> Self {
        Self {
            current: Self::INITIAL_DELAY,
            last: None,
        }
    }

    async fn wait(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last
            && now.duration_since(last) > Self::MAXIMUM_DELAY
        {
            self.current = Self::INITIAL_DELAY;
        }
        if self.current >= Self::PRINT_DELAY {
            eprintln!("retrying in {} seconds…", self.current.as_secs());
        }
        sleep(self.current).await;
        if self.current >= Self::PRINT_DELAY {
            eprintln!("retrying now");
        }
        self.current = (2 * self.current).min(Self::MAXIMUM_DELAY);
        self.last = Some(now);
    }
}
