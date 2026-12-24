//! The collection tree: loading, inheritance and script wrapping.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use bruno_lang::{js, json};
use icu_collator::{options::CollatorOptions, Collator, CollatorBorrowed};
use icu_locale_core::Locale;
use serde_json::{json, Map, Value};

use crate::files::{self, read_text};
use crate::filestore::{self, normalize_tags, or, Format};
use crate::sort::sort;
use crate::yml;

pub struct Item {
    pub path: PathBuf,
    /// The parsed request, or for a folder its name, type, root and sequence.
    pub data: Value,
    pub children: Vec<Rc<Item>>,
    pub folder: bool,
}

impl Item {
    fn root(&self) -> &Value {
        self.data.get(if self.folder { "root" } else { "__none" }).unwrap_or(&Value::Null)
    }
    pub fn kind(&self) -> &str {
        js::get_str(&self.data, "type").unwrap_or_default()
    }
    /// A request does not need one.
    pub fn name(&self) -> Option<&str> {
        js::get_str(&self.data, "name")
    }
}

pub struct Collection {
    pub path: PathBuf,
    pub format: Format,
    pub config: Value,
    pub root: Value,
    pub items: Vec<Rc<Item>>,
    /// Files that could not be parsed, with the reason.
    pub skipped: Vec<(PathBuf, String)>,
}

pub fn detect(path: &Path) -> Option<Format> {
    if path.join("opencollection.yml").exists() {
        Some(Format::Yml)
    } else {
        path.join("bruno.json").exists().then_some(Format::Bru)
    }
}

/// Why a collection cannot be loaded.
pub enum Unreadable {
    /// The configuration is broken.
    Config(String),
    /// A `collection.bru` or `folder.bru` does not parse. That crashes the original as soon as it has read all files.
    Settings(String),
}

impl From<String> for Unreadable {
    fn from(message: String) -> Self {
        Unreadable::Config(message)
    }
}

fn read(path: &Path) -> Result<String, String> {
    read_text(path).map_err(|e| e.message)
}

impl Collection {
    /// `warn` is told about every file that is skipped.
    pub fn load(path: &Path, format: Format, warn: &mut dyn FnMut(&Path, &str)) -> Result<Self, Unreadable> {
        let mut broken = None;
        let (config, root) = match format {
            Format::Yml => yml::parse_collection(&read(&path.join("opencollection.yml"))?)?,
            Format::Bru => {
                let config = json::parse(&read(&path.join("bruno.json"))?)?;
                let file = path.join("collection.bru");
                let root = if file.exists() {
                    filestore::parse_bru_collection(&read(&file)?).map_err(|e| broken = Some(e)).ok()
                } else {
                    None
                };
                (config, root.unwrap_or_else(|| json!({})))
            }
        };
        let mut out = Collection { path: path.into(), format, config, root, items: Vec::new(), skipped: Vec::new() };
        out.items = out.walk(path, warn, &mut broken)?;
        broken.map_or(Ok(out), |message| Err(Unreadable::Settings(message)))
    }

    /// `broken` receives the first mistake in a `folder.bru`.
    fn walk(
        &mut self,
        dir: &Path,
        warn: &mut dyn FnMut(&Path, &str),
        broken: &mut Option<String>,
    ) -> Result<Vec<Rc<Item>>, Unreadable> {
        let entries = std::fs::read_dir(dir).map_err(|e| files::error(&e, "scandir", dir).message)?;
        let mut names: Vec<_> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort_unstable();
        let (mut folders, mut requests) = (Vec::new(), Vec::new());
        for name in names {
            let path = dir.join(&name);
            if self.ignores(&path) {
                continue;
            }
            let info = std::fs::symlink_metadata(&path).map_err(|e| files::error(&e, "lstat", &path).message)?;
            if info.is_dir() {
                let reserved = dir == self.path && matches!(name.as_str(), "environments" | "mocks");
                if reserved || matches!(name.as_str(), ".git" | "node_modules") {
                    continue;
                }
                let children = self.walk(&path, warn, broken)?;
                let mut data = json!({"name": name, "type": "folder"});
                let file = path.join(self.format.folder_file());
                if file.exists() {
                    let root = match (filestore::parse_folder(&read(&file)?, self.format), self.format) {
                        (Ok(root), _) => root,
                        (Err(message), Format::Yml) => return Err(message.into()),
                        (Err(message), Format::Bru) => {
                            broken.get_or_insert(message);
                            json!({})
                        }
                    };
                    if let Some(seq) = js::get(&root, "meta.seq") {
                        data["seq"] = seq.clone();
                    }
                    data["root"] = root;
                }
                folders.push(Rc::new(Item { path, data, children, folder: true }));
            } else {
                let special = name == self.format.collection_file() || name == self.format.folder_file();
                if special || path.extension().is_none_or(|e| e != self.format.extension()) {
                    continue;
                }
                match read(&path).and_then(|t| filestore::parse_request(&t, self.format)) {
                    Ok(data) => requests.push(Rc::new(Item { path, data, children: Vec::new(), folder: false })),
                    Err(e) => {
                        warn(&path, &e);
                        self.skipped.push((path, e));
                    }
                }
            }
        }
        Ok(in_order(folders, requests, |item| &item.data))
    }

