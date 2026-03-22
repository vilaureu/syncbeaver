//! Syncing logic: receive paths to sync from the watcher, run rsync, and handle errors.

use std::{
    ffi::OsStr, os::unix::ffi::OsStrExt, path::Path, process::Stdio, sync::Arc, time::Duration,
};

use anyhow::{Context, Result, anyhow};
use syncbeaver::watcher::WatchEvent;
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    select,
    sync::watch::Sender,
    sync::{OwnedSemaphorePermit, Semaphore, mpsc::Receiver},
    time::sleep,
};

use crate::Backoff;

const QUIESCENCE: Duration = Duration::from_millis(100);
/// Number of failures until the [`Syncer`] state (paths to sync) is reset.
const RESET_AFTER: u64 = 2;

pub(crate) struct Syncer {
    direction: &'static str,
    src: String,
    dest: String,
    args: Vec<String>,
    receiver: Receiver<WatchEvent>,
    /// Paths to sync in the next rsync invocation.
    ///
    /// If [`None`], the next sync will be a full sync.
    paths: Option<Vec<Box<Path>>>,
    /// Shared lock between "to" and "from" syncers to avoid concurrent rsync runs.
    rsync_lock: Arc<Semaphore>,
    idle_sender: Sender<bool>,
}

impl Syncer {
    fn new(
        direction: &'static str,
        src: String,
        dest: String,
        filters: &[String],
        receiver: Receiver<WatchEvent>,
        rsync_lock: Arc<Semaphore>,
        idle_sender: Sender<bool>,
    ) -> Self {
        let args: Vec<_> = filters.iter().map(|f| format!("--filter={f}")).collect();

        Self {
            direction,
            src,
            dest,
            args,
            receiver,
            // Wait for the watcher to be ready before syncing.
            paths: Some(Default::default()),
            rsync_lock,
            idle_sender,
        }
    }

    /// Run rsync with the current paths to sync.
    async fn sync(&mut self, lock_guard: OwnedSemaphorePermit) -> Result<()> {
        let mut cmd = Command::new("rsync");
        if self.paths.is_some() {
            cmd.args(["--files-from=-", "--from0"]);
            cmd.stdin(Stdio::piped());
        }
        cmd.args(&self.args)
            .args([
                "--recursive",
                "--links",
                "--perms",
                "--times",
                "--delete",
                "--delete-missing-args",
                "--",
            ])
            .arg(&self.src)
            .arg(&self.dest)
            .kill_on_drop(true);
        log::debug!(
            "starting rsync direction={} src={} dest={} args={:?} paths={:?}",
            self.direction,
            self.src,
            self.dest,
            self.args,
            self.paths
        );
        let mut child = cmd.spawn().context("failed to spawn rsync")?;
        if let Some(paths) = self.paths.as_deref()
            && let Some(mut stdin) = child.stdin.take()
        {
            for path in paths {
                log::debug!("rsync --files-from entry: {:?}", path);
                stdin
                    .write_all(path.as_os_str().as_bytes())
                    .await
                    .context("failed to write to rsync stdin")?;
                stdin
                    .write_all(&[0])
                    .await
                    .context("failed to write null terminator to rsync stdin")?;
            }
        }
        let status = child.wait().await.context("failed to wait for rsync")?;
        log::trace!(
            "rsync finished direction={} status={}",
            self.direction,
            status
        );
        drop(lock_guard);

        if status.success() {
            self.paths = Some(Default::default());
            Ok(())
        } else {
            Err(anyhow!("rsync exited with status {}", status))
        }
    }

    /// Run the watching and syncing logic: receive paths to sync, run rsync, and handle errors.
    async fn watch_and_sync(&mut self) -> Result<()> {
        let lock_guard = match self.prepare_sync().await {
            Ok(lock_guard) => lock_guard,
            Err(e) => {
                self.reset();
                return Err(e);
            }
        };

        log::info!("starting “{}” rsync", self.direction);
        self.sync(lock_guard).await?;
        log::info!("“{}” rsync finished", self.direction);
        Ok(())
    }

