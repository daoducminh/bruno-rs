// Builds crates/bruno-engine/js/libs, the JavaScript libraries scripts can use, and mime.types, the
// content types of uploaded files by extension. Collects the licences in libs.licenses.txt.
// Usage: node tools/bundle-libs.mjs [Bruno checkout with node_modules installed]
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';

const root = resolve(process.argv[2] ?? 'reference/bruno');
const at = join(root, 'packages/bruno-js/package.json');
const load = createRequire(at);
const { rollup } = load('rollup');
const { nodeResolve } = load('@rollup/plugin-node-resolve');
const commonjs = load('@rollup/plugin-commonjs');
const json = load('@rollup/plugin-json');
const terser = load('@rollup/plugin-terser').default;

// Libraries that share objects are in one file: btoa and atob know Buffer.
const sources = {
  ajv: `import Ajv from 'ajv'; import addFormats from 'ajv-formats'; export { Ajv, addFormats };`,
  buffer: `import { Buffer } from 'buffer'; import btoa from 'btoa'; import atob from 'atob'; export { Buffer, btoa, atob };`,
  chai: `import chai from 'chai'; import chaiString from 'chai-string'; export { chai, chaiString };`,
  'crypto-js': `import * as cryptoJs from 'crypto-js'; export { cryptoJs };`,
  moment: `import moment from 'moment'; export { moment };`,
  tv4: `import tv4 from 'tv4'; export { tv4 };`
};
const folder = join(dirname(fileURLToPath(import.meta.url)), '../crates/bruno-engine/js');
const notice = '/* Third-party libraries; their licences are in libs.licenses.txt. */\n';
const entry = join(dirname(at), '__libs__.js');
const modules = [];
mkdirSync(join(folder, 'libs'), { recursive: true });
for (const [name, source] of Object.entries(sources)) {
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
  const { output } = await bundle.generate({ format: 'iife', name: '__lib' });
  // An expression, whose value is what the library exports.
  const code = output[0].code.trim().replace(/^var __lib=/, '(').replace(/;$/, ')\n');
  if (!/^\(function.*\)\n$/s.test(code)) throw new Error(`unexpected form of ${name}`);
  writeFileSync(join(folder, 'libs', `${name}.js`), notice + code);
  modules.push(...Object.keys(output[0].modules));
}

// Multipart uploads take their types from the copy of mime-types that form-data uses.
const uploads = createRequire(createRequire(load.resolve('form-data', { paths: [join(root, 'packages/bruno-cli')] })).resolve('mime-types'));
const { types } = uploads('./index.js');
const byType = Object.entries(types).reduce((all, [extension, type]) => all.set(type, [...(all.get(type) ?? []), extension]), new Map());
writeFileSync(join(folder, 'mime.types'), [...byType].map(([type, extensions]) => [type, ...extensions].join(' ')).sort().join('\n') + '\n');

const files = [...modules, uploads.resolve('mime-db')];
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
