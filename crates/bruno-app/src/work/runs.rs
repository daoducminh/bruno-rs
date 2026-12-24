//! Runs requests in threads of their own.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use bruno_core::auth::TokenStore;
use bruno_core::cookies::SharedJar;
use bruno_core::time;
use bruno_engine::collection::Item;
use bruno_engine::prepare::Scopes;
use bruno_engine::runner::{Options, Runner};
use bruno_engine::watch::{Watch, STOPPED};
use bruno_lang::js;
use serde_json::{json, Value};

use super::{Message, Messenger, Traces};
use crate::model::collection::Snapshot;
use crate::model::json::{shown, text};

/// Everything that a run needs to know.
pub struct Job {
    pub collection: Snapshot,
    pub scopes: Scopes,
    pub options: Options,
    pub cookies: SharedJar,
    pub tokens: TokenStore,
}

impl Job {
    fn start(self, watch: Watch) -> (Runner, Traces) {
        let (scopes, tokens) = (self.scopes.clone(), self.tokens.clone());
        let mut runner = Runner::new(self.collection.build(), self.scopes, self.options);
        runner.cookies = self.cookies;
        runner.tokens = self.tokens;
        runner.watch = watch;
        let traces = Traces {
            before: scopes.clone(),
            after: scopes,
            collection: None,
            tokens_before: tokens.clone(),
            tokens_after: tokens,
        };
        (runner, traces)
    }

    /// What a request asks for before it can be sent.
    pub fn prompts(self, path: &Path) -> Result<Vec<String>, String> {
        let (runner, _) = self.start(Watch::default());
        let item = item_at(&runner, path)?;
        runner.prompts_of(&item)
    }

    /// The request as it would be sent, with or without the values of its variables, and the token for it.
    pub fn outline(self, path: &Path, fills: bool) -> Result<(Value, Option<String>), String> {
        let (runner, _) = self.start(Watch::default());
        let item = item_at(&runner, path)?;
        let request = runner.outline_of(&item, fills)?;
        // The token is known by the filled-in names, whether the code shows them or not.
        let filled = if fills { request.clone() } else { runner.outline_of(&item, true)? };
        let [id, url] = ["credentialsId", "accessTokenUrl"].map(|name| text(&filled, &format!("oauth2.{name}")));
        let token = runner.tokens.get(id, url).map(|token| shown(&token["access_token"]));
        Ok((request, token.filter(|token| !token.is_empty())))
    }
}

fn item_at(runner: &Runner, path: &Path) -> Result<Rc<Item>, String> {
    runner.collection.tree_path(path).pop().ok_or_else(|| "The request is not there any more".into())
}

fn finish(runner: Runner, traces: Traces) -> Box<Traces> {
    Box::new(Traces {
        after: runner.scopes,
        collection: runner.changed_collection,
        tokens_after: runner.tokens,
        ..traces
    })
}

/// Tells the window about everything that happens in a run.
fn listen(messenger: &Messenger, run: u64) -> Watch {
    let messenger = messenger.clone();
    Watch::new(move |event| messenger.send(Message::Event { run, at: time::now_ms(), event }))
}

fn failed(message: String) -> Value {
    json!({"status": "error", "error": message, "response": {"status": "error"}})
}

/// Runs one request. A mistake in the engine must not leave the window waiting.
fn attempt(runner: &mut Runner, path: &Path) -> Value {
    let result = catch_unwind(AssertUnwindSafe(|| item_at(runner, path).map(|item| runner.run(&item))));
    match result {
        Ok(Ok(result)) => result,
        Ok(Err(message)) => failed(message),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
            failed(format!("The app made a mistake: {}", text.unwrap_or_default()))
        }
    }
}

/// Sends a request. What it returns can stop it.
pub fn send(messenger: &Messenger, run: u64, job: Job, path: PathBuf) -> Watch {
    let watch = listen(messenger, run);
    let own = watch.clone();
    messenger.spawn(move |messenger| {
        let (mut runner, traces) = job.start(own);
        let result = attempt(&mut runner, &path);
        messenger.send(Message::Done { run, result, traces: finish(runner, traces) });
    });
    watch
}

/// Sends requests one after another, with a pause between them. Scripts can change the order.
pub fn send_all(messenger: &Messenger, run: u64, job: Job, paths: Vec<PathBuf>, pause: Duration) -> Watch {
    let watch = listen(messenger, run);
    let own = watch.clone();
    messenger.spawn(move |messenger| {
        let (mut runner, traces) = job.start(own.clone());
        let reason = run_through(messenger, run, &mut runner, &paths, pause);
        messenger.send(Message::Ended { run, reason, traces: finish(runner, traces) });
    });
    watch
}

fn run_through(
    messenger: &Messenger,
    run: u64,
    runner: &mut Runner,
    paths: &[PathBuf],
    pause: Duration,
) -> Option<String> {
    let (mut index, mut jumps, mut is_first) = (0, 0, true);
    while let Some(path) = paths.get(index) {
        if !std::mem::take(&mut is_first) && !wait(pause, &runner.watch) {
            break;
        }
        messenger.send(Message::Next { run, index });
        let result = attempt(runner, path);
        let next = result.get("nextRequestName").cloned();
        let must_stop = result.get("shouldStopRunnerExecution").is_some_and(js::truthy);
        if runner.watch.is_stopped() {
            break;
        }
        messenger.send(Message::Passed { run, index, result });
        if must_stop {
            return Some("A script stopped the run".into());
        }
        index += 1;
        let Some(next) = next else { continue };
        if next.is_null() {
            return Some("A script ended the run".into());
        }
        jumps += 1;
        if jumps > 10_000 {
            return Some("The scripts jumped 10,000 times, so this could go on forever".into());
        }
        let name = js::to_string(&next);
        let is_meant = |path: &PathBuf| {
            runner.collection.tree_path(path).last().is_some_and(|item| item.name() == Some(name.as_str()))
        };
        // The run goes on with the next one when nothing has this name.
        index = paths.iter().position(is_meant).unwrap_or(index);
    }
    runner.watch.is_stopped().then(|| STOPPED.to_string())
}

/// Returns whether the run may go on after the pause.
fn wait(pause: Duration, watch: &Watch) -> bool {
    let end = Instant::now() + pause;
    while !watch.is_stopped() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    false
}

/// Gets the token of a request without sending the request.
pub fn fetch_token(messenger: &Messenger, run: u64, job: Job, path: PathBuf) {
    let watch = listen(messenger, run);
    messenger.spawn(move |messenger| {
        let (mut runner, traces) = job.start(watch);
        let result = item_at(&runner, &path).and_then(|item| runner.token_of(&item));
        messenger.send(Message::Token { path, result, traces: finish(runner, traces) });
    });
}
