# How fast it is

bruno-rs compared with Bruno itself, measured on 25 December 2026. In short:

- **Command line:** one request takes 7 ms instead of 0.9 s, because the original first has to start
  Node.js and load its code. Runs of many requests or heavy scripts are 5 to 31 times as fast,
  depending on what they do.
- **Desktop app:** ready in 0.1 s instead of 2.6 s, with a fifth of the memory.
- **Where Bruno is as good or better:** one very large answer takes both about the same time, and
  `bru` from here needs more memory for it (399 MB instead of 279 MB). Bruno also writes `.bru` files
  faster once it is warm.

## What was compared

| | |
| --- | --- |
| **bruno-rs** | This repository, `cargo build --release` with Rust 1.97 |
| **Bruno** | The original at commit [`85b4118`](https://github.com/usebruno/bruno/tree/85b41182fa24011e9c24a6c74e7c2aafcc0b0cd3) of 23 December 2026, which this port follows |
| **Bruno 4.4.0** | The newest `@usebruno/cli` on npm at that time, which is what people install |
| Machine | A virtual machine with 4 cores of an Intel Xeon at 2.1 GHz, 16 GB, Ubuntu 24.04, Node.js 22.24 |

The code at that commit calls itself 1.16.0, but it is not the 1.16.0 on npm, which is from May 2024.
It is newer than 4.4.0.

Each value is the median, with the fastest and slowest run in brackets. The last columns say how many
times as much the original needs, so **above 1 bruno-rs is better, below 1 it is worse**.

## Command line

Whole runs of the program against a small server on the same machine. The programs took turns. In
every run, every request had to pass, or the benchmark would have stopped.

| Time | bruno-rs | Bruno | Bruno 4.4.0 | Bruno / bruno-rs | 4.4.0 / bruno-rs |
| --- | --- | --- | --- | --- | --- |
| Start and print the version | 4.8 ms (4.0–7.1) | 805 ms (705–867) | 887 ms (839–1006) | 167× | 184× |
| 1 request | 7.3 ms (5.9–8.5) | 900 ms (840–942) | 1.00 s (0.96–1.05) | 124× | 138× |
| 100 requests | 41.9 ms (40.1–60.5) | 1.29 s (1.16–1.45) | 1.40 s (1.27–1.47) | 31× | 33× |
| 1000 requests in 100 folders | 470 ms (383–579) | 3.67 s (3.47–4.14) | 3.98 s (3.67–4.63) | 7.8× | 8.5× |
| 50 requests with a body, variables, an assertion, a script and a test | 608 ms (598–633) | 10.29 s (10.08–11.01) | 10.30 s (9.88–10.58) | 17× | 17× |
| 5 requests with scripts that compute | 356 ms (335–372) | 1.90 s (1.87–1.93) | 2.05 s (1.99–2.13) | 5.3× | 5.8× |
| 1 request, answered with 20 MB of JSON | 1.10 s (1.05–1.23) | 1.23 s (1.10–1.34) | 1.31 s (1.19–1.46) | 1.1× | 1.2× |

| Processor time | bruno-rs | Bruno | Bruno 4.4.0 | Bruno / bruno-rs | 4.4.0 / bruno-rs |
| --- | --- | --- | --- | --- | --- |
| Start and print the version | 4.6 ms (3.7–6.8) | 1.24 s (1.10–1.31) | 1.29 s (1.23–1.41) | 273× | 284× |
| 1 request | 6.2 ms (5.1–7.5) | 1.33 s (1.23–1.40) | 1.43 s (1.36–1.48) | 212× | 229× |
| 100 requests | 30.6 ms (28.0–41.6) | 1.79 s (1.63–1.97) | 1.94 s (1.76–1.99) | 58× | 64× |
| 1000 requests in 100 folders | 381 ms (306–445) | 4.57 s (4.09–5.12) | 4.86 s (4.55–5.59) | 12× | 13× |
| 50 requests with a body, variables, an assertion, a script and a test | 477 ms (467–496) | 11.04 s (10.84–11.74) | 11.10 s (10.61–11.33) | 23× | 23× |
| 5 requests with scripts that compute | 346 ms (326–363) | 2.59 s (2.58–2.66) | 2.73 s (2.65–2.83) | 7.5× | 7.9× |
| 1 request, answered with 20 MB of JSON | 1.09 s (1.04–1.22) | 1.89 s (1.74–2.03) | 1.96 s (1.85–2.09) | 1.7× | 1.8× |

| Peak memory | bruno-rs | Bruno | Bruno 4.4.0 | Bruno / bruno-rs | 4.4.0 / bruno-rs |
| --- | --- | --- | --- | --- | --- |
| Start and print the version | 6 MB | 171 MB | 205 MB | 28× | 34× |
| 1 request | 10 MB | 181 MB | 213 MB | 18× | 21× |
| 100 requests | 11 MB | 194 MB | 246 MB | 18× | 22× |
| 1000 requests in 100 folders | 24 MB | 290 MB | 298 MB | 12× | 12× |
| 50 requests with a body, variables, an assertion, a script and a test | 15 MB | 245 MB | 278 MB | 17× | 19× |
| 5 requests with scripts that compute | 18 MB | 212 MB | 244 MB | 12× | 14× |
| 1 request, answered with 20 MB of JSON | **399 MB** | 279 MB | 303 MB | **0.7×** | **0.8×** |

What to make of it:

- About 0.8 s of each run of the original is its start. The fewer requests a run has, the more this
  counts, so the large factors at the top say little about long runs.
- Without the start, a plain request costs the original about 3 ms and bruno-rs 0.5 ms. A request with
  scripts and tests costs 190 ms and 12 ms.
- The server answers at once. Over a real network both programs mostly wait, and the difference per
  request gets lost in that. The start and the scripts are then what is left to gain.

On the disk, `bru` is one file of 14 MB. The npm package with all it needs is 212 MB in 517 packages,
plus Node.js.

## Reading and writing files

Only the code for request files, without starting anything. The files are the 934 good requests of
Bruno's own repository. Both programs had time to warm up, which matters for Node.js. They refuse the
same 4 broken files and write the same text, byte for byte.

| | bruno-rs | Bruno | bruno-rs / Bruno |
| --- | --- | --- | --- |
| Read 581 `.bru` files (443 kB) | 6,172 files/s | 374 files/s | 17× |
| Write 581 `.bru` files (443 kB) | 59,182 files/s | 98,982 files/s | **0.6×** |
| Read 353 `.yml` files (256 kB) | 25,220 files/s | 6,965 files/s | 3.6× |
| Write 353 `.yml` files (256 kB) | 51,857 files/s | 14,143 files/s | 3.7× |

Bruno's warm code writes `.bru` files faster. An earlier run gave 0.8× instead of 0.6×. One file takes
17 µs here, which nobody notices when saving a request.

## Desktop app

The two apps are different programs, and Bruno's [can do much more](../DIFFERENCES.md#the-desktop-app).
This says what it costs to have each of them open, not that one replaces the other.

Both ran in a virtual screen of 1280 × 800 pixels, and the times come from looking at its pixels. The
collections have 10 and 1000 requests in folders of 10. bruno-rs reads the whole collection when it
starts. Bruno only does it when somebody clicks on the name, so the third line of each collection adds
the time from this click until the folders are there.

| | bruno-rs | Bruno | Bruno / bruno-rs |
| --- | --- | --- | --- |
| **10 requests:** first picture | 94 ms (85–100) | 2.28 s (2.14–2.49) | 24× |
| Ready to use | 102 ms (100–110) | 2.57 s (2.42–2.80) | 25× |
| Ready, and the collection is open | 102 ms (100–110) | 2.76 s (2.60–3.01) | 27× |
| Processor time until then | 390 ms (380–400) | 4.43 s (4.11–4.64) | 11× |
| Memory | 122 MB (122–123) | 599 MB (592–601) | 4.9× |
| **1000 requests:** first picture | 95 ms (87–108) | 2.34 s (2.25–2.55) | 25× |
| Ready to use | 222 ms (220–249) | 2.67 s (2.55–2.88) | 12× |
| Ready, and the collection is open | 222 ms (220–249) | 4.64 s (4.35–4.89) | 21× |
| Processor time until then | 450 ms (420–460) | 7.26 s (6.71–7.52) | 16× |
| Memory | 128 MB (128–129) | 707 MB (701–710) | 5.5× |

When nothing happens, neither app uses the processor. The program of bruno-rs is one file of 36 MB.
Electron alone, without Bruno's code, is 316 MB.

## What to keep in mind

- One virtual machine, one day. Other computers give other numbers, and the factors shift with them.
- Everything had run before, so all files were in memory. The first start after switching the computer
  on is slower for both, and was not measured.
- The screen had no graphics card, so both apps drew in software. With a card both are faster.
- Bruno's app ran from its built source code with its own Electron, in the mode of the released app.
  It was not the package from Bruno's website.
- The peak memory of `bru` was looked up every half millisecond. What it needed in the last moment
  before it ended can be missing.
- Not measured: Windows, macOS, TLS, uploads, and how smoothly the windows scroll and react.

## Do it again

It needs Linux, Python 3, Node.js 22 and the original, which takes a few minutes and a gigabyte:

```bash
tools/fetch-original.sh
```

```bash
cargo build --release && cargo build --release -p bruno-core --example read-files
```

Run the parts one after another, and nothing else at the same time. Together they take about 13 minutes.
The tables are printed, and every single value goes to `target/bench/`.

```bash
bench/run.py cli
```

```bash
bench/run.py files
```

To measure the published program too, install it somewhere and say where:

```bash
npm install --prefix /tmp/published @usebruno/cli@4.4.0
```

```bash
PUBLISHED=/tmp/published/node_modules/@usebruno/cli bench/run.py cli
```

The desktop part also needs `Xvfb`, `xdotool`, Electron and the pages of Bruno's app:

```bash
sudo apt install xvfb xdotool
```

```bash
cd reference/bruno && node node_modules/electron/install.js && npm run build:web
```

```bash
cd reference/bruno/packages && rm -rf bruno-electron/web && cp -r bruno-app/dist bruno-electron/web && sed -i 's@/static/@static/@g' bruno-electron/web/*.html && sed -i 's@/static/font@../../static/font@g' bruno-electron/web/static/css/*.css
```

```bash
bench/run.py app
```
