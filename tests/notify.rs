mod common;

use std::{fs, process::Stdio};

use syncbeaver::{
    driver::{
        Accumulator,
        notify::{Args, bootstrap_communication},
    },
    watcher::WatchEvent,
};
use tempfile::{TempDir, tempdir};
use tokio::{
    io::AsyncRead,
    pin,
    process::{Child, Command},
    select,
    time::sleep,
};

use crate::common::{WAIT_DURATION, rust_log};

#[tokio::test]
async fn simple() {
    let (dir, child, mut acc) = setup(&[]).await;
    let root = dir.path();

    fs::write(root.join("a"), "").unwrap();
    fs::create_dir(root.join("b")).unwrap();
    expect_output(&mut acc, vec!["a", "b"]).await;

    fs::write(root.join("b/c"), "").unwrap();
    expect_output(&mut acc, vec!["b/c"]).await;

    fs::rename(root.join("b"), root.join("d")).unwrap();
    expect_output(&mut acc, vec!["b", "d"]).await;

    fs::rename(root.join("d/c"), root.join("d/e")).unwrap();
    expect_output(&mut acc, vec!["d/c", "d/e"]).await;

    drop(child);
}

#[tokio::test]
async fn filtered() {
    let (dir, child, mut acc) = setup(&["- /ignore"]).await;
    let root = dir.path();

    fs::create_dir(root.join("ignore")).unwrap();
    fs::write(root.join("ignore/file"), "").unwrap();
    fs::write(root.join("tracked"), "").unwrap();

    expect_output(&mut acc, vec!["tracked"]).await;

    fs::rename(root.join("ignore/file"), root.join("file")).unwrap();
    expect_output(&mut acc, vec!["file"]).await;

    drop(child);
}

#[tokio::test]
async fn epipe() {
    let (dir, mut child, acc) = setup(&["- /ignore"]).await;

    drop(acc);
    // Wait for the child to exit, which should happen when we close our end of its STDOUT:
    let _ = child.wait().await;
    drop(dir);
}

async fn setup(filters: &[&str]) -> (TempDir, Child, Accumulator<impl AsyncRead + Unpin>) {
    let dir = tempdir().unwrap();
    let mut dir_arg = dir.path().to_str().unwrap().to_owned();
    dir_arg.push('/');
    let args = Args {
        dir: dir_arg,
        filters: filters.iter().map(|s| s.to_string()).collect(),
    };

    let mut child = Command::new(env!("CARGO_BIN_EXE_syncbeaver_notify"))
        .env("RUST_LOG", rust_log())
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

    (dir, child, acc)
}

async fn expect_output<R>(acc: &mut Accumulator<R>, mut expected: Vec<&str>)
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
        output.push(String::from_utf8(path).unwrap());
    }
    output.sort_unstable();
    expected.sort_unstable();
    assert_eq!(expected, output);
}
