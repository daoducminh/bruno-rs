//! What the app knows and what it can do. The pages read this and ask for actions, which happen after drawing.

pub mod actions;
pub mod messages;
pub mod session;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bruno_core::auth::TokenStore;
use bruno_core::cookies::SharedJar;
use bruno_core::filestore::Format;
use bruno_core::interpolate::Vars;
use bruno_engine::prepare::Scopes;
use bruno_engine::runner::Mode;
use bruno_engine::watch::Watch;
use eframe::egui;
use notify::RecommendedWatcher;

use crate::model::collection::{Collection, Item};
use crate::model::environment::{Environment, Secrets};
use crate::model::preferences::{Look, Preferences, Store};
use crate::model::variables::Variables;
use crate::theme;
use crate::ui::dialogs::Dialog;
use crate::ui::request::View;
use crate::work::document::Document;
use crate::work::follow::{Call, Ending, Follower, Line, Response};
use crate::work::runs::Job;
use crate::work::{Message, Messenger};
pub use actions::Action;

/// What a tab shows. All of them belong to a collection.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    Request(PathBuf),
    Folder(PathBuf),
    /// The collection itself.
    Settings,
    Environments,
    /// Runs all requests of a folder or of the collection.
    Runner(PathBuf),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Place {
    pub collection: PathBuf,
    pub page: Page,
}

impl Place {
    pub fn new(collection: &Path, page: Page) -> Self {
        Place { collection: collection.into(), page }
    }

    pub fn request(collection: &Path, path: &Path) -> Self {
        Place::new(collection, Page::Request(path.into()))
    }

    /// The file or folder that the page is about.
    pub fn path(&self) -> &Path {
        match &self.page {
            Page::Request(path) | Page::Folder(path) | Page::Runner(path) => path,
            Page::Settings | Page::Environments => &self.collection,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Tab {
    pub place: Place,
    /// It gives way to the next page, unless somebody wants to keep it.
    pub is_preview: bool,
}

/// What an answer belongs to.
#[derive(Clone, PartialEq, Debug)]
pub enum Owner {
    Request(PathBuf),
    /// One step of a run: the folder that runs, and the number of the step.
    Leg(PathBuf, usize),
}

/// A request on its way.
pub struct Running {
    pub run: u64,
    pub watch: Watch,
    pub since: Instant,
    pub follower: Follower,
}

/// What there is to show about a request besides its file.
#[derive(Default)]
pub struct Record {
    pub running: Option<Running>,
    pub response: Option<Response>,
    /// What went over the network, oldest first.
    pub calls: Vec<Call>,
    pub view: View,
}

/// One request in a run of many.
pub struct Leg {
    pub path: PathBuf,
    pub name: String,
    /// The folders above it.
    pub folder: String,
    pub method: String,
    pub follower: Follower,
    pub record: Record,
}

/// A run of many requests.
pub struct Tour {
    pub run: u64,
    pub watch: Watch,
    pub paths: Vec<PathBuf>,
    pub legs: Vec<Leg>,
    pub since: Instant,
    /// How long it took, once it is over.
    pub took: Option<Duration>,
    /// Why it did not get to the end.
    pub reason: Option<String>,
}

impl Tour {
    /// How many steps went well, went wrong and were left out.
    pub fn score(&self) -> (usize, usize, usize) {
        let mut score = (0, 0, 0);
        for response in self.legs.iter().filter_map(|leg| leg.record.response.as_ref()) {
            match response.ending {
                Ending::Skipped(_) => score.2 += 1,
                _ if response.is_good() => score.0 += 1,
                _ => score.1 += 1,
            }
        }
        score
    }

    fn forget_pictures(&mut self, ctx: &egui::Context) {
        self.legs.iter_mut().for_each(|leg| leg.record.view.answer.forget_picture(ctx));
    }
}

/// How somebody wants to run a folder.
#[derive(Default)]
pub struct Plan {
    pub is_flat: bool,
    /// In milliseconds.
    pub pause: String,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Requests that somebody has taken out.
    pub left_out: HashSet<PathBuf>,
    /// The order that somebody has chosen.
    pub order: Vec<PathBuf>,
    pub tour: Option<Tour>,
    pub chosen: Option<usize>,
    pub shows_failed_only: bool,
}

/// Who waits for the news of a run.
#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Request(Place),
    Tour(Place),
}

/// What requests and scripts have to say.
#[derive(Default)]
pub struct Console {
    pub is_open: bool,
    pub shows_calls: bool,
    pub lines: VecDeque<Line>,
    pub calls: VecDeque<(String, Call)>,
    pub chosen: Option<usize>,
    pub filter: String,
}

impl Console {
    const LIMIT: usize = 1000;

    pub fn add(&mut self, line: Line) {
        self.lines.push_back(line);
        if self.lines.len() > Self::LIMIT {
            self.lines.pop_front();
        }
    }

    fn add_calls(&mut self, source: &str, calls: &[Call]) {
        self.calls.extend(calls.iter().map(|call| (source.to_string(), call.clone())));
        let extra = self.calls.len().saturating_sub(Self::LIMIT);
        self.calls.drain(..extra);
        self.chosen = self.chosen.and_then(|chosen| chosen.checked_sub(extra));
    }
}

/// A line that comes up for a while.
pub struct Toast {
    pub text: String,
    pub is_error: bool,
    pub until: Instant,
}

/// How much room the parts of the window have.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sizes {
    pub sidebar: f32,
    /// The share of a request next to its answer.
    pub request: f32,
    pub console: f32,
    pub window: [f32; 2],
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes { sidebar: 270.0, request: 0.5, console: 220.0, window: [1280.0, 800.0] }
    }
}

