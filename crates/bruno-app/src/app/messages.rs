//! Takes in what happens in other threads.

use std::path::Path;

use bruno_core::interpolate::Vars;
use bruno_engine::collection::compare_names;
use bruno_engine::persist;
use bruno_lang::js;
use serde_json::Value;

use super::{Action, App, Leg, Owner, Page, Place, Target};
use crate::model::collection::Collection;
use crate::model::json::{is_set, rows, text};
use crate::ui::dialogs::Dialog;
use crate::ui::tabs::method_of;
use crate::work::files;
use crate::work::follow::{Ending, Line};
use crate::work::{Message, Traces, Wish};

/// How many exchanges a request remembers.
const HISTORY: usize = 100;

impl App {
    pub(super) fn take_messages(&mut self) {
        while let Ok(message) = self.inbox.try_recv() {
            self.take(message);
        }
    }

    pub fn take(&mut self, message: Message) {
        match message {
            Message::Loaded { path, result } => self.take_collection(&path, result),
            Message::FilesChanged(path) => self.refresh(&path),
            Message::Event { run, at, event } => {
                let line = match self.targets.get(&run).cloned() {
                    Some(Target::Request(place)) => {
                        let name = self.title(&place);
                        let record = self.records.get_mut(place.path());
                        let running = record.and_then(|record| record.running.as_mut());
                        running.and_then(|running| running.follower.take(event, at, &name))
                    }
                    Some(Target::Tour(place)) => {
                        let tour = self.plans.get_mut(place.path()).and_then(|plan| plan.tour.as_mut());
                        let leg = tour.and_then(|tour| tour.legs.last_mut());
                        leg.and_then(|leg| leg.follower.take(event, at, &leg.name))
                    }
                    None => None,
                };
                line.into_iter().for_each(|line| self.console.add(line));
            }
            Message::Done { run, result, traces } => self.take_answer(run, &result, *traces),
            Message::Next { run, index } => self.begin_leg(run, index),
            Message::Passed { run, result, .. } => {
                let Some(Target::Tour(place)) = self.targets.get(&run).cloned() else { return };
                let (ctx, number) = (self.ctx.clone(), self.number());
                let tour = self.plans.get_mut(place.path()).and_then(|plan| plan.tour.as_mut());
                let Some(leg) = tour.and_then(|tour| tour.legs.last_mut()) else { return };
                let response = leg.follower.finish(&result);
                leg.record.view.answer.reset(&response, &ctx, number);
                leg.record.response = Some(response);
                leg.record.calls = std::mem::take(&mut leg.follower.calls);
                let (name, calls) = (leg.name.clone(), leg.record.calls.clone());
                self.console.add_calls(&name, &calls);
            }
            Message::Ended { run, reason, traces } => {
                let Some(Target::Tour(place)) = self.targets.remove(&run) else { return };
                if let Some(tour) = self.plans.get_mut(place.path()).and_then(|plan| plan.tour.as_mut()) {
                    tour.took = Some(tour.since.elapsed());
                    tour.reason = reason;
                    // The one that somebody has stopped has no answer.
                    tour.legs.retain(|leg| leg.record.response.is_some());
                }
                self.keep_traces(&place.collection, &traces);
            }
            Message::Token { path, result, traces } => {
                let collection = self.collections.iter().find(|collection| path.starts_with(&collection.path));
                if let Some(path) = collection.map(|collection| collection.path.clone()) {
                    self.keep_traces(&path, &traces);
                }
                self.targets.retain(|_, target| !matches!(target, Target::Request(place) if place.path() == path));
                if let Some(record) = self.records.get_mut(&path) {
                    if let Some(running) = record.running.take() {
                        record.calls.extend(running.follower.calls);
                    }
                }
                match result {
                    Ok(Some(_)) => self.say("There is a new token"),
                    Ok(None) => self.complain("The server gave no token"),
                    Err(message) => self.complain(message),
                }
            }
            Message::Document { id, document } => self.show_document(id, document),
            Message::Chosen { wish, path } => self.take_choice(wish, path.as_deref()),
            Message::Said(Ok(text)) => self.say(text),
            Message::Said(Err(text)) => self.complain(text),
        }
    }

    fn take_collection(&mut self, path: &Path, result: Result<Box<Collection>, String>) {
        self.loading.retain(|loading| loading != path);
        self.missing.retain(|(missing, _)| missing != path);
        let mut collection = match result {
            Ok(collection) => collection,
            Err(message) => {
                self.missing.push((path.into(), message));
                return;
            }
        };
        let standard = text(&collection.saved.config, "presets.defaultEnvironment").to_string();
        collection.environment = Some(standard).filter(|name| !name.is_empty());
        if let Some(session) = self.memory.collections.get(path) {
            collection.is_open = is_set(session, "open");
            collection.environment = session.get("environment").and_then(Value::as_str).map(str::to_string);
            for folder in rows(session, "folders").iter().filter_map(Value::as_str) {
                if let Some(item) = collection.find_mut(&path.join(folder)) {
                    item.is_open = true;
                }
            }
        }
        collection.environments.iter_mut().for_each(|environment| environment.reveal(&self.secrets));
        if let Some(watcher) = files::follow(&self.messenger, path) {
            self.watchers.insert(path.into(), watcher);
        }
        self.collections.retain(|other| other.path != path);
        self.collections.push(*collection);
        self.sort_collections();
        self.forget_lost_pages(path);
    }

