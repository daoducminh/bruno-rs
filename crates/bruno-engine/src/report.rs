//! The run summary and the JSON, JUnit and HTML reports.

use bruno_lang::js;
use serde_json::{json, Map, Value};

use crate::runner::strip_extension;
use crate::{interpolate::odd_number, request::as_binary, style, time};

pub const UNSUPPORTED: &str = "WebSocket and gRPC requests are not supported in CLI";
const LISTS: [(&str, &str); 4] = [
    ("assertionResults", "Assertions"),
    ("testResults", "Tests"),
    ("preRequestTestResults", "PreRequestTests"),
    ("postResponseTestResults", "PostResponseTests"),
];

fn list<'a>(result: &'a Value, key: &str) -> &'a [Value] {
    result.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text<'a>(v: &'a Value, path: &str) -> &'a str {
    js::get_str(v, path).unwrap_or_default()
}

/// Whether a result counts as failed for `--bail`, and why.
pub fn failure_reason(result: &Value) -> Option<&'static str> {
    let failed = |key| list(result, key).iter().any(|r| text(r, "status") == "fail");
    if result.get("error").is_some_and(js::truthy) && !result.get("skipped").is_some_and(js::truthy) {
        Some("request failure")
    } else if failed("assertionResults") {
        Some("assertion failure")
    } else if failed("preRequestTestResults") {
        Some("pre-request test failure")
    } else if failed("postResponseTestResults") {
        Some("post-response test failure")
    } else {
        failed("testResults").then_some("test failure")
    }
}

/// Counts of everything that ran, in the order the report lists them.
pub fn summary(results: &[Value]) -> Value {
    let mut counts = Map::new();
    for name in ["total", "passed", "failed", "error", "skipped"] {
        counts.insert(format!("{name}Requests"), 0.into());
    }
    counts.insert("skippedByBail".into(), 0.into());
    for (_, kind) in LISTS {
        for name in ["total", "passed", "failed"] {
            counts.insert(format!("{name}{kind}"), 0.into());
        }
    }
    let mut add = |name: String| {
        if let Some(n) = counts.get_mut(&name) {
            *n = (n.as_u64().unwrap_or(0) + 1).into();
        }
    };
    for result in results {
        add("totalRequests".into());
        let skipped = text(result, "status") == "skipped";
        let mut failed = false;
        for (key, kind) in LISTS {
            for entry in list(result, key) {
                // A script that broke fails the request without counting as a test.
                if entry.get("isScriptError").is_some_and(js::truthy) {
                    failed = true;
                    continue;
                }
                add(format!("total{kind}"));
                let passed = text(entry, "status") == "pass";
                failed |= !passed;
                if !skipped {
                    add(format!("{}{kind}", if passed { "passed" } else { "failed" }));
                }
            }
        }
        if skipped {
            add("skippedRequests".into());
            if text(result, "skipReason") == "bail" {
                add("skippedByBail".into());
            }
        } else if failed {
            add("failedRequests".into());
        } else if text(result, "status") == "error" {
            add("errorRequests".into());
        } else {
            add("passedRequests".into());
        }
    }
    counts.into()
}

fn count(summary: &Value, name: &str) -> u64 {
    summary.get(name).and_then(Value::as_u64).unwrap_or(0)
}

pub fn has_failures(s: &Value) -> bool {
    ["Requests", "Assertions", "Tests", "PreRequestTests", "PostResponseTests"]
        .iter()
        .any(|k| count(s, &format!("failed{k}")) > 0)
        || count(s, "errorRequests") > 0
}

fn table(rows: &[(String, String, usize)]) {
    // Each row carries the visible width of its second cell, which may hold colour codes.
    let left = rows.iter().map(|r| r.0.chars().count()).max().unwrap_or(0);
    let right = rows.iter().map(|r| r.2).max().unwrap_or(0);
    let rule = |a, b, c| println!("{a}{}{b}{}{c}", "─".repeat(left + 2), "─".repeat(right + 2));
    rule("┌", "┬", "┐");
    for (i, (name, value, width)) in rows.iter().enumerate() {
        if i > 0 {
            rule("├", "┼", "┤");
        }
        let gap = right - width;
        let shown = if i == 0 { style::bold(name) } else { name.clone() };
        println!(
            "│ {shown}{} │ {}{value}{} │",
            " ".repeat(left - name.chars().count()),
            " ".repeat(gap / 2),
            " ".repeat(gap - gap / 2)
        );
    }
    rule("└", "┴", "┘");
}

