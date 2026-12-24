//! Lets an interface follow requests while they run, and stop them. Nobody follows the runs of the
//! command line, which prints what it has to say.

use std::collections::HashMap;
use std::fmt;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use crate::http::{Error, Headers, Reply};
use crate::inspect::Look;
use crate::style;

/// What a request that goes over the network is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Purpose {
    /// It is the one that runs.
    #[default]
    Request,
    /// It fetches a token for that one.
    Token,
    /// A script sent it.
    Script,
}

/// The scripts of a request, in the order in which they run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    PreRequest,
    PostResponse,
    Tests,
}

impl Phase {
    pub fn title(self) -> &'static str {
        match self {
            Phase::PreRequest => "Pre-Request Script",
            Phase::PostResponse => "Post-Response Script",
            Phase::Tests => "Test Script",
        }
    }
}

/// What happens while a request runs. Every exchange with a server belongs to a call. A call has more
/// than one when the server redirects, or asks for a login first.
#[derive(Clone, Debug)]
pub enum Event {
    /// A script calls `console.log` or one of its relatives.
    Console {
        level: String,
        values: Vec<Value>,
        text: String,
    },
    /// Something is wrong, but the request goes on.
    Warning(String),
    /// A script begins.
    Script(Phase),
    /// A script failed. `place` shows the lines around the mistake.
    ScriptFailed {
        phase: Phase,
        message: String,
        place: String,
    },
    /// The request uses variables that nobody has given a value.
    Unknown(Vec<String>),
    /// A script gave the response another body.
    Body(Value),
    /// `bru.runRequest` begins with this request, or is done with it.
    Nested(Option<String>),
    /// A line about the connection.
    Note {
        call: u64,
        text: String,
    },
    Sent {
        call: u64,
        purpose: Purpose,
        method: String,
        url: String,
        headers: Headers,
        body: Vec<u8>,
    },
    Received {
        call: u64,
        reply: Reply,
        millis: u64,
    },
    Failed {
        call: u64,
        message: String,
        millis: u64,
    },
}

type Listener = dyn Fn(Event) + Send + Sync;

struct Shared {
    listener: Box<Listener>,
    is_stopped: AtomicBool,
    calls: AtomicU64,
    /// The open connections, to be closed when the run is stopped.
    sockets: Mutex<HashMap<u64, TcpStream>>,
}

/// Who follows a run, if anybody does. Clones belong to the same run.
#[derive(Clone, Default)]
pub struct Watch {
    shared: Option<Arc<Shared>>,
    call: u64,
    purpose: Purpose,
}

impl fmt::Debug for Watch {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Watch").field("is_on", &self.is_on()).field("call", &self.call).finish()
    }
}

/// What a run says that somebody has stopped.
pub const STOPPED: &str = "Request cancelled";

impl Watch {
    /// `listener` gets everything that happens, from any thread.
    pub fn new(listener: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let shared = Shared {
            listener: Box::new(listener),
            is_stopped: AtomicBool::new(false),
            calls: AtomicU64::new(0),
            sockets: Mutex::default(),
        };
        Watch { shared: Some(Arc::new(shared)), ..Watch::default() }
    }

    /// Whether somebody follows. Then nothing may be printed.
    pub fn is_on(&self) -> bool {
        self.shared.is_some()
    }

    /// Calls `event` only when somebody follows.
    pub fn tell(&self, event: impl FnOnce() -> Event) {
        if let Some(shared) = &self.shared {
            (shared.listener)(event());
        }
    }

    /// Tells about something that is wrong, or prints it.
    pub fn warn(&self, line: &str) {
        match self.is_on() {
            true => self.tell(|| Event::Warning(line.into())),
            false => eprintln!("{line}"),
        }
    }

    /// How values look in a warning.
    pub(crate) fn errors(&self) -> Look {
        if self.is_on() {
            Look { colors: false, raw: false }
        } else {
            style::errors()
        }
    }

    /// How values look on the console.
    pub(crate) fn output(&self) -> Look {
        if self.is_on() {
            Look { colors: false, raw: false }
        } else {
            style::output()
        }
    }

    pub(crate) fn note(&self, text: impl FnOnce() -> String) {
        self.tell(|| Event::Note { call: self.call, text: text() });
    }

    /// The same for one more call over the network.
    pub(crate) fn call(&self, purpose: Purpose) -> Self {
        let call = self.shared.as_ref().map_or(0, |shared| shared.calls.fetch_add(1, Ordering::Relaxed) + 1);
        Watch { call, purpose, ..self.clone() }
    }

    pub(crate) fn sent(&self, method: &str, url: &str, headers: &Headers, body: Option<&[u8]>) {
        self.tell(|| Event::Sent {
            call: self.call,
            purpose: self.purpose,
            method: method.into(),
            url: url.into(),
            headers: headers.clone(),
            body: body.unwrap_or_default().into(),
        });
    }

    pub(crate) fn answered(&self, result: &Result<Reply, Error>, millis: u64) {
        self.tell(|| match result {
            Ok(reply) => Event::Received { call: self.call, reply: reply.clone(), millis },
            Err(e) => Event::Failed { call: self.call, message: e.message.clone(), millis },
        });
    }

    /// Ends the run as soon as possible. What waits for a server gets an error.
    pub fn stop(&self) {
        let Some(shared) = &self.shared else { return };
        shared.is_stopped.store(true, Ordering::SeqCst);
        for socket in shared.sockets.lock().unwrap_or_else(PoisonError::into_inner).values() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.as_ref().is_some_and(|shared| shared.is_stopped.load(Ordering::SeqCst))
    }

    /// An error once the run is stopped.
    pub fn check(&self) -> Result<(), Error> {
        if self.is_stopped() {
            Err(Error::coded("ERR_CANCELED", STOPPED))
        } else {
            Ok(())
        }
    }

    /// Closes this connection when the run is stopped, as long as the result is kept.
    pub(crate) fn guard(&self, socket: &TcpStream) -> Result<Guard, Error> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if let Some(shared) = &self.shared {
            let socket = socket.try_clone().map_err(|e| Error::new(e.to_string()))?;
            shared.sockets.lock().unwrap_or_else(PoisonError::into_inner).insert(id, socket);
        }
        // Whoever stops the run closes the connections after saying so.
        self.check()?;
        Ok(Guard { shared: self.shared.clone(), id })
    }
}

/// Holds the place of an open connection.
pub(crate) struct Guard {
    shared: Option<Arc<Shared>>,
    id: u64,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            shared.sockets.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
        }
    }
}
