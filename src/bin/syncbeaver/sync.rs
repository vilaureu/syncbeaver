//! Syncing logic: receive paths to sync from the watcher, run rsync, and handle errors.

use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow};
use syncbeaver::watcher::WatchEvent;
use tokio::{io::AsyncWriteExt, process::Command, select, sync::mpsc::Receiver, time::sleep};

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
}

impl Syncer {
    fn new(
        direction: &'static str,
        src: String,
        dest: String,
        filters: &[String],
        receiver: Receiver<WatchEvent>,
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
        }
    }

    /// Run rsync with the current paths to sync.
    async fn sync(&mut self) -> Result<()> {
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

        if status.success() {
            self.paths = Some(Default::default());
            Ok(())
        } else {
            Err(anyhow!("rsync exited with status {}", status))
        }
    }

    /// Run the watching and syncing logic: receive paths to sync, run rsync, and handle errors.
    async fn watch_and_sync(&mut self) -> Result<()> {
        if self.paths.is_some()
            && let Err(e) = self.receive_paths().await
        {
            self.reset();
            return Err(e);
        }

        log::info!("starting “{}” rsync", self.direction);
        self.sync().await?;
        log::info!("“{}” rsync finished", self.direction);
        Ok(())
    }

    /// Receive paths to sync from the watcher until a quiescence is observed.
    async fn receive_paths(&mut self) -> Result<()> {
        let paths = self
            .paths
            .as_mut()
            .expect("receive_paths called when full sync has been scheduled");
        loop {
            let duration = if paths.is_empty() {
                Duration::MAX
            } else {
                QUIESCENCE
            };
            let timer = sleep(duration);
            let event = select! {
                e = self.receiver.recv() => e.context("sender is gone")?,
                _ = timer => break,
            };

            let path = match event {
                WatchEvent::Discontinuity => {
                    log::debug!("received discontinuity event; scheduling full sync");
                    self.reset();
                    break;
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
        }

        Ok(())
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
) -> ! {
    let mut syncer = Syncer::new(direction, src, dest, filters, receiver);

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