pub fn print_summary(results: &[Value], unsupported: usize) -> Value {
    let s = summary(results);
    if results.is_empty() {
        println!("\n{}\n", style::yellow(if unsupported > 0 { UNSUPPORTED } else { "No requests found" }));
        return s;
    }
    let seconds: f64 = results.iter().filter_map(|r| r.get("runDuration")?.as_f64()).sum();
    let n = |name: &str| count(&s, name);
    let tests = |kind: &str| {
        ["Tests", "PreRequestTests", "PostResponseTests"].iter().map(|t| n(&format!("{kind}{t}"))).sum::<u64>()
    };
    let by_user = n("skippedRequests").saturating_sub(n("skippedByBail"));
    type Paint = fn(String) -> String;
    let parts: Vec<(String, Paint)> = [
        (n("passedRequests"), "Passed", style::green as Paint),
        (n("failedRequests") + n("errorRequests"), "Failed", style::red),
        (by_user, "Skipped", style::magenta),
        (n("skippedByBail"), "Skipped (Bail)", style::orange),
    ]
    .into_iter()
    .filter(|p| p.0 > 0)
    .map(|(n, label, paint)| (format!("{n} {label}"), paint))
    .collect();
    let plain = parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>().join(", ");
    let painted = parts.into_iter().map(|(t, paint)| paint(t)).collect::<Vec<_>>().join(", ");
    let total = n("totalRequests");
    let wrap = |inner: &str| if inner.is_empty() { total.to_string() } else { format!("{total} ({inner})") };
    let status =
        if has_failures(&s) { style::red(style::bold("✗ FAIL")) } else { style::green(style::bold("✓ PASS")) };
    let row = |name: &str, value: String| (name.to_string(), value.clone(), value.chars().count());
    println!("\n{}", style::bold("📊 Execution Summary"));
    table(&[
        ("Metric".into(), style::bold("Result"), 6),
        ("Status".into(), status, 6),
        ("Requests".into(), wrap(&painted), wrap(&plain).chars().count()),
        row("Tests", format!("{}/{}", tests("passed"), tests("total"))),
        row("Assertions", format!("{}/{}", n("passedAssertions"), n("totalAssertions"))),
        row("Duration (ms)", ((seconds * 1000.0).round() as u64).to_string()),
    ]);
    if unsupported > 0 {
        let noun = if unsupported == 1 { "request" } else { "requests" };
        println!("{}", style::yellow(format!("Ignored {unsupported} {noun}. {UNSUPPORTED}\n")));
    }
    s
}

/// What `--reporter-skip-*` leaves out of the reports.
#[derive(Default)]
pub struct Hide {
    pub all_headers: bool,
    pub headers: Vec<String>,
    pub request_body: bool,
    pub response_body: bool,
}

/// JSON has no form for some numbers, and writes `null` for them.
fn without_odd_numbers(v: &mut Value) {
    match v {
        Value::Array(items) => items.iter_mut().for_each(without_odd_numbers),
        Value::Object(fields) => fields.values_mut().for_each(without_odd_numbers),
        _ if odd_number(v).is_some() => *v = Value::Null,
        _ => {}
    }
}

/// Prepares a result for the reports.
pub fn sanitize(result: &mut Value, hide: &Hide) {
    for part in ["request", "response"] {
        let Some(part_value) = result.get_mut(part).and_then(Value::as_object_mut) else { continue };
        for name in ["headers", "data"] {
            part_value.get_mut(name).map(without_odd_numbers);
        }
        if let Some(Value::Object(headers)) = part_value.get_mut("headers") {
            if let Some(Value::Array(all)) = headers.get("set-cookie") {
                let joined = all.iter().map(js::to_string).collect::<Vec<_>>().join(", ");
                headers.insert("set-cookie".into(), joined.into());
            }
            headers.retain(|k, _| !hide.headers.iter().any(|h| h.eq_ignore_ascii_case(k)));
        }
        if hide.all_headers {
            part_value.insert("headers".into(), json!({}));
        }
        let no_body = if part == "request" { hide.request_body } else { hide.response_body };
        if no_body {
            part_value.shift_remove("data");
        } else if let Some(bytes) = part_value.get("data").and_then(as_binary) {
            part_value.insert("data".into(), json!({"type": "Buffer", "data": bytes}));
        }
    }
}