    pub(super) fn sort_collections(&mut self) {
        self.collections.sort_by(|a, b| compare_names(a.name(), b.name()).then_with(|| a.path.cmp(&b.path)));
    }

    /// Reads what is another one on the disk now.
    pub fn refresh(&mut self, path: &Path) {
        let Some(collection) = self.collections.iter_mut().find(|collection| collection.path == path) else { return };
        let trouble = collection.refresh();
        collection.environments.iter_mut().for_each(|environment| environment.reveal(&self.secrets));
        if let Some(message) = trouble {
            self.complain(message);
        }
        self.sort_collections();
        self.forget_lost_pages(path);
    }

    /// Closes the pages of files that are gone.
    pub(super) fn forget_lost_pages(&mut self, path: &Path) {
        let Some(collection) = self.collection(path) else { return };
        let is_lost =
            |place: &Place| place.collection == path && place.path() != path && collection.find(place.path()).is_none();
        let lost: Vec<Place> = self.tabs.iter().map(|tab| &tab.place).filter(|place| is_lost(place)).cloned().collect();
        if !lost.is_empty() {
            self.act(Action::CloseNow(lost));
        }
    }

    fn take_answer(&mut self, run: u64, result: &Value, traces: Traces) {
        let Some(Target::Request(place)) = self.targets.remove(&run) else { return };
        self.keep_traces(&place.collection, &traces);
        let ctx = self.ctx.clone();
        let name = self.title(&place);
        let Some(record) = self.records.get_mut(place.path()) else { return };
        let Some(mut running) = record.running.take() else { return };
        let response = running.follower.finish(result);
        let calls = running.follower.calls;
        if let Ending::Failed(message) = &response.ending {
            let at = bruno_core::time::now_ms();
            self.console.add(Line { at, level: "error".into(), text: message.clone(), source: name.clone() });
        }
        self.console.add_calls(&name, &calls);
        record.calls.extend(calls);
        let extra = record.calls.len().saturating_sub(HISTORY);
        record.calls.drain(..extra);
        record.view.answer.reset(&response, &ctx, run);
        record.response = Some(response);
        self.prepare(&Owner::Request(place.path().into()));
    }

    fn begin_leg(&mut self, run: u64, index: usize) {
        let Some(Target::Tour(place)) = self.targets.get(&run).cloned() else { return };
        let Some(path) = self.plans.get(place.path()).and_then(|plan| plan.tour.as_ref()?.paths.get(index).cloned())
        else {
            return;
        };
        let Some(collection) = self.collection(&place.collection) else { return };
        let trail = collection.trail(&path);
        let folders = trail.iter().filter(|item| item.is_folder).map(|item| item.name());
        let item = trail.last();
        let leg = Leg {
            name: item.map_or_else(String::new, |item| item.name().to_string()),
            folder: folders.collect::<Vec<_>>().join(" / "),
            method: item.map_or_else(String::new, |item| method_of(item.now()).to_string()),
            path,
            follower: Default::default(),
            record: Default::default(),
        };
        if let Some(tour) = self.plans.get_mut(place.path()).and_then(|plan| plan.tour.as_mut()) {
            tour.legs.push(leg);
        }
    }

    /// Takes over what a run has done to variables and tokens.
    fn keep_traces(&mut self, path: &Path, traces: &Traces) {
        let store = self.tokens.entry(path.into()).or_default();
        store.merge(&traces.tokens_before, &traces.tokens_after);
        let (before, after) = (&traces.before, &traces.after);
        let mut troubles = Vec::new();
        if let Some(collection) = self.collections.iter_mut().find(|collection| collection.path == path) {
            apply(&mut collection.runtime, &before.runtime, &after.runtime);
            if before.env != after.env {
                let siblings = collection.environments.iter().map(|e| (e.name.clone(), e.saved.clone())).collect();
                let siblings: Vec<(String, Value)> = siblings;
                let mut variables =
                    collection.environment().map(|e| e.variables(&collection.environments)).unwrap_or_default();
                apply(&mut variables, &before.env, &after.env);
                let name = before.env.get("__name__").map(js::to_string);
                let format = collection.format;
                let environment = collection.environments.iter_mut().find(|e| Some(&e.name) == name.as_ref());
                if let Some(environment) = environment {
                    troubles.extend(environment.take(&variables, &siblings, format, &mut self.secrets).err());
                }
            }
            if let Some(variables) = &traces.collection {
                collection.edit(|settings| persist::set_collection(&mut settings.root, variables));
                troubles.extend(collection.save_settings().err());
            }
        }
        if before.global != after.global {
            let mut variables = self.global_environment().map(|e| e.variables(&self.globals)).unwrap_or_default();
            apply(&mut variables, &before.global, &after.global);
            let siblings: Vec<(String, Value)> =
                self.globals.iter().map(|e| (e.name.clone(), e.saved.clone())).collect();
            let name = before.global.get("__name__").map(js::to_string);
            if let Some(environment) = self.globals.iter_mut().find(|e| Some(&e.name) == name.as_ref()) {
                troubles.extend(environment.take(&variables, &siblings, App::GLOBAL_FORMAT, &mut self.secrets).err());
            }
        }
        troubles.into_iter().for_each(|message| self.complain(message));
    }

