# Decisions of the port

The owner asked for a Rust version of Bruno made with rust-anything and left the rest open. These
decisions were made during the port and can still be changed.

## ADR-001: Port the command line tool, not the desktop app
Status: proposed (2026-12-23), built this way
Context: Bruno is an Electron app with a React interface, and a command line tool that runs the same
collections. Interface code is not a unit rust-anything can record.
Decision: `bru run` becomes a native program. The app, `bru import` and `bru docs generate` stay with
the original.
Consequences: Collections are edited with Bruno or a text editor. The library crates hold what a Rust
interface would need: the `.bru` language, the request engine and the script runtime.

## ADR-002: Same output, byte for byte, after one shared filter
Status: proposed (2026-12-23), built this way
Context: Reports contain times, random boundaries, and stack frames of Node.js and Bruno's own files.
Decision: Exit code, standard output, standard error and every written file must be equal. Both
programs run behind the same filter, `crates/bruno-cli/tests/support/steady.rs`, which removes only
what its first lines name.
Consequences: Whatever the filter removes is not checked. `DIFFERENCES.md` lists what is different on
purpose, and no recorded case contains it.

## ADR-003: Keep the original's behaviour, bugs included
Status: proposed (2026-12-23), built this way
Context: Collections in use depend on what Bruno does, not on what it should do.
Decision: The port does not repair the original, except where the original crashes or ends silently.
Consequences: `DIFFERENCES.md` names the kept behaviour that looks wrong.

## ADR-004: Run the original's grammars
Status: proposed (2026-12-23), built this way
Context: The `.bru` parsers are ohm-js grammars. What they accept, and the message for what they do
not, follows from the matching rules of that library.
Decision: `ohm.rs` is a small engine with the same rules. It reads the six grammars of Bruno, which
are text in `grammars.rs`, as they are text in the original's code.
Consequences: A new version of a grammar can be copied over.

## ADR-005: Scripts run in QuickJS
Status: proposed (2026-12-23), built this way
Context: The original has two sandboxes: "safe" is QuickJS compiled to WebAssembly, "developer" is
Node.js itself.
Decision: One sandbox, QuickJS-NG linked into the program, with Bruno's script API in
`js/prelude.js`. `--sandbox developer` warns and uses it too.
Consequences: Scripts that need Node.js modules or npm packages do not run. This QuickJS is a
different branch, so `prelude.js` also follows the original where scripts can see it: in the words of
errors, in how dates in text are read, and in `localeCompare`. Some error texts still differ.

## ADR-006: Bundle the libraries that scripts can use
Status: proposed (2026-12-23), built this way
Context: Scripts call chai, moment, crypto-js, ajv and others directly, so their exact behaviour is
visible.
Decision: `tools/bundle-libs.mjs` packs the original libraries into `js/libs/`. A library is compiled
when the first script asks for it, and only once. Tokens and the query language are Rust, because
the original runs them outside its sandbox too.
Consequences: 400 kB of JavaScript in the program, which runs for scripts only.

## ADR-007: A small HTTP client of its own
Status: proposed (2026-12-23), built this way
Context: The order and spelling of headers, redirects, cookies and error texts come from axios and
Node.js. Common Rust clients decide these themselves.
Decision: HTTP/1.1 over TCP and rustls, with axios' rules written out.
Consequences: What is sent is equal to the original's to the byte. No HTTP/2 and no kept connections.

## ADR-008: Keep the original out of the repository
Status: proposed (2026-12-23), built this way
Context: Only recording again needs the original, and it installs a gigabyte of packages.
Decision: `tools/fetch-original.sh` fetches and builds it at a fixed commit in `reference/bruno`,
which git ignores. The recordings are stored here.
Consequences: Building and testing need Rust only.

## ADR-009: Record against a local server
Status: proposed (2026-12-23), built this way
Context: What a request looks like on the wire is as much of the behaviour as what is printed.
Decision: The recorded requests go to `tests/support/server.rs`, which always answers the same way
and shows what it received. It listens on 127.0.0.1:18099, an address that is part of the
recordings and that systems do not hand out for outgoing connections.
Consequences: No test needs the internet. TLS is not recorded, because certificates expire. A
separate test covers it.

## ADR-010: Port the original's YAML reader
Status: proposed (2026-12-24), built this way
Context: The original reads `.yml` files with the npm package `yaml`. The YAML crates of Rust accept
and refuse other files, and say something else about broken ones.
Decision: `crates/bruno-core/src/yaml/` follows the lexer, parser and composer of that package.
Consequences: The same values, and the same errors with the same place in the file. What was left out
is in `DIFFERENCES.md`.

## ADR-011: A crate for what only computes
Status: proposed (2026-12-24), built this way
Context: rust-anything's gate judges a crate together with everything it depends on. The engine
contains an HTTP client, a script engine and JavaScript libraries, which its recorded functions do
not use.
Decision: `crates/bruno-core` holds the files, variables, logs, cookies, signatures and tokens, and
`bruno-core-port` hands the recorded calls to it. It needs no network, terminal or script engine.
Dates in text, for which the engine used to ask QuickJS, are read by a port of V8's parser.
Consequences: The gate says something about the code that was recorded. The rest of the engine is
checked by whole runs of the program only. The gate names two recorded texts that the port spells out
and the original's files do not: the content type of forms and the start of an AWS signature. Both
come from the npm package `aws4`, which rust-anything does not read.

## ADR-012: Read certificate and key files like OpenSSL
Status: proposed (2026-12-24), built this way
Context: The crates for PEM and PKCS #12 files do not read all that OpenSSL reads, such as what
Firefox exports, and say something else about files that cannot be used.
Decision: `der.rs`, `pem.rs` and `pfx.rs` in `crates/bruno-core` follow what Node.js does with such
files, down to the texts. Ciphers and hashes come from crates.
Consequences: The same files work, with the exceptions in `DIFFERENCES.md`.

## ADR-013: Two rules for colours
Status: proposed (2026-12-24), built this way
Context: The original colours its own words with chalk, and the values that scripts log with Node.js.
Both look at the environment and the terminal, but not in the same way: chalk ignores `NO_COLOR`, and
counts colours where Node.js only says yes or no.
Decision: `style.rs` has both rules, and `inspect.rs` the colours of `util.inspect`.
Consequences: The same output on a terminal, in a CI job and with `FORCE_COLOR`. `NO_COLOR` alone does
not switch all colours off on a terminal, as in the original. `FORCE_COLOR=0` does.

## ADR-014: Keep Faker's words as Rust strings
Status: proposed (2026-12-24), built this way
Context: Many names like `{{$randomCity}}` choose from Faker's lists. rust-anything 6.3.0 refuses
a file read with `include_str!` when three of its values are also in a recording, even if they come
from the original's source, as `password` and `yesterday` do. For strings in the code it looks up
first whether the original has them.
Decision: `tools/bundle-words.mjs` writes the lists as strings into `words.rs`.
Consequences: The gate reads every word. `words.rs` is not edited by hand.