pub fn json_report(summary: &Value, results: &[Value]) -> String {
    js::json_stringify(&json!({"summary": summary, "results": results}), 2)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

fn attributes(pairs: &[(&str, Option<String>)]) -> String {
    let value = |v: &str| escape(v).replace('\t', "&#x9;").replace('\n', "&#xA;").replace('\r', "&#xD;");
    pairs.iter().filter_map(|(k, v)| Some(format!(" {k}=\"{}\"", value(v.as_ref()?)))).collect()
}

/// Fails for control characters, which XML cannot hold in any form.
pub fn junit_report(results: &[Value], hostname: &str) -> Result<String, String> {
    let mut out = String::from("<?xml version=\"1.0\"?>\n");
    if results.is_empty() {
        return Ok(out + "<testsuites/>");
    }
    out += "<testsuites>\n";
    let stamp = time::iso(time::now_ms());
    for result in results {
        let classname = strip_extension(text(result, "path"));
        let duration = result.get("runDuration").and_then(Value::as_f64).unwrap_or(0.0);
        let entries: Vec<&Value> =
            ["assertionResults", "preRequestTestResults", "testResults", "postResponseTestResults"]
                .iter()
                .flat_map(|k| list(result, k))
                .collect();
        let each = format!("{:.3}", duration / entries.len().max(1) as f64);
        let own = |v: &Value, k: &str| v.get(k).filter(|v| !v.is_null()).map(js::to_string);
        let mut body = String::new();
        let mut failures = 0;
        for e in &entries {
            let name = if e.get("lhsExpr").is_some() {
                Some(format!("{} {}", text(e, "lhsExpr"), text(e, "rhsExpr")))
            } else {
                own(e, "description")
            };
            let head = attributes(&[
                ("name", name),
                ("status", own(e, "status")),
                ("classname", Some(classname.clone())),
                ("time", Some(each.clone())),
            ]);
            if text(e, "status") == "fail" {
                failures += 1;
                let failure = attributes(&[("type", Some("failure".into())), ("message", own(e, "error"))]);
                body += &format!("    <testcase{head}>\n      <failure{failure}/>\n    </testcase>\n");
            } else {
                body += &format!("    <testcase{head}/>\n");
            }
        }
        let (mut errors, mut skipped, mut tests) = (0, 0, entries.len());
        if result.get("skipped").is_some_and(js::truthy) {
            skipped = 1;
            let why =
                if text(result, "skipReason") == "bail" { "Request skipped due to bail" } else { "Request Skipped" };
            body += &format!("    <skipped message=\"{why}\"/>\n");
        } else if let Some(error) = result.get("error").filter(|e| js::truthy(e)) {
            (errors, tests) = (1, 1);
            let head = attributes(&[
                ("name", Some("Test suite has no errors".into())),
                ("status", Some("fail".into())),
                ("classname", Some(classname.clone())),
                ("time", Some(format!("{duration:.3}"))),
            ]);
            let error = attributes(&[("type", Some("error".into())), ("message", Some(js::to_string(error)))]);
            body = format!("    <testcase{head}>\n      <error{error}/>\n    </testcase>\n");
        }
        let head = attributes(&[
            ("name", own(result, "name")),
            ("file", Some(text(result, "test.filename").into())),
            ("errors", Some(errors.to_string())),
            ("failures", Some(failures.to_string())),
            ("skipped", Some(skipped.to_string())),
            ("tests", Some(tests.to_string())),
            ("timestamp", Some(stamp.trim_end_matches('Z').into())),
            ("hostname", Some(hostname.into())),
            ("time", Some(format!("{duration:.3}"))),
        ]);
        out += &if body.is_empty() {
            format!("  <testsuite{head}/>\n")
        } else {
            format!("  <testsuite{head}>\n{body}  </testsuite>\n")
        };
    }
    let is_wrong = |c| matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}');
    match out.split('"').find(|text| text.contains(is_wrong)) {
        Some(text) => Err(format!("A JUnit report cannot hold the control characters in {text:?}")),
        None => Ok(out + "</testsuites>"),
    }
}

