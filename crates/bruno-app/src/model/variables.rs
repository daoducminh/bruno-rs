//! Which variables a request can see, for the colours and hints in its fields.

use std::collections::BTreeMap;

use bruno_core::interpolate::{interpolate, lookup, Vars};
use bruno_core::{auth::TokenStore, mock};
use bruno_engine::collection::variables_map;
use bruno_lang::js;
use serde_json::{json, Value};

use super::collection::{Collection, Item};
use super::environment::Environment;
use super::json::{is_on, rows, shown, text};

/// Where a variable gets its value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Global,
    Collection,
    Environment,
    Folder,
    Request,
    Token,
    Runtime,
    Process,
    Random,
    Prompt,
}

impl Scope {
    pub fn title(self) -> &'static str {
        match self {
            Scope::Global => "Global environment",
            Scope::Collection => "Collection",
            Scope::Environment => "Environment",
            Scope::Folder => "Folder",
            Scope::Request => "Request",
            Scope::Token => "OAuth 2 token",
            Scope::Runtime => "Set by a script",
            Scope::Process => "System or .env file",
            Scope::Random => "Random value",
            Scope::Prompt => "Asked for when you send",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub value: Value,
    pub scope: Scope,
    pub is_secret: bool,
}

/// Everything that the braces in a request can stand for.
#[derive(Clone, Default)]
pub struct Variables {
    names: BTreeMap<String, Variable>,
    process: Vars,
}

impl Variables {
    /// What a request sees that has these folders above it, or what settings see. Later ones win.
    /// `global` is the environment for all collections with the variables that it gives.
    pub fn new(
        collection: &Collection,
        trail: &[&Item],
        global: Option<(&Environment, Vars)>,
        tokens: &TokenStore,
    ) -> Self {
        let mut all = Variables { names: BTreeMap::new(), process: collection.dotenv.clone() };
        let environment = collection.environment();
        if let Some((global, variables)) = global {
            all.add_all(variables, Scope::Global, &secrets_of(global));
        }
        all.add_rows(rows(&collection.now().root, "request.vars.req"), Scope::Collection);
        if let Some(environment) = environment {
            let variables = environment.variables(&collection.environments);
            all.add_all(variables, Scope::Environment, &secrets_of(environment));
        }
        for item in trail {
            let (path, scope) = if item.is_folder {
                ("root.request.vars.req", Scope::Folder)
            } else {
                ("request.vars.req", Scope::Request)
            };
            all.add_rows(rows(item.now(), path), scope);
        }
        all.add_all(tokens.variables(), Scope::Token, &[]);
        all.add_all(collection.runtime.clone(), Scope::Runtime, &[]);
        all
    }

    fn add_rows(&mut self, rows: &[Value], scope: Scope) {
        let on = variables_map(rows.iter().filter(|row| is_on(row)));
        self.add_all(on, scope, &[]);
    }

    fn add_all(&mut self, variables: Vars, scope: Scope, secrets: &[String]) {
        for (name, value) in variables {
            let is_secret = secrets.contains(&name);
            self.names.insert(name, Variable { value, scope, is_secret });
        }
    }

    /// The names that somebody can choose from, with their variables.
    pub fn all(&self) -> impl Iterator<Item = (&String, &Variable)> {
        self.names.iter().filter(|(name, _)| *name != "__name__")
    }

    /// `name` is what stands between the braces.
    pub fn get(&self, name: &str) -> Option<Variable> {
        let name = name.trim();
        let variable = |value: Value, scope| Some(Variable { value, scope, is_secret: false });
        if name.starts_with('?') {
            return variable(Value::Null, Scope::Prompt);
        }
        if let Some(known) = self.names.get(name) {
            return Some(known.clone());
        }
        if let Some(name) = name.strip_prefix("process.env.") {
            let own = self.process.get(name).cloned();
            let value = own.or_else(|| std::env::var(name).ok().map(Value::from))?;
            return variable(value, Scope::Process);
        }
        if let Some(name) = name.strip_prefix('$') {
            return mock::generate(name).and_then(|value| variable(value.into(), Scope::Random));
        }
        // `user.name` looks into the variable `user`.
        let first = name.split(['.', '[']).next().and_then(|first| self.names.get(first))?;
        let inside = Vars::from_iter([(name.split(['.', '[']).next()?.to_string(), first.value.clone())]);
        Some(Variable { value: lookup(&inside, name)?, ..first.clone() })
    }

    /// The value of a variable, with the variables in it filled in.
    pub fn filled(&self, variable: &Variable) -> String {
        self.fill(&shown(&variable.value))
    }

    /// A text with everything filled in that is known.
    pub fn fill(&self, text: &str) -> String {
        interpolate(text, &self.values(), false)
    }

    pub fn values(&self) -> Vars {
        let mut all: Vars = self.names.iter().map(|(name, v)| (name.clone(), v.value.clone())).collect();
        all.insert("process".into(), json!({"env": self.process}));
        all
    }
}

fn secrets_of(environment: &Environment) -> Vec<String> {
    let secret = rows(&environment.saved, "variables").iter().filter(|row| row.get("secret").is_some_and(js::truthy));
    secret.map(|row| text(row, "name").to_string()).collect()
}

/// The names of the random values that people ask for most, for the list of suggestions.
pub const RANDOM: [&str; 22] = [
    "$guid",
    "$isoTimestamp",
    "$randomAlphaNumeric",
    "$randomBoolean",
    "$randomCity",
    "$randomColor",
    "$randomCompanyName",
    "$randomCountry",
    "$randomCountryCode",
    "$randomDateFuture",
    "$randomDatePast",
    "$randomEmail",
    "$randomFirstName",
    "$randomFullName",
    "$randomInt",
    "$randomIP",
    "$randomLastName",
    "$randomLoremSentence",
    "$randomPhoneNumber",
    "$randomUrl",
    "$randomUUID",
    "$timestamp",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_random_value_exists() {
        for name in RANDOM {
            assert!(mock::generate(&name[1..]).is_some(), "{name}");
        }
    }
}
