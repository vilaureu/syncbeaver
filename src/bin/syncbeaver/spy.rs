use std::{convert::Infallible, process::Stdio};

use anyhow::{Context, Result, anyhow};
use syncbeaver::watcher::WatchEvent;
use tokio::io::AsyncWriteExt;
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
    sync::mpsc::Sender,
};

pub(crate) async fn do_spy(
    path: &str,
    filters: &[String],
    sender: &Sender<WatchEvent>,
) -> Result<Infallible> {
    let mut child = match path.split_once(':') {
        Some((host, path)) => spawn_remote(host, path, filters).await?,
        None => spawn_local(path, filters)?,
    };

    let mut output = Vec::new();
    loop {
        let read = child
            .stdout
            .as_mut()
            .unwrap()
            .read_buf(&mut output)
            .await
            .context("reading from remote syncbeaver_notify process failed")?;
        if read == 0 {
            return Err(anyhow!(
                "remote syncbeaver_notify process exited unexpectedly"
            ));
        }
        while let Some((idx, _)) = output.iter().enumerate().find(|&(_, &b)| b == 0) {
            let mut rest = output.split_off(idx + 1);
            std::mem::swap(&mut rest, &mut output);
            assert_eq!(rest.pop(), Some(0));
            let event = rest;
            let event = match event.first() {
                Some(b'1') => WatchEvent::Path(
                    str::from_utf8(&event[1..])
                        .context("could not parse syncbeaver_notify output as unicode")?
                        .into(),
                ),
                Some(b'2') => WatchEvent::Discontinuity,
                _ => return Err(anyhow!("received invalid event from remote watcher")),
            };
            sender.send(event).await.context("receiver closed")?;
        }
    }
}

fn spawn_local(path: &str, filters: &[String]) -> Result<Child> {
    Command::new("syncbeaver_notify")
        .arg("--")
        .arg(path)
        .args(filters)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("failed to spawn syncbeaver_notify process on remote host")
}

async fn spawn_remote(host: &str, path: &str, filters: &[String]) -> Result<Child> {
    let mut child = Command::new("ssh")
        .args([
            host,
            "--",
            "xargs",
            "--null",
            "--",
            "syncbeaver_notify",
            "--",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("failed to spawn syncbeaver_notify process on remote host")?;

    let mut stdin = child.stdin.take().unwrap();
    const WRITE_ERROR: &str = "failed to send arguments to remote syncbeaver_notify process";
    stdin
        .write_all(path.as_bytes())
        .await
        .context(WRITE_ERROR)?;
    stdin.write_all(&[0]).await.context(WRITE_ERROR)?;
    for filter in filters {
        stdin
            .write_all(filter.as_bytes())
            .await
            .context(WRITE_ERROR)?;
        stdin.write_all(&[0]).await.context(WRITE_ERROR)?
    }
    stdin.shutdown().await.context(WRITE_ERROR)?;

    Ok(child)
}
