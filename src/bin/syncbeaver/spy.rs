use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use tokio::{io::AsyncReadExt, process::Command, sync::mpsc::Sender};

pub(crate) async fn do_spy(path: &Path, sender: Sender<PathBuf>) -> ! {
    let path = path.as_os_str().to_str().unwrap();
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
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();

    let mut child = child;
    let mut output = Vec::new();
    loop {
        let read = child
            .stdout
            .as_mut()
            .unwrap()
            .read_buf(&mut output)
            .await
            .unwrap();
        assert_ne!(read, 0);
        while let Some((idx, _)) = output.iter().enumerate().find(|&(_, &b)| b == 0) {
            let mut rest = output.split_off(idx + 1);
            std::mem::swap(&mut rest, &mut output);
            assert_eq!(rest.pop(), Some(0));
            let path = rest;
            sender
                .send(String::from_utf8(path).unwrap().into())
                .await
                .unwrap();
        }
    }
}
