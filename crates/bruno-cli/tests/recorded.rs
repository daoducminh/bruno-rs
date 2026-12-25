//! Replays every recorded case of the original against this `bru`: the exit code, what is printed
//! and every file must be the same. `rust-anything app replay` runs the same cases, which are
//! written like those of trycmd. That crate cannot run them, because it reads `\` as `/`.
#![cfg(unix)]

#[path = "support/server.rs"]
mod server;
#[path = "support/steady.rs"]
mod steady;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

/// The requests in the recordings go here.
const ADDRESS: &str = "127.0.0.1:18099";

#[test]
fn recorded_cases() {
    match TcpListener::bind(ADDRESS) {
        Ok(listener) => drop(std::thread::spawn(|| server::serve(listener))),
        // `cargo run --example parity-server` can already be there.
        Err(e) => assert!(TcpStream::connect(ADDRESS).is_ok(), "{ADDRESS}: {e}"),
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rust/app-cases");
    let files = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path());
    let mut cases: Vec<PathBuf> = files.filter(|f| f.extension().is_some_and(|e| e == "toml")).collect();
    let mut open: Vec<_> = cases.iter().map(|c| c.file_stem().unwrap().to_string_lossy().into_owned()).collect();
    assert!(!cases.is_empty());
    cases.sort();

    let cases: &'static Mutex<Vec<PathBuf>> = Box::leak(Box::new(Mutex::new(cases)));
    let (send, results) = mpsc::channel();
    for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
        let send = send.clone();
        std::thread::spawn(move || loop {
            let Some(case) = cases.lock().unwrap().pop() else { return };
            let name = case.file_stem().unwrap().to_string_lossy().into_owned();
            send.send((name, replay(&case))).unwrap();
        });
    }
    let mut wrong = Vec::new();
    while !open.is_empty() {
        let Ok((name, result)) = results.recv_timeout(Duration::from_secs(60)) else {
            panic!("these cases did not end: {}", open.join(", "));
        };
        open.retain(|o| *o != name);
        wrong.extend(result.err().map(|why| format!("{name}: {why}")));
    }
    assert!(wrong.is_empty(), "{} cases differ\n{}", wrong.len(), wrong.join("\n"));
}

fn replay(case: &Path) -> Result<(), String> {
    let settings: toml::Table = std::fs::read_to_string(case).unwrap().parse().unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let cwd = temporary.path().canonicalize().unwrap();
    let mut wanted = tree(&case.with_extension("in"));
    for (name, content) in &wanted {
        std::fs::create_dir_all(cwd.join(name).parent().unwrap()).unwrap();
        std::fs::write(cwd.join(name), content).unwrap();
    }
    wanted.extend(tree(&case.with_extension("out")));

    let args: Vec<_> = settings["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect();
    let more = settings.get("env").and_then(|e| e["add"].as_table()).cloned().unwrap_or_default();
    let output = Command::new(env!("CARGO_BIN_EXE_bru"))
        .args(&args)
        .current_dir(&cwd)
        .env_clear()
        .envs(more.iter().map(|(k, v)| (k, v.as_str().unwrap())))
        .output()
        .unwrap();

    // Without a network, looking up any name ends with another error.
    let shown = |text: &str| text.replace(cwd.to_str().unwrap(), "[CWD]").replace("EAI_AGAIN", "ENOTFOUND");
    let code = output.status.code().map_or("none".to_string(), |c| c.to_string());
    compare("exit code", &settings["status"]["code"].to_string(), &code)?;
    for (name, bytes) in [("stdout", output.stdout), ("stderr", output.stderr)] {
        let wanted = std::fs::read_to_string(case.with_extension(name)).unwrap();
        compare(name, &wanted, &shown(&steady::text(&String::from_utf8_lossy(&bytes))))?;
    }
    let mut found = tree(&cwd);
    for name in steady::reports(&args) {
        if let Some(content) = found.get_mut(Path::new(name)) {
            *content = shown(&steady::report(content));
        }
    }
    for (name, content) in &found {
        let wanted = wanted.get(name).ok_or_else(|| format!("{} is new", name.display()))?;
        compare(&name.to_string_lossy(), wanted, content)?;
    }
    match wanted.keys().find(|name| !found.contains_key(*name)) {
        Some(name) => Err(format!("{} is missing", name.display())),
        None => Ok(()),
    }
}

/// The files in a folder, by the path from there.
fn tree(folder: &Path) -> BTreeMap<PathBuf, String> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten() {
        let path = entry.unwrap().path();
        let name = PathBuf::from(path.file_name().unwrap());
        if path.is_dir() {
            out.extend(tree(&path).into_iter().map(|(inner, content)| (name.join(inner), content)));
        } else {
            out.insert(name, String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned());
        }
    }
    out
}

/// The last message of an NTLM login holds the name of the computer, so how it is padded depends on
/// where it was recorded.
fn unpadded(line: &str) -> Cow<'_, str> {
    if line.contains("\"NTLM ") {
        line.replace('=', "").into()
    } else {
        line.into()
    }
}

/// `[..]` in the recording is any text within a line.
fn compare(what: &str, wanted: &str, found: &str) -> Result<(), String> {
    let is_same = |wanted: &str, found: &str| {
        let (wanted, found) = (unpadded(wanted), unpadded(found));
        let mut parts = wanted.split("[..]");
        let Some(mut rest) = found.strip_prefix(parts.next().unwrap_or_default()) else { return false };
        let mut parts: Vec<_> = parts.collect();
        let Some(last) = parts.pop() else { return rest.is_empty() };
        for part in parts {
            let Some(at) = rest.find(part) else { return false };
            rest = &rest[at + part.len()..];
        }
        rest.ends_with(last)
    };
    let (wanted, found): (Vec<_>, Vec<_>) = (wanted.split('\n').collect(), found.split('\n').collect());
    let line = |lines: &[&str], i: usize| lines.get(i).map_or("(the end)".to_string(), |l| l.to_string());
    let different = |i: &usize| wanted.get(*i).zip(found.get(*i)).is_none_or(|(a, b)| !is_same(a, b));
    match (0..wanted.len().max(found.len())).find(different) {
        Some(i) => Err(format!("{what}, line {}\n  wanted {}\n  found  {}", i + 1, line(&wanted, i), line(&found, i))),
        None => Ok(()),
    }
}