    /// Receive paths to sync from the watcher until a quiescence is observed.
    ///
    /// This function then tries to acquire the rsync lock. The caller should hold on to the lock
    /// guard until rsync finishes to prevent concurrent rsync runs.
    async fn prepare_sync(&mut self) -> Result<OwnedSemaphorePermit> {
        let mut sync_now = self.paths.is_none();
        let mut owned_idle = None;
        loop {
            let nothing_to_sync = if let Some(paths) = self.paths.as_ref()
                && paths.is_empty()
            {
                if owned_idle.is_none() {
                    owned_idle = Some(OwnedIdle::new(self.idle_sender.clone())?);
                }
                true
            } else {
                drop(owned_idle.take());
                false
            };

            let duration = if sync_now || nothing_to_sync {
                Duration::MAX
            } else {
                QUIESCENCE
            };
            let timer = sleep(duration);
            sync_now |= select! {
                e = self.receiver.recv(), if self.paths.is_some() => {
                    self.handle_path(e.context("sender is gone")?)?
                }
                _ = timer => true,
                p = self.rsync_lock.clone().acquire_owned(), if sync_now => {
                    return p.context("failed to acquire rsync lock");
                }
            };
        }
    }

    /// Handle a path event from the watcher by adding it to the list of paths to sync.
    fn handle_path(&mut self, event: WatchEvent) -> Result<bool> {
        let paths = self
            .paths
            .as_mut()
            .expect("handle_path called when full sync has been scheduled");

        let path = match event {
            WatchEvent::Discontinuity => {
                log::debug!("received discontinuity event; scheduling full sync");
                self.reset();
                return Ok(true);
            }
            WatchEvent::Path(ref bytes) => Path::new(OsStr::from_bytes(bytes)),
        };
        log::trace!("received watch path for syncing: {:?}", path);

        // Remove sub-paths: if new path is a prefix of existing paths, remove them.
        // If an existing path is a prefix of the new path, skip adding.
        // Rsync already syncs sub-paths when syncing a parent directory.
        if !paths.iter().any(|p| {
            if path.starts_with(p) {
                log::trace!(
                    "skipping path {:?} since parent {:?} is already queued",
                    path,
                    p
                );
                true
            } else {
                false
            }
        }) {
            let removed: Vec<_> = paths
                .iter()
                .filter(|p| p.starts_with(path))
                .map(|p| p.to_path_buf())
                .collect();
            if !removed.is_empty() {
                log::trace!(
                    "path {:?} supersedes sub-paths; removing {:?}",
                    path,
                    removed
                );
            }
            paths.retain(|p| {
                if p.starts_with(path) {
                    log::trace!(
                        "removing sub-path {:?} since parent {:?} is going to be queued",
                        p,
                        path
                    );
                    false
                } else {
                    true
                }
            });
            paths.push(path.into());
            log::trace!("queued path {:?}", path);
        }

        Ok(false)
    }

    fn reset(&mut self) {
        self.paths = None;
    }
}

pub(crate) async fn do_syncing(
    direction: &'static str,
    src: String,
    dest: String,
    filters: &[String],
    receiver: Receiver<WatchEvent>,
    rsync_lock: Arc<Semaphore>,
    idle_sender: Sender<bool>,
) -> ! {
    let mut syncer = Syncer::new(
        direction,
        src,
        dest,
        filters,
        receiver,
        rsync_lock,
        idle_sender,
    );

    let mut failures_in_a_row: u64 = 0;
    let mut backoff = Backoff::new();
    loop {
        match syncer.watch_and_sync().await {
            Ok(()) => {
                failures_in_a_row = 0;
            }
            Err(error) => {
                log::warn!("syncing {} remote failed: {:#}", direction, error);
                failures_in_a_row += 1;
                if failures_in_a_row >= RESET_AFTER {
                    // Reset state since repeated failures likely indicate that the state is
                    // inconsistent, e.g., a rsync cannot handle a requested sync path. Resetting
                    // means that the next sync will be a full sync.
                    syncer.reset();
                }
                backoff.wait().await;
            }
        }
    }
}

/// While `OwnedIdle` is alive, it keeps signaling that the syncing logic is idle.
///
/// This is done by sending `true` on the idle channel when `OwnedIdle` is created, and sending
/// `false` when it is dropped.
struct OwnedIdle {
    idle_sender: Sender<bool>,
}

impl OwnedIdle {
    fn new(idle_sender: Sender<bool>) -> Result<Self> {
        idle_sender.send(true).context("idle channel closed")?;
        Ok(Self { idle_sender })
    }
}

impl Drop for OwnedIdle {
    fn drop(&mut self) {
        let _ = self.idle_sender.send(false);
    }
}
