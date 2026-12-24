//! What the app remembers between two starts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{App, Page, Place, Sizes, Tab};
use crate::model::environment::{Environment, Secrets};
use crate::model::json::{is_set, rows, text};
use crate::model::preferences::Preferences;
use crate::work::files;

/// What is in the files at the moment, to write only what is new.
#[derive(Default)]
pub struct Memory {
    written: HashMap<&'static str, Value>,
    /// What to do with collections once they are read.
    pub(super) collections: HashMap<PathBuf, Value>,
}

const SETTINGS: &str = "settings.json";
const SESSION: &str = "session.json";
const SECRETS: &str = "secrets.json";
const COOKIES: &str = "cookies.json";

fn text_of(path: &Path) -> Value {
    path.to_string_lossy().into_owned().into()
}

impl Place {
    fn to_json(&self) -> Value {
        let name = match &self.page {
            Page::Request(_) => "request",
            Page::Folder(_) => "folder",
            Page::Settings => "settings",
            Page::Environments => "environments",
            Page::Runner(_) => "runner",
        };
        let relative = self.path().strip_prefix(&self.collection).unwrap_or(Path::new(""));
        json!({"collection": text_of(&self.collection), "page": name, "path": text_of(relative)})
    }

    fn from_json(value: &Value) -> Option<Self> {
        let collection = PathBuf::from(text(value, "collection"));
        let relative = text(value, "path");
        let path = if relative.is_empty() { collection.clone() } else { collection.join(relative) };
        let page = match text(value, "page") {
            "request" => Page::Request(path),
            "folder" => Page::Folder(path),
            "settings" => Page::Settings,
            "environments" => Page::Environments,
            "runner" => Page::Runner(path),
            _ => return None,
        };
        Some(Place { collection, page })
    }
}

impl App {
    /// Reads everything that was there the last time.
    pub(super) fn recall(&mut self) {
        let Some(store) = self.store.clone() else { return };
        self.preferences = Preferences::from_json(&store.read(SETTINGS).unwrap_or_default());
        self.secrets = Secrets::from_json(&store.read(SECRETS).unwrap_or_default());
        let cookies = store.read(COOKIES).unwrap_or_default();
        for cookie in cookies.as_array().into_iter().flatten() {
            self.cookies.lock().put(cookie);
        }
        self.read_globals();

        let session = store.read(SESSION).unwrap_or_default();
        self.global = session.get("global").and_then(Value::as_str).map(str::to_string);
        self.recent = rows(&session, "recent").iter().filter_map(Value::as_str).map(PathBuf::from).collect();
        self.is_sidebar_hidden = is_set(&session, "sidebarHidden");
        self.console.is_open = is_set(&session, "consoleOpen");
        let standard = Sizes::default();
        let size = |path: &str, other: f32, least: f32, most: f32| {
            let value = bruno_lang::js::get(&session, path).and_then(Value::as_f64);
            value.map_or(other, |value| (value as f32).clamp(least, most))
        };
        self.sizes = Sizes {
            sidebar: size("sizes.sidebar", standard.sidebar, 160.0, 800.0),
            request: size("sizes.request", standard.request, 0.1, 0.9),
            console: size("sizes.console", standard.console, 100.0, 1200.0),
            window: [
                size("sizes.width", standard.window[0], 640.0, 8000.0),
                size("sizes.height", standard.window[1], 420.0, 8000.0),
            ],
        };
        for tab in rows(&session, "tabs") {
            let Some(place) = Place::from_json(tab) else { continue };
            self.tabs.push(Tab { place, is_preview: is_set(tab, "preview") });
        }
        self.active = session.get("active").and_then(Place::from_json);
        for collection in rows(&session, "collections") {
            let path = PathBuf::from(text(collection, "path"));
            self.memory.collections.insert(path.clone(), collection.clone());
            self.loading.push(path.clone());
            files::load(&self.messenger, path);
        }
        for (name, value) in
            [(SETTINGS, self.preferences.to_json()), (SECRETS, self.secrets.to_json()), (COOKIES, cookies)]
        {
            self.memory.written.insert(name, value);
        }
    }

    pub fn read_globals(&mut self) {
        let Some(store) = &self.store else { return };
        let known = std::mem::take(&mut self.globals);
        self.globals = Environment::read_all(&store.folder.join("environments"), App::GLOBAL_FORMAT, known);
        self.globals.iter_mut().for_each(|environment| environment.reveal(&self.secrets));
    }

    fn session(&self) -> Value {
        let mut collections: Vec<Value> = Vec::new();
        for collection in &self.collections {
            let mut folders = Vec::new();
            collection.walk(&mut |item| {
                if item.is_folder && item.is_open {
                    folders.push(Value::from(collection.relative(&item.path)));
                }
            });
            collections.push(json!({
                "path": text_of(&collection.path), "open": collection.is_open, "folders": folders,
                "environment": collection.environment,
            }));
        }
        // Those that are not read yet stay as they were.
        let others = self.loading.iter().chain(self.missing.iter().map(|(path, _)| path));
        collections.extend(others.map(|path| {
            let known = self.memory.collections.get(path).cloned();
            known.unwrap_or_else(|| json!({"path": text_of(path), "open": true, "folders": []}))
        }));
        let is_loose = |place: &Place| self.collection(&place.collection).is_some_and(|c| c.is_loose(place.path()));
        let tabs = self.tabs.iter().filter(|tab| !is_loose(&tab.place)).map(|tab| {
            let mut value = tab.place.to_json();
            value["preview"] = tab.is_preview.into();
            value
        });
        json!({
            "collections": collections,
            "global": self.global,
            "tabs": tabs.collect::<Vec<_>>(),
            "active": self.active.as_ref().map(Place::to_json),
            "recent": self.recent.iter().map(|path| text_of(path)).collect::<Vec<_>>(),
            "sidebarHidden": self.is_sidebar_hidden,
            "consoleOpen": self.console.is_open,
            "sizes": {
                "sidebar": self.sizes.sidebar, "request": self.sizes.request, "console": self.sizes.console,
                "width": self.sizes.window[0], "height": self.sizes.window[1],
            },
        })
    }

    /// Writes what is new since the last time.
    pub fn remember(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let all = [
            (SETTINGS, self.preferences.to_json()),
            (SECRETS, self.secrets.to_json()),
            (COOKIES, self.cookies.lock().all().into()),
            (SESSION, self.session()),
        ];
        for (name, value) in all {
            if self.memory.written.get(name) == Some(&value) {
                continue;
            }
            let result = store.write(name, &value);
            // It would fail again and again, so it counts as written.
            self.memory.written.insert(name, value);
            if let Err(message) = result {
                self.complain(message);
            }
        }
    }
}
