//! Follows the files of collections, and asks for files and folders.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::Duration;

use bruno_engine::collection::detect;
use notify::event::{AccessKind, AccessMode, EventKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use super::{Message, Messenger, Wish};
use crate::model::collection::Collection;

/// Reads a collection.
pub fn load(messenger: &Messenger, path: PathBuf) {
    messenger.spawn(move |messenger| {
        let result = Collection::load(&path).map(Box::new);
        messenger.send(Message::Loaded { path, result });
    });
}

/// The collection at a path, or above it, or those in the folders below it.
pub fn collections_at(path: &Path) -> Vec<PathBuf> {
    if let Some(above) = path.ancestors().find(|path| detect(path).is_some()) {
        return vec![above.into()];
    }
    fn look(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let is_dir = |entry: &std::fs::DirEntry| entry.file_type().is_ok_and(|kind| kind.is_dir());
        for entry in entries.filter(is_dir) {
            let name = entry.file_name();
            let is_other = name == "node_modules" || name.to_string_lossy().starts_with('.');
            if is_other || found.len() >= 50 {
                continue;
            }
            if detect(&entry.path()).is_some() {
                found.push(entry.path());
            } else if depth > 0 {
                look(&entry.path(), depth - 1, found);
            }
        }
    }
    let mut found = Vec::new();
    look(path, 2, &mut found);
    found.sort_unstable();
    found
}

/// Tells about changes in a folder, as long as the result is kept.
pub fn follow(messenger: &Messenger, folder: &Path) -> Option<RecommendedWatcher> {
    let (sender, receiver) = channel::<()>();
    let handler = move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        let is_read = match event.kind {
            EventKind::Access(kind) => kind != AccessKind::Close(AccessMode::Write),
            _ => false,
        };
        let is_elsewhere =
            |path: &PathBuf| path.components().any(|c| matches!(c.as_os_str().to_str(), Some(".git" | "node_modules")));
        if !is_read && !event.paths.iter().all(is_elsewhere) {
            let _ = sender.send(());
        }
    };
    let mut watcher = notify::recommended_watcher(handler).ok()?;
    watcher.watch(folder, RecursiveMode::Recursive).ok()?;
    let folder = folder.to_path_buf();
    messenger.spawn(move |messenger| {
        // Programs write many files at once, or one in several steps.
        while receiver.recv().is_ok() {
            loop {
                match receiver.recv_timeout(Duration::from_millis(120)) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            messenger.send(Message::FilesChanged(folder.clone()));
        }
    });
    Some(watcher)
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Waits for a result in this thread.
fn wait_for<T>(future: impl Future<Output = T>) -> T {
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

/// Shows the system's dialog for a file or folder. Some systems want it to start in the thread of the window.
pub fn ask(messenger: &Messenger, wish: Wish, folder: Option<&Path>, name: &str) {
    let mut dialog = rfd::AsyncFileDialog::new();
    if let Some(folder) = folder.filter(|folder| folder.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    type Answer = std::pin::Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>>;
    let answer: Answer = match &wish {
        Wish::OpenCollection | Wish::CollectionFolder => Box::pin(dialog.pick_folder()),
        Wish::Field(_) => Box::pin(dialog.pick_file()),
        Wish::SaveBody(_) => Box::pin(dialog.set_file_name(name).save_file()),
    };
    messenger.spawn(move |messenger| {
        let path = wait_for(answer).map(|handle| handle.path().to_path_buf());
        messenger.send(Message::Chosen { wish, path });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collections_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let make = |name: &str| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("bruno.json"), "{}").unwrap();
            path
        };
        let (one, two) = (make("apis/one"), make("two"));
        make("node_modules/three");
        std::fs::create_dir(one.join("users")).unwrap();
        assert_eq!(collections_at(folder.path()), [one.clone(), two.clone()]);
        assert_eq!(collections_at(&one.join("users")), [one]);
        assert_eq!(collections_at(&two.join("bruno.json")), [two]);
        assert!(collections_at(&folder.path().join("nothing")).is_empty());
    }

    #[test]
    fn changes_are_told_once() {
        let folder = tempfile::tempdir().unwrap();
        let (messenger, receiver) = Messenger::new(eframe::egui::Context::default());
        let watcher = follow(&messenger, folder.path());
        assert!(watcher.is_some());
        for n in 0..5 {
            std::fs::write(folder.path().join(format!("{n}.bru")), "x").unwrap();
        }
        let message = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(message, Message::FilesChanged(path) if path == folder.path()));
        // Reading is no change.
        std::fs::read(folder.path().join("0.bru")).unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(400)).is_err());
        drop(watcher);
    }

    #[test]
    fn waiting_ends_when_somebody_wakes_the_thread() {
        let mut turns = 0;
        let future = std::future::poll_fn(|context| {
            turns += 1;
            let waker = context.waker().clone();
            std::thread::spawn(move || waker.wake());
            if turns < 3 {
                Poll::Pending
            } else {
                Poll::Ready(turns)
            }
        });
        assert_eq!(wait_for(future), 3);
    }
}
