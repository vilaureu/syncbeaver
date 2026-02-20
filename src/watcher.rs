use std::{
    collections::HashMap,
    convert::Infallible,
    path::{Path, PathBuf},
};

use anyhow::{Context, Error, Result};
use inotify::{EventMask, EventStream, Inotify, WatchDescriptor, WatchMask};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::Sender;
use tokio_stream::StreamExt;

use crate::filter::FilterChain;

struct Watcher<'c> {
    root: PathBuf,
    filters: &'c FilterChain,
    stream: EventStream<Box<[u8]>>,
    descriptors: HashMap<WatchDescriptor, Box<Path>>,
}

impl<'c> Watcher<'c> {
    fn new(root: &Path, filters: &'c FilterChain) -> Result<Self> {
        let mut this = Self {
            root: root.to_owned(),
            filters,
            stream: Inotify::init()
                .and_then(|inotify| inotify.into_event_stream(vec![0; 8192].into_boxed_slice()))
                .context("failed to initialize inotify")?,
            descriptors: Default::default(),
        };
        this.add(Path::new(""))?;
        Ok(this)
    }

    fn add(&mut self, path: &Path) -> Result<()> {
        if self.filters.excludes(path) {
            return Ok(());
        }

        // TODO: Ignore any not-found errors that are due to racy file deletions/renames.
        let full_path = self.root.join(path);
        let descriptor = self
            .stream
            .watches()
            .add(
                &full_path,
                WatchMask::MODIFY | WatchMask::CREATE | WatchMask::DELETE | WatchMask::MOVE,
            )
            .with_context(|| {
                format!(
                    "failed to add inotify watch for “{}”",
                    full_path.to_string_lossy()
                )
            })?;
        self.descriptors
            .insert(descriptor, path.to_path_buf().into_boxed_path());
        let read_err = || format!("failed to read directory “{}”", full_path.to_string_lossy());
        for child in full_path.read_dir().with_context(read_err)? {
            let child = child.with_context(read_err)?;
            if child
                .file_type()
                .with_context(|| {
                    format!(
                        "failed to get file type of “{}”",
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
            if self.root.join(&path).is_dir()
                && event
                    .mask
                    .intersects(EventMask::MOVED_TO | EventMask::CREATE)
            {
                self.add(&path)?;
            }

            // TODO: Delete descriptors when deleted or moved (?).

            let path = path.to_str().with_context(|| {
                format!(
                    "watcher encountered non-unicode path '{}'",
                    path.to_string_lossy()
                )
            })?;
            // If the receiver shut down for good; so we should exit too.
            sender
                .send(WatchEvent::Path(path.to_owned()))
                .await
                .context("receiver has been closed")?;
        }
    }
}

#[must_use]
pub async fn do_watching(root: &Path, filters: &FilterChain, sender: &Sender<WatchEvent>) -> Error {
    let mut watcher = match Watcher::new(root, filters) {
        Ok(watcher) => watcher,
        Err(e) => return e,
    };
    match watcher.do_watching(sender).await {
        Err(e) => e,
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum WatchEvent {
    Path(String),
    Discontinuity,
}
