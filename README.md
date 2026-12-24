# bruno-rs

Runs [Bruno](https://www.usebruno.com) API collections from the command line, as one native program
that needs no Node.js.

This is an unofficial Rust port of Bruno's command line tool `bru` 1.16.0. It is not made or endorsed
by the Bruno project. The desktop app is not part of it: edit your collections with Bruno or a text
editor.

## Install

You need Rust 1.88 or newer and a C compiler.

```bash
git clone https://github.com/daoducminh/bruno-rs
```

```bash
cargo install --locked --path bruno-rs/crates/bruno-cli
```

`cargo install --git` does not work here, because Cargo cannot read repositories with SHA-256 commit
ids yet.

The program is called `bru`, like the original. If you have both, the first one in your `PATH` runs.

## Use

Go to the folder of a collection and run all of it, or a part:

```bash
bru run --env local
```

```bash
bru run users/create.bru --env-var token=abc --reporter-junit results.xml
```

The options, the exit codes and the JSON and JUnit reports are those of the original.
`bru run --help` lists all options.

## What works

- `.bru` and OpenCollection (`.yml`) files, environments, `.env` files and workspaces
- All kinds of request bodies, path parameters, cookies, redirects, proxies and client certificates
- Basic, bearer, API key, digest, NTLM, WSSE, AWS, Akamai EdgeGrid, OAuth 1 and OAuth 2 (client
  credentials and password)
- Variables, assertions, tests and scripts with `bru`, `req`, `res` and the libraries of Bruno's safe
  sandbox: ajv, axios, chai, crypto-js, jsonwebtoken, moment, nanoid, tv4, uuid and others
- JSON, JUnit and HTML reports

Not there: `bru import`, `bru docs generate`, HTTP/2, proxy configuration scripts, and the developer
sandbox with its Node.js modules. [DIFFERENCES.md](DIFFERENCES.md) lists everything that is known to
differ.

## Speed

| | bruno-rs | Bruno 1.16.0 |
| --- | --- | --- |
| One request | 0.03 s | 1.2 s |
| 100 requests, each with a body, a variable, an assertion, a script and a test | 1.2 s | 19.4 s |
| Memory for the 100 requests | 15 MB | 271 MB |

Measured with 4 cores against a server on the same machine. Bruno ran on Node.js 22.

## How it was made and checked

The port was made with [rust-anything](https://github.com/erkamyaman/rust-anything), which records
what the original does and replays it against the Rust code.

| Recorded from the original | Cases | Same here |
| --- | --- | --- |
| Whole runs of `bru`: exit code, printed text, reports, changed files, and what a server received | 343 | 343 |
| Reading and writing `.bru` and `.env` files | 12,138 | 12,138 |
| YAML files, variables, queries, `console.log`, cookies, signatures and tokens | 7,349 | 7,349 |

Random and damaged input went through both as well: 700,000 JSON bodies with comments, 240,000 `.bru`
files, 240,000 YAML files, 120,000 certificate and key files, 90,000 logged values, 80,000 dates and
75,000 regular expressions in scripts, 71,000 command lines and 36,000 replies. For each of the 120
names like `{{$randomEmail}}`, 40,000 values of both were compared by their form and frequency. What
still differs is in [DIFFERENCES.md](DIFFERENCES.md).

Bruno's own repository contains 328 collections. Both programs ran them, and 944 of 1,021 results are
identical. The other 77 hold random values, answers of live servers that change, or something that
[DIFFERENCES.md](DIFFERENCES.md) lists. Two collections read an endless stream, and neither program
ends there.

This is evidence, not proof. Times, random values and stack frames inside Node.js are left out of the
comparison. rust-anything also lists 345 parts that it cannot link to a recorded case, 224 of them in
files of this repository. The [map](rust/MAP.md) says what they are.

## Work on it

`cargo test` replays all recorded cases. It needs neither Node.js nor the internet.

| Folder | What is in it |
| --- | --- |
| `crates/bruno-lang` | The `.bru` language |
| `crates/bruno-core` | YAML files, variables, queries, cookies, signatures and tokens |
| `crates/bruno-engine` | Requests, scripts and reports |
| `crates/bruno-cli` | The `bru` program |
| `rust` | The recordings, the [map](rust/MAP.md) of the port and its [decisions](rust/DECISIONS.md) |
| `parity` | What makes the inputs of the recordings, and `compare.mjs`, which runs both programs on a collection |

To compare both programs on your own collection, get the original first. This takes a few minutes and
a gigabyte:

```bash
tools/fetch-original.sh
```

```bash
cargo build --release && node parity/compare.mjs path/to/collection -- --env local
```

How to record again is in the [map](rust/MAP.md#record-again).

## Licence

[MIT](LICENSE). Parts come from Bruno and other projects; see [THIRD_PARTY.md](THIRD_PARTY.md).
