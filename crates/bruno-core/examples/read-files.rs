//! Times reading and writing request files, for the benchmarks: `read-files <list of files> <seconds>`.
//! The counterpart for the original is `bench/read-files.mjs`. Both print the same kind of JSON.

use std::hint::black_box;
use std::time::{Duration, Instant};

use bruno_core::filestore::{parse_request, stringify_request, Format};
use md5::{Digest, Md5};
use serde_json::{json, Map, Value};

/// The median time of one round, in milliseconds. The first half warms up and does not count.
fn time(seconds: f64, work: impl Fn()) -> f64 {
    let half = Duration::from_secs_f64(seconds / 2.0);
    let mut rounds = Vec::new();
    for counts in [false, true] {
        let end = Instant::now() + half;
        loop {
            let start = Instant::now();
            work();
            if counts {
                rounds.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            if Instant::now() >= end {
                break;
            }
        }
    }
    rounds.sort_by(f64::total_cmp);
    rounds[rounds.len() / 2]
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let names = std::fs::read_to_string(arguments.next().expect("a list of files")).unwrap();
    let seconds: f64 = arguments.next().expect("seconds").parse().unwrap();
    let mut result = Map::new();
    for format in [Format::Bru, Format::Yml] {
        // Some files are broken on purpose. Both programs must refuse the same ones.
        let (texts, broken): (Vec<String>, Vec<String>) = names
            .lines()
            .filter(|name| name.ends_with(&format!(".{}", format.extension())))
            .map(|name| std::fs::read_to_string(name).unwrap())
            .partition(|text| parse_request(text, format).is_ok());
        let items: Vec<Value> = texts.iter().map(|text| parse_request(text, format).unwrap()).collect();
        let written: Vec<String> = items.iter().map(|item| stringify_request(item, format).unwrap()).collect();
        let read = time(seconds, || {
            for text in &texts {
                black_box(parse_request(black_box(text), format).unwrap());
            }
        });
        let write = time(seconds, || {
            for item in &items {
                black_box(stringify_request(black_box(item), format).unwrap());
            }
        });
        result.insert(
            format.extension().into(),
            json!({
                "files": texts.len(),
                "broken": broken.len(),
                "bytes": texts.iter().map(String::len).sum::<usize>(),
                "written": hex::encode(Md5::digest(written.join("\0"))),
                "read": read,
                "write": write,
            }),
        );
    }
    println!("{}", Value::Object(result));
}
