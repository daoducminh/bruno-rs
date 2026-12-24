// Prints recording inputs for adapters/lang.ts: every .bru and .env file in
// the Bruno checkout, the literals in its language specs, and mutated copies.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import blocks from './blocks.mjs';
const root = path.resolve(process.argv[2]);
const lang = createRequire(import.meta.url)(path.join(root, 'packages/bruno-lang/src/index.js'));
console.log = console.error = () => {};
const emit = (fn, arg) => process.stdout.write(JSON.stringify({ fn, args: [arg] }) + '\n');

// mulberry32: simpler generators overflow a double here and repeat after a few thousand numbers.
let seed = Number(process.env.RUST_ANYTHING_SEED ?? 20250923) | 0;
const rnd = (n) => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * n);
};
const mutate = (s) => {
  const lines = s.split('\n');
  const i = rnd(lines.length);
  switch (rnd(10)) {
    case 0: lines.splice(i, 1); break;
    case 1: lines.splice(i, 0, lines[rnd(lines.length)]); break;
    case 2: lines[i] = lines[i].slice(0, rnd(lines[i].length + 1)); break;
    case 3: lines[i] = '\t' + lines[i] + ' '; break;
    case 4: return s.replace(/\n/g, '\r\n');
    case 5: { const p = rnd(s.length); return s.slice(0, p) + '{}[]:~@"\'\n \\é😀'[rnd(15)] + s.slice(p); }
    case 6: lines[i] = lines[i].replace(/[:{}[\]"']/, ''); break;
    case 7: lines.splice(i, 1 + rnd(10)); break;
    // A text that ends early, sometimes inside a block that is closed.
    case 8: return s.slice(0, rnd(s.length)) + ['', '\n}\n', '\n  }\n}\n'][rnd(3)];
    default: lines[i] = lines[i].replace(/^(\s*)/, '$1~');
  }
  return lines.join('\n');
};
const walk = (d, out = []) => {
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    if (['node_modules', '.git', 'rust', 'dist'].includes(e.name)) continue;
    const p = path.join(d, e.name);
    if (e.isDirectory()) walk(p, out); else out.push(p);
  }
  return out;
};
const seen = new Set();
const parse = (fn, writer, parser, text) => {
  text = Buffer.from(text).toString('utf8');
  if (text.length > 60000 || seen.has(fn + text)) return;
  seen.add(fn + text);
  emit(fn, text);
  try {
    const doc = JSON.parse(JSON.stringify(parser(text)));
    emit(writer, doc);
    // The app moves the additional OAuth2 blocks onto the auth object before it writes.
    if (doc.auth?.oauth2 && /additional_params/.test(text)) {
      const pick = (at) => [['headers', 'headers'], ['queryparams', 'queryparams'], ['bodyvalues', 'body']]
        .flatMap(([from, sendIn]) => (doc[`oauth2_additional_parameters_${at}_${from}`] ?? []).map((p) => ({ ...p, sendIn })));
      doc.auth.oauth2.additionalParameters = { authorization: pick('auth_req'), token: pick('access_token_req'), refresh: pick('refresh_token_req') };
      emit(writer, doc);
    }
  } catch {}
};
const request = (t) => parse('parseRequestFile', 'writeRequestFile', lang.bruToJsonV2, t);
const collection = (t) => parse('parseCollectionFile', 'writeCollectionFile', lang.collectionBruToJson, t);
const environment = (t) => parse('parseEnvironmentFile', 'writeEnvironmentFile', lang.bruToEnvJsonV2, t);

for (const f of walk(path.join(root, 'packages'))) {
  const base = path.basename(f);
  if (base.startsWith('.env') || base.endsWith('.env')) emit('parseDotEnvFile', fs.readFileSync(f, 'utf8'));
  if (!f.endsWith('.bru')) continue;
  const text = fs.readFileSync(f, 'utf8');
  const kind = /environments[\\/]/.test(f) ? environment : /^(collection|folder)\.bru$/.test(base) ? collection : request;
  [text, mutate(text), mutate(text), mutate(text)].forEach(kind);
}
for (const f of walk(path.join(root, 'packages/bruno-lang')).filter((f) => f.endsWith('.spec.js'))) {
  const src = fs.readFileSync(f, 'utf8');
  for (const m of src.matchAll(/`((?:\\[\s\S]|[^`\\$])*)`/g)) {
    let text;
    try { text = (0, eval)('`' + m[1] + '`'); } catch { continue; }
    if (!/[\n{[]/.test(text)) continue;
    const dedent = text.replace(/^\n/, '').replace(new RegExp('^' + (text.match(/^\n?([ \t]*)/)?.[1] ?? ''), 'gm'), '');
    const kinds = /env/i.test(path.basename(f)) ? [environment] : /collection/.test(f) ? [collection] : [request, collection, environment];
    for (const kind of kinds) for (const t of [text, dedent, mutate(dedent), mutate(dedent)]) kind(t);
  }
}
for (const b of blocks) for (const t of [b + '\n', mutate(b)]) { request(t); collection(t); }
for (const part of ['request', 'response', 'request: {\n  url: a\n}\nresponse'])
  for (const end of ['', '\n', ' ', '\n}\n', ' }']) request(`example {\n  name: a\n  ${part}: {${end}\n}\n`);
request(blocks.join('\n\n'));
collection(blocks.join('\n\n'));
for (const t of ['', '\n', 'A=1', ' export B = two # c', 'C="x\\ny"\nD=\'q # z\'\nE=`b`\nF: yes', 'G="a\nb"\r\nH=1\r\n', 'I="un\nJ=2', 'K==a=b', 'bad line\nL=ok', 'M=a#b', 'N="a" trailing', '2=b\n1=a\nz=c'])
  emit('parseDotEnvFile', t);
