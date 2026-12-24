//! What a request sends along.

use eframe::egui::{Align, Id, Layout, RichText, Ui};
use serde_json::{json, Value};

use super::fields::Editor;
use super::table::{bodies, parts, Pairs};
use super::widgets::{caption, choice, hint, quiet};
use crate::icons;
use crate::model::json::{put, rows, rows_mut, shown, text};
use crate::model::variables::Variables;
use crate::syntax::Language;
use crate::theme::theme;
use crate::work::document::{pretty_json, pretty_markup};

const MODES: [(&str, &str); 8] = [
    ("none", "No body"),
    ("json", "JSON"),
    ("xml", "XML"),
    ("text", "Text"),
    ("sparql", "SPARQL"),
    ("formUrlEncoded", "Form"),
    ("multipartForm", "Form with files"),
    ("file", "File"),
];

/// The mode that a request without one has.
pub fn mode_of(request: &Value) -> &str {
    Some(text(request, "body.mode")).filter(|mode| !mode.is_empty()).unwrap_or("none")
}

pub fn show(ui: &mut Ui, id: Id, request: &mut Value, variables: &Variables, ask: &mut dyn FnMut(String)) {
    let now = mode_of(request).to_string();
    let mut mode = MODES.iter().map(|(mode, _)| *mode).find(|mode| *mode == now).unwrap_or("none");
    let mut trouble = None;
    ui.horizontal(|ui| {
        if choice(ui, &mut mode, &MODES, Some(150.0)) {
            put(request, "body.mode", mode);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if matches!(mode, "json" | "xml") && quiet(ui, icons::WAND, "Tidy up").clicked() {
                let path = format!("body.{mode}");
                match tidy(text(request, &path), mode) {
                    Some(tidied) => put(request, &path, tidied),
                    None => trouble = Some("This is not valid JSON"),
                }
            }
        });
    });
    // It stays until somebody changes the text.
    let trouble_id = id.with("trouble");
    if let Some(trouble) = trouble {
        ui.data_mut(|data| data.insert_temp(trouble_id, (trouble, text(request, "body.json").len())));
    }
    let known: Option<(&'static str, usize)> = ui.data(|data| data.get_temp(trouble_id));
    if let Some((words, _)) = known.filter(|(_, length)| mode == "json" && *length == text(request, "body.json").len())
    {
        ui.label(RichText::new(words).size(12.0).color(theme(ui).red));
    }
    let id = id.with(mode);
    match mode {
        "json" => editor(ui, id, request, "body.json", Language::Json, variables, "{ }"),
        "xml" => editor(ui, id, request, "body.xml", Language::Xml, variables, "< >"),
        "text" => editor(ui, id, request, "body.text", Language::Text, variables, ""),
        "sparql" => editor(ui, id, request, "body.sparql", Language::Text, variables, "SELECT * WHERE { … }"),
        "formUrlEncoded" => {
            let mut list = rows(request, "body.formUrlEncoded").to_vec();
            let blank = json!({"name": "", "value": "", "enabled": true});
            let table = Pairs { id, title: "Fields", blank, variables, names: &[] };
            if table.show(ui, &mut list) {
                *rows_mut(request, "body.formUrlEncoded") = list;
            }
        }
        "multipartForm" => {
            let mut list = rows(request, "body.multipartForm").to_vec();
            if parts(ui, id, &mut list, variables, "body.multipartForm", ask) {
                *rows_mut(request, "body.multipartForm") = list;
            }
        }
        "file" => {
            let mut list = rows(request, "body.file").to_vec();
            if bodies(ui, id, &mut list, variables, ask) {
                *rows_mut(request, "body.file") = list;
            }
        }
        _ => drop(hint(ui, "The request has no body.")),
    }
}

/// A query for GraphQL with its variables.
pub fn graphql(ui: &mut Ui, id: Id, request: &mut Value, variables: &Variables) {
    let whole = ui.available_height();
    let mut query = text(request, "body.graphql.query").to_string();
    let hint = "query { … }";
    let height = (whole * 0.62).max(120.0);
    let (language, known) = (Language::GraphQl, Some(variables));
    let field = Editor { id: id.with("query"), label: "Query", language, variables: known, hint, height };
    if field.show(ui, &mut query).changed() {
        put(request, "body.mode", "graphql");
        put(request, "body.graphql.query", query);
    }
    ui.add_space(2.0);
    caption(ui, "Variables");
    // They can be an object in older files.
    let mut values = shown(request.pointer("/body/graphql/variables").unwrap_or(&Value::Null));
    let height = (ui.available_height() - 6.0).max(80.0);
    let language = Language::Json;
    let field =
        Editor { id: id.with("variables"), label: "Variables", language, variables: known, hint: "{ }", height };
    if field.show(ui, &mut values).changed() {
        put(request, "body.mode", "graphql");
        put(request, "body.graphql.variables", values);
    }
}

/// An editor over the rest of the page for the text at a path.
pub fn editor(
    ui: &mut Ui,
    id: Id,
    value: &mut Value,
    path: &str,
    language: Language,
    variables: &Variables,
    hint: &str,
) {
    let mut content = text(value, path).to_string();
    let height = (ui.available_height() - 6.0).max(120.0);
    let label = match path.split('.').next() {
        Some("body") => "Body",
        Some("tests") => "Tests",
        _ => "Script",
    };
    let field = Editor { id, label, language, variables: Some(variables), hint, height };
    if field.show(ui, &mut content).changed() {
        put(value, path, content);
    }
}

/// Gives every value a line of its own. Variables may stand everywhere, also where JSON does not allow them.
fn tidy(content: &str, mode: &str) -> Option<String> {
    if mode == "xml" {
        return Some(pretty_markup(content, false));
    }
    if let Some(tidied) = pretty_json(content) {
        return Some(tidied);
    }
    // Each variable outside of quotes becomes a text for a moment.
    let mark = |n: usize| format!("\"\u{E000}{n}\u{E000}\"");
    let found: Vec<_> = crate::model::address::placeholders(content)
        .into_iter()
        .filter(|range| content[..range.start].matches('"').count().is_multiple_of(2))
        .collect();
    let mut changed = content.to_string();
    for (n, range) in found.iter().enumerate().rev() {
        changed.replace_range(range.clone(), &mark(n));
    }
    let mut tidied = pretty_json(&changed)?;
    for (n, range) in found.iter().enumerate() {
        tidied = tidied.replace(&mark(n), &content[range.clone()]);
    }
    Some(tidied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_survive_tidying_up() {
        assert_eq!(tidy("{\"a\":{{b}},\"c\":\"{{d}}\"}", "json").unwrap(), "{\n  \"a\": {{b}},\n  \"c\": \"{{d}}\"\n}");
        assert_eq!(tidy("[1,2]", "json").unwrap(), "[\n  1,\n  2\n]");
        assert_eq!(tidy("{\"a\":", "json"), None);
        assert_eq!(tidy("<a><b>1</b></a>", "xml").unwrap(), "<a>\n  <b>1</b>\n</a>");
    }
}
