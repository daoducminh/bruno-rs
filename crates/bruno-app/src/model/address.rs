//! Keeps the address of a request and the table of its parameters in step.

use std::ops::Range;

use serde_json::{json, Value};

use super::json::{is_on, put, rows, rows_mut, text};

/// Where the variables of a text are, with their braces.
pub fn placeholders(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find("{{").map(|n| at + n) {
        let Some(end) = text[start + 2..].find("}}").map(|n| start + 2 + n + 2) else { break };
        // `{{a {{b}}`: the inner one counts.
        let start = text[start..end - 2].rfind("{{").map_or(start, |n| start + n);
        if !text[start..end].contains('\n') {
            found.push(start..end);
        }
        at = end;
    }
    found
}

/// The first place of a character that is not part of a variable.
fn find(text: &str, wanted: char) -> Option<usize> {
    let inside = placeholders(text);
    text.match_indices(wanted).map(|(at, _)| at).find(|at| !inside.iter().any(|range| range.contains(at)))
}

fn split_at(text: &str, wanted: char) -> (&str, Option<&str>) {
    match find(text, wanted) {
        Some(at) => (&text[..at], Some(&text[at + wanted.len_utf8()..])),
        None => (text, None),
    }
}

/// The names and values in an address, as they are written there.
pub fn query_of(url: &str) -> Vec<(String, String)> {
    pairs_of(url).into_iter().map(|(name, value)| (name.into(), value.unwrap_or_default().into())).collect()
}

/// The same, with no value for a name without a `=`.
fn pairs_of(url: &str) -> Vec<(&str, Option<&str>)> {
    let Some(query) = split_at(url, '?').1 else { return Vec::new() };
    let mut rest = Some(split_at(query, '#').0);
    let mut pairs = Vec::new();
    while let Some(text) = rest {
        let (pair, more) = split_at(text, '&');
        let (name, value) = split_at(pair, '=');
        if !name.is_empty() {
            pairs.push((name, value));
        }
        rest = more;
    }
    pairs
}

/// The names of the parts of a path that stand for a value, like `:id`.
pub fn path_names(url: &str) -> Vec<String> {
    let path = split_at(split_at(url, '?').0, '#').0;
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.into());
        }
    };
    for segment in path.split('/') {
        if let Some(name) = segment.strip_prefix(':') {
            add(name);
            continue;
        }
        // `Orders(:id)` and `Orders(Id=:id,Line=':line')`
        let Some((entity, keys)) = segment.strip_suffix(')').and_then(|segment| segment.split_once('(')) else {
            continue;
        };
        let is_entity = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        if entity.is_empty() || !entity.chars().all(is_entity) || keys.contains(')') {
            continue;
        }
        for key in keys.split(':').skip(1) {
            let end = key.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(key.len());
            if !key.starts_with(|c: char| c.is_ascii_digit()) {
                add(&key[..end]);
            }
        }
    }
    names
}

fn is_path(row: &Value) -> bool {
    text(row, "type") == "path"
}

/// Puts the parameters of the address into the table. Those that are switched off stay where they are.
pub fn follow_url(request: &mut Value) {
    let url = text(request, "url").to_string();
    let (path_rows, query_rows): (Vec<Value>, Vec<Value>) = rows(request, "params").iter().cloned().partition(is_path);

    let pairs = query_of(&url);
    let mut old: Vec<Option<Value>> = query_rows.iter().filter(|row| is_on(row)).cloned().map(Some).collect();
    let mut new: Vec<Option<Value>> = vec![None; pairs.len()];
    // A row keeps its description when its name, its value or both are still there.
    let same_name = |row: &Value, pair: &(String, String)| text(row, "name") == pair.0;
    let same_value = |row: &Value, pair: &(String, String)| text(row, "value") == pair.1;
    type Rule<'a> = &'a dyn Fn(&Value, &(String, String)) -> bool;
    let rules: [Rule; 3] = [&|row, pair| same_name(row, pair) && same_value(row, pair), &same_name, &same_value];
    for rule in rules {
        for (slot, pair) in new.iter_mut().zip(&pairs).filter(|(slot, _)| slot.is_none()) {
            *slot = old.iter_mut().find(|row| row.as_ref().is_some_and(|row| rule(row, pair))).and_then(Option::take);
        }
    }
    let mut new = new.into_iter().zip(pairs).map(|(row, (name, value))| {
        let mut row = row.unwrap_or_else(|| json!({"name": "", "value": "", "type": "query", "enabled": true}));
        row["name"] = name.into();
        row["value"] = value.into();
        row
    });
    let mut all = Vec::new();
    for row in query_rows {
        all.extend(if is_on(&row) { new.next() } else { Some(row) });
    }
    all.extend(new);

    for name in path_names(&url) {
        let known = path_rows.iter().find(|row| text(row, "name") == name).cloned();
        all.push(known.unwrap_or_else(|| json!({"name": name, "value": "", "type": "path", "enabled": true})));
    }
    if rows(request, "params") != all {
        put(request, "params", all);
    }
}

