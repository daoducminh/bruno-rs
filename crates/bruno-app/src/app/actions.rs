//! Everything that somebody can do.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bruno_core::filestore::Format;
use bruno_core::interpolate::Vars;
use bruno_engine::collection::tags_included;
use bruno_engine::runner::Mode;
use serde_json::Value;

use super::{App, Owner, Page, Place, Plan, Running, Tab, Target, Tour};
use crate::model::collection::{Collection, Item};
use crate::model::environment::Environment;
use crate::model::json::text;
use crate::model::request::blank_for;
use crate::ui::dialogs::{Dialog, NewItem, Prompts};
use crate::work::{files, runs, Wish};

pub enum Action {
    OpenCollection(PathBuf),
    /// Asks first when something is not saved.
    CloseCollection(PathBuf),
    CloseCollectionNow(PathBuf),
    /// Shows a page until the next one comes.
    Peek(Place),
    /// Shows a page in a tab that stays.
    Open(Place),
    /// Asks first when something is not saved.
    Close(Vec<Place>),
    CloseNow(Vec<Place>),
    /// Takes changes back that are not saved.
    Discard(Vec<Place>),
    Save(Place),
    SaveAll,
    /// Saves pages and goes on when nothing is left that could be lost.
    SaveThen(Vec<Place>, Box<Action>),
    Send(Place),
    SendWith(Place, Vars),
    Stop(Place),
    /// Takes an answer away, with everything that went over the network for it.
    Forget(Owner),
    FetchToken(Place),
    /// Forgets a token of a collection by its name.
    ForgetToken(PathBuf, String),
    Run(Place),
    /// Runs only these requests of a folder.
    RunOnly(Place, Vec<PathBuf>),
    StopRun(Place),
    /// Starts a request without a file.
    NewRequest(PathBuf, Value),
    Show(Dialog),
    /// Asks for a file or folder.
    Ask(Wish),
    /// Shows a file in the file manager.
    Reveal(PathBuf),
    /// Opens or closes a folder in the list.
    Fold(PathBuf, PathBuf),
    FoldAll(PathBuf),
    Move {
        collection: PathBuf,
        path: PathBuf,
        folder: PathBuf,
        before: Option<PathBuf>,
    },
    /// Chooses the environment of a collection.
    Use(PathBuf, Option<String>),
    UseGlobal(Option<String>),
    /// Prepares an answer again, in another form.
    Prepare(Owner),
    /// Tells what has been done, or what went wrong.
    Say(Result<String, String>),
    Leave,
}

