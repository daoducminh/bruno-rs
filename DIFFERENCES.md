# How bruno-rs differs from the original

The original is Bruno's command line tool `bru` 1.16.0, at commit
[`85b4118`](https://github.com/usebruno/bruno/tree/85b41182fa24011e9c24a6c74e7c2aafcc0b0cd3).
These are the known differences. Any other one is a bug.

## Not there

| Original | bruno-rs |
| --- | --- |
| The desktop app | Not ported. This project has one of its own, [with differences of its own](#the-desktop-app) |
| `bru import`, `bru docs generate` | Not ported: `bru` says so and exits with 1 |
| `--sandbox developer` | Prints a warning and runs the scripts in the safe sandbox. Node.js modules and npm packages are not available |
| HTTP/2 | Not supported: `--http-version 2` says so and exits with 1, and `auto` uses HTTP/1.1. A collection with the setting `2` runs over HTTP/1.1 after a warning |
| Proxy configuration scripts (PAC) and the proxy of the operating system's settings | Not supported. The proxy settings of the collection and the variables `http_proxy`, `https_proxy`, `all_proxy` and `no_proxy` are |
| `bru.sendRequest` with `httpVersion: 2`, `socketPath` or `responseType: "stream"` | The script gets an error that says so |
| Tokens signed or checked with RSA-PSS, DSA, Ed25519, Ed448, X25519 or secp256k1 keys | An error says that this kind of key is not supported |

## The desktop app

The app `bruno-rs` is not a port. It works with the files of the original and sends requests with the
same code as `bru` from here, so what this page says about requests, scripts and connections is true
for it too. Everything else about it is its own, and it can do much less.

Not there:

| Original | The app |
| --- | --- |
| gRPC and WebSocket requests, and apps in collections | They are in the list, but cannot be opened. Their files stay as they are |
| OAuth 2 with a sign-in page (authorization code, implicit) | The settings can be changed, but the app cannot get a token this way |
| The developer sandbox | Scripts always run in the safe one |
| Saved examples of answers | They stay in the files. The app does not show them |
| Imports and exports: Postman, Insomnia, OpenAPI, WSDL, environments, generated documentation | Only curl commands, pasted as an address |
| Schemas of GraphQL servers | The app does not load them, so it cannot suggest fields |
| Workspaces | Collections stand side by side. Environments for all of them are in the settings folder |
| Git, OpenAPI sync, API specifications, mock servers, the AI assistant, the terminal | Not there |
| Answers that stream | Shown when they have ended |
| Answers as web pages, sound, video and PDF | HTML is shown as text. Pictures are shown, and everything can be saved as a file |
| Themes and own shortcuts | A light and a dark look, and fixed shortcuts |

On purpose:

- Secret values are in `secrets.json` in the settings folder, which only you may read. They are not
  encrypted. The original encrypts them with a key from the system.
- Tokens of OAuth 2 are forgotten when the app ends. The original keeps them on the disk.
- The app tells servers that it is `bruno-rs/0.1.0`. `bru` says `bruno-runtime/1.16.0`, like the
  original.
- The code for other languages is written in another way, and for fewer of them.

Not on purpose, but like the original: when the app saves a `.yml` file, the comments in it are lost.

## On purpose

- The help and version texts and the HTML report are this project's own.
- A new connection is made for each request.
- `--env-file` with a missing file: Node.js takes this option for itself and exits with 9. bruno-rs
  prints `Environment file not found` and exits with 6, or runs without a file if the name is empty.
- Messages about options are always in English. The original translates some of them.
- `bru.runRequest()` without a path ends the original without a word and with exit code 0.
  `bru.runRequest(5)`, `bru.sendRequest` with a negative `timeout`, `bru.cookies.add()` and
  `bru.cookies.remove()` without arguments crash it. Here the script gets an error or an empty result,
  and the run goes on.
- The original stops in the middle of the run without a word, with exit code 0, after
  `bru.cookies.remove` with a function, `bru.cookies.add` with two values, and when a script reads or
  removes the cookies of a server that is called just `test`, `example` or `local`. bruno-rs gives the
  script an error and goes on.
- A script that calls itself without end crashes the original's script engine. Here it gets a
  `RangeError`.
- With a timeout of more than 24 days, a request fails at once in the original. bruno-rs waits.
- A JUnit report cannot hold control characters. When a name or message has one, the original says
  that it wrote the report, but there is none. bruno-rs prints an error and exits with 1.
- The original also stops like that when a server switches to another protocol, with status 101 and the
  header `Upgrade`. bruno-rs shows the reply.
- After some calls of `bru.sendRequest` the original never ends: when the server does not read, for a
  form with `maxBodyLength`, or with the header `Trailer`. The same goes for a multipart form that is
  sent with a digest login. bruno-rs ends.
- bruno-rs does not print the warnings of Node.js: for a cookie with an odd date that a script sets,
  for a map or list as a key in a `.yml` file, such as `value: {{name}}` without quotes, for `NO_COLOR`
  together with `FORCE_COLOR`, and for a `--delay` of more than 24 days, which neither program waits
  for.
- When the reader of the output leaves, as in `bru run | head`, bruno-rs ends without a word. The
  original prints an error of Node.js. Both exit with 1.
- A broken `example { … }` block makes the original print the state of its parser. bruno-rs does not.
- The original can print that its script engine crashed during cleanup and was replaced. The engine
  here is another build of QuickJS, which does not.
- `--ignore-truststore` trusts only `--cacert` and `NODE_EXTRA_CA_CERTS`, as the help of the
  original promises. The original still trusts the authorities that come with Node.js.

## TLS

bruno-rs uses rustls. It judges certificates like OpenSSL in the original, with these exceptions:

- Servers with only old cipher suites (without ECDHE and AEAD), TLS 1.1 or older, an RSA key under
  2048 bits or a P-521 certificate cannot be reached.
- When several trusted certificates have the same name, OpenSSL can pick the wrong one and refuse a
  server. bruno-rs finds the right one.
- The certificate of a server that is an authority itself is refused when its issuer limits names.
- The words of failed handshakes, such as `received fatal alert: CertificateRequired`.
- Client certificates with a P-521, Ed448 or DSA key or an RSA key under 2048 bits cannot be used:
  `This kind of private key is not supported`. Private keys that are locked with ARIA or Camellia are
  refused like those with an old cipher, `digital envelope routines::unsupported`.
- For a damaged certificate or key, OpenSSL can name another mistake inside of it. The property
  `opensslErrorStack` of the error that a script gets can then be shorter or missing.

## Error texts

- The column in stack traces and in the errors of scripts can be another one. Frames inside Node.js
  and Bruno's own code are left out, and so are the properties that Node.js lists after them for an
  error in a `.yml` file.
- Many syntax errors of scripts are worded differently: `Unexpected token '}'` or
  `Unexpected end of input` instead of `expecting ')'`, `not a constructor` instead of
  `Foo is not a constructor`, and a broken regular expression is reported without its position. So are
  a few rare errors of the script engine, such as `string too long` for `invalid string length`.
- `cannot read property 'b' of undefined` names the property for `a.b`, not for `a[b]`. bruno-rs has to
  guess which of them the code says, and can be wrong when `b` appears next to it or in `eval`.
- `JSON.parse` in a script: the position in the error can differ when the text has several lines,
  and a minus sign without a digit is `No number after minus sign`.
- When an object that is not an error is thrown, its `stack` has only the first line. The same goes
  for the errors of `bru.sendRequest`, whose `config` holds the request but not the settings that
  axios adds to it.

## Rare input

- YAML: an alias inside of the value that it stands for is an error. A map or list as a key becomes
  other text if it has comments, tags, empty lines or lines over 80 characters. `%YAML 1.1` and the
  tags `!!binary`, `!!timestamp`, `!!set`, `!!omap` and `!!pairs` have no effect.
- `bru.sendRequest` and token requests refuse `data:` addresses as an unsupported protocol, like any
  other that is not `http` or `https`. The original reads them, and words the refusal of `file:`
  differently. The options `adapter`, `family` and `transport` have no effect, and neither have
  options that the original refuses: those of a wrong type, such as `method: 5`, and unknown ones in
  `transitional`.
- Header names that axios uses for itself: the original never sends one called `constructor`, sends
  `getAccept` as `GetAccept`, and leaves out its usual headers when a request has one called `common`.
- Names that JavaScript values have by themselves, as in `{{toString}}`, `{{$constructor}}`, `{{list.map}}`
  or `res('valueOf')`: the original finds a function and uses its text, `function map() { [native code] }`.
  For bruno-rs these names are unknown. A variable cannot be called `__proto__` in the original.
- Numbers in JSON or in a `@number` variable that are too large for a double become `null`, not
  `Infinity`.
- When a script gives Bruno a symbol or a big integer such as `10n`, for example as a variable or in a
  list of headers, later calls, scripts or requests of the original fail. bruno-rs goes on, with `10`
  in requests and files.
- A JSON body with comments and, outside of quotes, an invalid regular expression such as `/(/` loses
  its comments. The original sends it as it is.
- JSON and YAML nested deeper than 1000 levels are refused. Form data and parameters nested deeper
  than 100 levels, which the original refuses, are sent.
- Half of a surrogate pair becomes `U+FFFD`.
- Addresses: a `^` in the path is sent as `%5E`, as the current standard asks. `.` and `..` after an
  odd step such as `C:` or `.a` can lead elsewhere.
- `import` and `export` inside an expression give another error.
- A time zone given as a rule, such as `TZ=CET-1CEST`, is used. Node.js ignores it.
- Damaged replies that were compressed with Brotli or Zstandard: the code of the error can be another
  one, and some damage that the original notices goes unnoticed.
- Request files over 10 MB are sent with `Content-Length`, not in chunks.
- The EdgeGrid signature of a multipart body: the original signs the internal state of a JavaScript
  object, which no server can check.
- A cookie from a script with a date that moment reads and `Date` does not, such as `2031-W01-1`:
  `jar.getCookies` shows every field of the cookies then, and `{}` for all of their dates. bruno-rs
  shows `{}` for this date only.
- The objects of scripts lack the original's inner helpers, such as `req._setBody`.
- A script that logs an object with the properties `__cleanJSONType` and `__cleanJSONValue` sees just
  that. The original takes it for its own note about binary data.
- Multipart request data in the JSON report is the rows of the form. The original writes the
  internal state of a JavaScript object there.

## Kept, although it looks wrong

The port keeps the original's behaviour, bugs included. Some that may surprise you:

- A request to a server that is called just `test`, `example` or `local` fails, unless cookies are off.
- `response.url` contains the address twice when a proxy handles a plain HTTP request.
- Some requests ignore `--insecure`, `--cacert`, client certificates and the proxy of the collection:
  those of `require('axios')` in scripts, and those of `bru.sendRequest` and for tokens once a
  redirect has led them from `http` to `https` or back.
- `req.onFail` does not exist in the safe sandbox.
- The `token_source` setting of OAuth 2 is ignored.
- Repeated query parameters, header names and cookies follow axios, down to the order on the wire.
