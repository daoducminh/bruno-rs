//! What happens away from the window: requests, runs, files and dialogs. Everything answers with a message.

pub mod document;
pub mod files;
pub mod follow;
pub mod runs;

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use bruno_core::auth::TokenStore;
use bruno_core::interpolate::Vars;
use bruno_engine::prepare::Scopes;
use bruno_engine::watch::Event;
use eframe::egui;
use serde_json::Value;

use crate::app::Owner;
use crate::model::collection::Collection;
use document::Document;

/// What a run has left behind besides its answer.
pub struct Traces {
    pub before: Scopes,
    pub after: Scopes,
    pub collection: Option<Vars>,
    pub tokens_before: TokenStore,
    pub tokens_after: TokenStore,
}

/// What somebody chooses a file or a folder for.
#[derive(Clone, PartialEq, Debug)]
pub enum Wish {
    OpenCollection,
    /// The folder for a new collection.
    CollectionFolder,
    /// A file for a field with this name.
    Field(String),
    /// Where to write the body of an answer.
    SaveBody(Owner),
}

pub enum Message {
    Loaded {
        path: PathBuf,
        result: Result<Box<Collection>, String>,
    },
    /// Something in a collection is another one on the disk now.
    FilesChanged(PathBuf),
    /// A line about a run with this number.
    Event {
        run: u64,
        at: i64,
        event: Event,
    },
    /// The run of one request is over.
    Done {
        run: u64,
        result: Value,
        traces: Box<Traces>,
    },
    /// The run of many requests goes on to this one.
    Next {
        run: u64,
        index: usize,
    },
    /// It is done with it.
    Passed {
        run: u64,
        index: usize,
        result: Value,
    },
    /// The run of many requests is over, for a reason if it did not get to the end.
    Ended {
        run: u64,
        reason: Option<String>,
        traces: Box<Traces>,
    },
    /// Somebody asked for a token.
    Token {
        path: PathBuf,
        result: Result<Option<String>, String>,
        traces: Box<Traces>,
    },
    /// A body is ready to be shown. `id` tells which one.
    Document {
        id: u64,
        document: Arc<Document>,
    },
    Chosen {
        wish: Wish,
        path: Option<PathBuf>,
    },
    /// Something that takes long is done, with a line about it.
    Said(Result<String, String>),
}

/// Sends messages to the window and wakes it up.
#[derive(Clone)]
pub struct Messenger {
    sender: Sender<Message>,
    ctx: egui::Context,
}

impl Messenger {
    pub fn new(ctx: egui::Context) -> (Self, Receiver<Message>) {
        let (sender, receiver) = channel();
        (Messenger { sender, ctx }, receiver)
    }

    pub fn send(&self, message: Message) {
        // Nobody listens once the window is closed.
        let _ = self.sender.send(message);
        self.ctx.request_repaint();
    }

    /// Does something in another thread.
    pub fn spawn(&self, work: impl FnOnce(&Messenger) + Send + 'static) {
        let messenger = self.clone();
        std::thread::spawn(move || work(&messenger));
    }
}