const PAGE_STYLE: &str = include_str!("report.css");

/// One self-contained page: totals first, then every request with its details folded.
pub fn html_report(
    summary: &Value,
    results: &[Value],
    started: &str,
    finished: &str,
    environment: Option<&str>,
) -> String {
    let n = |k: &str| count(summary, k);
    let sum = |kind: &str| {
        ["Tests", "PreRequestTests", "PostResponseTests"].iter().map(|t| n(&format!("{kind}{t}"))).sum::<u64>()
    };
    let ok = !has_failures(summary);
    let millis: u64 = results.iter().filter_map(|r| js::get(r, "response.responseTime")?.as_u64()).sum();
    let fact = |label: &str, value: String| format!("<div><dt>{label}</dt><dd>{}</dd></div>", escape(&value));
    let mut out = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Run report</title>\n<style>{PAGE_STYLE}</style>\n</head>\n<body>\n<main>\n<h1 class=\"{}\">{}</h1>\n<dl>{}{}{}{}{}{}{}</dl>\n",
        if ok { "pass" } else { "fail" },
        if ok { "Run passed" } else { "Run failed" },
        fact("Requests passed", format!("{} of {}", n("passedRequests"), n("totalRequests"))),
        fact("Requests skipped", n("skippedRequests").to_string()),
        fact("Tests passed", format!("{} of {}", sum("passed"), sum("total"))),
        fact("Assertions passed", format!("{} of {}", n("passedAssertions"), n("totalAssertions"))),
        fact("Response time", format!("{millis} ms")),
        fact("Environment", environment.unwrap_or("None").into()),
        fact("Started, finished", format!("{started}, {finished}")),
    );
    for r in results {
        let state = match text(r, "status") {
            "skipped" => "skipped",
            _ if failure_reason(r).is_some() => "fail",
            _ => "pass",
        };
        let get = |p: &str| js::get(r, p).filter(|v| !v.is_null()).map(js::to_string).unwrap_or_default();
        out += &format!(
            "<details{}>\n<summary><span class=\"{state}\">{state}</span> <b>{}</b> <code>{} {}</code> <span>{} {} · {} ms</span></summary>\n",
            if state == "fail" { " open" } else { "" },
            escape(&get("path")), escape(&get("request.method")), escape(&get("request.url")),
            escape(&get("response.status")), escape(&get("response.statusText")), escape(&get("response.responseTime")),
        );
        if let Some(error) = r.get("error").filter(|e| js::truthy(e)) {
            out += &format!("<p class=\"fail\">{}</p>\n", escape(&js::to_string(error)));
        }
        for (key, label) in [
            ("preRequestTestResults", "Pre-request tests"),
            ("postResponseTestResults", "Post-response tests"),
            ("testResults", "Tests"),
            ("assertionResults", "Assertions"),
        ] {
            if list(r, key).is_empty() {
                continue;
            }
            out += &format!("<h2>{label}</h2>\n<ul>\n");
            for e in list(r, key) {
                let name = js::get_str(e, "description")
                    .map_or_else(|| format!("{}: {}", text(e, "lhsExpr"), text(e, "rhsExpr")), str::to_string);
                let state = if text(e, "status") == "pass" { "pass" } else { "fail" };
                let error = if text(e, "error").is_empty() {
                    String::new()
                } else {
                    format!("<pre>{}</pre>", escape(text(e, "error")))
                };
                out += &format!("<li><span class=\"{state}\">{state}</span> {}{error}</li>\n", escape(&name));
            }
            out += "</ul>\n";
        }
        for (side, label) in [("request", "Request"), ("response", "Response")] {
            for (field, what) in [("headers", "headers"), ("data", "body")] {
                let Some(value) = js::get(r, &format!("{side}.{field}")).filter(|v| js::truthy(v)) else { continue };
                let shown = value.as_str().map_or_else(|| js::json_stringify(value, 2), str::to_string);
                out += &format!("<h2>{label} {what}</h2>\n<pre>{}</pre>\n", escape(&shown));
            }
        }
        out += "</details>\n";
    }
    out + "</main>\n</body>\n</html>\n"
}
