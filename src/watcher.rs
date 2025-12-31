use std::{
    collections::HashMap,
    convert::Infallible,
    path::{Path, PathBuf},
};

use anyhow::{Context, Error, Result};
use inotify::{EventMask, EventStream, Inotify, WatchDescriptor, WatchMask};
use tokio::sync::mpsc::Sender;
use tokio_stream::StreamExt;

struct Watcher {
    root: PathBuf,
    stream: EventStream<Box<[u8]>>,
    descriptors: HashMap<WatchDescriptor, Box<Path>>,
}

impl Watcher {
    fn new(root: &Path) -> Result<Self> {
        let mut this = Self {
            root: root.to_owned(),
            stream: Inotify::init()
                .and_then(|inotify| inotify.into_event_stream(vec![0; 8192].into_boxed_slice()))
                .context("failed to initialize inotify")?,
            descriptors: Default::default(),
        };
        this.add(root)?;
        Ok(this)
    }

    fn add(&mut self, path: &Path) -> Result<()> {
        // TODO: Apply filters to watches too.
        let descriptor = self
            .stream
            .watches()
            .add(
                path,
                WatchMask::MODIFY | WatchMask::CREATE | WatchMask::DELETE | WatchMask::MOVE,
            )
            .with_context(|| {
                format!(
                    "failed to add inotify watch for '{}'",
                    path.to_string_lossy()
                )
            })?;
        self.descriptors
            .insert(descriptor, path.to_path_buf().into_boxed_path());
        let read_err = || format!("failed to read directory '{}'", path.to_string_lossy());
        for child in path.read_dir().with_context(read_err)? {
            let child = child.with_context(read_err)?;
            if child
                .file_type()
                .with_context(|| {
                    format!(
                        "failed to get file type of '{}'",
                        child.path().to_string_lossy()
                    )
                })?
                .is_dir()
            {
                self.add(&path.join(child.file_name()))?;
            }
        }
        Ok(())
    }

    async fn do_watching(&mut self, sender: &Sender<WatchEvent>) -> Result<Infallible> {
        // Initiate synchronization after we set up all watches.
        sender
            .send(WatchEvent::Discontinuity)
            .await
            .context("receiver has been closed")?;

        loop {
            let event = self
                .stream
                .next()
                .await
                .context("no more inotify events")?
                .context("failed to read inotify events")?;

            let Some(name) = event.name else {
                continue;
            };

            let parent = self
                .descriptors
                .get(&event.wd)
                .context("inotify event with unknown descriptor")?;
            let path = parent.join(name);
            if path.is_dir()
                && event
                    .mask
                    .intersects(EventMask::MOVED_TO | EventMask::CREATE)
            {
                self.add(&path)?;
            }

            // TODO: Delete descriptors when deleted or moved (?).

            let Ok(file) = path.strip_prefix(&self.root) else {
                eprintln!(
                    "warning: inotify event path '{}' is not under root '{}'",
                    path.to_string_lossy(),
                    self.root.to_string_lossy()
                );
                continue;
            };
            // If the receiver shut down for good; so we should exit too.
            sender
                .send(file.to_owned().into())
                .await
                .context("receiver has been closed")?;
        }
    }
}

#[must_use]
pub async fn do_watching(root: &Path, sender: &Sender<WatchEvent>) -> Error {
    let mut watcher = match Watcher::new(root) {
        Ok(watcher) => watcher,
        Err(e) => return e,
    };
    match watcher.do_watching(sender).await {
        Err(e) => e,
    }
}

pub enum WatchEvent {
    Path(PathBuf),
    Discontinuity,
}

impl From<PathBuf> for WatchEvent {
    fn from(path: PathBuf) -> Self {
        WatchEvent::Path(path)
    }
}