impl App {
    pub fn act(&mut self, action: Action) {
        match action {
            Action::OpenCollection(path) => self.open_collection(&path),
            Action::CloseCollection(path) => {
                let changed: Vec<Place> = self.changed_places();
                let changed: Vec<Place> = changed.into_iter().filter(|place| place.collection == path).collect();
                if changed.is_empty() {
                    self.close_collection(&path);
                } else {
                    let then = Box::new(Action::CloseCollectionNow(path));
                    self.dialog = Some(Dialog::Unsaved { changed, then });
                }
            }
            Action::CloseCollectionNow(path) => self.close_collection(&path),
            Action::Peek(place) => self.open(place, false),
            Action::Open(place) => self.open(place, true),
            Action::Close(places) => {
                let changed: Vec<Place> = places.iter().filter(|place| self.is_changed(place)).cloned().collect();
                if changed.is_empty() {
                    self.close(places);
                } else {
                    self.dialog = Some(Dialog::Unsaved { changed, then: Box::new(Action::CloseNow(places)) });
                }
            }
            Action::CloseNow(places) => self.close(places),
            Action::Discard(places) => places.iter().for_each(|place| self.discard(place)),
            Action::Save(place) => self.save(&place),
            Action::SaveAll => {
                for place in self.changed_places() {
                    self.save(&place);
                }
            }
            Action::SaveThen(places, then) => {
                places.iter().for_each(|place| self.save(place));
                if !places.iter().any(|place| self.is_changed(place)) {
                    self.act(*then);
                }
            }
            Action::Send(place) => self.send(&place, None),
            Action::SendWith(place, prompt) => self.send(&place, Some(prompt)),
            Action::Stop(place) => {
                if let Some(running) = self.records.get(place.path()).and_then(|record| record.running.as_ref()) {
                    running.watch.stop();
                }
            }
            Action::Forget(owner) => {
                if let Some(record) = self.record_mut(&owner) {
                    (record.response, record.calls) = (None, Vec::new());
                    record.view.answer = Default::default();
                }
            }
            Action::FetchToken(place) => self.fetch_token(&place),
            Action::ForgetToken(collection, id) => self.tokens.entry(collection).or_default().remove(&id),
            Action::Run(place) => self.run(&place, None),
            Action::RunOnly(place, paths) => self.run(&place, Some(paths)),
            Action::StopRun(place) => {
                if let Some(tour) = self.plans.get(place.path()).and_then(|plan| plan.tour.as_ref()) {
                    tour.watch.stop();
                }
            }
            Action::NewRequest(collection, request) => {
                let Some(open) = self.collection_mut(&collection) else { return };
                let path = open.add_loose(request);
                self.open(Place::new(&collection, Page::Request(path)), true);
            }
            Action::Show(dialog) => self.dialog = Some(dialog),
            Action::Ask(wish) => self.ask(wish),
            Action::Reveal(path) => {
                if reveal(&path).is_err() {
                    self.complain(format!("There is no file manager that shows {}", path.display()));
                }
            }
            Action::Fold(collection, path) => {
                let Some(collection) = self.collection_mut(&collection) else { return };
                if collection.path == path {
                    collection.is_open = !collection.is_open;
                } else if let Some(item) = collection.find_mut(&path) {
                    item.is_open = !item.is_open;
                }
            }
            Action::FoldAll(path) => {
                let Some(collection) = self.collection_mut(&path) else { return };
                let mut folders = Vec::new();
                collection.walk(&mut |item| folders.extend(item.is_open.then(|| item.path.clone())));
                for folder in folders {
                    if let Some(item) = collection.find_mut(&folder) {
                        item.is_open = false;
                    }
                }
            }
            Action::Move { collection, path, folder, before } => {
                let Some(open) = self.collection_mut(&collection) else { return };
                match open.move_item(&path, &folder, before.as_deref()) {
                    Ok(new) => {
                        self.has_moved(&collection, &path, &new);
                        self.unfold(&collection, &new);
                    }
                    Err(message) => self.complain(message),
                }
            }
            Action::Use(path, name) => {
                if let Some(collection) = self.collection_mut(&path) {
                    collection.environment = name;
                }
            }
            Action::UseGlobal(name) => self.global = name,
            Action::Prepare(owner) => self.prepare(&owner),
            Action::Say(Ok(text)) => self.say(text),
            Action::Say(Err(text)) => self.complain(text),
            Action::Leave => {
                self.is_leaving = true;
                self.ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            }
        }
    }

    /// Opens a collection, or those in a folder that is not one itself.
    fn open_collection(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
        let path: PathBuf = path.components().collect();
        let found = files::collections_at(&path);
        if found.is_empty() {
            self.complain(match path.exists() {
                true => format!("There is no collection in {}", path.display()),
                false => format!("{} does not exist", path.display()),
            });
        }
        for path in found {
            self.missing.retain(|(missing, _)| *missing != path);
            self.recent.retain(|recent| *recent != path);
            self.recent.insert(0, path.clone());
            self.recent.truncate(12);
            if let Some(collection) = self.collection_mut(&path) {
                collection.is_open = true;
            } else if !self.loading.contains(&path) {
                self.loading.push(path.clone());
                files::load(&self.messenger, path);
            }
        }
    }

