use clap::Parser;
use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io::Write,
    path::Path,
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

    /// Filter rules to pass to rsync
    #[arg(long, short)]
    filter: Vec<String>,
}

fn main() {
    let args = Args::parse();

    assert_eq!(args.src.as_encoded_bytes().last(), Some(&b'/'));

    let rsync_filters: Vec<_> = args
        .filter
        .iter()
        .map(|f| format!("--filter={f}"))
        .collect();

    let mut watcher = Watcher::default();
    watcher.add(Path::new(&args.src));
    sync(&args.src, &args.dest, None, &rsync_filters);
    let mut buffer = [0u8; 4096];
    loop {
        let events = watcher
            .inotify
            .read_events_blocking(&mut buffer)
            .expect("Failed to read inotify events");
        let mut files = Vec::new();
        for event in events {
            let Some(name) = event.name else {
                continue;
            };

            let parent = watcher.descriptors.get(&event.wd).unwrap();
            let path = parent.join(name);
            if path.is_dir()
                && event
                    .mask
                    .intersects(EventMask::MOVED_TO | EventMask::CREATE)
            {
                watcher.add(&path);
            }

            // TODO: Delete descriptors when deleted or moved (?).

            let file = path.strip_prefix(&args.src).unwrap();
            files.extend_from_slice(file.as_os_str().as_encoded_bytes());
            files.push(0);
        }
        sync(&args.src, &args.dest, Some(&files), &rsync_filters);
    }
}

struct Watcher {
    pub(crate) inotify: Inotify,
    pub(crate) descriptors: HashMap<WatchDescriptor, Box<Path>>,
}

impl Default for Watcher {
    fn default() -> Self {
        Self {
            inotify: Inotify::init().unwrap(),
            descriptors: Default::default(),
        }
    }
}

impl Watcher {
    fn add(&mut self, path: &Path) {
        // TODO: Apply filters to watches too.
        let descriptor = self
            .inotify
            .watches()
            .add(
                path,
                WatchMask::MODIFY | WatchMask::CREATE | WatchMask::DELETE | WatchMask::MOVE,
            )
            .unwrap();
        self.descriptors
            .insert(descriptor, path.to_path_buf().into_boxed_path());
        for child in path.read_dir().unwrap() {
            let child = child.unwrap();
            if child.file_type().unwrap().is_dir() {
                self.add(&path.join(child.file_name()));
            }
        }
    }
}

fn sync(src: &OsStr, dest: &OsStr, files: Option<&[u8]>, args: &[String]) {
    let mut cmd = Command::new("rsync");
    if files.is_some() {
        cmd.args(["--files-from=-", "--from0"]);
        cmd.stdin(Stdio::piped());
    }
    cmd.args(args)
        .args([
            "--recursive",
            "--links",
            "--perms",
            "--times",
            "--delete",
            "--delete-missing-args",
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
