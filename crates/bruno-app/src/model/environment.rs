//! Environments: their files, and the secrets that are kept out of them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bruno_core::files::read_text;
use bruno_core::filestore::{self, Format};
use bruno_core::interpolate::Vars;
use bruno_engine::collection::{compare_names, inherit_environment, variables_map};
use bruno_engine::persist::{merge_environment, EnvFile, EnvFormat};
use bruno_lang::js;
use serde_json::{json, Value};

use super::collection::{stamp, Stamp};
use super::json::{rows, rows_mut, text};
use super::names::free_path;

/// The values of secret variables: by the file of the environment, and by their name.
#[derive(Clone, Debug, Default)]
pub struct Secrets(pub HashMap<PathBuf, HashMap<String, String>>);

impl Secrets {
    pub fn from_json(value: &Value) -> Self {
        let files = value.as_object().into_iter().flatten().map(|(file, values)| {
            let values = values.as_object().into_iter().flatten();
            (file.into(), values.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.into()))).collect())
        });
        Secrets(files.collect())
    }

    pub fn to_json(&self) -> Value {
        let mut files: Vec<_> = self.0.iter().filter(|(_, values)| !values.is_empty()).collect();
        files.sort_by_key(|(file, _)| *file);
        files.into_iter().map(|(file, values)| (file.to_string_lossy().into_owned(), json!(values))).collect()
    }

    /// Fills the secret values into an environment that comes from a file.
    fn fill(&self, path: &Path, environment: &mut Value) {
        let known = self.0.get(path);
        for row in rows_mut(environment, "variables").iter_mut().filter(|row| is_secret(row)) {
            let value = known.and_then(|values| values.get(text(row, "name")));
            row["value"] = value.cloned().unwrap_or_default().into();
        }
    }

    /// Remembers the secret values of an environment, and only those.
    fn keep(&mut self, path: &Path, environment: &Value) {
        let secret = rows(environment, "variables").iter().filter(|row| is_secret(row));
        let values = secret.map(|row| (text(row, "name").to_string(), super::json::shown(&row["value"])));
        self.0.insert(path.into(), values.filter(|(_, value)| !value.is_empty()).collect());
    }

    pub fn moved(&mut self, from: &Path, to: &Path) {
        let inside: Vec<PathBuf> = self.0.keys().filter(|path| path.starts_with(from)).cloned().collect();
        for path in inside {
            let rest = path.strip_prefix(from).map(Path::to_path_buf).unwrap_or_default();
            let new = if rest.as_os_str().is_empty() { to.into() } else { to.join(rest) };
            if let Some(values) = self.0.remove(&path) {
                self.0.insert(new, values);
            }
        }
    }
}

fn is_secret(row: &Value) -> bool {
    row.get("secret").is_some_and(js::truthy)
}

#[derive(Clone, Debug)]
pub struct Environment {
    pub path: PathBuf,
    /// The name of the file without its ending.
    pub name: String,
    pub saved: Value,
    pub draft: Option<Value>,
    pub error: Option<String>,
    stamp: Option<Stamp>,
}

