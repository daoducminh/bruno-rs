// Builds crates/bruno-engine/js/libs.js: the JavaScript libraries scripts can use.
// Usage: node tools/bundle-libs.mjs <bruno checkout with node_modules installed>
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { writeFileSync } from 'node:fs';

const root = resolve(process.argv[2] ?? 'reference');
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
const notice = '/* Third-party libraries under their own MIT-style licences; see THIRD_PARTY.md. */\n';
const file = join(dirname(fileURLToPath(import.meta.url)), '../crates/bruno-engine/js/libs.js');
writeFileSync(file, notice + output[0].code);
