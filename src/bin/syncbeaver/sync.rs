use std::{convert::Infallible, process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow};
use syncbeaver::watcher::WatchEvent;
use tokio::{io::AsyncWriteExt, pin, process::Command, select, sync::mpsc::Receiver, time::sleep};

use crate::Backoff;

const QUIESCENCE: Duration = Duration::from_millis(100);

pub(crate) struct Syncer {
    direction: &'static str,
    src: String,
    dest: String,
    args: Vec<String>,
    receiver: Receiver<WatchEvent>,
    paths: Option<Vec<u8>>,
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
        let mut child = cmd.spawn().context("failed to spawn rsync")?;
        if let Some(paths) = self.paths.as_deref()
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin
                .write_all(paths)
                .await
                .context("failed to write to rsync stdin")?;
        }
        let status = child.wait().await.context("failed to wait for rsync")?;

        if status.success() {
            self.paths = Some(Default::default());
            Ok(())
        } else {
            Err(anyhow!("rsync exited with status {}", status))
        }
    }

    async fn sync_loop(&mut self) -> Result<Infallible> {
        loop {
            if let Some(paths) = self.paths.as_deref()
                && paths.is_empty()
                && let Err(e) = self.receive_paths().await
            {
                self.paths = None;
                return Err(e);
            }

            eprintln!("starting “{}” rsync", self.direction);
            self.sync().await?;
            eprintln!("“{}” rsync finished", self.direction);
        }
    }

    async fn receive_paths(&mut self) -> Result<()> {
        let paths = self
            .paths
            .as_mut()
            .expect("receive_paths called when full sync has been scheduled");
        let timer = sleep(Duration::MAX);
        pin!(timer);
        loop {
            let event = select! {
                e = self.receiver.recv() => e.context("sender is gone")?,
                _ = &mut timer => break,
            };
            timer.set(sleep(QUIESCENCE));

            let path = match event {
                WatchEvent::Discontinuity => {
                    self.paths = None;
                    break;
                }
                WatchEvent::Path(path) => path,
            };
            paths.extend_from_slice(
                path.to_str()
                    .with_context(|| {
                        format!("cannot sync non-unicode path '{}'", path.to_string_lossy())
                    })?
                    .as_bytes(),
            );
            paths.push(0);
        }

        Ok(())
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

    let mut backoff = Backoff::new();
    loop {
        let Err(error) = syncer.sync_loop().await;
        eprintln!("syncing {} remote failed: {:#}", direction, error);
        backoff.wait().await;
    }
}
