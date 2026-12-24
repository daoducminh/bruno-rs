#!/usr/bin/env node
// Runs a collection with Bruno's own CLI and with bruno-rs and compares everything a user can see:
// standard output, standard error, the exit code, the JSON and JUnit reports and the files that changed.
//
//   node parity/compare.mjs [--serial] [--quiet] <collection folder> [-- <arguments for `bru run`>]
//
// BRUNO_CLI is Bruno's bin/bru.js (default: reference/bruno/packages/bruno-cli/bin/bru.js),
// BRU_RS is the Rust binary (default: target/release/bru).
import { spawn } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(import.meta.url), '../..');
const split = process.argv.indexOf('--');
const own = process.argv.slice(2, split < 0 ? undefined : split);
const extra = split < 0 ? [] : process.argv.slice(split + 1);
const serial = own.includes('--serial');
const quiet = own.includes('--quiet');
const folder = own.find((a) => !a.startsWith('--'));
if (!folder) {
  console.error('Usage: node parity/compare.mjs [--serial] [--quiet] <collection folder> [-- <arguments for bru run>]');
  process.exit(2);
}
const programs = {
  bruno: ['node', process.env.BRUNO_CLI || join(root, 'reference/bruno/packages/bruno-cli/bin/bru.js')],
  rust: [process.env.BRU_RS || join(root, 'target/release/bru')]
};

const work = mkdtempSync(join(tmpdir(), 'bruno-parity-'));
const run = (name) =>
  new Promise((done) => {
    const dir = join(work, name);
    cpSync(folder, join(dir, 'c'), { recursive: true, filter: (f) => !f.endsWith('node_modules') });
    const [command, ...first] = programs[name];
    const reports = ['--reporter-json', '../out.json', '--reporter-junit', '../out.xml'];
    const started = process.hrtime.bigint();
    const child = spawn(command, [...first, 'run', ...extra, ...reports], { cwd: join(dir, 'c') });
    const out = { stdout: '', stderr: '' };
    for (const s of ['stdout', 'stderr']) child[s].setEncoding('utf8').on('data', (d) => (out[s] += d));
    child.on('close', (code) => {
      const read = (f) => (existsSync(join(dir, f)) ? readFileSync(join(dir, f), 'utf8') : '');
      done({ dir, code, ...out, json: read('out.json'), junit: read('out.xml'), seconds: Number(process.hrtime.bigint() - started) / 1e9 });
    });
  });

// Values that change from run to run.
const steady = (text, dir) =>
  text
    .replaceAll(dir, '<dir>')
    .replace(/-{26}[0-9a-f]{24}/g, '<boundary>')
    .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z?/g, '<time>')
    .replace(/[A-Z][a-z]{2}, \d\d [A-Z][a-z]{2} \d{4} \d\d:\d\d:\d\d GMT/g, '<date>')
    .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/g, '<uuid>')
    .replace(/\b(nonce|cnonce|response|oauth_nonce|oauth_signature|oauth_timestamp)=(\\?")[^"\\]*/g, '$1=$2<random>')
    .replace(/nonce: '[^']*'/g, "nonce: '<random>'")
    .replace(/ - \d+ ms/g, ' - N ms')
    .replace(/(Duration \(ms\) *│) *\d+ */, '$1 N ')
    .replace(/ time="[^"]*"/g, '')
    .replace(/^[┌├└].*$/gm, '<rule>');

const lines = (text) =>
  text.split('\n').filter((l) => !/^\s*(Host: |at .*(node:|\/node_modules\/|\/packages\/bruno-))/.test(l)).map((l) => l.replace(/(\.(?:bru|yml|js):\d+):\d+\)/, '$1)'));

const differences = [];
const note = (where, bruno, rust) => differences.push({ where, bruno, rust });