    fn close_collection(&mut self, path: &Path) {
        for running in self.records.iter().filter(|(file, _)| file.starts_with(path)) {
            running.1.running.iter().for_each(|running| running.watch.stop());
        }
        for (_, plan) in self.plans.iter().filter(|(folder, _)| folder.starts_with(path)) {
            plan.tour.iter().for_each(|tour| tour.watch.stop());
        }
        let places = self.tabs.iter().map(|tab| tab.place.clone()).filter(|place| place.collection == path);
        self.close(places.collect());
        self.watchers.remove(path);
        self.collections.retain(|collection| collection.path != path);
        self.loading.retain(|loading| loading != path);
        self.missing.retain(|(missing, _)| missing != path);
        self.records.retain(|file, _| !file.starts_with(path));
        self.plans.retain(|folder, _| !folder.starts_with(path));
        self.views.retain(|folder, _| !folder.starts_with(path));
        self.shown_environments.remove(path);
        self.tokens.remove(path);
        self.memory.collections.remove(path);
    }

    /// Opens the folders above an item, so that the list shows it.
    pub fn unfold(&mut self, collection: &Path, path: &Path) {
        let Some(collection) = self.collection_mut(collection) else { return };
        collection.is_open = true;
        let above: Vec<PathBuf> = collection.trail(path).iter().map(|item| item.path.clone()).collect();
        for folder in above.iter().filter(|folder| *folder != path) {
            if let Some(item) = collection.find_mut(folder) {
                item.is_open = true;
            }
        }
    }