    fn take_choice(&mut self, wish: Wish, path: Option<&Path>) {
        let Some(path) = path else { return };
        match wish {
            Wish::OpenCollection => {
                self.dialog = None;
                self.act(Action::OpenCollection(path.into()));
            }
            Wish::CollectionFolder => {
                if let Some(Dialog::NewCollection(form)) = &mut self.dialog {
                    form.parent = path.to_string_lossy().into_owned();
                }
            }
            Wish::Field(name) => self.fill_field(&name, path),
            Wish::SaveBody(owner) => {
                let body = self.record_mut(&owner).and_then(|record| record.response.as_ref()).map(|r| r.body.clone());
                let Some(body) = body else { return };
                let path = path.to_path_buf();
                self.messenger.spawn(move |messenger| {
                    let result = std::fs::write(&path, &*body);
                    messenger.send(Message::Said(match result {
                        Ok(()) => Ok(format!("Saved to {}", path.display())),
                        Err(e) => Err(format!("Cannot write {}: {e}", path.display())),
                    }));
                });
            }
        }
    }

    /// Puts a path into the field that somebody has chosen a file for: `<page>#<what>`.
    fn fill_field(&mut self, name: &str, path: &Path) {
        let Some((page, field)) = name.split_once('#') else { return };
        let page = Path::new(page);
        let Some(collection) = self.collections.iter_mut().find(|collection| page.starts_with(&collection.path)) else {
            // It is a field of the preferences.
            if field == "authorities" {
                self.preferences.authorities = path.to_string_lossy().into_owned();
            }
            return;
        };
        // A file in the collection is found on every computer.
        let shown = collection.relative(path).replace('\\', "/");
        if collection.path == page {
            collection.edit(|settings| crate::ui::settings::fill_field(settings, field, &shown));
        } else if let Some(item) = collection.find_mut(page) {
            item.edit(|value| crate::ui::request::fill_field(value, field, &shown));
        }
    }

    /// Asks what to do with changes before the window closes.
    pub(super) fn ask_before_leaving(&mut self, ctx: &eframe::egui::Context) {
        let changed = self.changed_places();
        if changed.is_empty() {
            return;
        }
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::CancelClose);
        self.dialog = Some(Dialog::Leave(changed));
    }

    /// All pages with changes that are not in a file yet.
    pub fn changed_places(&self) -> Vec<Place> {
        let mut places = Vec::new();
        for collection in &self.collections {
            let place = |page| Place::new(&collection.path, page);
            if collection.draft.is_some() {
                places.push(place(Page::Settings));
            }
            if collection.environments.iter().any(|environment| environment.draft.is_some()) {
                places.push(place(Page::Environments));
            }
            collection.walk(&mut |item| {
                if item.is_changed() {
                    let path = item.path.clone();
                    places.push(place(if item.is_folder { Page::Folder(path) } else { Page::Request(path) }));
                }
            });
        }
        if let Some(collection) = self.collections.first() {
            let place = Place::new(&collection.path, Page::Environments);
            if self.globals.iter().any(|environment| environment.draft.is_some()) && !places.contains(&place) {
                places.push(place);
            }
        }
        places
    }
}

/// Does to `now` what has made `after` out of `before`.
fn apply(now: &mut Vars, before: &Vars, after: &Vars) {
    before.keys().filter(|name| !after.contains_key(*name)).for_each(|name| drop(now.shift_remove(name)));
    for (name, value) in after.iter().filter(|(name, value)| before.get(*name) != Some(value)) {
        now.insert(name.clone(), value.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn changes_go_on_top_of_others() {
        let vars = |value: Value| value.as_object().cloned().unwrap();
        let mut now = vars(json!({"a": 1, "b": 2, "mine": 3}));
        apply(&mut now, &vars(json!({"a": 1, "b": 1})), &vars(json!({"a": 5, "b": 1, "c": 6})));
        assert_eq!(now, vars(json!({"a": 5, "b": 2, "mine": 3, "c": 6})));
        apply(&mut now, &vars(json!({"a": 5})), &Vars::new());
        assert_eq!(now, vars(json!({"b": 2, "mine": 3, "c": 6})));
    }
}
