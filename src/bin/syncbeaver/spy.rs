use std::{convert::Infallible, process::Stdio};

use anyhow::{Context, anyhow};
use syncbeaver::watcher::WatchEvent;
use tokio::{io::AsyncReadExt, process::Command, sync::mpsc::Sender};

pub(crate) async fn do_spy(
    path: &str,
    filters: &[String],
    sender: &Sender<WatchEvent>,
) -> Result<Infallible, anyhow::Error> {
    let (mut cmd, path) = match path.split_once(':') {
        Some((host, path)) => {
            let mut cmd = Command::new("ssh");
            cmd.args([host, "--", "syncbeaver_notify"]);
            (cmd, path)
        }
        None => (Command::new("syncbeaver_notify"), path),
    };
    let child = cmd
        .arg("--")
        .arg(path)
        .args(filters)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("failed to spawn syncbeaver_notify process on remote host")?;

    let mut child = child;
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