    fn open(&mut self, place: Place, keeps: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.place == place) {
            tab.is_preview &= !keeps;
        } else {
            let tab = Tab { place: place.clone(), is_preview: !keeps };
            let old = self.tabs.iter().position(|old| old.is_preview && old.place.collection == place.collection);
            match old.filter(|_| !keeps) {
                Some(at) => self.tabs[at] = tab,
                None => self.tabs.push(tab),
            }
        }
        self.active = Some(place);
    }

    /// Keeps the page that somebody works with.
    pub fn keep(&mut self, place: &Place) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.place == *place) {
            tab.is_preview = false;
        }
    }

    fn close(&mut self, places: Vec<Place>) {
        for place in places {
            self.discard(&place);
            if let (Some(collection), Page::Request(path)) = (self.collection_mut(&place.collection), &place.page) {
                collection.loose.retain(|item| item.path != *path);
            }
            let Some(at) = self.tabs.iter().position(|tab| tab.place == place) else { continue };
            self.tabs.remove(at);
            if self.active.as_ref() == Some(&place) {
                let is_near = |tab: &&Tab| tab.place.collection == place.collection;
                let next = self.tabs[at..].iter().find(is_near);
                let next = next.or_else(|| self.tabs[..at].iter().rev().find(is_near));
                self.active = next.or(self.tabs.last()).map(|tab| tab.place.clone());
            }
        }
    }

    fn discard(&mut self, place: &Place) {
        let Some(collection) = self.collections.iter_mut().find(|collection| collection.path == place.collection)
        else {
            return;
        };
        match &place.page {
            Page::Request(path) | Page::Folder(path) => {
                if let Some(item) = collection.find_mut(path) {
                    item.draft = None;
                }
            }
            Page::Settings => collection.draft = None,
            Page::Environments => {
                self.globals.iter_mut().chain(&mut collection.environments).for_each(|e| e.draft = None);
            }
            Page::Runner(_) => {}
        }
    }

    fn save(&mut self, place: &Place) {
        let Some(collection) = self.collections.iter_mut().find(|collection| collection.path == place.collection)
        else {
            return;
        };
        let result = match &place.page {
            Page::Request(path) if collection.is_loose(path) => {
                let dialog = NewItem::save_as(collection, path);
                self.dialog = dialog.map(|form| Dialog::NewItem(Box::new(form)));
                return;
            }
            Page::Request(path) | Page::Folder(path) => collection.save(path),
            Page::Settings => collection.save_settings(),
            Page::Environments => {
                let format = collection.format;
                let own = collection.environments.iter_mut().map(|environment| (environment, format));
                let all = own.chain(self.globals.iter_mut().map(|environment| (environment, App::GLOBAL_FORMAT)));
                let secrets = &mut self.secrets;
                all.map(|(environment, format)| environment.save(format, secrets)).fold(Ok(()), Result::and)
            }
            Page::Runner(_) => Ok(()),
        };
        collection.environments.iter_mut().for_each(|environment| environment.reveal(&self.secrets));
        self.sort_collections();
        if let Err(message) = result {
            self.complain(message);
        }
        self.keep(place);
    }

    /// Saves everything that has a file, without a word when it works.
    pub(super) fn save_quietly(&mut self) {
        for place in self.changed_places() {
            let is_loose = self.collection(&place.collection).is_some_and(|c| c.is_loose(place.path()));
            // An environment is saved by hand, because half a name would be a new variable.
            if !is_loose && place.page != Page::Environments {
                self.save(&place);
            }
        }
    }

    fn send(&mut self, place: &Place, prompt: Option<Vars>) {
        let path = place.path().to_path_buf();
        if self.is_running(&path) {
            return;
        }
        let Some(item) = self.item(place) else { return };
        if !item.is_sendable() {
            self.complain("This app can only send HTTP and GraphQL requests");
            return;
        }
        if text(item.now(), "request.url").trim().is_empty() {
            self.complain("Enter an address first");
            return;
        }
        if prompt.is_none() && self.asks_first(place, &path, Action::SendWith) {
            return;
        }
        let Some(job) = self.job(&place.collection, Mode::Standalone, prompt.unwrap_or_default()) else { return };
        let run = self.number();
        let watch = runs::send(&self.messenger, run, job, path.clone());
        self.targets.insert(run, Target::Request(place.clone()));
        let running = Running { run, watch, since: Instant::now(), follower: Default::default() };
        self.records.entry(path).or_default().running = Some(running);
    }

    /// Opens the dialog for the values that a request asks for. Returns whether there are any.
    fn asks_first(&mut self, place: &Place, path: &Path, then: fn(Place, Vars) -> Action) -> bool {
        let Some(job) = self.job(&place.collection, Mode::Standalone, Vars::new()) else { return false };
        // What goes wrong here goes wrong again when the request is sent, and is told then.
        let names = job.prompts(path).unwrap_or_default();
        if names.is_empty() {
            return false;
        }
        self.dialog = Some(Dialog::Prompts(Prompts::new(place.clone(), names, then)));
        true
    }

    fn fetch_token(&mut self, place: &Place) {
        let path = place.path().to_path_buf();
        if self.is_running(&path) {
            return;
        }
        let Some(job) = self.job(&place.collection, Mode::Standalone, Vars::new()) else { return };
        let run = self.number();
        runs::fetch_token(&self.messenger, run, job, path.clone());
        self.targets.insert(run, Target::Request(place.clone()));
        let running = Running { run, watch: Default::default(), since: Instant::now(), follower: Default::default() };
        self.records.entry(path).or_default().running = Some(running);
    }

    /// Runs the requests of a folder, or only some of them.
    pub fn run(&mut self, place: &Place, only: Option<Vec<PathBuf>>) {
        let folder = place.path().to_path_buf();
        let plan = self.plans.entry(folder.clone()).or_default();
        let collection = self.collections.iter().find(|collection| collection.path == place.collection);
        let Some(collection) = collection.filter(|_| !plan.is_running()) else { return };
        let paths = only.unwrap_or_else(|| plan.chosen_paths(collection, &folder));
        let pause = Duration::from_millis(plan.pause.trim().parse().unwrap_or(0));
        if paths.is_empty() {
            self.complain("There is nothing to run");
            return;
        }
        let Some(job) = self.job(&place.collection, Mode::Runner, Vars::new()) else { return };
        let run = self.number();
        let watch = runs::send_all(&self.messenger, run, job, paths.clone(), pause);
        self.targets.insert(run, Target::Tour(place.clone()));
        let tour = Tour { run, watch, paths, legs: Vec::new(), since: Instant::now(), took: None, reason: None };
        if let Some(plan) = self.plans.get_mut(&folder) {
            plan.tour.iter_mut().for_each(|old| old.forget_pictures(&self.ctx));
            (plan.tour, plan.chosen) = (Some(tour), None);
        }
    }

    fn ask(&mut self, wish: Wish) {
        let folder = match &wish {
            Wish::OpenCollection => self.recent.first().and_then(|path| path.parent()).map(Path::to_path_buf),
            Wish::CollectionFolder => match &self.dialog {
                Some(Dialog::NewCollection(form)) => Some(PathBuf::from(&form.parent)),
                _ => None,
            },
            Wish::Field(name) => {
                let page = Path::new(name.split('#').next().unwrap_or_default());
                self.collections.iter().find(|c| page.starts_with(&c.path)).map(|c| c.path.clone())
            }
            Wish::SaveBody(_) => std::env::home_dir(),
        };
        let name = match &wish {
            Wish::SaveBody(owner) => self.record_mut(owner).and_then(|r| r.response.as_ref()).map(suggested_name),
            _ => None,
        };
        files::ask(&self.messenger, wish, folder.as_deref(), &name.unwrap_or_default());
    }

    /// Follows a file or folder that has another path now.
    fn has_moved(&mut self, collection: &Path, from: &Path, to: &Path) {
        if from == to {
            return;
        }
        let new = |path: &Path| -> Option<PathBuf> {
            let rest = path.strip_prefix(from).ok()?;
            Some(if rest.as_os_str().is_empty() { to.into() } else { to.join(rest) })
        };
        let places = self.tabs.iter_mut().map(|tab| &mut tab.place).chain(&mut self.active);
        for place in places.filter(|place| place.collection == collection) {
            if let Page::Request(path) | Page::Folder(path) | Page::Runner(path) = &mut place.page {
                *path = new(path).unwrap_or_else(|| path.clone());
            }
        }
        for target in self.targets.values_mut() {
            let (Target::Request(place) | Target::Tour(place)) = target;
            if let Page::Request(path) | Page::Runner(path) = &mut place.page {
                *path = new(path).unwrap_or_else(|| path.clone());
            }
        }
        let moved: Vec<PathBuf> = self.records.keys().filter(|path| path.starts_with(from)).cloned().collect();
        for path in moved {
            if let (Some(record), Some(new)) = (self.records.remove(&path), new(&path)) {
                self.records.insert(new, record);
            }
        }
        let moved: Vec<PathBuf> = self.plans.keys().filter(|path| path.starts_with(from)).cloned().collect();
        for path in moved {
            if let (Some(plan), Some(new)) = (self.plans.remove(&path), new(&path)) {
                self.plans.insert(new, plan);
            }
        }
    }

    pub fn create_collection(&mut self, parent: &Path, folder: &str, name: &str, format: Format) -> Result<(), String> {
        let path = Collection::create(parent, folder, name, format)?;
        self.open_collection(&path);
        self.open(Place::new(&path, Page::Settings), true);
        Ok(())
    }

    /// Writes a new request and shows it.
    pub fn create_request(
        &mut self,
        collection: &Path,
        folder: &Path,
        file: &str,
        request: Value,
    ) -> Result<(), String> {
        let open = self.collection_mut(collection).ok_or("The collection is not open any more")?;
        let path = open.create_request(folder, file, request)?;
        self.unfold(collection, &path);
        self.open(Place::new(collection, Page::Request(path)), true);
        Ok(())
    }

    pub fn create_folder(&mut self, collection: &Path, parent: &Path, name: &str, folder: &str) -> Result<(), String> {
        let open = self.collection_mut(collection).ok_or("The collection is not open any more")?;
        let path = open.create_folder(parent, name, folder)?;
        if let Some(item) = open.find_mut(&path) {
            item.is_open = true;
        }
        self.unfold(collection, &path);
        Ok(())
    }

    /// Gives a request without a file a place in a folder.
    pub fn save_loose(
        &mut self,
        collection: &Path,
        loose: &Path,
        folder: &Path,
        name: &str,
        file: &str,
    ) -> Result<(), String> {
        let open = self.collection_mut(collection).ok_or("The collection is not open any more")?;
        let mut request = open.find(loose).ok_or("The request is not there any more")?.now().clone();
        request["name"] = name.into();
        let path = open.create_request(folder, file, request)?;
        open.loose.retain(|item| item.path != loose);
        self.has_moved(collection, loose, &path);
        self.unfold(collection, &path);
        Ok(())
    }

    pub fn rename(&mut self, place: &Place, name: &str, file: &str) -> Result<(), String> {
        let open = self.collection_mut(&place.collection).ok_or("The collection is not open any more")?;
        let new = open.rename(place.path(), name, file)?;
        self.has_moved(&place.collection, place.path(), &new);
        Ok(())
    }

    pub fn duplicate(&mut self, place: &Place, name: &str, file: &str) -> Result<(), String> {
        let open = self.collection_mut(&place.collection).ok_or("The collection is not open any more")?;
        let is_folder = open.find(place.path()).is_some_and(|item| item.is_folder);
        let new = open.duplicate(place.path(), name, file)?;
        self.unfold(&place.collection, &new);
        if !is_folder {
            self.open(Place::new(&place.collection, Page::Request(new)), true);
        }
        Ok(())
    }

    pub fn delete(&mut self, place: &Place) -> Result<(), String> {
        let open = self.collection_mut(&place.collection).ok_or("The collection is not open any more")?;
        open.delete(place.path())?;
        self.records.retain(|path, _| !path.starts_with(place.path()));
        self.forget_lost_pages(&place.collection);
        Ok(())
    }

    /// The folder of the environments that a list shows, and the format of its files.
    fn environment_folder(&self, collection: Option<&Path>) -> Result<(PathBuf, Format), String> {
        match collection {
            Some(path) => {
                let open = self.collection(path).ok_or("The collection is not open any more")?;
                Ok((path.join("environments"), open.format))
            }
            None => {
                let store = self.store.as_ref().ok_or("The app has no folder for its settings")?;
                Ok((store.folder.join("environments"), App::GLOBAL_FORMAT))
            }
        }
    }

    /// The environments of a collection, or those for all of them, with the one in use.
    fn environments_mut(
        &mut self,
        collection: Option<&Path>,
    ) -> Result<(&mut Vec<Environment>, &mut Option<String>), String> {
        match collection {
            Some(path) => {
                let open = self.collection_mut(path).ok_or("The collection is not open any more")?;
                Ok((&mut open.environments, &mut open.environment))
            }
            None => Ok((&mut self.globals, &mut self.global)),
        }
    }

    fn read_environments(&mut self, collection: Option<&Path>) {
        match collection {
            Some(path) => self.refresh(path),
            None => self.read_globals(),
        }
    }

    /// Creates an environment for a collection, or for all of them. The first one is used at once.
    pub fn create_environment(
        &mut self,
        collection: Option<&Path>,
        name: &str,
        environment: Value,
    ) -> Result<PathBuf, String> {
        let (folder, format) = self.environment_folder(collection)?;
        let (list, _) = self.environments_mut(collection)?;
        if list.iter().any(|known| known.name.eq_ignore_ascii_case(name)) {
            return Err(format!("There is already an environment “{name}”"));
        }
        let path = Environment::create(&folder, name, format, environment, &mut self.secrets)?;
        self.read_environments(collection);
        let (list, used) = self.environments_mut(collection)?;
        if list.len() == 1 {
            *used = path.file_stem().map(|name| name.to_string_lossy().into_owned());
        }
        Ok(path)
    }

    pub fn rename_environment(
        &mut self,
        collection: Option<&Path>,
        path: &Path,
        name: &str,
    ) -> Result<PathBuf, String> {
        let (_, format) = self.environment_folder(collection)?;
        let (list, _) = self.environments_mut(collection)?;
        let environment = list.iter().find(|e| e.path == path).cloned().ok_or("The environment is gone")?;
        let new = environment.rename(name, format, &mut self.secrets)?;
        // Changes that are not saved go along.
        let (list, used) = self.environments_mut(collection)?;
        if let Some(open) = list.iter_mut().find(|e| e.path == path) {
            open.path = new.clone();
        }
        if used.as_ref() == Some(&environment.name) {
            *used = Some(name.into());
        }
        self.read_environments(collection);
        Ok(new)
    }

    pub fn delete_environment(&mut self, collection: Option<&Path>, path: &Path) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|e| format!("Cannot delete {}: {e}", path.display()))?;
        self.secrets.0.remove(path);
        self.read_environments(collection);
        Ok(())
    }

    /// Starts a request where somebody works at the moment.
    pub fn new_request(&mut self) {
        match self.current().map(|collection| (collection.path.clone(), blank_for(&collection.now().config))) {
            Some((collection, request)) => self.act(Action::NewRequest(collection, request)),
            None => self.complain("Open or create a collection first"),
        }
    }
}

