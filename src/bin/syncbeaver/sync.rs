use std::{convert::Infallible, process::Stdio, time::Duration};

use anyhow::{Context, Error, Result, anyhow};
use syncbeaver::watcher::WatchEvent;
use tokio::{io::AsyncWriteExt, pin, process::Command, select, sync::mpsc::Receiver, time::sleep};

pub(crate) struct Syncer {
    src: String,
    dest: String,
    args: Vec<String>,
}

impl Syncer {
    fn new(src: String, dest: String, filters: &[String]) -> Self {
        let args: Vec<_> = filters.iter().map(|f| format!("--filter={f}")).collect();

        Self { src, dest, args }
    }

    async fn sync(&self, files: Option<&[u8]>) -> Result<()> {
        let mut cmd = Command::new("rsync");
        if files.is_some() {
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
        if let Some(files) = files
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin
                .write_all(files)
                .await
                .context("failed to write to rsync stdin")?;
        }
        let status = child.wait().await.context("failed to wait for rsync")?;

        if status.success() {
            Ok(())
        } else {
            Err(anyhow!("rsync exited with status {}", status))
        }
    }

    async fn sync_loop(&mut self, receiver: &mut Receiver<WatchEvent>) -> Result<Infallible> {
        self.sync(None).await?;

        loop {
            let mut paths = Vec::new();
            let timer = sleep(Duration::MAX);
            pin!(timer);
            let paths = loop {
                let event = select! {
                    e = receiver.recv() => e.context("sender is gone")?,
                    _ = &mut timer => break Some(paths),
                };
                if paths.is_empty() {
                    timer.set(sleep(Duration::from_millis(10)));
                }

                let path = match event {
                    WatchEvent::Discontinuity => break None,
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
            };
            self.sync(paths.as_deref()).await?;
        }
    }
}

pub(crate) async fn do_syncing(
    src: String,
    dest: String,
    filters: &[String],
    receiver: &mut Receiver<WatchEvent>,
) -> Error {
    let mut syncer = Syncer::new(src, dest, filters);
    match syncer.sync_loop(receiver).await {
        Err(e) => e,
    }
}