    fn ignores(&self, path: &Path) -> bool {
        let rel = self.relative(path);
        let entries = self.config.get("ignore").and_then(Value::as_array);
        entries
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|e| e.replace('\\', "/"))
            .any(|e| !e.is_empty() && (rel == e || rel.strip_prefix(&e).is_some_and(|r| r.starts_with('/'))))
    }

    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.path).unwrap_or(path).to_string_lossy().into_owned()
    }

    /// The folders above an item, outermost first, and the item itself.
    pub fn tree_path(&self, path: &Path) -> Vec<Rc<Item>> {
        fn find(items: &[Rc<Item>], path: &Path, out: &mut Vec<Rc<Item>>) -> bool {
            for item in items {
                out.push(item.clone());
                if item.path == path || find(&item.children, path, out) {
                    return true;
                }
                out.pop();
            }
            false
        }
        let mut out = Vec::new();
        find(&self.items, path, &mut out);
        out
    }

    /// The requests that the given paths stand for, in run order.
    pub fn requests(&self, paths: &[PathBuf], recursive: bool) -> Vec<Rc<Item>> {
        fn collect(items: &[Rc<Item>], recursive: bool, out: &mut Vec<Rc<Item>>) {
            for item in items {
                if !item.folder {
                    out.push(item.clone());
                } else if recursive {
                    collect(&item.children, recursive, out);
                }
            }
        }
        let mut out = Vec::new();
        for path in paths {
            if *path == self.path {
                collect(&self.items, recursive, &mut out);
            } else if let Some(item) = self.tree_path(path).last() {
                if item.folder {
                    collect(&item.children, recursive, &mut out);
                } else {
                    out.push(item.clone());
                }
            }
        }
        out
    }

    pub fn effective_tags(&self, item: &Item) -> Vec<String> {
        let mut tags = normalize_tags(item.data.get("tags"));
        let path = self.tree_path(&item.path);
        for folder in path.iter().filter(|i| i.folder) {
            for tag in normalize_tags(js::get(folder.root(), "meta.tags")) {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        tags
    }

    /// The item with everything it inherits from its folders and the collection.
    pub fn merged(&self, item: &Item) -> Value {
        let mut data = item.data.clone();
        let path = self.tree_path(&item.path);
        let mut request = data["request"].take();
        if !path.is_empty() && request.is_object() {
            let levels: Vec<&Value> = std::iter::once(&self.root)
                .chain(path.iter().map(|i| if i.folder { i.root() } else { &i.data }))
                .collect();
            merge_headers(&levels, &mut request);
            self.merge_scripts(&path, item, &mut request);
            merge_vars(&levels, &mut request);
            self.merge_auth(&path, &mut request);
        }
        data["request"] = request;
        data
    }

    fn merge_auth(&self, path: &[Rc<Item>], request: &mut Value) {
        if js::get_str(request, "auth.mode") != Some("inherit") {
            return;
        }
        let folder = path
            .iter()
            .filter_map(|i| js::get(i.root(), "request.auth"))
            .rfind(|a| !matches!(js::get_str(a, "mode"), None | Some("" | "none" | "inherit")));
        let own = js::get(&self.root, "request.auth").filter(|a| js::truthy(a));
        request["auth"] = folder.or(own).cloned().unwrap_or(json!({"mode": "none"}));
    }

    fn merge_scripts(&self, path: &[Rc<Item>], item: &Item, request: &mut Value) {
        let sequential = js::get_str(&self.config, "scripts.flow") == Some("sequential");
        for (field, code_at, meta_at) in [
            ("script.req", ["script", "req"], ["script", "reqMetadata"]),
            ("script.res", ["script", "res"], ["script", "resMetadata"]),
            ("tests", ["", "tests"], ["", "testsMetadata"]),
        ] {
            let of =
                |v: &Value, prefix: &str| js::get_str(v, &format!("{prefix}{field}")).unwrap_or_default().to_string();
            let mut parts = vec![Part {
                code: of(&self.root, "request."),
                file: self.path.join(self.format.collection_file()),
                own: false,
            }];
            parts.extend(path.iter().filter(|i| i.folder).map(|i| Part {
                code: of(i.root(), "request."),
                file: i.path.join(self.format.folder_file()),
                own: false,
            }));
            parts.push(Part { code: of(request, ""), file: item.path.clone(), own: true });
            if field != "script.req" && !sequential {
                parts.reverse();
            }
            let (code, metadata) = self.join(&parts);
            let mut put = |at: [&str; 2], v: Value| {
                if at[0].is_empty() {
                    request[at[1]] = v;
                } else {
                    if !request[at[0]].is_object() {
                        request[at[0]] = json!({});
                    }
                    request[at[0]][at[1]] = v;
                }
            };
            put(code_at, code.into());
            put(meta_at, metadata);
        }
    }

    /// Gives every script its own scope and remembers where its lines ended up.
    fn join(&self, parts: &[Part]) -> (String, Value) {
        let (mut code, mut offset) = (String::new(), 0);
        let mut own = (0, 0);
        let mut segments = Vec::new();
        for part in parts.iter().filter(|p| !js::trim(&p.code).is_empty()) {
            let script = part.code.replace("\r\n", "\n").replace('\r', "\n");
            let dir = part.file.parent().unwrap_or(&self.path);
            let wrapped = format!(
                "await (async (__dirname, __filename) => {{\n{script}\n}})({}, {});",
                js::quote(&dir.to_string_lossy()),
                js::quote(&part.file.to_string_lossy()),
            );
            let lines = wrapped.split('\n').count();
            let range = (offset + 1, offset + lines);
            if part.own {
                own = range;
            } else {
                segments.push(json!({
                    "startLine": range.0, "endLine": range.1,
                    "filePath": part.file.to_string_lossy(), "displayPath": self.relative(&part.file),
                }));
            }
            if !code.is_empty() {
                code += "\n\n";
            }
            code += &wrapped;
            offset += lines + 1;
        }
        if code.is_empty() {
            return (code, Value::Null);
        }
        let mut meta = json!({"requestStartLine": own.0, "requestEndLine": own.1});
        if !segments.is_empty() {
            meta["segments"] = segments.into();
        }
        (code, meta)
    }
}

struct Part {
    code: String,
    file: PathBuf,
    own: bool,
}

fn rows<'a>(level: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> {
    js::get(level, path).and_then(Value::as_array).into_iter().flatten()
}

