# bruno-rs

Two native programs for [Bruno](https://www.usebruno.com) API collections. Neither needs Node.js or
a browser engine:

- `bruno-rs`, a desktop app to write requests, send them and look at what comes back
- `bru`, which runs collections from the command line. It is a port of Bruno's own `bru` 1.16.0.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="crates/bruno-app/pictures/dark.png">
  <img alt="The app with a list of requests, the JSON body of one of them, and its answer" src="crates/bruno-app/pictures/light.png">
</picture>

This is an unofficial project. It is not made or endorsed by the Bruno project. Both programs work
with Bruno's files, so you can go back and forth between them and the original. The app is not a copy
of Bruno's: it has its own look, its own words and its own way to do things.

## Install

### Linux

Every push is built for Linux on x86_64, for systems with glibc 2.35 or newer, such as Ubuntu 22.04,
Debian 12 and Fedora. Sign in to GitHub, open the last run of
[Build](https://github.com/daoducminh/bruno-rs/actions/workflows/build.yml) and get the zip file under
*Artifacts*. Versions with a number are under
[releases](https://github.com/daoducminh/bruno-rs/releases), as soon as there is one. Unpack the file
and run the installer in it:

```bash
./install.sh
```

It installs both programs in `~/.local` and the app in the menu, or with `sudo` in `/usr/local`, for
everybody. To update, do the same with a newer zip file: the installer replaces the old version and
leaves your settings alone. `./install.sh --uninstall` removes it again.

If Bruno's own `bru` is in the same folder, the installer stops and says so instead of replacing it.

### From the source

You need a C compiler, and Rust 1.95 or newer for the app. For the command line program 1.88 is
enough.

```bash
git clone https://github.com/daoducminh/bruno-rs
```

The desktop app:

```bash
cargo install --locked --path bruno-rs/crates/bruno-app
```

The command line program:

```bash
cargo install --locked --path bruno-rs/crates/bruno-cli
```

`cargo install --git` does not work here, because Cargo cannot read repositories with SHA-256 commit
ids yet.

The command line program is called `bru`, like the original. If you have both, the first one in your
`PATH` runs.

The app has been tried on Linux only. For Windows and macOS its code compiles, but nobody has started
it there yet. On Linux it needs OpenGL, and with X11 the library `libxkbcommon-x11`, which small
systems lack:

```bash
sudo apt install libxkbcommon-x11-0
```

## Use the app

Start it with the folder of a collection, or without one and open or create a collection in the
window:

```bash
bruno-rs path/to/collection
```

- Collections in `.bru` and OpenCollection (`.yml`) files, with their folders and settings. Changes
  that another program makes to the files show up at once.
- HTTP and GraphQL requests with their parameters, headers, bodies, sign-in, variables, checks,
  scripts, tests, notes and tags
- Answers with coloured JSON, XML and HTML, a filter, a search, pictures, and what went over the
  network, redirects included
- Environments for one collection or for all of them. The values of secret variables stay out of the
  files.
- Runs of a collection or folder, in any order, with a pause, by tags, or only what failed before
- Cookies, proxies, client certificates and a console for what scripts write
- A curl command that you paste as an address becomes a request, and a request becomes code for curl
  or one of nine languages

The app sends your requests and nothing else. It does not look for updates and does not count what you
do. What it remembers is in a folder that the preferences name; `--settings <folder>` takes another
one.

It is much smaller than Bruno's own app. gRPC, WebSocket, Git and imports from other programs are some
of the things that are [not there](DIFFERENCES.md#the-desktop-app).

## Use the command line

Go to the folder of a collection and run all of it, or a part:

```bash
bru run --env local
```

```bash
bru run users/create.bru --env-var token=abc --reporter-junit results.xml
```

The options, the exit codes and the JSON and JUnit reports are those of the original.
`bru run --help` lists all options.

What works:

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

| | From here | Bruno | |
| --- | --- | --- | --- |
| `bru`: 1 request | 7 ms | 0.9 s | 124× |
| `bru`: 1000 requests | 0.47 s | 3.7 s | 7.8× |
| `bru`: 50 requests, each with a body, variables, an assertion, a script and a test | 0.6 s | 10.3 s | 17× |
| `bru`: 1 request, answered with 20 MB of JSON | 1.1 s | 1.2 s | 1.1× |
| `bru`: memory for 1000 requests | 24 MB | 290 MB | 12× |
| `bru`: memory for the 20 MB answer | 399 MB | 279 MB | 0.7× |
| App: started, with a collection of 1000 requests open | 0.2 s | 4.6 s | 21× |
| App: memory with this collection | 128 MB | 707 MB | 5.5× |

Measured with 4 cores against a server on the same machine, so there is no network to wait for. Bruno
is the version that was ported, on Node.js 22. Its app does much more than the one from here.
[All results](docs/BENCHMARKS.md), how they were measured, and where Bruno is faster.

## How it was made and checked

What `bru` does was ported with [rust-anything](https://github.com/erkamyaman/rust-anything), which
records what the original does and replays it against the Rust code.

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

The app uses the same code for its files, requests and scripts. The parts that only it needs, which
write requests, folders, settings and environments, were recorded and compared as well. Its window is
new, so there is no original to compare it with. Its tests use it like a person does: they click, type
and drag, and look at the window, at the files and at what a server receives. The code that it writes
for other languages was run by them, and the server had to receive the same request every time.

This is evidence, not proof. Times, random values and stack frames inside Node.js are left out of the
comparison. rust-anything also lists 345 parts that it cannot link to a recorded case, 224 of them in
files of this repository. The [map](rust/MAP.md) says what they are.

## Work on it

`cargo test` replays all recorded cases and uses the window. It needs neither Node.js, nor the
internet, nor a screen. The code that the app writes for other languages is only tried when you ask
for it, with those that are installed:

```bash
cargo test -p bruno-app --test snippets -- --ignored
```

| Folder | What is in it |
| --- | --- |
| `crates/bruno-lang` | The `.bru` language |
| `crates/bruno-core` | YAML files, variables, queries, cookies, signatures and tokens |
| `crates/bruno-engine` | Requests, scripts and reports |
| `crates/bruno-cli` | The `bru` program |
| `crates/bruno-app` | The desktop app |
| `rust` | The recordings, the [map](rust/MAP.md) of the port and its [decisions](rust/DECISIONS.md) |
| `bench` | The [benchmarks](docs/BENCHMARKS.md) |
| `packaging` | The Linux package and its installer |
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

To make a release, set the version in `Cargo.toml` and push a tag with the same number, such as
`v0.1.0`. GitHub then tests it, packs it and publishes the zip file. To pack one yourself:

```bash
cargo build --release && packaging/linux/package.sh
```

## Licence

[MIT](LICENSE). Parts come from Bruno and other projects; see [THIRD_PARTY.md](THIRD_PARTY.md).
