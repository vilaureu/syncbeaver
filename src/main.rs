use clap::Parser;
use inotify::{Inotify, WatchMask};
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    os::unix::ffi::OsStrExt,
    process::{Command, Stdio},
};

/// TODO
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Source path
    src: OsString,

    /// Destination path
    dest: OsString,
}

fn main() {
    let args = Args::parse();

    assert_eq!(args.src.as_encoded_bytes().last(), Some(&b'/'));

    let mut inotify = Inotify::init().expect("Failed to initialize inotify");
    inotify
        .watches()
        .add(
            &args.src,
            WatchMask::MODIFY | WatchMask::CREATE | WatchMask::DELETE,
        )
        .expect("Failed to add inotify watch");
    sync(&args.src, &args.dest, None);
    let mut buffer = [0u8; 4096];
    loop {
        let events = inotify
            .read_events_blocking(&mut buffer)
            .expect("Failed to read inotify events");
        let mut files = Vec::new();
        for event in events {
            files.extend_from_slice(event.name.unwrap().as_bytes());
            files.push(0);
        }
        sync(&args.src, &args.dest, Some(&files));
    }
}

fn sync(src: &OsStr, dest: &OsStr, files: Option<&[u8]>) {
    let mut cmd = Command::new("rsync");
    if files.is_some() {
        cmd.args(["--files-from=-", "--from0"]);
        cmd.stdin(Stdio::piped());
    }
    cmd.args([
        "--recursive",
        "--links",
        "--perms",
        "--times",
        "--delete",
        "--verbose",
        "--",
    ])
    .arg(src)
    .arg(dest);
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
