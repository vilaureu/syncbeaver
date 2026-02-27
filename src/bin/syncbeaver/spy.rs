use std::{convert::Infallible, process::Stdio};

use anyhow::{Context, Result};
use syncbeaver::driver::{Args, bootstrap_communication};
use syncbeaver::watcher::WatchEvent;
use tokio::{process::Command, sync::mpsc::Sender};

/// Spy on a remote directory by running `syncbeaver_notify` on the remote host
///
/// The received events are forwarded to the given sender.
pub(crate) async fn do_spy(
    path: &str,
    filters: &[String],
    sender: &Sender<WatchEvent>,
) -> Result<Infallible> {
    let (mut command, path) = match path.split_once(':') {
        Some((host, path)) => {
            let mut command = Command::new("ssh");
            command.args([host, "syncbeaver_notify"]);
            (command, path)
        }
        None => (Command::new("syncbeaver_notify"), path),
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("failed to spawn syncbeaver_notify process on remote host")?;

    let args = Args {
        dir: path.to_owned(),
        filters: filters.to_owned(),
    };
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut acc = bootstrap_communication(&args, stdout, stdin)
        .await
        .context("failed to get remote syncbeaver_notify running")?;

    loop {
        let event = acc
            .next()
            .await
            .context("failed to read from remote syncbeaver_notify")?;
        sender.send(event).await.context("receiver closed")?;
    }
}
