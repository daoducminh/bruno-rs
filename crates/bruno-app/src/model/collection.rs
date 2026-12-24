//! A collection that is open: its files, and what somebody has changed since they were read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use bruno_core::files::read_text;
use bruno_core::filestore::{self, normalize_tags, Format};
use bruno_core::interpolate::Vars;
use bruno_core::yml;
use bruno_engine::collection::{self as engine, detect, in_order};
use bruno_lang::{js, json as reader};
use serde_json::{json, Value};

use super::environment::Environment;
use super::json::{put, rows, text};
use super::names::{file_name, free_path};
use super::request::{blank, for_file};

/// Tells whether a file is another one than before.
pub type Stamp = (Option<SystemTime>, u64);

pub fn stamp(path: &Path) -> Option<Stamp> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.modified().ok(), info.len()))
}

fn read(path: &Path) -> Result<String, String> {
    read_text(path).map_err(|e| e.message)
}

fn write(path: &Path, content: &str) -> Result<(), String> {
    std::fs::write(path, content).map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

/// A request or a folder.
#[derive(Clone, Debug)]
pub struct Item {
    /// The file of a request, or the folder.
    pub path: PathBuf,
    pub is_folder: bool,
    /// What the file says. A folder has its settings under `root`.
    pub saved: Value,
    /// The same with changes that are not in the file yet.
    pub draft: Option<Value>,
    pub items: Vec<Item>,
    /// Whether the list shows what is in this folder.
    pub is_open: bool,
    /// Why the file cannot be read.
    pub error: Option<String>,
    stamp: Option<Stamp>,
}

impl Item {
    /// With all changes.
    pub fn now(&self) -> &Value {
        self.draft.as_ref().unwrap_or(&self.saved)
    }

    pub fn is_changed(&self) -> bool {
        self.draft.is_some()
    }

    pub fn name(&self) -> &str {
        let named = if self.is_folder { text(self.now(), "root.meta.name") } else { "" };
        let named = if named.is_empty() { text(self.now(), "name") } else { named };
        if named.is_empty() {
            self.path.file_stem().and_then(|name| name.to_str()).unwrap_or_default()
        } else {
            named
        }
    }

    /// What kind of request it is, like `http-request`.
    pub fn kind(&self) -> &str {
        text(self.now(), "type")
    }

    /// Whether the app can send it.
    pub fn is_sendable(&self) -> bool {
        self.error.is_none() && matches!(self.kind(), "http-request" | "graphql-request")
    }

    /// Lets something change the values. They count as changed only when they are not those of the file.
    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Value) -> R) -> R {
        let mut value = self.draft.take().unwrap_or_else(|| self.saved.clone());
        let result = change(&mut value);
        self.draft = (value != self.saved).then_some(value);
        result
    }

    /// The item and everything in it.
    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a Item)) {
        visit(self);
        self.items.iter().for_each(|item| item.walk(visit));
    }

    fn to_engine(&self) -> Plain {
        let items = self.items.iter().filter(|item| item.error.is_none()).map(Item::to_engine).collect();
        Plain { path: self.path.clone(), data: self.now().clone(), is_folder: self.is_folder, items }
    }
}

/// The settings of a collection.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// `bruno.json`, or what stands for it in an `opencollection.yml`.
    pub config: Value,
    pub root: Value,
}

#[derive(Clone, Debug)]
pub struct Collection {
    pub path: PathBuf,
    pub format: Format,
    pub saved: Settings,
    pub draft: Option<Settings>,
    pub items: Vec<Item>,
    /// Requests that have no file yet.
    pub loose: Vec<Item>,
    pub environments: Vec<Environment>,
    /// The name of the environment that requests use.
    pub environment: Option<String>,
    /// What scripts have remembered.
    pub runtime: Vars,
    /// What `.env` says.
    pub dotenv: Vars,
    pub is_open: bool,
    stamps: HashMap<PathBuf, Stamp>,
}

impl Collection {
    pub fn load(path: &Path) -> Result<Self, String> {
        let format = detect(path).ok_or_else(|| {
            format!("{} is not a collection: it has neither a bruno.json nor an opencollection.yml", path.display())
        })?;
        let mut collection = Collection {
            path: path.into(),
            format,
            saved: Settings { config: json!({}), root: json!({}) },
            draft: None,
            items: Vec::new(),
            loose: Vec::new(),
            environments: Vec::new(),
            environment: None,
            runtime: Vars::new(),
            dotenv: Vars::new(),
            is_open: true,
            stamps: HashMap::new(),
        };
        collection.read_settings()?;
        collection.refresh();
        Ok(collection)
    }

