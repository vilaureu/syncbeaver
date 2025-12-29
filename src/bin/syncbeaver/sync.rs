use std::{convert::Infallible, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Error, Result, anyhow};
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
        cmd.kill_on_drop(true);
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
            .arg(&self.dest);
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

    async fn sync_loop(&mut self, receiver: &mut Receiver<PathBuf>) -> Result<Infallible> {
        self.sync(None).await?;

        loop {
            let mut paths = Vec::new();
            let timer = sleep(Duration::MAX);
            pin!(timer);
            loop {
                let path = select! {
                    p = receiver.recv() => p.context("sender is gone")?,
                    _ = &mut timer => break,
                };
                if paths.is_empty() {
                    timer.set(sleep(Duration::from_millis(10)));
                }
                paths.extend_from_slice(
                    path.to_str()
                        .with_context(|| {
                            format!("cannot sync non-unicode path '{}'", path.to_string_lossy())
                        })?
                        .as_bytes(),
                );
                paths.push(0);
            }
            self.sync(Some(&paths)).await?;
        }
    }
}

pub(crate) async fn do_syncing(
    src: String,
    dest: String,
    filters: &[String],
    receiver: &mut Receiver<PathBuf>,
) -> Error {
    let mut syncer = Syncer::new(src, dest, filters);
    syncer.sync_loop(receiver).await.unwrap_err()
}