fn on(row: &Value) -> bool {
    row.get("enabled").is_some_and(js::truthy)
}

fn name_of(row: &Value) -> String {
    row.get("name").map_or_else(|| "undefined".into(), js::to_string)
}

fn merge_headers(levels: &[&Value], request: &mut Value) {
    let (mut enabled, mut disabled) = (Map::new(), Map::new());
    for row in levels.iter().flat_map(|l| rows(l, "request.headers")) {
        let value = row.get("value").cloned().unwrap_or(Value::Null);
        if on(row) {
            enabled.insert(name_of(row), value);
        } else if js::get_str(row, "name").is_some_and(|n| !n.is_empty()) {
            disabled.insert(name_of(row), value);
        }
    }
    let entry = |on: bool| move |(name, value): (String, Value)| json!({"name": name, "value": value, "enabled": on});
    request["headers"] = enabled.into_iter().map(entry(true)).chain(disabled.into_iter().map(entry(false))).collect();
}

fn merge_vars(levels: &[&Value], request: &mut Value) {
    let last = levels.len() - 1;
    for (field, kind) in [("req", "request"), ("res", "response")] {
        let mut all = Map::new();
        let mut scopes = [Map::new(), Map::new(), Map::new()];
        for (i, level) in levels.iter().enumerate() {
            for row in rows(level, &format!("request.vars.{field}")).filter(|r| on(r)) {
                let value = row.get("value").cloned().unwrap_or(Value::Null);
                let scope = if i == 0 {
                    0
                } else if i == last {
                    2
                } else {
                    1
                };
                scopes[scope].insert(name_of(row), value.clone());
                all.insert(name_of(row), value);
            }
        }
        if field == "req" {
            for (name, scope) in ["collectionVariables", "folderVariables", "requestVariables"].into_iter().zip(scopes)
            {
                request[name] = js::order_keys(scope).into();
            }
        }
        if request.get("vars").is_some_and(js::truthy) {
            request["vars"][field] = all
                .into_iter()
                .map(|(name, value)| json!({"name": name, "value": value, "enabled": true, "type": kind}))
                .collect();
        }
    }
}