impl Plan {
    pub fn is_running(&self) -> bool {
        self.tour.as_ref().is_some_and(|tour| tour.took.is_none())
    }

    /// All requests that a run could have, in the order that somebody has chosen.
    pub fn candidates<'a>(&self, collection: &'a Collection, folder: &Path) -> Vec<&'a Item> {
        let mut found = Vec::new();
        for item in collection.items_in(folder) {
            let mut add = |item: &'a Item| found.extend((!item.is_folder && item.is_sendable()).then_some(item));
            if self.is_flat {
                add(item);
            } else {
                item.walk(&mut add);
            }
        }
        found.retain(|item| tags_included(&collection.tags_of(&item.path), &self.include, &self.exclude));
        let place = |item: &&Item| self.order.iter().position(|path| *path == item.path).unwrap_or(usize::MAX);
        found.sort_by_key(place);
        found
    }

    fn chosen_paths(&self, collection: &Collection, folder: &Path) -> Vec<PathBuf> {
        let all = self.candidates(collection, folder).into_iter().map(|item| &item.path);
        all.filter(|path| !self.left_out.contains(*path)).cloned().collect()
    }
}

/// A name for the file with an answer.
fn suggested_name(response: &crate::work::follow::Response) -> String {
    let given = response.header("content-disposition").split(';').find_map(|part| {
        let (name, value) = part.split_once('=')?;
        let value = value.trim().trim_matches('"');
        (name.trim().eq_ignore_ascii_case("filename") && !value.is_empty()).then(|| value.to_string())
    });
    let kind = response.content_type().split(';').next().unwrap_or_default().trim().to_lowercase();
    let ending = match kind.rsplit(['/', '+']).next().unwrap_or_default() {
        "json" => "json",
        "html" => "html",
        "xml" => "xml",
        "javascript" => "js",
        "css" => "css",
        "csv" => "csv",
        "png" => "png",
        "jpeg" | "jpg" => "jpg",
        "gif" => "gif",
        "webp" => "webp",
        "pdf" => "pdf",
        "zip" => "zip",
        "plain" => "txt",
        _ if response.body.starts_with(b"{") || response.body.starts_with(b"[") => "json",
        _ => "bin",
    };
    let given = given.map(|name| crate::model::names::file_name(&name)).filter(|name| !name.is_empty());
    given.unwrap_or_else(|| format!("response.{}", if kind == "image/svg+xml" { "svg" } else { ending }))
}

/// Shows a file where it is.
fn reveal(path: &Path) -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-R").arg(path).spawn().map(drop)
    } else if cfg!(windows) {
        std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn().map(drop)
    } else {
        let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        open::that_detached(folder)
    }
}