    /// Makes the folder of a new collection.
    pub fn create(parent: &Path, folder: &str, name: &str, format: Format) -> Result<PathBuf, String> {
        let path = parent.join(folder);
        if path.exists() {
            return Err(format!("{} already exists", path.display()));
        }
        std::fs::create_dir_all(&path).map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
        let ignore = json!(["node_modules", ".git"]);
        match format {
            Format::Bru => {
                let config = json!({"version": "1", "name": name, "type": "collection", "ignore": ignore});
                write(&path.join("bruno.json"), &js::json_stringify(&config, 2))?;
            }
            Format::Yml => {
                let config = json!({"opencollection": "1.0.0", "name": name, "type": "collection", "ignore": ignore});
                let text = filestore::stringify_collection(&json!({"request": {}}), &config, format);
                write(&path.join("opencollection.yml"), &text)?;
            }
        }
        write(
            &path.join(".gitignore"),
            "# Secrets\n.env*\n\n# Dependencies\nnode_modules\n\n# OS files\n.DS_Store\nThumbs.db\n",
        )?;
        Ok(path)
    }

    pub fn now(&self) -> &Settings {
        self.draft.as_ref().unwrap_or(&self.saved)
    }

    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Settings) -> R) -> R {
        let mut settings = self.draft.take().unwrap_or_else(|| self.saved.clone());
        let result = change(&mut settings);
        self.draft = (settings != self.saved).then_some(settings);
        result
    }

    pub fn name(&self) -> &str {
        match text(&self.now().config, "name") {
            "" => self.path.file_name().and_then(|name| name.to_str()).unwrap_or_default(),
            name => name,
        }
    }

    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.path).unwrap_or(path).to_string_lossy().into_owned()
    }

    fn read_settings(&mut self) -> Result<(), String> {
        let file = self.path.join(self.format.collection_file());
        let (config, root) = match self.format {
            Format::Yml => yml::parse_collection(&read(&file)?)?,
            Format::Bru => {
                let config = reader::parse(&read(&self.path.join("bruno.json"))?)
                    .map_err(|e| format!("bruno.json cannot be read: {e}"))?;
                let root = if file.exists() {
                    filestore::parse_bru_collection(&read(&file)?)
                        .map_err(|e| format!("collection.bru cannot be read: {e}"))?
                } else {
                    json!({})
                };
                (config, root)
            }
        };
        self.saved = Settings { config, root };
        self.draft.take_if(|draft| *draft == self.saved);
        Ok(())
    }

    /// The files next to the requests, which belong to the whole collection.
    fn settings_files(&self) -> [PathBuf; 3] {
        [self.path.join("bruno.json"), self.path.join(self.format.collection_file()), self.path.join(".env")]
    }

    /// Reads what is another one on the disk now. Returns what went wrong with the settings, if anything did.
    pub fn refresh(&mut self) -> Option<String> {
        let files = self.settings_files();
        let stamps: HashMap<PathBuf, Stamp> =
            files.iter().filter_map(|file| Some((file.clone(), stamp(file)?))).collect();
        let mut trouble = None;
        if stamps != self.stamps {
            trouble = self.read_settings().err();
            self.dotenv = read(&files[2]).map(|text| bruno_lang::dotenv_to_json(&text)).unwrap_or_default();
            self.stamps = stamps;
        }
        let mut known = HashMap::new();
        fn flatten(items: Vec<Item>, known: &mut HashMap<PathBuf, Item>) {
            for mut item in items {
                flatten(std::mem::take(&mut item.items), known);
                known.insert(item.path.clone(), item);
            }
        }
        flatten(std::mem::take(&mut self.items), &mut known);
        self.items = self.read_folder(&self.path, &mut known);
        self.environments =
            Environment::read_all(&self.path.join("environments"), self.format, std::mem::take(&mut self.environments));
        trouble
    }

    fn ignores(&self, path: &Path) -> bool {
        let relative = self.relative(path).replace('\\', "/");
        let entries = rows(&self.saved.config, "ignore").iter().filter_map(Value::as_str);
        entries.map(|entry| entry.replace('\\', "/")).any(|entry| {
            let inside = relative.strip_prefix(&entry).is_some_and(|rest| rest.starts_with('/'));
            !entry.is_empty() && (relative == entry || inside)
        })
    }

    fn read_folder(&self, folder: &Path, known: &mut HashMap<PathBuf, Item>) -> Vec<Item> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
        names.sort_unstable();
        let (mut folders, mut requests) = (Vec::new(), Vec::new());
        for name in names {
            let (path, name) = (folder.join(&name), name.to_string_lossy());
            let Ok(info) = std::fs::symlink_metadata(&path) else { continue };
            let reserved = folder == self.path && matches!(&*name, "environments" | "mocks");
            if reserved || matches!(&*name, ".git" | "node_modules") || self.ignores(&path) {
                continue;
            }
            if info.is_dir() {
                let mut item = self.read_folder_file(&path, &name, known.remove(&path));
                item.items = self.read_folder(&path, known);
                folders.push(item);
            } else {
                let is_special = name == self.format.collection_file() || name == self.format.folder_file();
                if !is_special && path.extension().is_some_and(|e| e == self.format.extension()) {
                    let known = known.remove(&path);
                    requests.push(self.read_request(path, known));
                }
            }
        }
        // The order needs something that can be cloned at no cost.
        let as_shared = |items: Vec<Item>| items.into_iter().map(Rc::new).collect::<Vec<_>>();
        let ordered = in_order(as_shared(folders), as_shared(requests), |item| &item.saved);
        ordered.into_iter().map(|item| Rc::try_unwrap(item).unwrap_or_else(|shared| (*shared).clone())).collect()
    }

    fn read_request(&self, path: PathBuf, known: Option<Item>) -> Item {
        let stamp = stamp(&path);
        if let Some(item) = known.as_ref().filter(|item| item.stamp == stamp && !item.is_folder) {
            return item.clone();
        }
        let parsed = read(&path).and_then(|text| filestore::parse_request(&text, self.format));
        let (saved, error) = match parsed {
            Ok(value) => (value, None),
            Err(error) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                (json!({"name": name, "type": "broken"}), Some(error))
            }
        };
        let draft = known.and_then(|item| item.draft).filter(|draft| *draft != saved);
        Item { path, is_folder: false, saved, draft, items: Vec::new(), is_open: false, error, stamp }
    }

    /// `name` is that of the folder.
    fn read_folder_file(&self, path: &Path, name: &str, known: Option<Item>) -> Item {
        let file = path.join(self.format.folder_file());
        let stamp = stamp(&file);
        if let Some(item) = known.as_ref().filter(|item| item.stamp == stamp && item.is_folder) {
            return Item { items: Vec::new(), ..item.clone() };
        }
        let mut saved = json!({"name": name, "type": "folder"});
        let mut error = None;
        if stamp.is_some() {
            match read(&file).and_then(|text| filestore::parse_folder(&text, self.format)) {
                Ok(root) => {
                    if let Some(seq) = js::get(&root, "meta.seq") {
                        saved["seq"] = seq.clone();
                    }
                    saved["root"] = root;
                }
                Err(message) => error = Some(message),
            }
        }
        let is_open = known.as_ref().is_some_and(|item| item.is_open);
        let draft = known.and_then(|item| item.draft).filter(|draft| *draft != saved);
        Item { path: path.into(), is_folder: true, saved, draft, items: Vec::new(), is_open, error, stamp }
    }

    /// The item at a path, together with the folders above it, outermost first.
    pub fn trail(&self, path: &Path) -> Vec<&Item> {
        fn find<'a>(items: &'a [Item], path: &Path, trail: &mut Vec<&'a Item>) -> bool {
            for item in items {
                if item.path == path || item.is_folder && path.starts_with(&item.path) {
                    trail.push(item);
                    return item.path == path || find(&item.items, path, trail) || trail.pop().is_none();
                }
            }
            false
        }
        let mut trail = Vec::new();
        if !find(&self.items, path, &mut trail) {
            trail.clear();
            trail.extend(self.loose.iter().find(|item| item.path == path));
        }
        trail
    }

    pub fn find(&self, path: &Path) -> Option<&Item> {
        self.trail(path).last().copied()
    }

    pub fn find_mut(&mut self, path: &Path) -> Option<&mut Item> {
        fn find<'a>(items: &'a mut [Item], path: &Path) -> Option<&'a mut Item> {
            let item = items.iter_mut().find(|i| i.path == path || i.is_folder && path.starts_with(&i.path))?;
            if item.path == path {
                Some(item)
            } else {
                find(&mut item.items, path)
            }
        }
        // Requests without a file have paths that nothing else has.
        match self.loose.iter().position(|item| item.path == path) {
            Some(at) => self.loose.get_mut(at),
            None => find(&mut self.items, path),
        }
    }

    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a Item)) {
        self.items.iter().chain(&self.loose).for_each(|item| item.walk(visit));
    }

    /// The items of a folder, or of the collection.
    pub fn items_in(&self, folder: &Path) -> &[Item] {
        if folder == self.path {
            &self.items
        } else {
            self.find(folder).map_or(&[], |item| &item.items)
        }
    }

    pub fn count_requests(&self) -> usize {
        let mut count = 0;
        self.items.iter().for_each(|item| item.walk(&mut |item| count += usize::from(!item.is_folder)));
        count
    }

    /// The tags of an item and of the folders above it.
    pub fn tags_of(&self, path: &Path) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for item in self.trail(path).into_iter().rev() {
            let own = js::get(item.now(), if item.is_folder { "root.meta.tags" } else { "tags" });
            let new: Vec<String> = normalize_tags(own).into_iter().filter(|tag| !tags.contains(tag)).collect();
            tags.extend(new);
        }
        tags
    }

    /// All tags that something in the collection has, in the order of the alphabet.
    pub fn all_tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        self.walk(&mut |item| {
            tags.extend(normalize_tags(js::get(item.now(), if item.is_folder { "root.meta.tags" } else { "tags" })));
        });
        tags.sort_by_key(|tag| tag.to_lowercase());
        tags.dedup();
        tags
    }

    pub fn is_loose(&self, path: &Path) -> bool {
        self.loose.iter().any(|item| item.path == path)
    }

    /// Starts a request that has no file yet and returns its path. It counts as changed when it is not a blank one.
    pub fn add_loose(&mut self, mut request: Value) -> PathBuf {
        let free = |n: &usize| !self.is_loose(&self.path.join(format!("~untitled-{n}")));
        let number = (1..).find(free).unwrap_or(1);
        if text(&request, "name").is_empty() {
            request["name"] = format!("Untitled {number}").into();
        }
        let path = self.path.join(format!("~untitled-{number}"));
        let mut saved = blank(text(&request, "type"));
        saved["name"] = request["name"].clone();
        let draft = (request != saved).then_some(request);
        let item = Item {
            path: path.clone(),
            is_folder: false,
            saved,
            draft,
            items: Vec::new(),
            is_open: false,
            error: None,
            stamp: None,
        };
        self.loose.push(item);
        path
    }

    /// The place of the next request in a folder.
    fn next_seq(&self, folder: &Path) -> u64 {
        let requests = self.items_in(folder).iter().filter(|item| !item.is_folder);
        requests.filter_map(|item| item.saved.get("seq")?.as_f64()).fold(0.0, f64::max) as u64 + 1
    }

    /// Writes a new request into a folder and returns its path.
    pub fn create_request(&mut self, folder: &Path, file: &str, mut request: Value) -> Result<PathBuf, String> {
        request["seq"] = self.next_seq(folder).into();
        let path = free_path(folder, file, Some(self.format.extension()));
        write(&path, &filestore::stringify_request(&for_file(&request), self.format)?)?;
        self.refresh();
        Ok(path)
    }

    pub fn create_folder(&mut self, parent: &Path, name: &str, folder: &str) -> Result<PathBuf, String> {
        let path = parent.join(folder);
        if path.exists() {
            return Err(format!("There is already a “{folder}” in this folder"));
        }
        let seq = self.items_in(parent).iter().filter(|item| item.is_folder).count() + 1;
        std::fs::create_dir(&path).map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
        let root = json!({"meta": {"name": name, "seq": seq}, "request": {"auth": {"mode": "inherit"}}});
        write(&path.join(self.format.folder_file()), &filestore::stringify_folder(&root, self.format))?;
        self.refresh();
        Ok(path)
    }

    /// Writes the changes of a request or folder into its file.
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        let format = self.format;
        let item = self.find_mut(path).ok_or("It is not there any more")?;
        let Some(draft) = item.draft.clone() else { return Ok(()) };
        let (file, content) = if item.is_folder {
            (path.join(format.folder_file()), filestore::stringify_folder(&with_folder_name(&draft), format))
        } else {
            (path.into(), filestore::stringify_request(&for_file(&draft), format)?)
        };
        write(&file, &content)?;
        item.draft = None;
        // What the file says now, which can differ in form.
        item.stamp = None;
        self.refresh();
        Ok(())
    }

    pub fn save_settings(&mut self) -> Result<(), String> {
        let Some(settings) = self.draft.clone() else { return Ok(()) };
        let file = self.path.join(self.format.collection_file());
        if self.format == Format::Bru && settings.config != self.saved.config {
            write(&self.path.join("bruno.json"), &js::json_stringify(&settings.config, 2))?;
        }
        if self.format == Format::Yml || settings.root != self.saved.root {
            write(&file, &filestore::stringify_collection(&settings.root, &settings.config, self.format))?;
        }
        self.saved = settings;
        self.draft = None;
        self.stamps.clear();
        self.refresh();
        Ok(())
    }

    /// Gives an item another name, and its file or folder too. Returns where it is now.
    pub fn rename(&mut self, path: &Path, name: &str, file: &str) -> Result<PathBuf, String> {
        let format = self.format;
        let item = self.find_mut(path).ok_or("It is not there any more")?;
        let is_folder = item.is_folder;
        let mut saved = item.saved.clone();
        let (target, content) = if is_folder {
            put(&mut saved, "root.meta.name", name);
            (path.join(format.folder_file()), filestore::stringify_folder(&with_folder_name(&saved), format))
        } else {
            saved["name"] = name.into();
            (path.to_path_buf(), filestore::stringify_request(&saved, format)?)
        };
        if let Some(draft) = &mut item.draft {
            put(draft, if is_folder { "root.meta.name" } else { "name" }, name);
        }
        write(&target, &content)?;
        let parent = path.parent().unwrap_or(&self.path);
        let new = parent.join(if is_folder { file.into() } else { format!("{file}.{}", format.extension()) });
        if new != path {
            self.move_file(path, &new)?;
        }
        self.refresh();
        Ok(new)
    }

    /// Moves a file or folder without losing changes that are not saved.
    fn move_file(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        // Some systems do not tell `a` from `A`.
        let is_same =
            std::fs::canonicalize(to).is_ok_and(|to| std::fs::canonicalize(from).is_ok_and(|from| to == from));
        if to.exists() && !is_same {
            let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
            return Err(format!("There is already a “{name}” in this folder"));
        }
        std::fs::rename(from, to).map_err(|e| format!("Cannot move {}: {e}", from.display()))?;
        fn adjust(items: &mut [Item], from: &Path, to: &Path) {
            for item in items {
                if let Ok(rest) = item.path.strip_prefix(from) {
                    item.path = if rest.as_os_str().is_empty() { to.into() } else { to.join(rest) };
                }
                adjust(&mut item.items, from, to);
            }
        }
        adjust(&mut self.items, from, to);
        Ok(())
    }

    /// Copies an item next to itself and returns the path of the copy.
    pub fn duplicate(&mut self, path: &Path, name: &str, file: &str) -> Result<PathBuf, String> {
        let item = self.find(path).ok_or("It is not there any more")?;
        let folder = path.parent().unwrap_or(&self.path).to_path_buf();
        if !item.is_folder {
            let mut request = item.now().clone();
            request["name"] = name.into();
            return self.create_request(&folder, file, request);
        }
        let new = free_path(&folder, file, None);
        copy_folder(path, &new).map_err(|e| format!("Cannot copy {}: {e}", path.display()))?;
        let mut root = js::get(&item.saved, "root").cloned().unwrap_or_else(|| json!({"request": {}}));
        put(&mut root, "meta.name", name);
        put(&mut root, "meta.seq", self.items_in(&folder).iter().filter(|item| item.is_folder).count() + 1);
        write(&new.join(self.format.folder_file()), &filestore::stringify_folder(&root, self.format))?;
        self.refresh();
        Ok(new)
    }

    /// Deletes an item with everything in it.
    pub fn delete(&mut self, path: &Path) -> Result<(), String> {
        if self.is_loose(path) {
            self.loose.retain(|item| item.path != path);
            return Ok(());
        }
        let result = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        result.map_err(|e| format!("Cannot delete {}: {e}", path.display()))?;
        self.refresh();
        Ok(())
    }

    /// Moves an item into a folder, in front of another item there or to the end. Returns its new path.
    pub fn move_item(&mut self, path: &Path, folder: &Path, before: Option<&Path>) -> Result<PathBuf, String> {
        let is_folder = self.find(path).ok_or("It is not there any more")?.is_folder;
        if folder.starts_with(path) || before == Some(path) {
            return Ok(path.into());
        }
        let new = folder.join(path.file_name().unwrap_or_default());
        if new != path {
            self.move_file(path, &new)?;
            self.refresh();
        }
        // Folders stand before requests. Each kind counts for itself.
        let siblings = self.items_in(folder).iter().filter(|item| item.is_folder == is_folder);
        let mut order: Vec<PathBuf> = siblings.map(|item| item.path.clone()).filter(|path| *path != new).collect();
        let at = before.and_then(|before| order.iter().position(|path| path == before)).unwrap_or(order.len());
        order.insert(at, new.clone());
        for (number, path) in order.iter().enumerate() {
            self.set_seq(path, number as u64 + 1)?;
        }
        self.refresh();
        Ok(new)
    }

    fn set_seq(&mut self, path: &Path, seq: u64) -> Result<(), String> {
        let format = self.format;
        let Some(item) = self.find_mut(path).filter(|item| item.error.is_none()) else { return Ok(()) };
        if item.saved.get("seq").and_then(Value::as_f64) == Some(seq as f64) {
            return Ok(());
        }
        let mut saved = item.saved.clone();
        saved["seq"] = seq.into();
        let (file, content) = if item.is_folder {
            put(&mut saved, "root.meta.seq", seq);
            (path.join(format.folder_file()), filestore::stringify_folder(&with_folder_name(&saved), format))
        } else {
            (path.to_path_buf(), filestore::stringify_request(&saved, format)?)
        };
        if let Some(draft) = &mut item.draft {
            draft["seq"] = seq.into();
            if item.is_folder {
                put(draft, "root.meta.seq", seq);
            }
        }
        write(&file, &content)
    }

    pub fn environment(&self) -> Option<&Environment> {
        self.environments.iter().find(|environment| Some(&environment.name) == self.environment.as_ref())
    }

    /// Everything that a run needs, with the changes that are not saved.
    pub fn snapshot(&self) -> Snapshot {
        let Settings { config, root } = self.now().clone();
        let items = self.items.iter().chain(&self.loose).filter(|item| item.error.is_none());
        Snapshot {
            path: self.path.clone(),
            format: self.format,
            config,
            root,
            items: items.map(Item::to_engine).collect(),
        }
    }
}