/// Puts the parameters of the table into the address.
pub fn follow_table(request: &mut Value) {
    let url = text(request, "url");
    let (path, rest) = split_at(url, '?');
    let fragment = rest.and_then(|rest| split_at(rest, '#').1);
    // Servers can tell `?name` from `?name=`, so the first stays as somebody has written it.
    let bare: Vec<&str> =
        pairs_of(url).into_iter().filter(|(_, value)| value.is_none()).map(|(name, _)| name).collect();
    let on = rows(request, "params").iter().filter(|row| !is_path(row) && is_on(row));
    let pairs = on.filter(|row| !text(row, "name").trim().is_empty()).map(|row| {
        match (text(row, "name"), text(row, "value")) {
            (name, "") if bare.contains(&name) => name.to_string(),
            (name, value) => format!("{name}={value}"),
        }
    });
    let query = pairs.collect::<Vec<_>>().join("&");
    let mut new = path.to_string();
    if !query.is_empty() {
        new += &format!("?{query}");
    }
    if let Some(fragment) = fragment {
        new += &format!("#{fragment}");
    }
    if new != url {
        put(request, "url", new);
    }
}

/// Changes the rows of one kind and leaves the others.
pub fn edit_rows(request: &mut Value, is_for_path: bool, change: impl FnOnce(&mut Vec<Value>) -> bool) -> bool {
    let all = rows(request, "params").to_vec();
    let (mut own, others): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|row| is_path(row) == is_for_path);
    if !change(&mut own) {
        return false;
    }
    let params = rows_mut(request, "params");
    *params =
        if is_for_path { others.into_iter().chain(own).collect() } else { own.into_iter().chain(others).collect() };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(url: &str) -> Vec<(String, String)> {
        query_of(url)
    }

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.into(), value.into())
    }

    #[test]
    fn variables_are_found() {
        assert_eq!(placeholders("{{a}}/{{ b }}"), [0..5, 6..13]);
        assert_eq!(placeholders("{{a {{b}}"), vec![4..9]);
        assert!(placeholders("{{a\n}} {{b").is_empty());
    }

    #[test]
    fn an_address_gives_its_parameters() {
        assert_eq!(pairs("http://x/a?b=1&c&d=e=f&&=g#h?i=j"), [pair("b", "1"), pair("c", ""), pair("d", "e=f")]);
        assert_eq!(pairs("{{base?x&y}}/a?q={{a&b=c}}&r=2"), [pair("q", "{{a&b=c}}"), pair("r", "2")]);
        assert_eq!(pairs("http://x/a"), []);
        assert_eq!(pairs("http://x/a?"), []);
    }

    #[test]
    fn a_path_gives_its_names() {
        assert_eq!(path_names("localhost:80/users/:id/posts/:post?x=:no"), ["id", "post"]);
        assert_eq!(path_names("https://x:80/:id/:id#:no"), ["id"]);
        assert_eq!(path_names("{{url}}/Orders(:id)/Lines(Id=:line,Name=':name')/a(:x"), ["id", "line", "name"]);
    }

    #[test]
    fn the_table_follows_the_address() {
        let mut request = json!({"url": "http://x/:id/:new?a=1&b=3&d=4", "params": [
            {"name": "off", "value": "0", "type": "query", "enabled": false},
            {"name": "a", "value": "1", "type": "query", "enabled": true, "description": "first"},
            {"name": "gone", "value": "4", "type": "query", "enabled": true, "description": "same value"},
            {"name": "b", "value": "2", "type": "query", "enabled": true, "description": "same name"},
            {"name": "id", "value": "7", "type": "path", "enabled": true},
            {"name": "old", "value": "8", "type": "path", "enabled": true},
        ]});
        follow_url(&mut request);
        assert_eq!(
            request["params"],
            json!([
                {"name": "off", "value": "0", "type": "query", "enabled": false},
                {"name": "a", "value": "1", "type": "query", "enabled": true, "description": "first"},
                {"name": "b", "value": "3", "type": "query", "enabled": true, "description": "same name"},
                {"name": "d", "value": "4", "type": "query", "enabled": true, "description": "same value"},
                {"name": "id", "value": "7", "type": "path", "enabled": true},
                {"name": "new", "value": "", "type": "path", "enabled": true},
            ])
        );
    }

    #[test]
    fn an_address_without_parameters_leaves_the_request_alone() {
        let mut request = json!({"url": "http://x/a"});
        follow_url(&mut request);
        follow_table(&mut request);
        assert_eq!(request, json!({"url": "http://x/a"}));
    }

    #[test]
    fn the_address_follows_the_table() {
        let mut request = json!({"url": "{{u?}}/:id?old=1&flag#top", "params": [
            {"name": "a", "value": "1", "type": "query", "enabled": true},
            {"name": "off", "value": "0", "type": "query", "enabled": false},
            {"name": "flag", "value": "", "type": "query", "enabled": true},
            {"name": "empty", "value": "", "type": "query", "enabled": true},
            {"name": " ", "value": "x", "type": "query", "enabled": true},
            {"name": "id", "value": "7", "type": "path", "enabled": true},
        ]});
        follow_table(&mut request);
        assert_eq!(request["url"], "{{u?}}/:id?a=1&flag&empty=#top");
        request["params"] = json!([]);
        follow_table(&mut request);
        assert_eq!(request["url"], "{{u?}}/:id#top");
    }

    #[test]
    fn rows_of_one_kind_change_alone() {
        let query = json!({"name": "a", "value": "1", "type": "query", "enabled": true});
        let path = json!({"name": "id", "value": "", "type": "path", "enabled": true});
        let mut request = json!({"params": [path, query]});
        assert!(!edit_rows(&mut request, true, |_| false));
        assert_eq!(request["params"][0], path);
        assert!(edit_rows(&mut request, true, |rows| {
            rows[0]["value"] = "5".into();
            true
        }));
        assert_eq!(request["params"], json!([query, {"name": "id", "value": "5", "type": "path", "enabled": true}]));
    }
}
