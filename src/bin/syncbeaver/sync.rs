use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

use tokio::{pin, select, sync::mpsc::Receiver, time::sleep};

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

    fn sync(&self, files: Option<&[u8]>) {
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

    async fn sync_loop(&mut self, mut receiver: Receiver<PathBuf>) -> ! {
        self.sync(None);

        loop {
            let mut paths = Vec::new();
            let timer = sleep(Duration::MAX);
            pin!(timer);
            loop {
                let path = select! {
                    p = receiver.recv() => p,
                    _ = &mut timer => break,
                }
                .unwrap();
                if paths.is_empty() {
                    timer.set(sleep(Duration::from_millis(10)));
                }
                paths.extend_from_slice(path.to_str().unwrap().as_bytes());
                paths.push(0);
            }
            self.sync(Some(&paths));
        }
    }
}

pub(crate) async fn do_syncing(
    src: String,
    dest: String,
    filters: &[String],
    receiver: Receiver<PathBuf>,
) -> ! {
    let mut syncer = Syncer::new(src, dest, filters);
    syncer.sync_loop(receiver).await;
}
