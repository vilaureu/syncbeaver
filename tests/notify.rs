mod common;

use std::{fs, process::Stdio};

use tempfile::tempdir;
use tokio::{
    io::AsyncReadExt,
    pin,
    process::{ChildStdout, Command},
    select,
    time::sleep,
};

use crate::common::{WAIT_DURATION, wait};

#[tokio::test]
async fn test() {
    let dir = tempdir().unwrap();
    let mut dir_arg = dir.path().as_os_str().to_os_string();
    dir_arg.push("/");
    let mut child = Command::new(env!("CARGO_BIN_EXE_syncbeaver_notify"))
        .arg(dir_arg)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    wait();

    fs::write(dir.path().join("a"), "").unwrap();
    fs::create_dir(dir.path().join("b")).unwrap();
    expect_output(&mut stdout, vec!["a", "b"]).await;

    fs::write(dir.path().join("b/c"), "").unwrap();
    expect_output(&mut stdout, vec!["b/c"]).await;

    drop(child);
}

async fn expect_output(stdout: &mut ChildStdout, mut expected: Vec<&str>) {
    let mut output = Vec::new();
    let timer = sleep(WAIT_DURATION);
    pin!(timer);
    loop {
        let read_future = stdout.read_buf(&mut output);
        let result = select! {
            r = read_future => r,
            _ = &mut timer => break,
        };
        assert_ne!(0, result.unwrap(), "unexpected EOF");
    }
    assert_eq!(output.last().cloned(), Some(0));
    output.pop();
    let mut output: Vec<_> = output
        .split(|&b| b == 0)
        .map(|p| str::from_utf8(p).unwrap().to_string())
        .collect();
    output.sort_unstable();
    expected.sort_unstable();
    assert_eq!(expected, output);
}