/// The settings of a folder. They have to say its name, or it would get another one.
fn with_folder_name(folder: &Value) -> Value {
    let mut root = folder.get("root").cloned().unwrap_or_else(|| json!({"request": {}}));
    if text(&root, "meta.name").is_empty() {
        put(&mut root, "meta.name", text(folder, "name"));
    }
    root
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The name of the file for a request or folder with this name.
pub fn suggested_file(name: &str) -> String {
    let name = file_name(name);
    if name.is_empty() {
        "untitled".into()
    } else {
        name
    }
}

struct Plain {
    path: PathBuf,
    data: Value,
    is_folder: bool,
    items: Vec<Plain>,
}

impl Plain {
    fn build(self) -> Rc<engine::Item> {
        let children = self.items.into_iter().map(Plain::build).collect();
        Rc::new(engine::Item { path: self.path, data: self.data, children, folder: self.is_folder })
    }
}

/// A collection as it is at one moment. It can go to another thread.
pub struct Snapshot {
    path: PathBuf,
    format: Format,
    config: Value,
    root: Value,
    items: Vec<Plain>,
}

impl Snapshot {
    /// The collection for the engine.
    pub fn build(self) -> engine::Collection {
        engine::Collection {
            path: self.path,
            format: self.format,
            config: self.config,
            root: self.root,
            items: self.items.into_iter().map(Plain::build).collect(),
            skipped: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMATS: [Format; 2] = [Format::Bru, Format::Yml];

    /// A collection with `one` and `two`, and a folder `in` with `three`.
    fn sample(folder: &Path, format: Format) -> Collection {
        let path = Collection::create(folder, "shop", "My shop", format).unwrap();
        let mut collection = Collection::load(&path).unwrap();
        for name in ["one", "two"] {
            collection.create_request(&path, name, request(name)).unwrap();
        }
        let inside = collection.create_folder(&path, "In here", "in").unwrap();
        collection.create_request(&inside, "three", request("three")).unwrap();
        collection
    }

    fn request(name: &str) -> Value {
        let request = json!({
            "method": "GET", "url": "http://localhost", "params": [], "headers": [], "auth": {"mode": "none"},
            "body": {"mode": "none"},
        });
        json!({"type": "http-request", "name": name, "request": request, "settings": {"encodeUrl": true}})
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(Item::name).collect()
    }

    fn for_both(test: impl Fn(Collection, &str)) {
        for format in FORMATS {
            let folder = tempfile::tempdir().unwrap();
            test(sample(folder.path(), format), format.extension());
        }
    }

    #[test]
    fn a_new_collection_can_be_read_again() {
        for_both(|collection, extension| {
            let again = Collection::load(&collection.path).unwrap();
            assert_eq!((again.name(), again.count_requests()), ("My shop", 3));
            assert_eq!(names(&again.items), ["In here", "one", "two"]);
            assert_eq!(names(&again.items[0].items), ["three"]);
            let path = again.path.join("in").join(format!("three.{extension}"));
            assert_eq!(names(&again.trail(&path).into_iter().cloned().collect::<Vec<_>>()), ["In here", "three"]);
            assert_eq!(again.trail(&again.path.join("in/four")).len(), 0);
            assert!(again.draft.is_none() && again.items.iter().all(|item| !item.is_changed()));
        });
    }

    #[test]
    fn changes_wait_until_they_are_saved() {
        for_both(|mut collection, extension| {
            let path = collection.path.join(format!("one.{extension}"));
            let before = std::fs::read_to_string(&path).unwrap();
            let item = collection.find_mut(&path).unwrap();
            item.edit(|value| put(value, "request.url", "http://other"));
            assert!(item.is_changed());
            item.edit(|value| put(value, "request.url", "http://localhost"));
            assert!(!item.is_changed(), "the same value again is no change");
            item.edit(|value| put(value, "request.url", "http://other"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
            collection.save(&path).unwrap();
            let item = collection.find(&path).unwrap();
            assert_eq!((item.is_changed(), text(item.now(), "request.url")), (false, "http://other"));
            assert!(std::fs::read_to_string(&path).unwrap().contains("http://other"));
        });
    }

    #[test]
    fn changes_on_the_disk_come_in() {
        for_both(|mut collection, extension| {
            let one = collection.path.join(format!("one.{extension}"));
            let two = collection.path.join(format!("two.{extension}"));
            let change = |value: &mut Value| put(value, "request.url", "http://mine");
            collection.find_mut(&two).unwrap().edit(change);
            let text_of = |path: &Path| std::fs::read_to_string(path).unwrap();
            std::fs::write(&one, text_of(&one).replace("localhost", "elsewhere")).unwrap();
            std::fs::write(&two, text_of(&two).replace("localhost", "elsewhere")).unwrap();
            std::fs::remove_dir_all(collection.path.join("in")).unwrap();
            assert_eq!(collection.refresh(), None);
            assert_eq!(names(&collection.items), ["one", "two"]);
            assert_eq!(text(collection.find(&one).unwrap().now(), "request.url"), "http://elsewhere");
            let two = collection.find(&two).unwrap();
            assert_eq!(text(two.now(), "request.url"), "http://mine", "my changes stay");
            assert_eq!(text(&two.saved, "request.url"), "http://elsewhere");
        });
    }

    #[test]
    fn a_broken_file_is_only_marked() {
        for_both(|mut collection, extension| {
            let path = collection.path.join(format!("one.{extension}"));
            std::fs::write(&path, "meta {\n: [").unwrap();
            collection.refresh();
            let item = collection.find(&path).unwrap();
            assert!(item.error.is_some() && !item.is_sendable());
            assert_eq!(collection.snapshot().build().items.len(), 2, "runs leave it out");
        });
    }

    #[test]
    fn items_get_other_names() {
        for_both(|mut collection, extension| {
            let one = collection.path.join(format!("one.{extension}"));
            let change = |value: &mut Value| put(value, "request.url", "http://mine");
            collection.find_mut(&one).unwrap().edit(change);
            let new = collection.rename(&one, "First: one", "first").unwrap();
            assert_eq!(new, collection.path.join(format!("first.{extension}")));
            let item = collection.find(&new).unwrap();
            assert_eq!((item.name(), text(item.now(), "request.url")), ("First: one", "http://mine"));
            assert_eq!(text(&item.saved, "request.url"), "http://localhost", "only the name is saved");

            let taken = collection.rename(&new, "two", "two").unwrap_err();
            assert!(taken.contains("already"), "{taken}");
            let folder = collection.rename(&collection.path.join("in"), "Other", "other").unwrap();
            assert_eq!(names(collection.items_in(&folder)), ["three"]);
            assert_eq!(collection.find(&folder).unwrap().name(), "Other");
        });
    }

    #[test]
    fn items_can_be_copied_and_deleted() {
        for_both(|mut collection, extension| {
            let one = collection.path.join(format!("one.{extension}"));
            let copy = collection.duplicate(&one, "one copy", "one").unwrap();
            assert_eq!(copy, collection.path.join(format!("one 2.{extension}")));
            let folder = collection.duplicate(&collection.path.join("in"), "In copy", "in copy").unwrap();
            assert_eq!(names(&collection.items), ["In here", "In copy", "one", "two", "one copy"]);
            assert_eq!(names(collection.items_in(&folder)), ["three"]);
            collection.delete(&folder).unwrap();
            collection.delete(&one).unwrap();
            assert_eq!(names(&collection.items), ["In here", "two", "one copy"]);
        });
    }

    #[test]
    fn items_can_be_moved() {
        for_both(|mut collection, extension| {
            let file = |name: &str| format!("{name}.{extension}");
            let (path, folder) = (collection.path.clone(), collection.path.join("in"));
            collection.move_item(&path.join(file("two")), &path, Some(&path.join(file("one")))).unwrap();
            assert_eq!(names(&collection.items), ["In here", "two", "one"]);
            let new = collection.move_item(&path.join(file("one")), &folder, Some(&folder.join(file("three"))));
            assert_eq!(new.unwrap(), folder.join(file("one")));
            assert_eq!(names(collection.items_in(&folder)), ["one", "three"]);
            // A folder cannot go into itself.
            assert_eq!(collection.move_item(&folder, &folder, None).unwrap(), folder);
            let again = Collection::load(&path).unwrap();
            assert_eq!(names(again.items_in(&folder)), ["one", "three"]);
        });
    }

    #[test]
    fn requests_can_wait_for_a_file() {
        for_both(|mut collection, _| {
            let path = collection.add_loose(blank("http-request"));
            let copy = collection.add_loose(request(""));
            assert_eq!(copy, collection.path.join("~untitled-2"));
            assert_eq!(collection.find(&path).unwrap().name(), "Untitled 1");
            collection.refresh();
            assert!(collection.is_loose(&path) && !collection.find(&path).unwrap().is_changed());
            assert!(collection.find(&copy).unwrap().is_changed(), "it has something to lose");
            assert_eq!(collection.snapshot().build().items.len(), 5);
            collection.delete(&path).unwrap();
            assert!(!collection.is_loose(&path));
        });
    }

    #[test]
    fn settings_are_saved() {
        for_both(|mut collection, _| {
            collection.edit(|settings| {
                put(&mut settings.config, "name", "Other shop");
                put(&mut settings.root, "request.headers", json!([{"name": "a", "value": "b", "enabled": true}]));
            });
            collection.save_settings().unwrap();
            let again = Collection::load(&collection.path).unwrap();
            assert_eq!((again.name(), collection.draft.is_none()), ("Other shop", true));
            assert_eq!(text(&rows(&again.now().root, "request.headers")[0], "value"), "b");
            assert_eq!(rows(&again.now().config, "ignore").len(), 2, "the rest stays");
        });
    }

    #[test]
    fn folders_without_a_file_get_one() {
        for_both(|mut collection, extension| {
            let folder = collection.path.join("bare");
            std::fs::create_dir(&folder).unwrap();
            collection.refresh();
            let change = |value: &mut Value| put(value, "root.docs", "Hello");
            collection.find_mut(&folder).unwrap().edit(change);
            collection.save(&folder).unwrap();
            let item = collection.find(&folder).unwrap();
            assert_eq!((item.name(), item.is_changed()), ("bare", false));
            let file = folder.join(if extension == "bru" { "folder.bru" } else { "folder.yml" });
            assert!(std::fs::read_to_string(file).unwrap().contains("name: bare"));
        });
    }
}