impl Environment {
    /// Reads the environments in a folder. What is known already keeps its changes and its secrets.
    pub fn read_all(folder: &Path, format: Format, known: Vec<Environment>) -> Vec<Environment> {
        let mut known: HashMap<PathBuf, Environment> = known.into_iter().map(|e| (e.path.clone(), e)).collect();
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let mut all: Vec<Environment> = files
            .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == format.extension()))
            .map(|path| {
                let known = known.remove(&path);
                let stamp = stamp(&path);
                match known {
                    Some(environment) if environment.stamp == stamp => environment,
                    known => Self::read(path, format, known),
                }
            })
            .collect();
        all.sort_by(|a, b| compare_names(&a.name, &b.name));
        all
    }

    fn read(path: PathBuf, format: Format, known: Option<Environment>) -> Environment {
        let stamp = stamp(&path);
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let parsed = read_text(&path).map_err(|e| e.message);
        let parsed = parsed.and_then(|text| filestore::parse_environment(&text.replace("\r\n", "\n"), format));
        let (mut saved, error) = match parsed {
            Ok(value) => (value, None),
            Err(error) => (json!({"variables": []}), Some(error)),
        };
        if let Some(known) = &known {
            let mut old = Secrets::default();
            old.keep(&path, &known.saved);
            old.fill(&path, &mut saved);
        }
        let draft = known.and_then(|known| known.draft).filter(|draft| *draft != saved);
        Environment { path, name, saved, draft, error, stamp }
    }

    /// Fills in the secret values that are known.
    pub fn reveal(&mut self, secrets: &Secrets) {
        if secrets.0.contains_key(&self.path) {
            secrets.fill(&self.path, &mut self.saved);
        }
    }

    pub fn now(&self) -> &Value {
        self.draft.as_ref().unwrap_or(&self.saved)
    }

    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Value) -> R) -> R {
        let mut value = self.draft.take().unwrap_or_else(|| self.saved.clone());
        let result = change(&mut value);
        self.draft = (value != self.saved).then_some(value);
        result
    }

    /// Writes the changes into the file, and the secret values to the others.
    pub fn save(&mut self, format: Format, secrets: &mut Secrets) -> Result<(), String> {
        let Some(mut draft) = self.draft.clone() else { return Ok(()) };
        rows_mut(&mut draft, "variables").retain(|row| !text(row, "name").trim().is_empty());
        write(&self.path, &draft, format)?;
        secrets.keep(&self.path, &draft);
        self.saved = draft;
        self.draft = None;
        self.stamp = stamp(&self.path);
        Ok(())
    }

    /// Writes a new environment into a folder and returns its path.
    pub fn create(
        folder: &Path,
        name: &str,
        format: Format,
        mut environment: Value,
        secrets: &mut Secrets,
    ) -> Result<PathBuf, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("Cannot create {}: {e}", folder.display()))?;
        let path = free_path(folder, name, Some(format.extension()));
        environment["name"] = path.file_stem().unwrap_or_default().to_string_lossy().into();
        write(&path, &environment, format)?;
        secrets.keep(&path, &environment);
        Ok(path)
    }

    pub fn rename(&self, name: &str, format: Format, secrets: &mut Secrets) -> Result<PathBuf, String> {
        let new = self.path.with_file_name(format!("{name}.{}", format.extension()));
        if new == self.path {
            return Ok(new);
        }
        if new.exists() && !new.to_string_lossy().eq_ignore_ascii_case(&self.path.to_string_lossy()) {
            return Err(format!("There is already an environment “{name}”"));
        }
        std::fs::rename(&self.path, &new).map_err(|e| format!("Cannot rename {}: {e}", self.path.display()))?;
        if format == Format::Yml {
            let mut environment = self.saved.clone();
            environment["name"] = name.into();
            write(&new, &environment, format)?;
        }
        secrets.moved(&self.path, &new);
        Ok(new)
    }

    /// The enabled variables with their values, as requests see them, and those of its parents.
    pub fn variables(&self, siblings: &[Environment]) -> Vars {
        let all: Vec<(String, Value)> = siblings.iter().map(|e| (e.name.clone(), e.saved.clone())).collect();
        let inherited = inherit_environment(&self.saved, &self.name, &all).variables;
        let mut variables = variables_map(inherited.iter().chain(rows(&self.saved, "variables")));
        variables.insert("__name__".into(), self.name.clone().into());
        variables
    }

    /// Takes over what scripts have done to the variables, and writes it. Changes that were not saved go with it.
    pub fn take(
        &mut self,
        variables: &Vars,
        siblings: &[(String, Value)],
        format: Format,
        secrets: &mut Secrets,
    ) -> Result<(), String> {
        let foreign = inherit_environment(&self.saved, &self.name, siblings).variables;
        let file =
            EnvFile { path: self.path.clone(), format: EnvFormat::Store(format), foreign, overrides: HashMap::new() };
        let mut environment = self.now().clone();
        let merged = merge_environment(rows(&environment, "variables"), variables, &file);
        environment["variables"] = merged.into();
        for row in rows_mut(&mut environment, "variables").iter_mut().filter(|row| is_secret(row)) {
            // The merge empties them, because it is meant for files.
            row["value"] = variables.get(text(row, "name")).map(super::json::shown).unwrap_or_default().into();
        }
        self.draft = Some(environment);
        self.save(format, secrets)
    }
}

