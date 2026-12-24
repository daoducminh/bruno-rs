# Map of the port

**Goal:** `bru run` as one native program that does what Bruno's command line tool 1.16.0 does, down
to the bytes it prints, writes and sends. Bruno itself is only a reference.

- What was decided, and why: [DECISIONS.md](DECISIONS.md)
- What is different: [DIFFERENCES.md](../DIFFERENCES.md)
- What rust-anything checks: `bruno-lang-port/`, `bruno-core-port/` and `app-cases/`

## Units

| Unit | Original | State | Checked by |
| --- | --- | --- | --- |
| The `.bru` language, `.env` files | `packages/bruno-lang` | done | `bruno-lang-port`: 12,138 cases, gate passed |
| What the engine only computes: YAML and OpenCollection files, JSON, variables, queries, `console.log`, cookies, signatures, tokens | `packages/bruno-{common,filestore,query,requests,js}` and the packages they use | done | `bruno-core-port`: 7,349 cases, gate passed |
| Script runtime | `packages/bruno-js` (QuickJS sandbox) | done | `app-cases` |
| HTTP client, proxies, TLS, authentication | `packages/bruno-cli/src/runner`, `packages/bruno-requests`, axios | done | `app-cases`; TLS in `crates/bruno-cli/tests/cli.rs` |
| `bru run`: options, order, variables, reports | `packages/bruno-cli` | done | `app-cases`: 343 cases |

The writers of requests, folders, settings and environments are part of the first two units. Only the
desktop app needs most of them.

The port crates only hand each call to `crates/bruno-lang` and `crates/bruno-core`, so what is
checked is the code of the program. There is no front door: the program never calls the original.

## Open

`rust-anything obligations . --check` lists 345 parts without a recorded case. Only a person can waive
them, after reading them, and nobody has yet.

| Parts | Where | What they are |
| --- | --- | --- |
| 224 | Files of this repository: 181 in `crates/bruno-engine/js/libs`, 29 in `prelude.js`, 14 in `parity`, `tools` and the port crates | Not the original. rust-anything counts every JavaScript file it finds |
| 27 | `bru import` and `bru docs generate`: 2 commands and 25 options | Out of scope |
| 37 | Options of `bru run`, and `-h` | Recorded cases use each of them except `-h` and `--reporter-html`, whose text and report are this project's own. rust-anything links none of them, because it cannot read `libs/ajv.js` |
| 46 | Functions of `packages/bruno-lang` | The recorded calls ran 95% of the lines of that package. They enter through `parity/adapters/lang.ts`, which is why rust-anything does not link them |
| 6 | Errors of the parsers in `packages/bruno-lang` | In recorded cases. rust-anything cannot link them, since the messages are not fixed texts |
| 5 | Constants and `run` in `packages/bruno-cli` | Checked by whole runs |

It also asks a person to sign six lists that it cannot complete by itself: exports, commands, options,
routes, environment variables and errors.

Until all of this is settled, `rust-anything app lift` refuses to run. That last step removes the way
back to the original from a program, and this program has none.

## Record again

Needed when the inputs in `parity/` change, or to follow a newer version of Bruno. It takes the
original (`tools/fetch-original.sh`), Node.js 22 and
[rust-anything](https://github.com/erkamyaman/rust-anything) 6.3.0. Never edit a recording by hand.

The port crates, here `lang`; for `core` it is the same:

```bash
mkdir -p target/parity && node parity/inputs-lang.mjs reference/bruno > target/parity/lang.jsonl
```

```bash
rust-anything record rust/bruno-lang-port --count 0 --inputs target/parity/lang.jsonl --messages
```

```bash
rust-anything build rust/bruno-lang-port && rust-anything gate rust/bruno-lang-port
```

The whole program needs the server that answers the recorded requests, in a terminal of its own:

```bash
cargo run --example parity-server
```

`env -i` keeps your own settings, such as a proxy, out of the recording, which takes about six
minutes:

```bash
cargo build --examples && node parity/inputs-app.mjs > target/parity/app.jsonl && rm -r rust/app-cases
```

```bash
env -i PATH="$PATH" HOME="$HOME" LANG=C.UTF-8 TERM=dumb rust-anything app record . \
  --inputs target/parity/app.jsonl --no-traps --name bru --normalize timestamps --normalize uuids \
  -- target/debug/examples/parity-run node reference/bruno/packages/bruno-cli/bin/bru.js
```

```bash
cargo build --release && env -i PATH="$PATH" HOME="$HOME" LANG=C.UTF-8 TERM=dumb \
  rust-anything app replay . --build "target/debug/examples/parity-run target/release/bru"
```

## Out of scope

- The window of Bruno's desktop app and everything else that needs React or Electron. The app in
  `crates/bruno-app` is a new one, not a unit of the port ([ADR-015](DECISIONS.md)).
- `bru import` and `bru docs generate`.
- `--sandbox developer`, HTTP/2, proxy configuration scripts.
- gRPC and WebSocket requests, which the original's command line tool skips as well.
