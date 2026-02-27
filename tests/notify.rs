mod common;

use std::{fs, process::Stdio};

use syncbeaver::{
    driver::{Accumulator, Args, bootstrap_communication},
    watcher::WatchEvent,
};
use tempfile::tempdir;
use tokio::{io::AsyncRead, pin, process::Command, select, time::sleep};

use crate::common::WAIT_DURATION;

#[tokio::test]
async fn test() {
    let dir = tempdir().unwrap();
    let mut dir_arg = dir.path().to_str().unwrap().to_owned();
    dir_arg.push('/');
    let args = Args {
        dir: dir_arg,
        filters: Default::default(),
    };

    let mut child = Command::new(env!("CARGO_BIN_EXE_syncbeaver_notify"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut acc = bootstrap_communication(&args, stdout, stdin).await.unwrap();

    let event = acc.next::<WatchEvent>().await.unwrap();
    assert!(matches!(event, WatchEvent::Discontinuity));

    fs::write(dir.path().join("a"), "").unwrap();
    fs::create_dir(dir.path().join("b")).unwrap();
    expect_output(&mut acc, vec!["a", "b"]).await;

    fs::write(dir.path().join("b/c"), "").unwrap();
    expect_output(&mut acc, vec!["b/c"]).await;

    fs::rename(dir.path().join("b"), dir.path().join("d")).unwrap();
    expect_output(&mut acc, vec!["b", "d"]).await;

    fs::rename(dir.path().join("d/c"), dir.path().join("d/e")).unwrap();
    expect_output(&mut acc, vec!["d/c", "d/e"]).await;

    drop(child);
}

async fn expect_output<R>(acc: &mut Accumulator<R>, expected: Vec<&str>)
where
    R: AsyncRead + Unpin,
{
    let mut output = Vec::new();
    let timer = sleep(WAIT_DURATION);
    pin!(timer);
    loop {
        let read_future = acc.next::<WatchEvent>();
        let event = select! {
            r = read_future => r,
            _ = &mut timer => break,
        }
        .unwrap();
        let WatchEvent::Path(path) = event else {
            panic!();
        };
        output.push(path);
    }
    output.sort_unstable();
    let mut expected_bytes: Vec<Vec<u8>> = expected.iter().map(|s| s.as_bytes().to_vec()).collect();
    expected_bytes.sort_unstable();
    assert_eq!(expected_bytes, output);
}