// A small longest-common-subsequence diff over lines.
const compareLines = (where, a, b) => {
  const [x, y] = [lines(a), lines(b)];
  while (x.length && y.length && x[0] === y[0]) x.shift(), y.shift();
  while (x.length && y.length && x.at(-1) === y.at(-1)) x.pop(), y.pop();
  const table = Array.from({ length: x.length + 1 }, () => new Uint32Array(y.length + 1));
  for (let i = x.length - 1; i >= 0; i--) {
    for (let j = y.length - 1; j >= 0; j--) table[i][j] = x[i] === y[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
  }
  let [i, j] = [0, 0];
  let [only, other] = [[], []];
  const flush = () => {
    if (only.length || other.length) note(where, only.join('\n'), other.join('\n'));
    [only, other] = [[], []];
  };
  while (i < x.length || j < y.length) {
    if (i < x.length && j < y.length && x[i] === y[j]) flush(), i++, j++;
    else if (j >= y.length || (i < x.length && table[i + 1][j] >= table[i][j + 1])) only.push(x[i++]);
    else other.push(y[j++]);
  }
  flush();
};

const VOLATILE = new Set([
  'uid', 'responseTime', 'duration', 'runDuration', 'date', 'etag', 'age', 'x-request-id', 'x-session-id', 'x-real-ip', 'x-forwarded-for',
  'cf-ray', 'nonce', 'sessionId', 'timestamp', 'report-to', 'nel', 'x-railway-request-id', 'x-railway-edge', 'x-vercel-id', 'access_token', 'refresh_token'
]);
const shown = (v) => (v === undefined ? 'missing' : JSON.stringify(v));
const compareValues = (where, a, b) => {
  const plain = (v) => v !== null && typeof v === 'object';
  if (!plain(a) || !plain(b) || Array.isArray(a) !== Array.isArray(b)) {
    if (a !== b) note(where, shown(a), shown(b));
    return;
  }
  const [x, y] = [Object.keys(a), Object.keys(b)];
  const both = x.filter((k) => y.includes(k));
  if (both.join() !== y.filter((k) => x.includes(k)).join()) note(`${where} (order of keys)`, x.join(', '), y.join(', '));
  for (const k of new Set([...x, ...y])) if (!VOLATILE.has(k)) compareValues(`${where}.${k}`, a[k], b[k]);
};

const files = (dir, base = '') =>
  readdirSync(join(dir, base)).flatMap((f) => (statSync(join(dir, base, f)).isDirectory() ? files(dir, join(base, f)) : [join(base, f)]));

const names = Object.keys(programs);
const runs = serial ? [await run(names[0]), await run(names[1])] : await Promise.all(names.map(run));
const [a, b] = runs.map((r) => {
  const text = Object.fromEntries(['stdout', 'stderr', 'json', 'junit'].map((k) => [k, steady(r[k], r.dir)]));
  return { ...r, ...text };
});
if (a.code !== b.code) note('exit code', a.code, b.code);
compareLines('stdout', a.stdout, b.stdout);
compareLines('stderr', a.stderr, b.stderr);
compareLines('junit', a.junit, b.junit);
let requests = 0;
let same = 0;
if (a.json && b.json) {
  const [x, y] = [JSON.parse(a.json), JSON.parse(b.json)];
  compareValues('summary', x.summary, y.summary);
  if (x.results.length !== y.results.length) note('number of results', x.results.length, y.results.length);
  requests = x.results.length;
  x.results.forEach((r, i) => {
    const before = differences.length;
    compareValues(`${r.path ?? i}: `, r, y.results[i]);
    if (differences.length === before) same += 1;
  });
} else if (a.json !== b.json) {
  note('json report', a.json ? 'written' : 'missing', b.json ? 'written' : 'missing');
}
const [f, g] = [files(join(a.dir, 'c')), files(join(b.dir, 'c'))];
if (f.join() !== g.join()) note('files', f.join(), g.join());
for (const name of f.filter((n) => g.includes(n))) {
  const [m, n] = [a, b].map((r) => readFileSync(join(r.dir, 'c', name)));
  if (!m.equals(n)) compareLines(`file ${name}`, m.toString(), n.toString());
}

if (!quiet) {
  for (const d of differences) {
    const cut = (v) => String(v).slice(0, 600).split('\n').join('\n         ');
    console.log(`\n${d.where}\n  bruno: ${cut(d.bruno)}\n  rust:  ${cut(d.rust)}`);
  }
  if (differences.length) console.log();
}
console.log(
  `${folder}${extra.length ? ` ${extra.join(' ')}` : ''}: ${same} of ${requests} request results identical, ${differences.length} difference(s); `
  + `bruno ${a.seconds.toFixed(1)} s, rust ${b.seconds.toFixed(1)} s`
);
rmSync(work, { recursive: true, force: true });
process.exit(differences.length ? 1 : 0);