pub struct App {
    pub ctx: egui::Context,
    /// Where the app remembers things. Without it, it forgets them.
    pub store: Option<Store>,
    pub preferences: Preferences,
    pub collections: Vec<Collection>,
    /// Folders that are being read.
    pub loading: Vec<PathBuf>,
    /// Folders that could not be read, and why.
    pub missing: Vec<(PathBuf, String)>,
    pub recent: Vec<PathBuf>,
    /// The environments for all collections.
    pub globals: Vec<Environment>,
    pub global: Option<String>,
    pub secrets: Secrets,
    pub cookies: SharedJar,
    pub tokens: HashMap<PathBuf, TokenStore>,
    pub tabs: Vec<Tab>,
    pub active: Option<Place>,
    pub records: HashMap<PathBuf, Record>,
    pub plans: HashMap<PathBuf, Plan>,
    /// What somebody looks at on the pages of folders and collections.
    pub views: HashMap<PathBuf, crate::ui::settings::View>,
    /// The file of the environment that the page of a collection shows.
    pub shown_environments: HashMap<PathBuf, PathBuf>,
    pub console: Console,
    pub dialog: Option<Dialog>,
    pub toasts: Vec<Toast>,
    pub sizes: Sizes,
    pub is_sidebar_hidden: bool,
    pub filter: String,
    pub actions: Vec<Action>,
    pub messenger: Messenger,
    inbox: Receiver<Message>,
    targets: HashMap<u64, Target>,
    watchers: HashMap<PathBuf, RecommendedWatcher>,
    /// The number of the last run or document.
    count: u64,
    memory: session::Memory,
    /// When somebody has last done something.
    last_input: Instant,
    pub is_leaving: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, store: Option<Store>, open: Vec<PathBuf>) -> Self {
        theme::install(ctx);
        let (messenger, inbox) = Messenger::new(ctx.clone());
        let mut app = App {
            ctx: ctx.clone(),
            store,
            preferences: Preferences::default(),
            collections: Vec::new(),
            loading: Vec::new(),
            missing: Vec::new(),
            recent: Vec::new(),
            globals: Vec::new(),
            global: None,
            secrets: Secrets::default(),
            cookies: SharedJar::default(),
            tokens: HashMap::new(),
            tabs: Vec::new(),
            active: None,
            records: HashMap::new(),
            plans: HashMap::new(),
            views: HashMap::new(),
            shown_environments: HashMap::new(),
            console: Console::default(),
            dialog: None,
            toasts: Vec::new(),
            sizes: Sizes::default(),
            is_sidebar_hidden: false,
            filter: String::new(),
            actions: Vec::new(),
            messenger,
            inbox,
            targets: HashMap::new(),
            watchers: HashMap::new(),
            count: 0,
            memory: session::Memory::default(),
            last_input: Instant::now(),
            is_leaving: false,
        };
        app.recall();
        app.apply_preferences();
        for path in open {
            app.act(Action::OpenCollection(path));
        }
        app
    }

    pub fn apply_preferences(&self) {
        self.ctx.set_theme(match self.preferences.look {
            Look::System => egui::ThemePreference::System,
            Look::Light => egui::ThemePreference::Light,
            Look::Dark => egui::ThemePreference::Dark,
        });
        theme::set_code_size(&self.ctx, self.preferences.code_size);
    }

    fn number(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    pub fn collection(&self, path: &Path) -> Option<&Collection> {
        self.collections.iter().find(|collection| collection.path == path)
    }

    pub fn collection_mut(&mut self, path: &Path) -> Option<&mut Collection> {
        self.collections.iter_mut().find(|collection| collection.path == path)
    }

    /// The collection that somebody works with at the moment.
    pub fn current(&self) -> Option<&Collection> {
        match &self.active {
            Some(place) => self.collection(&place.collection),
            None => self.collections.first(),
        }
    }

    pub fn item(&self, place: &Place) -> Option<&Item> {
        self.collection(&place.collection)?.find(place.path())
    }

    pub fn global_environment(&self) -> Option<&Environment> {
        self.globals.iter().find(|environment| Some(&environment.name) == self.global.as_ref())
    }

    /// Everything that a request, a folder or the settings of a collection can use in braces.
    pub fn variables(&self, place: &Place) -> Variables {
        let Some(collection) = self.collection(&place.collection) else { return Variables::default() };
        let none = TokenStore::default();
        let tokens = self.tokens.get(&place.collection).unwrap_or(&none);
        let trail = match &place.page {
            Page::Request(path) | Page::Folder(path) | Page::Runner(path) => collection.trail(path),
            Page::Settings | Page::Environments => Vec::new(),
        };
        let global = self.global_environment().map(|e| (e, e.variables(&self.globals)));
        Variables::new(collection, &trail, global, tokens)
    }

    fn scopes(&self, collection: &Collection, prompt: Vars) -> Scopes {
        let system = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value)));
        let mut process: Vars = system.map(|(name, value)| (name, value.to_string_lossy().into())).collect();
        process.extend(collection.dotenv.clone());
        Scopes {
            env: collection.environment().map(|e| e.variables(&collection.environments)).unwrap_or_default(),
            runtime: collection.runtime.clone(),
            global: self.global_environment().map(|e| e.variables(&self.globals)).unwrap_or_default(),
            process,
            prompt,
        }
    }

    pub fn job(&self, collection: &Path, mode: Mode, prompt: Vars) -> Option<Job> {
        let collection = self.collection(collection)?;
        Some(Job {
            collection: collection.snapshot(),
            scopes: self.scopes(collection, prompt),
            options: self.preferences.options(mode),
            cookies: self.cookies.clone(),
            tokens: self.tokens.get(&collection.path).cloned().unwrap_or_default(),
        })
    }

    /// Whether a page has changes that are not in a file yet.
    pub fn is_changed(&self, place: &Place) -> bool {
        let Some(collection) = self.collection(&place.collection) else { return false };
        match &place.page {
            Page::Request(path) | Page::Folder(path) => collection.find(path).is_some_and(Item::is_changed),
            Page::Settings => collection.draft.is_some(),
            Page::Environments => {
                self.globals.iter().chain(&collection.environments).any(|environment| environment.draft.is_some())
            }
            Page::Runner(_) => false,
        }
    }

    pub fn title(&self, place: &Place) -> String {
        match &place.page {
            Page::Request(path) | Page::Folder(path) => match self.item(place) {
                Some(item) => item.name().to_string(),
                None => path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            },
            Page::Settings => "Collection".into(),
            Page::Environments => "Environments".into(),
            Page::Runner(path) if *path == place.collection => "Runner".into(),
            Page::Runner(_) => match self.item(place) {
                Some(item) => format!("Runner: {}", item.name()),
                None => "Runner".into(),
            },
        }
    }

    /// The pages of the collection that somebody works with.
    pub fn shown_tabs(&self) -> impl Iterator<Item = &Tab> {
        let collection = self.active.as_ref().map(|place| &place.collection);
        self.tabs.iter().filter(move |tab| Some(&tab.place.collection) == collection)
    }

    /// Lets two tabs change places.
    pub fn exchange_tabs(&mut self, one: &Place, other: &Place) {
        let find = |place: &Place| self.tabs.iter().position(|tab| tab.place == *place);
        if let (Some(one), Some(other)) = (find(one), find(other)) {
            self.tabs.swap(one, other);
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.toast(text.into(), false);
    }

    pub fn complain(&mut self, text: impl Into<String>) {
        self.toast(text.into(), true);
    }

    fn toast(&mut self, text: String, is_error: bool) {
        self.toasts.retain(|toast| toast.text != text);
        let until = Instant::now() + Duration::from_secs(if is_error { 12 } else { 4 });
        self.toasts.push(Toast { text, is_error, until });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn record_mut(&mut self, owner: &Owner) -> Option<&mut Record> {
        match owner {
            Owner::Request(path) => self.records.get_mut(path),
            Owner::Leg(folder, number) => {
                let tour = self.plans.get_mut(folder)?.tour.as_mut()?;
                tour.legs.get_mut(*number).map(|leg| &mut leg.record)
            }
        }
    }

    /// Prepares the body of an answer for the screen. A long one takes a thread of its own.
    pub fn prepare(&mut self, owner: &Owner) {
        const LONG: usize = 200_000;
        let id = self.number();
        let Some(record) = self.record_mut(owner) else { return };
        let Some(response) = &record.response else { return };
        let (body, content_type) = (response.body.clone(), response.content_type().to_string());
        let view = &mut record.view.answer;
        let form = view.form_of(response);
        let (is_pretty, filter) = (view.is_pretty, view.filter.clone());
        let work = move || Document::of_body(&body, &content_type, form, is_pretty, &filter);
        view.wanted = Some(id);
        if response.body.len() > LONG {
            self.messenger.spawn(move |messenger| {
                messenger.send(Message::Document { id, document: Arc::new(work()) });
            });
        } else {
            self.show_document(id, Arc::new(work()));
        }
    }

    fn show_document(&mut self, id: u64, document: Arc<Document>) {
        let tours = self.plans.values_mut().filter_map(|plan| plan.tour.as_mut());
        let legs = tours.flat_map(|tour| &mut tour.legs).map(|leg| &mut leg.record);
        let views = self.records.values_mut().chain(legs).map(|record| &mut record.view.answer);
        if let Some(view) = views.into_iter().find(|view| view.wanted == Some(id)) {
            view.wanted = None;
            view.show(document);
        }
    }

    pub fn is_running(&self, path: &Path) -> bool {
        self.records.get(path).is_some_and(|record| record.running.is_some())
    }

    /// The format of files that a new environment for all collections gets.
    pub const GLOBAL_FORMAT: Format = Format::Yml;
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        crate::ui::show(self, ui);
        self.act_all();
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.remember();
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}

impl App {
    /// What has to happen before each picture.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.take_messages();
        let now = Instant::now();
        self.toasts.retain(|toast| toast.until > now);
        if let Some(next) = self.toasts.iter().map(|toast| toast.until).min() {
            ctx.request_repaint_after(next - now);
        }
        let (is_busy, is_closing, size) = ctx.input(|input| {
            let size = input.viewport().inner_rect.map(|rect| rect.size());
            (!input.events.is_empty(), input.viewport().close_requested(), size)
        });
        if let Some(size) = size.filter(|size| size.x > 100.0) {
            self.sizes.window = [size.x, size.y];
        }
        if is_closing && !self.is_leaving {
            self.ask_before_leaving(ctx);
        }
        if is_busy {
            self.last_input = now;
        }
        // Files are written once nobody has done anything for a moment.
        let rest = Duration::from_millis(900);
        let since = now - self.last_input;
        if since >= rest {
            if self.preferences.saves_itself && self.dialog.is_none() {
                self.save_quietly();
            }
            self.remember();
        } else {
            ctx.request_repaint_after(rest - since + Duration::from_millis(20));
        }
    }

    fn act_all(&mut self) {
        let actions = std::mem::take(&mut self.actions);
        if !actions.is_empty() {
            self.ctx.request_repaint();
        }
        for action in actions {
            self.act(action);
        }
    }
}
