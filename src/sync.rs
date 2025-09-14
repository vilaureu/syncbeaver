use std::{
    ffi::OsString,
    io::Write,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

use tokio::{
    pin, select,
    time::{Timeout, sleep},
};
use tokio_stream::{Stream, StreamExt};

pub(crate) struct Syncer {
    src: OsString,
    dest: OsString,
    args: Vec<String>,
}

impl Syncer {
    pub(crate) fn new(src: OsString, dest: OsString, filters: &[String]) -> Self {
        let args: Vec<_> = filters.iter().map(|f| format!("--filter={f}")).collect();

        Self { src, dest, args }
    }

    pub(crate) fn sync(&self, files: Option<&[u8]>) {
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
            .arg(&self.dest);
        let mut child = cmd.spawn().expect("failed to execute rsync");
        if let Some(files) = files
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin.write_all(files).unwrap();
        }
        let status = child.wait().unwrap();

        if !status.success() {
            eprintln!("rsync failed with status: {}", status);
            std::process::exit(status.code().unwrap_or(1));
        }
    }

    pub(crate) async fn sync_loop(&mut self, mut stream: impl Stream<Item = PathBuf> + Unpin) -> ! {
        self.sync(None);

        loop {
            let mut paths = Vec::new();
            let timer = sleep(Duration::MAX);
            pin!(timer);
            loop {
                let path = select! {
                    p = stream.next() => p,
                    _ = &mut timer => break,
                }
                .unwrap();
                if paths.is_empty() {
                    timer.set(sleep(Duration::from_millis(10)));
                }
                let path = path.strip_prefix(&self.src).unwrap();
                paths.extend_from_slice(path.as_os_str().as_bytes());
                paths.push(0);
            }
            self.sync(Some(&paths));
        }
    }
}
