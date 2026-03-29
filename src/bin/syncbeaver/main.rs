//! This is the main entry point for the `syncbeaver` binary, which is responsible for parsing
//! command-line arguments and orchestrating the synchronization process.

mod args;
mod spy;
mod sync;
mod wait;

use anyhow::Result;
use clap::Parser;
use env_logger::Env;
use std::{
    convert::Infallible,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
    vec,
};
use syncbeaver::watcher::do_watching;
use syncbeaver::{driver::wait::socket_key, filter::FilterChain};
use tokio::{sync::Semaphore, sync::watch, task::JoinSet, time::sleep};

use crate::{
    args::{Args, Direction},
    spy::do_spy,
    sync::do_syncing,
    wait::WaitHandler,
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<Infallible> {
    env_logger::init_from_env(Env::default().default_filter_or("info"));
    let args = Args::parse();

    let (idle_to_tx, idle_to_rx) = watch::channel(true);
    let (idle_from_tx, idle_from_rx) = watch::channel(true);
    let idle_receivers = vec![idle_to_rx, idle_from_rx];
    let mut wait_handler = WaitHandler::new(&socket_key(&args.local)?, idle_receivers)?;
    let filters_to = FilterChain::new(&args.filter_to)?;
    let shared_rsync_lock = Arc::new(Semaphore::new(1));

    let mut join_set = JoinSet::new();
    if matches!(args.dir, Direction::To | Direction::Both) {
        let (sender, receiver) = tokio::sync::mpsc::channel(1024);

        // Task for watching the local directory for changes.
        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut backoff = Backoff::new();
            loop {
                if let Err(error) =
                    do_watching(Path::new(&cloned_args.local), &filters_to, &sender).await
                {
                    log::warn!("local inotify watching failed: {:#}", error);
                    backoff.wait().await;
                }
            }
        });

        // Task for syncing local changes to the remote directory.
        let cloned_args = args.clone();
        let rsync_lock = shared_rsync_lock.clone();
        let idle_sender = idle_to_tx.clone();
        join_set.spawn(async move {
            do_syncing(
                "to",
                cloned_args.local,
                cloned_args.remote,
                &cloned_args.filter_to,
                receiver,
                rsync_lock,
                idle_sender,
            )
            .await;
        });
    }

    if matches!(args.dir, Direction::From | Direction::Both) {
        let (sender, receiver) = tokio::sync::mpsc::channel(1024);

        // Task for watching the remote directory for changes by running `syncbeaver_notify` on the
        // remote host.
        let cloned_args = args.clone();
        join_set.spawn(async move {
            let mut backoff = Backoff::new();
            loop {
                let Err(error) =
                    do_spy(&cloned_args.remote, &cloned_args.filter_from, &sender).await;
                log::warn!("remote inotify watching failed: {:#}", error);
                backoff.wait().await;
            }
        });

        // Task for syncing remote changes to the local directory.
        let cloned_args = args.clone();
        let rsync_lock = shared_rsync_lock.clone();
        let idle_sender = idle_from_tx.clone();
        join_set.spawn(async move {
            do_syncing(
                "from",
                cloned_args.remote,
                cloned_args.local,
                &cloned_args.filter_from,
                receiver,
                rsync_lock,
                idle_sender,
            )
            .await;
        });
    }

    join_set.spawn(async move {
        wait_handler.accept_loop().await;
    });

    let Err(error) = join_set.join_next().await.unwrap();
    join_set.shutdown().await;
    Err(error.into())
}

/// Helper for waiting when something fails with a backoff strategy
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
            log::info!("retrying in {} seconds…", self.current.as_secs());
        }
        sleep(self.current).await;
        if self.current >= Self::PRINT_DELAY {
            log::info!("retrying now");
        }
        self.current = (2 * self.current).min(Self::MAXIMUM_DELAY);
        self.last = Some(now);
    }
}
