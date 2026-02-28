//! Watch for file system changes using _inotify_

use std::{
    collections::HashMap,
    convert::Infallible,
    ffi::OsString,
    io::ErrorKind,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Error, Result, bail};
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
                .and_then(|inotify| inotify.into_event_stream(vec![0; 8192].into()))
                .context("failed to initialize inotify")?,
            descriptors: Default::default(),
        };
        this.add(Path::new(""))?;
        Ok(this)
    }

    /// Add a watch for the given path and all its subdirectories
    fn add(&mut self, path: &Path) -> Result<()> {
        let full_path = self.root.join(path);
        let descriptor = self.stream.watches().add(
            &full_path,
            WatchMask::ATTRIB
                | WatchMask::CREATE
                | WatchMask::DELETE
                | WatchMask::DELETE_SELF
                | WatchMask::MODIFY
                | WatchMask::MOVE
                | WatchMask::DONT_FOLLOW
                | WatchMask::EXCL_UNLINK
                | WatchMask::ONLYDIR,
        );
        if is_non_exists(&descriptor) {
            // Ignore any errors that are due to racy file deletions/renames.
            return Ok(());
        }
        let descriptor = descriptor.with_context(|| {
            format!(
                "failed to add inotify watch for “{}”",
                full_path.to_string_lossy()
            )
        })?;

        // Ignore overwritten entries in the descriptor map.
        // This happens if a watched directory (or any parent) is renamed.
        self.descriptors.insert(descriptor, path.into());

        let read_err = || format!("failed to read directory “{}”", full_path.to_string_lossy());
        let read_dir = full_path.read_dir();
        if is_non_exists(&read_dir) {
            return Ok(());
        }
        for child in read_dir.with_context(read_err)? {
            let child = child.with_context(read_err)?;
            let child_path = path.join(child.file_name());
            let file_type = child.file_type();

            if !is_non_exists(&file_type)
                && file_type
                    .with_context(|| {
                        format!(
                            "failed to get file type of “{}”",
                            child.path().to_string_lossy()
                        )
                    })?
                    .is_dir()
                && !self.filters.excludes(&child_path)
            {
                self.add(&child_path)?;
            }
        }
        Ok(())
    }

    /// Run the watching loop and forward events to the given sender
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
            if event.mask.intersects(EventMask::Q_OVERFLOW) {
                bail!("event queue overflow");
            }

            let parent = self
                .descriptors
                .get(&event.wd)
                .context("inotify event with unknown descriptor")?;
            let path = match event.name {
                Some(name) => parent.join(name),
                None => parent.clone().into(),
            };

            if event.mask.intersects(EventMask::IGNORED) {
                // The watch was removed.
                self.descriptors.remove(&event.wd);
                continue;
            }
            if event.mask.intersects(EventMask::DELETE_SELF) {
                // Ignore remove errors as watch descriptors might have been removed already by a
                // MOVE_FROM.
                let _ = self.stream.watches().remove(event.wd);
            }
            if event.mask.intersects(EventMask::MOVED_FROM) {
                for (wd, p) in &self.descriptors {
                    // The watcher is stored with a wrong path.
                    // Remove it and wait for MOVED_TO to re-create the watcher with the correct
                    // path.
                    if p.starts_with(&path) {
                        let _ = self.stream.watches().remove(wd.clone());
                    }
                }
            }

            if self.filters.excludes(&path) {
                continue;
            }
            if event
                .mask
                .intersects(EventMask::MOVED_TO | EventMask::CREATE)
                && event.mask.intersects(EventMask::ISDIR)
            {
                self.add(&path)?;
            }

            if !event.mask.intersects(
                EventMask::ATTRIB
                    | EventMask::CREATE
                    | EventMask::DELETE
                    | EventMask::DELETE_SELF
                    | EventMask::MODIFY
                    | EventMask::MOVED_FROM
                    | EventMask::MOVED_TO,
            ) {
                // Ignore events like UNMOUNT.
                continue;
            }

            // Convert path to bytes using OsStr methods
            let path_bytes = OsString::from(path).into_vec();
            // If the receiver shut down for good; so we should exit too.
            sender
                .send(WatchEvent::Path(path_bytes))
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
    Path(Vec<u8>),
    /// Indicates a discontinuity in the event stream, i.e., that some events might have been lost.
    Discontinuity,
}

fn is_non_exists<T>(result: &std::io::Result<T>) -> bool {
    if let Err(ref e) = *result
        && matches!(e.kind(), ErrorKind::NotADirectory | ErrorKind::NotFound)
    {
        true
    } else {
        false
    }
}
