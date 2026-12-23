// Builds crates/bruno-engine/js/libs.js, the JavaScript libraries scripts can use, and mime.types,
// the content types of uploaded files by extension. Collects the licences in libs.licenses.txt.
// Usage: node tools/bundle-libs.mjs [Bruno checkout with node_modules installed]
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';

const root = resolve(process.argv[2] ?? 'reference/bruno');
const at = join(root, 'packages/bruno-js/package.json');
const load = createRequire(at);
const { rollup } = load('rollup');
const { nodeResolve } = load('@rollup/plugin-node-resolve');
const commonjs = load('@rollup/plugin-commonjs');
const json = load('@rollup/plugin-json');
const terser = load('@rollup/plugin-terser').default;

const source = `
import chai from 'chai';
import chaiString from 'chai-string';
import { Buffer } from 'buffer';
import moment from 'moment';
import btoa from 'btoa';
import atob from 'atob';
import * as cryptoJs from 'crypto-js';
import tv4 from 'tv4';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
export { chai, chaiString, Buffer, moment, btoa, atob, cryptoJs, tv4, Ajv, addFormats };
`;
const entry = join(dirname(at), '__libs__.js');
const bundle = await rollup({
  input: entry,
  onwarn() {},
  plugins: [
    { name: 'entry', resolveId: (id) => (id === entry ? id : null), load: (id) => (id === entry ? source : null) },
    nodeResolve({ preferBuiltins: false, browser: false }),
    commonjs(),
    json(),
    terser()
  ]
});
const { output } = await bundle.generate({ format: 'iife', name: '__libs' });
const folder = join(dirname(fileURLToPath(import.meta.url)), '../crates/bruno-engine/js');
const notice = '/* Third-party libraries; their licences are in libs.licenses.txt. */\n';
writeFileSync(join(folder, 'libs.js'), notice + output[0].code);

// Multipart uploads take their types from the copy of mime-types that form-data uses.
const uploads = createRequire(createRequire(load.resolve('form-data', { paths: [join(root, 'packages/bruno-cli')] })).resolve('mime-types'));
const { types } = uploads('./index.js');
const byType = Object.entries(types).reduce((all, [extension, type]) => all.set(type, [...(all.get(type) ?? []), extension]), new Map());
writeFileSync(join(folder, 'mime.types'), [...byType].map(([type, extensions]) => [type, ...extensions].join(' ')).sort().join('\n') + '\n');

const files = [...Object.keys(output[0].modules), uploads.resolve('mime-db')];
const packages = new Set(files.map((id) => id.match(/^.*node_modules\/(?:@[^/]+\/)?[^/]+(?=\/)/)?.[0]));
const licences = [...packages].filter((dir) => dir && existsSync(join(dir, 'package.json'))).sort().map((dir) => {
  const { name, version } = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
  const files = readdirSync(dir).filter((f) => /^licen[cs]e/i.test(f) && !/docs/i.test(f));
  const text = files.map((f) => readFileSync(join(dir, f), 'utf8').trim()).join('\n\n')
    || readFileSync(join(dir, 'README.md'), 'utf8').split(/^#+ License\s*$/im)[1]?.trim();
  if (!text) throw new Error(`no licence found for ${name}`);
  return `${name} ${version}\n${'='.repeat(`${name} ${version}`.length)}\n\n${text}\n`;
});
writeFileSync(join(folder, 'libs.licenses.txt'), licences.join('\n\n').replace(/\r/g, ''));