fn write(path: &Path, environment: &Value, format: Format) -> Result<(), String> {
    let mut public = environment.clone();
    for row in rows_mut(&mut public, "variables").iter_mut().filter(|row| is_secret(row)) {
        row["value"] = "".into();
    }
    let text = filestore::stringify_environment(&public, format);
    std::fs::write(path, text).map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({"variables": [
            {"name": "host", "value": "http://localhost", "enabled": true, "secret": false, "type": "text"},
            {"name": "off", "value": "x", "enabled": false, "secret": false, "type": "text"},
            {"name": "token", "value": "s3cret", "enabled": true, "secret": true, "type": "text"},
        ]})
    }

    #[test]
    fn secrets_stay_out_of_the_files() {
        for format in [Format::Bru, Format::Yml] {
            let folder = tempfile::tempdir().unwrap();
            let mut secrets = Secrets::default();
            let path = Environment::create(folder.path(), "Local", format, sample(), &mut secrets).unwrap();
            assert!(!std::fs::read_to_string(&path).unwrap().contains("s3cret"));

            let secrets = Secrets::from_json(&secrets.to_json());
            let mut all = Environment::read_all(folder.path(), format, Vec::new());
            assert_eq!(all[0].variables(&[]).get("token"), Some(&json!("")));
            all[0].reveal(&secrets);
            let variables = all[0].variables(&[]);
            assert_eq!(variables.get("token"), Some(&json!("s3cret")));
            assert_eq!((variables.get("__name__"), variables.get("off")), (Some(&json!("Local")), None));
            assert!(all[0].draft.is_none());
        }
    }

    #[test]
    fn changes_of_scripts_are_written() {
        for format in [Format::Bru, Format::Yml] {
            let folder = tempfile::tempdir().unwrap();
            let mut secrets = Secrets::default();
            Environment::create(folder.path(), "Local", format, sample(), &mut secrets).unwrap();
            let mut environment = Environment::read_all(folder.path(), format, Vec::new()).remove(0);
            environment.reveal(&secrets);
            let mut variables = environment.variables(&[]);
            variables.insert("token".into(), "new secret".into());
            variables.insert("user".into(), 7.into());
            variables.shift_remove("host");
            environment.take(&variables, &[], format, &mut secrets).unwrap();

            let written = std::fs::read_to_string(&environment.path).unwrap();
            assert!(!written.contains("new secret") && !written.contains("__name__") && !written.contains("host"));
            assert_eq!(secrets.0[&environment.path]["token"], "new secret");
            let mut again = Environment::read_all(folder.path(), format, Vec::new()).remove(0);
            again.reveal(&secrets);
            // Files in the `.bru` format list the secret ones at the end.
            let mut names: Vec<_> = rows(&again.saved, "variables").iter().map(|row| text(row, "name")).collect();
            names.sort_unstable();
            assert_eq!(names, ["off", "token", "user"]);
            assert_eq!(again.variables(&[]).get("user"), Some(&json!(7)));
        }
    }

    #[test]
    fn a_new_name_keeps_the_secrets() {
        for format in [Format::Bru, Format::Yml] {
            let folder = tempfile::tempdir().unwrap();
            let mut secrets = Secrets::default();
            Environment::create(folder.path(), "Local", format, sample(), &mut secrets).unwrap();
            let environment = Environment::read_all(folder.path(), format, Vec::new()).remove(0);
            let new = environment.rename("Test", format, &mut secrets).unwrap();
            assert_eq!(secrets.0[&new]["token"], "s3cret");
            let known = vec![environment];
            let all = Environment::read_all(folder.path(), format, known);
            assert_eq!(all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Test"]);
        }
    }

    #[test]
    fn changes_survive_a_new_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut secrets = Secrets::default();
        let path = Environment::create(folder.path(), "Local", Format::Bru, sample(), &mut secrets).unwrap();
        let mut all = Environment::read_all(folder.path(), Format::Bru, Vec::new());
        all[0].reveal(&secrets);
        all[0].edit(|value| rows_mut(value, "variables").remove(1));
        std::fs::write(&path, std::fs::read_to_string(&path).unwrap().replace("localhost", "other")).unwrap();
        let mut all = Environment::read_all(folder.path(), Format::Bru, all);
        assert_eq!(rows(&all[0].saved, "variables").len(), 3);
        assert_eq!(all[0].variables(&[]).get("token"), Some(&json!("s3cret")), "secrets are not lost");
        assert_eq!(rows(all[0].now(), "variables").len(), 2);
        all[0].save(Format::Bru, &mut secrets).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("off"));
    }
}