/// The items of a folder in the order in which they run: folders by name, with numbered ones moved to their position,
/// then requests by number. `data` gives what a file or folder holds, with its `name` and `seq`.
pub fn in_order<T: Clone>(mut folders: Vec<T>, mut requests: Vec<T>, data: impl Fn(&T) -> &Value) -> Vec<T> {
    let name = |item: &T| js::get_str(data(item), "name").unwrap_or_default().to_string();
    let position = |folder: &T| {
        let n = data(folder).get("seq")?.as_f64()?;
        (n > 0.0 && n.fract() == 0.0).then_some(n as usize)
    };
    folders.sort_by(|a, b| compare_names(&name(a), &name(b)));
    let (mut numbered, plain): (Vec<_>, Vec<_>) = folders.into_iter().partition(|f| position(f).is_some());
    numbered.sort_by_key(|f| position(f));
    let mut slots: Vec<Vec<T>> = plain.into_iter().map(|f| vec![f]).collect();
    for folder in numbered {
        let at = position(&folder).unwrap_or(1) - 1;
        match slots.get_mut(at) {
            Some(slot) if position(&slot[0]) == position(&folder) => slot.push(folder),
            Some(_) => slots.insert(at, vec![folder]),
            None => slots.push(vec![folder]),
        }
    }
    let seq = |request: &T| match &data(request)["seq"] {
        Value::Null => f64::NAN,
        seq => js::to_number(&js::to_string(seq)),
    };
    sort(&mut requests, |a, b| seq(a) - seq(b) < 0.0);
    slots.into_iter().flatten().chain(requests).collect()
}

/// Compares names like `localeCompare` in Node.js: in the order of the user's language.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    static COLLATOR: LazyLock<CollatorBorrowed> = LazyLock::new(|| {
        Collator::try_new(language().into(), CollatorOptions::default()).expect("the crate contains its data")
    });
    COLLATOR.compare(a, b)
}

/// The language of the environment. Every other one has the order of English.
fn language() -> Locale {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let name = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set).unwrap_or_default();
    // `vi_VN.UTF-8@variant`
    let name = name.split(['.', '@', ':']).next().unwrap_or_default().replace('_', "-");
    name.parse().unwrap_or(Locale::UNKNOWN)
}

/// Applies `--tags` and `--exclude-tags`.
pub fn tags_included(tags: &[String], include: &[String], exclude: &[String]) -> bool {
    (include.is_empty() || tags.iter().any(|t| include.contains(t))) && !tags.iter().any(|t| exclude.contains(t))
}

/// Name to value for the enabled variables; a secret is not replaced by a plain one.
pub fn variables_map<'a>(rows: impl IntoIterator<Item = &'a Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let mut secrets = std::collections::HashSet::new();
    for row in rows {
        let Some(name) = row.get("name").filter(|n| js::truthy(n)).map(js::to_string).filter(|_| on(row)) else {
            continue;
        };
        if row.get("secret").is_some_and(js::truthy) {
            secrets.insert(name.clone());
        } else if secrets.contains(&name) {
            continue;
        }
        out.insert(name, row.get("value").cloned().unwrap_or(Value::Null));
    }
    js::order_keys(out)
}

pub struct Inherited {
    pub variables: Vec<Value>,
    pub missing: Option<String>,
    pub cycle: Option<Vec<String>>,
}

/// Follows an environment's `extends` chain through its siblings.
pub fn inherit_environment(env: &Value, name: &str, siblings: &[(String, Value)]) -> Inherited {
    let by_name: HashMap<_, _> = siblings.iter().rev().map(|(n, e)| (n.as_str(), e)).collect();
    let mut out = Inherited { variables: Vec::new(), missing: None, cycle: None };
    let mut walked = vec![name.to_string()];
    let mut chain = Vec::new();
    let mut at = env;
    while let Some(parent) = js::get_str(at, "extends") {
        let Some(next) = by_name.get(parent) else {
            out.missing = Some(parent.into());
            break;
        };
        if let Some(start) = walked.iter().position(|w| w == parent) {
            out.cycle = Some(walked[start..].iter().cloned().chain([parent.to_string()]).collect());
            break;
        }
        walked.push(parent.into());
        chain.push(*next);
        at = next;
    }
    let (mut plain, mut secret) = (Map::new(), Map::new());
    for row in chain.iter().rev().flat_map(|e| rows(e, "variables")).filter(|r| on(r)) {
        let map = if row.get("secret").is_some_and(js::truthy) { &mut secret } else { &mut plain };
        map.insert(name_of(row), row.clone());
    }
    for row in rows(env, "variables").filter(|r| on(r)) {
        let map = if row.get("secret").is_some_and(js::truthy) { &mut secret } else { &mut plain };
        map.shift_remove(&name_of(row));
    }
    out.variables = plain.into_iter().chain(secret).map(|(_, v)| v).collect();
    out
}

/// The own `vars.res` and assertions after merging.
pub fn request_rows(item: &Value, path: &str) -> Vec<Value> {
    or(item, path, json!([])).as_array().cloned().unwrap_or_default()
}
