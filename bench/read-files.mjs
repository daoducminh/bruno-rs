// Times Bruno's own code for request files: node bench/read-files.mjs <bruno> <list of files> <seconds>
// The counterpart is crates/bruno-core/examples/read-files.rs. Both print the same kind of JSON.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';

const [bruno, names, seconds] = process.argv.slice(2);
const load = createRequire(join(resolve(bruno), 'packages/bruno-cli/package.json'));
const { parseRequest, stringifyRequest } = load('@usebruno/filestore');
// Warnings about odd files would cost time.
console.log = console.warn = console.error = () => {};

const result = {};
for (const format of ['bru', 'yml']) {
  // Some files are broken on purpose. Both programs must refuse the same ones.
  const isGood = (text) => {
    try {
      return Boolean(parseRequest(text, { format }));
    } catch {
      return false;
    }
  };
  const all = readFileSync(names, 'utf8').split('\n').filter((f) => f.endsWith(`.${format}`)).map((f) => readFileSync(f, 'utf8'));
  const texts = all.filter(isGood);
  const items = texts.map((text) => parseRequest(text, { format }));
  const time = (work) => {
    const rounds = [];
    // The first half warms the compiler of Node.js up and does not count.
    for (const counts of [false, true]) {
      const end = performance.now() + (seconds * 1000) / 2;
      do {
        const start = performance.now();
        work();
        if (counts) rounds.push(performance.now() - start);
      } while (performance.now() < end);
    }
    return rounds.sort((a, b) => a - b)[rounds.length >> 1];
  };
  result[format] = {
    files: texts.length,
    broken: all.length - texts.length,
    bytes: texts.reduce((sum, text) => sum + Buffer.byteLength(text), 0),
    written: createHash('md5').update(items.map((item) => stringifyRequest(item, { format })).join('\0')).digest('hex'),
    read: time(() => texts.forEach((text) => parseRequest(text, { format }))),
    write: time(() => items.forEach((item) => stringifyRequest(item, { format })))
  };
}
process.stdout.write(`${JSON.stringify(result)}\n`);
