use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use inotify::{EventMask, EventStream, Inotify, WatchDescriptor, WatchMask};
use tokio::sync::mpsc::Sender;
use tokio_stream::StreamExt;

pub struct Watcher {
    root: PathBuf,
    stream: EventStream<Box<[u8]>>,
    descriptors: HashMap<WatchDescriptor, Box<Path>>,
}

impl Watcher {
    pub fn new(root: &Path) -> Self {
        let mut this = Self {
            root: root.to_owned(),
            stream: Inotify::init()
                .unwrap()
                .into_event_stream(vec![0; 4096].into_boxed_slice())
                .unwrap(),
            descriptors: Default::default(),
        };
        this.add(root);
        this
    }

    fn add(&mut self, path: &Path) {
        // TODO: Apply filters to watches too.
        let descriptor = self
            .stream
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

    pub async fn do_watching(&mut self, sender: Sender<PathBuf>) -> ! {
        loop {
            let event = self.stream.next().await.unwrap().unwrap();

            let Some(name) = event.name else {
                continue;
            };

            let parent = self.descriptors.get(&event.wd).unwrap();
            let path = parent.join(name);
            if path.is_dir()
                && event
                    .mask
                    .intersects(EventMask::MOVED_TO | EventMask::CREATE)
            {
                self.add(&path);
            }

            // TODO: Delete descriptors when deleted or moved (?).

            let file = path.strip_prefix(&self.root).unwrap();
            sender.send(file.to_owned()).await.unwrap();
        }
    }
}
