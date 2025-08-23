use clap::Parser;
use inotify::{Inotify, WatchMask};
use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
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
    sync(&args.src, &args.dest);
    let mut buffer = [0u8; 4096];
    loop {
        let events = inotify
            .read_events_blocking(&mut buffer)
            .expect("Failed to read inotify events");
        for event in events {
            sync(
                Path::new(&args.src).join(event.name.unwrap()),
                Path::new(&args.dest).join(event.name.unwrap()),
            );
        }
    }
}

fn sync(src: impl AsRef<OsStr>, dest: impl AsRef<OsStr>) {
    let status = Command::new("rsync")
        .args([
            "--recursive",
            "--links",
            "--perms",
            "--times",
            "--delete",
            "--",
        ])
        .arg(src)
        .arg(dest)
        .status()
        .expect("failed to execute rsync");

    if !status.success() {
        eprintln!("rsync failed with status: {}", status);
        std::process::exit(status.code().unwrap_or(1));
    }
}
