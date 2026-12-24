// Prints recording inputs for adapters/core.ts: YAML files of the Bruno checkout and random
// values. `RUST_ANYTHING_SEED` changes the random ones and `RUST_ANYTHING_CASES` how many there are.
// DIFFERENCES.md says what is left out, under "Rare input": maps and lists as keys and aliases of
// themselves in YAML, half surrogate pairs, numbers that no double can hold, `..` in addresses, and
// broken regular expressions in JSON bodies.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const root = path.resolve(process.argv[2]);
const files = createRequire(path.join(root, 'packages/bruno-filestore/package.json'));
const [YAML, store] = [files('yaml'), files('./dist/cjs/index.js')];
const count = Number(process.env.RUST_ANYTHING_CASES ?? 225);

const encode = (v) => {
  if (v === undefined) return { $undefined: true };
  if (typeof v === 'string') return v.toWellFormed();
  if (Object.is(v, -0)) return 0;
  if (Array.isArray(v)) return v.map(encode);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).map(([k, x]) => [k.toWellFormed(), encode(x)]));
  return v;
};
const lines = new Set();
const emit = (fn, ...args) => lines.add(JSON.stringify({ fn, args: args.map(encode) }));

// mulberry32
let seed = Number(process.env.RUST_ANYTHING_SEED ?? 20251223) | 0;
const chance = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const rnd = (n) => Math.floor(chance() * n);
const pick = (list) => list[rnd(list.length)];
const some = (most, make) => Array.from({ length: rnd(most + 1) }, make);
const maybe = (v) => (rnd(2) ? v : undefined);
const each = (times, make) => { for (let i = 0; i < times; i++) make(i); };
/** Changes a text in a few places. */
const damage = (text, bits, most = 3) => {
  each(rnd(most + 1), () => {
    const at = rnd(text.length + 1);
    const [cut, put] = pick([[0, pick(bits)], [1 + rnd(3), ''], [1, pick(bits)], [0, text.slice(at, at + rnd(6))], [Infinity, '']]);
    text = text.slice(0, at) + put + text.slice(at + cut);
  });
  return text.toWellFormed();
};

// ------------------------------------------------------------------ YAML
const samples = [
  'a: 1\nb: [x, "y", {c: d}]\n', 'a: >\n  folded\n  text\n\n  more\n   indented\n  end\nb: |-\n  x\n', 'k: "multi\n  line\n\n  text"\nz: plain\n  multi\n  line\n',
  "s: 'it''s'\nt: !!str 5\nu: !!int '7'\nv: !foo bar\n", 'x: &a {p: 1}\ny: *a\nz: [*a, *a]\n', '# comment\na: b # c\n#d\nlist:\n- 1\n- - 2\n  - 3\n-\n  k: v\n',
  'n: ~\nm:\nt: True\nf: FALSE\no: 0o17\nh: 0xFf\ne: 1e3\nd: .5\ng: 5.\nq: +12\nl: 0123\ny: yes\n<<: {a: 1}\n', '---\na: 1\n...\n', 'a:\r\n  - b\r\n  - "c\r\n    d"\r\n',
  'url: http://a.b/c?d=e&f#g\ntime: 12:30:45\ndate: 2020-01-01\nv: "{{host}}"\n', '- |\n  a\n   b\n\n\n- >+\n  a\n\n  b\n\n- |2\n    x\n', '"a b": 1\n\'c\': 2\n1: 3\n2.5: 4\ntrue: 5\nnull: 6\n',
  '{a: 1, b: [1, 2, ], "c":3, d: }\n', '', '\n', '# nothing\n', 'text', '5'
];
const walk = (dir, name) => fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
  if (['node_modules', '.git', 'dist'].includes(e.name)) return [];
  const at = path.join(dir, e.name);
  return e.isDirectory() ? walk(at, name) : name.test(e.name) && fs.statSync(at).size < 4000 ? [at] : [];
});
const documents = walk(path.join(root, 'packages'), /\.ya?ml$/).sort().map((f) => fs.readFileSync(f, 'utf8'));
for (const text of samples) emit('readYaml', text);
each(count, () => emit('readYaml', pick(documents)));
const broken = [
  'a: "x', "a: 'x\n", 'a: "\\q"', 'a: [1', 'a: {b: 1', 'a: [1 2]', 'a: [1,, 2]', '[a: b\n: c]', '{a b: c, d}', 'a: b: c', 'a: b\n c: d', 'a:\n  b: 1\n c: 2', ' a: 1\nb: 2', 'a: 1\na: 2', '{a: 1, a: 2}', 'a\nb: 1', 'a: 1\nb', '- a\nb', '- a\n - b\n- c', 'a: - b',
  'a:\n\tb: 1', '-\t- a', 'a: |x\n  b', 'a: |\n    b\n  c\n', 'a: |\n \n  \n b\n', 'a: @b', 'a: `b`', 'a: %b', 'a: ,', '[|]', 'a: "b"c', 'a: [b]c', 'a: "b"#c', '[a]#b', 'a: *b', 'a: &b *c', 'a: &b &c d', 'a: !b !c d', 'a: &b- c\nd: *b', 'a: &', 'a: *', 'a: !!', 'a: !x!y z', 'a: !<x y',
  '--- a\n--- b\n', 'a: 1\n---\nb: 2\n', '... \na', '%YAML 1.2\na: 1', '%YAML\n---\na', '%YAML x\n---\na', '%TAG !\n---\na', '--- a: 1', '}', ']', 'a: ]', '? a\nb', '? a\n: b\n c', '"a\nb": c', '[a\n]: b', `${'k'.repeat(1100)}: v`, `a: ${'b'.repeat(90)}: c`, `${'a: 1\n'.repeat(3)}${' '.repeat(70)}"b`, 'a: 1\n\n\n  - b', '{{host}}/a: b', 'url: {{host}}/a',
  'x: &a [1, 2, 3]\ny: [' + '*a, '.repeat(120) + ']'
];
for (const text of broken) emit('readYaml', text);
const yamlBits = [' ', '  ', '\n', '\n  ', '\n\n', ':', ': ', '- ', '#', ' #', '"', "'", '|', '>', '[', ']', '{', '}', ',', '&a ', '*a', '!', '!!str ', '?', '? ', '%', '@', '`', '\t', '\\', '\r\n', '\r', '---\n', '...\n', '--- ', '~', 'a', '1', '|+\n', '>-\n', '|2-\n', '\u2028', '\ufeff', '😀', '\\x4', '!<', '\n- '];
/** Whether a map or list is a key, or an alias a part of itself. */
const isLeftOut = (text) => {
  let found = false;
  YAML.visit(YAML.parseDocument(text), { Pair: (_, pair) => { found ||= YAML.isCollection(pair.key); } });
  try { JSON.stringify(YAML.parse(text, { logLevel: 'error' })); } catch (e) { found ||= /circular/.test(e.message); }
  return found;
};
each(2 * count, (i) => {
  const text = damage(pick([pick(samples), pick(broken), pick(documents).slice(0, 700)]), yamlBits);
  if (!isLeftOut(text)) emit(i % 5 ? 'readYaml' : 'readRequest', text);
});
const textBits = ['a', 'token', 'http://x.y/z?a=b&c', ' ', '  ', '\n', '\n\n', ': ', ':', '#', ' #', '- ', '-', '"', "'", '\\', '{', '}', '[', ']', '{{v}}', ',', '&', '*', '!', '|', '>', '%', '@', '`', '?', '? ', 'é', '😀', 'true', 'null', '~', '1', '1.5', '0x1f', '1e3', '.5', '.inf', '2020-01-01', '\t', '\r', '\u0001', '\u2028', '\u0085', '---', '...', '=', '<<', 'x'.repeat(90), 'word '.repeat(30), 'yes', '0o7', '012', '+1', '\ufeff', '\u00a0'];
const str = () => some(4, () => pick(textBits)).join('');
const tree = (depth) => pick([str, str, str, () => rnd(100) / 4, () => !rnd(2), () => null, () => some(3, () => (depth ? tree(depth - 1) : 'x')), () => Object.fromEntries(some(4, () => [rnd(3) ? pick(['a', 'b', 'c d', '1']) : str(), depth ? tree(depth - 1) : 'x']))])();
const styles = { indent: [2, 4], lineWidth: [80, 20, 0], collectionStyle: ['any', 'block', 'flow'], indentSeq: [true, false], defaultStringType: ['PLAIN', 'QUOTE_DOUBLE', 'QUOTE_SINGLE', 'BLOCK_LITERAL', 'BLOCK_FOLDED'], nullStr: ['null', '~', ''] };
each(count, () => emit('readYaml', YAML.stringify({ a: tree(2), b: tree(1) }, Object.fromEntries(Object.entries(styles).map(([k, all]) => [k, pick(all)])))));

// ------------------------------------------------------------------ OpenCollection files
const described = () => pick([undefined, 'd', { content: 'c', type: 'text/markdown' }]);
const header = () => ({ name: 'X-A', value: 'v', disabled: maybe(true), description: described() });
const variable = () => ({ name: 'v', value: pick(['x', { type: 'number', data: '5' }, { type: 'boolean', data: 'true' }, { type: 'object', data: '{"a":1}' }, 5]), disabled: maybe(true), secret: maybe(true), description: described() });
const parameter = (placement) => some(1, () => ({ name: 'a', value: 'b', placement, disabled: maybe(true) }));
const authorization = () => pick([
  undefined, 'inherit', 'none', { type: 'basic', username: 'u', password: 'p' }, { type: 'bearer', token: 't' }, { type: 'digest', username: 'u', password: 'p' },
  { type: 'ntlm', username: 'u', password: 'p', domain: 'd' }, { type: 'wsse', username: 'u', password: 'p' }, { type: 'apikey', key: 'k', value: 'v', placement: pick(['header', 'query', undefined]) },
  { type: 'awsv4', accessKeyId: 'a', secretAccessKey: 's', sessionToken: 't', service: 'x', region: 'r', profileName: 'p' },
  { type: 'oauth1', consumerKey: 'c', consumerSecret: 's', signatureMethod: 'HMAC-SHA1', privateKey: pick([undefined, { type: 'file', value: 'f' }, { type: 'text', value: 'f' }]), timestamp: '1', nonce: 'n', version: '1.0', placement: 'query', includeBodyHash: true },
  { type: pick(['edgegrid', 'akamai-edgegrid']), accessToken: 'a', clientToken: 'b', clientSecret: 'c', nonce: 'n', timestamp: 't', baseUrl: 'b', headersToSign: pick([['a'], 'a']), maxBodySize: 5 },
  { type: 'oauth2', flow: pick(['client_credentials', 'resource_owner_password_credentials', 'authorization_code', 'implicit', 'x', undefined]), accessTokenUrl: 'u', refreshTokenUrl: 'r', authorizationUrl: 'a', callbackUrl: 'c',
    credentials: { clientId: 'i', clientSecret: 's', placement: pick(['basic_auth_header', 'body', undefined]) }, resourceOwner: { username: 'u', password: 'p' }, scope: 's', state: 'st', pkce: pick([undefined, { enabled: true }, { disabled: true }]),
    tokenConfig: { id: 'x', placement: pick([{ header: 'Bearer' }, { query: 'q' }, undefined]), source: maybe('id_token') }, settings: { autoFetchToken: maybe(false), autoRefreshToken: true },
    additionalParameters: { authorizationRequest: parameter('query'), accessTokenRequest: parameter('body'), refreshTokenRequest: parameter('header') } }
]);
const body = () => pick([
  undefined, { type: 'json', data: '{}' }, { type: 'text', data: 't' }, { type: 'xml', data: '<a/>' }, { type: 'sparql', data: 's' }, { type: 'form-urlencoded', data: [{ name: 'a', value: 'b', disabled: maybe(true) }] },
  { type: 'multipart-form', data: [{ name: 'a', type: pick(['text', 'file']), value: pick(['b', ['f1', 'f2'], 'f1']), contentType: maybe('text/plain') }] }, { type: 'file', data: [{ filePath: 'f', contentType: 'text/plain', selected: true }] }
]);
const scripts = () => ['before-request', 'after-response', 'tests', 'hooks'].filter(() => rnd(2)).map((type) => ({ type, code: 'code' }));
const action = () => ({ type: 'set-variable', phase: pick(['after-response', 'before-request']), selector: { expression: 'res.body.a', method: maybe('jsonq') }, variable: { name: 'n', scope: pick(['runtime', 'request', undefined]) }, disabled: maybe(true) });
const assertion = () => ({ expression: 'res.status', operator: pick(['eq', 'isNull', 'in']), value: pick(['200', 200, undefined]), disabled: maybe(true) });
const settings = () => maybe({ encodeUrl: pick([true, false, 'false', undefined]), timeout: pick([0, 5, 'inherit', '5', undefined]), followRedirects: pick([true, false]), maxRedirects: pick([0, 3, 2.5, -1, '3']), forwardAuthorizationHeader: maybe(true), omitHeaders: pick([undefined, ['A', ' b '], 'x', []]) });
const info = (type) => ({ name: pick(['n', 5, undefined]), type, seq: pick([1, 2.5, '3', undefined]), tags: pick([undefined, ['a', 'b'], ['a b'], 'a']), description: described() });
const defaults = () => maybe({ headers: some(2, header), auth: authorization(), variables: some(2, variable), scripts: scripts(), actions: some(1, action) });
const messages = {
  grpc: () => pick([undefined, '{}', ' ', some(2, () => ({ title: maybe('m'), message: pick(['{}', undefined, 5]) }))]),
  websocket: () => pick([undefined, { type: maybe('json'), data: pick(['{}', ' ', 5]) }, some(2, () => ({ title: maybe('m'), selected: maybe(true), message: maybe({ type: maybe('xml'), data: pick(['x', undefined]) }) }))])
};
const make = {
  readRequest: () => {
    const type = pick(['http', 'http', 'http', 'graphql', 'grpc', 'websocket', 'script', 'folder', 'x']);
    const parameters = some(2, () => ({ name: 'p', value: 'v', type: pick(['query', 'path']), disabled: maybe(true) }));
    const part = { method: pick(['GET', 'post', undefined]), url: maybe('http://x'), headers: some(2, header), metadata: some(2, header), message: messages[type]?.(), methodType: maybe('unary'), protoFilePath: maybe('a.proto'), params: parameters, auth: authorization(), body: type === 'graphql' ? { query: 'q', variables: '{}' } : body() };
    return { info: info(type), [type]: part, runtime: { scripts: scripts(), variables: some(2, variable), actions: some(2, action), assertions: some(2, assertion), auth: rnd(4) ? undefined : authorization() }, settings: settings(), docs: maybe('docs') };
  },
  readFolder: () => ({ info: info('folder'), request: defaults(), docs: described() }),
  readCollection: () => ({
    opencollection: maybe('1.0.0'), info: { name: maybe('n'), version: pick([undefined, 1, '2']) }, request: defaults(), docs: described(),
    config: {
      proxy: maybe({ inherit: pick([true, false, 'x']), disabled: maybe(true), config: { protocol: 'http', hostname: 'h', port: pick([1, '2']), auth: maybe({ username: 'u', password: 'p', disabled: maybe(true) }), bypassProxy: 'b' } }),
      clientCertificates: some(2, () => pick([{ domain: 'd', type: 'pem', certificateFilePath: 'c', privateKeyFilePath: 'k', passphrase: 'p' }, { domain: 'd', type: 'pkcs12', pkcs12FilePath: 'p', disabled: true }, { type: 'x' }]))
    },
    extensions: maybe({ bruno: { ignore: maybe(['a']), presets: pick([undefined, { request: { type: 'http', url: 'u' } }, { defaultEnvironment: 'E' }]), scripts: maybe({ flow: 'sequential', additionalContextRoots: ['a', 5] }) } })
  }),
  readEnvironment: () => ({ name: maybe('n'), color: maybe('red'), variables: some(3, variable), extends: pick([undefined, 'a', ['a', 'b']]), externalSecrets: maybe({ type: 'vault', variables: [{ name: 'n', path: 'p' }] }) })
};
const odd = () => pick([null, '', 'text', 0, 5, true, false, [], {}, [null], ['s'], [5], { a: null }, [[]], 'none']);
/** Replaces or removes up to two values anywhere in a document. */
const bend = (doc) => {
  const spots = [];
  const visit = (o) => Object.keys(o ?? {}).forEach((k) => { if (typeof o === 'object') { spots.push([o, k]); visit(o[k]); } });
  visit(doc);
  each(rnd(3), () => { const [o, k] = pick(spots); if (rnd(5)) o[k] = odd(); else delete o[k]; });
  return doc;
};
for (const [fn, document] of Object.entries(make)) each(count, () => emit(fn, YAML.stringify(rnd(50) ? bend(encode(document())) : odd())));

const typed = () => pick([{ dataType: 'number', value: String(rnd(100) / 4) }, { dataType: 'boolean', value: String(!rnd(2)) }, { dataType: 'object', value: JSON.stringify({ a: rnd(9), b: str() }, null, rnd(2) * 2) }]);
each(count, () => emit('writeEnvironment', {
  name: rnd(3) ? 'Env' : str(), color: pick([null, '#ff00aa']), extends: rnd(5) ? undefined : str(),
  variables: some(3, () => ({ name: str(), value: str(), type: 'text', enabled: rnd(4) > 0, secret: !rnd(4), description: rnd(4) ? undefined : str(), ...(rnd(4) ? {} : typed()) })),
  externalSecrets: rnd(4) ? undefined : { type: str(), variables: some(2, () => ({ name: str(), path: str(), key: str() })) }
}));

// ------------------------------------------------------------------ JSON, variables, queries, logs
const json = ['{"a":1,"b":[true,false,null,-0.5e+10],"c":{"d":"x\\n\\u00e9\\ud83d\\ude00"}}', '[]', '{}', '[1,2,{"x":"y"}]', '"str"', 'undefined', 'NaN', '[object Object]', '{"10":1,"2":3,"a":4,"1":5}', 'nope', '{\n  "a": 1,\r\n  "b": [\r 2 ]\n}', '12345678901234567890', ''];
const jsonBits = ['{', '}', '[', ']', ',', ':', '"', '\\', '\\u', '\\u12', '-', '0', '1', '.', 'e', '+', 't', 'true', 'null', 'nul', ' ', '\n', '\r\n', '\t', '\u0001', 'x', "'", 'é', '😀', '\ufeff', '\u2028', '/', '\\/', '\\q', '//', '01', '1.', '1e'];
for (const text of json) emit('parseJson', text);
each(2 * count, () => {
  const text = damage(pick(json), jsonBits);
  if (!/\\ud[89a-f]|\de\+?\d{3}/i.test(text.replace('n\\u00e9\\ud83d\\ude00', ''))) emit('parseJson', text);
});

const names = ['a', 'b', 'o', 'list', 'n', 'é', 'x y', '10', 'a.b', 'o.a', 'o.o.a', 'o["x y"]', "o['a']", 'list[0]', 'list.1', 'list.length', 'a.length', 'a[0]', 'list[9]', 'o.', '.o', 'missing', 'o.missing.a', ' a ', '$nothing', 'process.env.HOME_PAGE'];
const placeholders = () => some(4, () => pick([`{{${pick(names)}}}`, `{{${pick(names)}}}`, 'text', ' ', '{{', '}}', '{', '}', '"', '\n', '{{}}', '€', '$&', '{{{a}}}'])).join('');
const bound = (depth) => pick([placeholders, placeholders, placeholders, () => rnd(100) / 4, () => !rnd(2), () => null, () => (depth ? some(3, () => bound(depth - 1)) : 'x'), () => (depth ? variables(depth - 1) : 'y')])();
const variables = (depth) => Object.fromEntries(some(5, () => [pick(['a', 'b', 'o', 'list', 'n', 'é', 'x y', '10', 'a.b', 'process']), bound(depth)]));
each(2 * count, () => emit('interpolate', placeholders(), variables(2)));

const keys = ['a', 'b', 'c', 'id', '0', '1', '-1', 'length', 'é', '0x1', '2abc', '10', 'name'];
const data = (depth) => {
  const leaf = [() => rnd(5) - 1, () => pick(['', 'x', 'abc', '5']), () => null, () => !rnd(2), () => pick([1.5, 1e21])];
  const list = () => some(3, () => data(depth + 1));
  const object = () => Object.fromEntries(some(4, () => [pick(keys), data(depth + 1)]));
  return pick(depth > 3 ? leaf : [...leaf, list, list, list, object, object, object, object])();
};
each(count, (i) => emit('parseJson', JSON.stringify(data(0), null, i % 3)));
const filter = () => (rnd(3) ? { $fn: pick(['all', 'none', 'same', 'pair']) } : pick([{ a: 1 }, { id: data(2) }, { length: rnd(4) }, {}, [data(2)], 5, 'x', null, true, { a: 'x', b: 1 }, { 0: 'a' }]));
each(2 * count, (i) => {
  const step = () => (i % 2 ? pick(['.', '..', '.', '[?]', '[0]', '[1]']) : pick(['.', '..', '.', '.', '[?]', '[0]', '[1]', '[-1]', '[01]', '', ' ', '[', ']', '...'])) + pick([...keys, '', '', 'a', 'b', 'c']);
  const at = step() + some(4, step).join('');
  emit('query', i % 2 ? [data(1), { a: [data(1), { b: data(1), id: 1 }], b: data(1) }] : data(0), rnd(3) ? at : at.replace(/^\.+/, ''), some(3, filter));
});

const words = ['a', 'bb', 'hello', 'content-type', "it's", 'say "x"', '`q`\'"', 'line\nbreak', 'tab\t', 'é', 'x'.repeat(17), 'y'.repeat(60), `${'z'.repeat(90)}\n${'w'.repeat(20)}\n`, '\u000b\u0001', '\\', '', '${x}\'"', 'application/json; charset=utf-8', '1', '42px', '3.5e2x', '-7', 'Infinity', ' 0x1Fg', '-0', '中文', '한국어', '👍🏽', '👩‍👧', 'e\u0301\u200b', '±½', '\x1b[1mb'];
const unnamed = ['$undefined', '$NaN', '$Infinity', '$-Infinity', '$-0', '$5n', '$-12345678901234567890n', '$Symbol(a b)', '$Symbol()'];
let withUnnamed = false;
const logged = (depth) => {
  const list = () => {
    const [size, same] = [pick([0, 1, 2, 3, 6, 7, 8, 12, 20, 40, 101, 130]), rnd(3)];
    return Array.from({ length: depth > 1 ? size % 21 : size }, () => (same === 0 ? rnd(10 ** (1 + rnd(4))) : same === 1 ? pick(words) : logged(depth + 1)));
  };
  const object = () => Object.fromEntries(some(5, () => [pick(words).slice(0, 20) + (rnd(2) ? rnd(9) : ''), logged(depth + 1)]));
  const leaf = [() => pick(words), () => pick(words), () => (rnd(3) ? rnd(100000) : rnd(1000) / 7), () => pick([true, false, null]), () => (withUnnamed ? pick(unnamed) : rnd(10))];
  return pick(depth > 4 ? leaf : [...leaf, list, list, object, object, object])();
};
const formats = ['%s and %d', '%o', '%O|%j', '100%', '%i %f %%', '%c styled', '%x %s', 'plain', '%s', '%%', '%%s', 'a%', '%j', '%d|%i|%f|%s'];
each(3 * count, () => {
  withUnnamed = !rnd(3);
  emit('formatLog', rnd(3) ? some(2, () => logged(1)).concat(logged(1)) : [pick(formats), ...some(4, () => logged(2))], !rnd(2));
});

// ------------------------------------------------------------------ cookies
const sites = ['http://example.com/', 'https://example.com/a/b', 'https://www.example.com/a', 'http://api.example.com/a/b/c?d', 'http://localhost:8080/a/', 'http://127.0.0.1/x', 'https://example.co.uk/', 'http://other.org/a'];
const attribute = () => pick(['Path=/', 'Path=/a', 'Path=/a/', 'path=a', 'Path=', 'Domain=example.com', 'Domain=.example.com', 'Domain=www.example.com', 'domain=Example.COM', 'Domain=co.uk', 'Domain=com', 'Domain=localhost', 'Domain=127.0.0.1', 'Domain=[::1]', 'Domain=::1', 'Domain=test', 'Domain=bücher.example', 'Domain=', 'Secure', 'HttpOnly', 'SameSite=Strict', 'SameSite=x', 'Max-Age=0', 'Max-Age=-5', 'Max-Age=4000000000', 'Max-Age=x', 'Expires=Thu, 01 Jan 2015 00:00:00 GMT', 'Expires=Thu, 01-Jan-2099 00:00:00 GMT', 'expires=1 jan 99 1:2:3', 'Expires=soon', 'odd', '=']);
const cookie = () => [pick(['a=1', 'a=2', 'b="q r"', 'c', '=v', 'd=', 'a = 3 ', 'é=ü', '1=x', '0=y', '__Secure-s=1', '__Host-h=1', 'e=x=y', '']), ...some(3, attribute)].join(pick(['; ', ';', ' ; ']));
const oddAddresses = ['', 'x', '/a?b=c', '?q', '//h/a', 'http://', 'http://ex mple.com/a', 'http://[::1', 'http://h:99999/', 'https:example.com/a', 'mailto:x@y', 'data:x', 'file:///a', ' http://example.com/a ', 'http://example.com/%zz', 'http://[::1]:8080/a', 'http://test/', 'https://EXAMPLE/a', 'http://local:8080/', 'http://invalid/a', 'http://a.test/', 'http://www.bücher.example/a', 'http://example.com./', 'http://a_.example.com/', 'http://a!b.example.com/a', 'http://-a.example.com/', 'http://a..example.com/', 'httpz://A.Example.com/a'];
const site = () => (rnd(30) ? pick(sites) : pick(oddAddresses));
each(count, () => emit('sendCookies', some(6, () => [site(), cookie()]), some(3, site).concat(sites[1])));

// ------------------------------------------------------------------ signatures
const urlBits = ['a', 'b', 'Z', '0', '~', '.', '-', '_', '%20', '+', '%2F', '%2f', 'é', '%C3%A9', '*', "'", '(', '!', '%41', ';', ',', ':', '@', '$', '=', '%25', '%', '[', '|', '"', ' ', '`', '{', '..', '%2e'];
const word = () => some(4, () => (rnd(5) > 1 ? pick(urlBits.slice(0, 8)) : pick(urlBits))).join('');
const address = (hosts, reserved = 'a') => {
  if (!rnd(12)) return pick(oddAddresses);
  const pair = () => pick([`${word()}=${word()}`, word(), `a=${word()}`, 'a=1', 'b=2', `${reserved}=1`, '=x', '']);
  const url = `${pick(hosts)}${some(4, () => `/${word()}`).join('')}${pick(['', '/', '//', '?'])}`;
  return url.includes('?') || !rnd(3) ? url : `${url}?${some(4, pair).join('&')}${pick(['', '', '#x'])}`;
};
const local = ['http://localhost:8080', 'https://Example.COM', 'http://h:80', 'https://h:443', 'http://[::1]:9', 'http://user:pw@h'];
const isLeftOutUrl = (url) => /\/(\.|%2e){1,2}([/?#]|$)/i.test(url);
each(count, () => {
  const url = address(local, 'oauth_x');
  if (isLeftOutUrl(url)) return;
  const form = rnd(5) < 2;
  const headers = form ? { [pick(['Content-Type', 'content-type'])]: pick(['application/x-www-form-urlencoded', 'application/x-www-form-urlencoded; charset=utf-8', 'Application/X-WWW-Form-Urlencoded']) } : maybe({ 'content-type': 'application/json' }) ?? {};
  const content = form ? some(4, () => pick(['b=2', 'c=%20+%C3%A9', 'é%41%', '中=%zz%E4+é', '%4+1é', 'oauth_y=1', 'oauth_y=2', 'a=1', 'oauth_nonce=body', 'd', '='])).join('&') : pick([undefined, '', '{"a":"é"}', 'text']);
  emit('signOAuth1', { url, method: pick(['GET', 'post', 'PUT', 'HEAD', 'DELETE']), headers, data: content, oauth1config: {
    consumerKey: word(), consumerSecret: word(), accessToken: maybe(word()), accessTokenSecret: maybe(word()), callbackUrl: maybe('http://cb/?x=1'), verifier: maybe(word()), signatureMethod: pick(['HMAC-SHA1', 'HMAC-SHA256', 'HMAC-SHA512', 'PLAINTEXT', 'RSA-SHA256', '', undefined, 'MD5']),
    privateKey: pick(['', undefined]), privateKeyType: 'text', timestamp: pick(['1700000000', '5']), nonce: pick(['n', word() || 'm']), version: pick(['1.0', '', '2']), realm: maybe('a"b\\c'), placement: pick(['header', 'query', 'body', '', undefined, 'odd']), includeBodyHash: pick([true, false, undefined])
  } });
});
const challenge = () => `${pick(['Digest', 'digest', 'DIGEST', ' Digest', 'Digestive', 'Digest realm="x",', 'Basic', 'Dig'])} ${some(6, () => pick(['realm="r"', 'realm="a b"', 'nonce="abc"', 'nonce=abc=', 'realm="r"', 'nonce="n"', 'qop="auth"', 'qop=auth', 'qop="auth,auth-int"', 'qop="auth-int"', 'QOP="AUTH"', 'opaque="o"', 'algorithm=MD5', 'algorithm=md5', 'algorithm=SHA-256', 'stale=false', 'odd', 'realm=""'])).join(pick([', ', ',']))}`;
const login = (all) => pick(rnd(20) ? all : [' ', '', 'undefined']);
each(count, () => {
  const url = address(local);
  if (!isLeftOutUrl(url)) emit('signDigest', url, pick(['GET', 'post']), { username: login(['u', 'é', 'a"b']), password: login(['p', 'é']) }, challenge());
});
each(count, () => {
  const headers = Object.fromEntries(some(3, () => [pick(['X-A', 'x-b', 'Accept']), pick(['1', ' a  b ', 'é', ''])]));
  const url = address(local);
  const config = { accessToken: rnd(9) ? 'at' : '', clientToken: 'ct', clientSecret: pick(['cs', 'é']), baseURL: pick([undefined, undefined, '', '', 'localhost:6000', 'https://Other.example/x', 'https://o:443', ' http://p ', 'http://']), nonce: 'n', timestamp: '20200101T00:00:00+0000', headersToSign: pick([undefined, '', 'x-a', 'X-B, x-a,accept', ' ,nope,']), maxBodySize: pick([undefined, '', '5', 3, 'x', '0', 1e6]) };
  if (!isLeftOutUrl(url)) emit('signEdgeGrid', config, { url, method: pick(['GET', 'post', 'PUT', 'POST']), headers, data: pick([undefined, '', 'body', '{"a":"é"}', 'éééééé']) });
});
const amazon = ['localhost:8080', 'example.com', 's3.amazonaws.com', 'bucket.s3.amazonaws.com', 'bucket.s3.eu-west-1.amazonaws.com', 's3-eu-west-1.amazonaws.com', 'sqs.us-east-2.amazonaws.com', 'email.us-east-1.amazonaws.com', 'search-x.us-east-1.es.amazonaws.com', 'x.us-east-1.aoss.amazonaws.com', 'iam.amazonaws.com', 'ec2.cn-north-1.amazonaws.com.cn', 'sqs.us-east-2.amazonaws.com:8443', 'amazonaws.com', '[::1]:9000'];
const signable = [['X-A', 'x-b', 'Range', 'User-Agent', 'X-Amzn-Trace-Id', 'Connection', 'authorization', 'Authorization'], ['1', ' a  b ', 'é', '']];
const special = [
  [['Host', 'host'], ['other.example', 's3.amazonaws.com', '']], [['X-Amz-Date', 'x-amz-date'], ['20200101T000000Z', 'soon', '']], [['Date', 'date'], ['Tue, 27 Mar 2007 19:36:42 +0000', '2020-02-03T04:05:06Z', '2020-02-03', '3 february 2020 4:05 pm EST', '2/3/20 24:00 GMT-0130', 'yesterday', '']],
  [['X-Amz-Content-Sha256'], ['UNSIGNED-PAYLOAD', '']], [['X-Amz-Security-Token', 'x-amz-security-token'], ['mine', '']], [['Content-Type', 'content-type'], ['application/json', 'text/plain', '']], [['Content-Length'], ['3']]
];
// Both programs refuse every other scheme, so a signature for it is never sent.
const isWeb = (url) => { try { return /^https?:$/.test(new URL(url).protocol); } catch { return true; } };
each(count, () => {
  const url = address(amazon.map((host) => `${pick(['http', 'https'])}://${host}`));
  const headers = { Accept: 'application/json, text/plain, */*' };
  for (const [named, values] of [...some(3, () => signable), ...special.filter(() => !rnd(6))]) {
    const name = pick(named);
    if (!Object.keys(headers).some((k) => k.toLowerCase() === name.toLowerCase())) headers[name] = pick(values);
  }
  const config = { accessKeyId: 'AKID', secretAccessKey: pick(['SECRET', 'é']), sessionToken: pick(['', 'S', null]), service: pick(['s3', 'execute-api', '', 'email', null]), region: pick(['', 'eu-west-1', null]) };
  if (!isLeftOutUrl(url) && isWeb(url)) emit('signAws', config, pick(['GET', 'POST', 'put', 'DELETE']), url, headers, pick(['', 'x', '{"a":"é"}']));
});

// ------------------------------------------------------------------ tokens
const now = 1700000000;
const strange = () => pick([null, 0, 5, -1, 1.5, '', 'x', '1h', '2 days', '-5m', '10', 'soon', true, false, [], ['a'], {}, { a: 1 }, '1.5h', 1e12, '.5s', ' 1h', '1y', '100ms']);
const time = () => pick([now, now - 100, now + 100, now + 5, 0, strange()]);
const claims = () => ({ a: pick([undefined, 1, 'é', '😀', null, { b: [1, 2] }]), iat: rnd(5) ? undefined : time(), exp: rnd(5) ? undefined : time(), nbf: rnd(7) ? undefined : time(), aud: rnd(5) ? undefined : pick(['a', 'b', ['a', 'b'], ['c'], strange()]), iss: rnd(5) ? undefined : pick(['a', 'b', strange()]), sub: rnd(5) ? undefined : pick(['a', 'b']), jti: rnd(5) ? undefined : pick(['a', 'b']), nonce: rnd(9) ? undefined : pick(['a', 5]) });
const payload = () => (rnd(5) ? claims() : pick([undefined, null, 'text', '{"a":1}', '[1]', '"x"', '', 5, true, [], [1], 'é']));
const secret = () => (rnd(4) ? pick(['s', 's', 'é']) : pick(['secret', '', undefined, null, 5, {}, { key: 'x' }, true, '-----BEGIN PUBLIC KEY-----']));
const chosen = (all, most) => Object.fromEntries(some(most, () => pick(Object.keys(all))).map((k) => [k, all[k]()]));
const hmac = () => pick(['HS256', 'HS256', 'HS384', 'HS512', rnd(3) ? 'HS256' : 'none']);
const toSign = { algorithm: () => pick(['HS256', 'HS384', 'HS512', 'none', 'RS256', 'ES256', 'nope', 5]), expiresIn: strange, notBefore: strange, audience: strange, issuer: strange, subject: strange, jwtid: strange, keyid: strange, noTimestamp: strange, header: () => pick([{ x: 1 }, { typ: 'x' }, { kid: 'é' }, 5, null, 'ab', { alg: 'nope' }]), other: strange };
const toVerify = { algorithms: () => pick([['HS256', 'HS384', 'HS512'], ['HS256'], ['RS256'], 'HS256', [], null, 5, ['none']]), clockTimestamp: () => pick([now, now + 1000, 0, 'x', null]), clockTolerance: () => pick([0, 10, 1000, 'x']), nonce: () => pick(['a', 'b', '', 5]), audience: () => pick(['a', ['a', 'b'], [], 5, '']), issuer: () => pick(['a', ['a', 'b'], [], 5, '']), subject: () => pick(['a', 'b', '', 5]), jwtid: () => pick(['a', 'b', 5]), ignoreExpiration: strange, ignoreNotBefore: strange, maxAge: strange, complete: strange };
each(count, () => emit('signToken', payload(), secret(), { algorithm: maybe(hmac()), ...chosen(toSign, rnd(3)) }));
const base64 = (text) => Buffer.from(text).toString('base64url');
const jwt = createRequire(path.join(root, 'packages/bruno-js/package.json'))('jsonwebtoken');
const token = () => {
  const body = encode(claims());
  // Without a time of its own a token gets the current one, and every recording would differ.
  const made = (() => { try { return jwt.sign({ ...body, iat: body.iat || now }, 's', { algorithm: hmac() }); } catch { return `${base64('{"alg":"HS256","typ":"JWT"}')}.${base64('{"a":1}')}.x`; } })();
  return rnd(6) ? made : damage(made, ['A', '-', '=', '.', '+', '/', ' ', 'é'], 1);
};
each(count, () => emit('verifyToken', rnd(9) ? token() : pick([undefined, null, '', 5, 'x', 'x.y', 'x.y.z', {}, '..']), rnd(3) ? 's' : secret(), chosen(toVerify, rnd(4))));
each(count, () => {
  const written = [['{"alg":"HS256","typ":"JWT"}', '{"alg":"HS256"}', 'x', '5', 'null', '"JWT"', ''], ['{"a":1}', '[1]', 'text', '5', '"x"', 'null', 'é', '', '{"a":', '{"é":1}'], ['', 'abc', 'a+b', 'a_b', 'a']];
  const [head, content, signature] = written.map(pick);
  emit('decodeToken', rnd(4) ? `${base64(head)}.${base64(content)}.${signature}` : pick([token(), undefined, null, 5, 'x', '', 'a.b', {}, 'a.b.c.d']), pick([{}, {}, { complete: true }, { json: true }, { json: true, complete: true }]));
});

// ------------------------------------------------------------------ JSON bodies
const decomment = createRequire(path.join(root, 'packages/bruno-cli/package.json'))('decomment');
const note = () => pick(['// note', '// it\'s "here"', '//', '/* a */', '/* a\n   b */', '/**/', '/* {{x}} // y */', '/* open', '<!-- c', '--> d', '# no']);
const gap = () => pick(['', '', ' ', '  ', '\t', '\n', '\n  ', '\n\n', '\r\n', '\r\n  ', '\r', '\u2028', '\u00a0', '\ufeff']);
const bits = [
  '{', '{', '}', '}', '[', ']', '(', ')', ':', ',', ',', '"a"', '"b c"', '"é😀"', '"\\""', '"\\\\"', '"http://x/y"', '"/* no */"', "'s'", '"open', '"two\nlines"', '"\\\nnext"',
  '"\\u00e9\\x41\\u{1F600}\\0"', '"\\u12"', '"\\x1"', '"\\u{110000}"', '"\\8"', '`t\n${ {a: 1} } u`', '`${', '`\\x4`', '`\\01`', '`\\u{41}\\u1`', '`open',
  '1', '-1.5e3', '.5', '1e', '1.e+2', '0x1F', '0x', '0b11', '0b2', '0o17', '0o8', '017', '018', '019a', '1a', '1é', '1😀', '1𝒳', '...', '>>>=', '=>', '&&', '-', '=', '{{name}}', '{{a-b}}', '{{$x}}',
  'null', 'true', 'this', 'if', 'function', 'function f() {}', '= function() {}', 'é', '𝒳', 'ª', '\u200d', '\\u0061b', '\\u{62}', '\\u0031', '\\u006eull', '\\x', 'ⴰ𞤀', '😀', '#', '@', '\\', '/', '/', '/re/g', '/[/]/', '/\\//', '\u0085'
];
const value = (depth) => pick([
  () => pick(['1', '-2.50', '"a"', '"//"', '"it\'s"', '"\\"/*\\""', 'null', '{{x}}', '"{{y}}"', '"é😀"']), () => `[${some(3, () => value(depth + 1)).map((v) => gap() + v + gap()).join(',')}]`,
  () => `{${some(3, () => `"k": ${value(depth + 1)}`).map((v) => gap() + v + gap()).join(',')}}`
].slice(0, depth > 3 ? 1 : 3))();
/** Puts comments between the parts of a text, or damages it. */
const noted = (text) => text.replace(/[\s,]+/g, (blank) => (rnd(4) ? blank : pick([blank + note() + blank, blank + note() + '\n', `\n${gap()}${note()}${gap()}\n`])));
const bodies = [
  () => noted(value(0)), () => noted(value(0)), () => damage(noted(value(0)), ['"', "'", '\n', '/', '//', '*/', '\\', '`']), () => some(8, () => pick(bits) + gap()).join(''), () => some(8, () => pick(bits) + gap()).join(''),
  () => some(6, () => pick(['<a>', '</a>', 'text', '  ', '<!-- c -->', '<!-- c\n -->', '<!--', '-->', '// x', '"q', '\n', '\n  ', '\r\n'])).join('')
];
each(4 * count, () => {
  const body = pick(bodies)().replace(/^(?=\s*$)/, () => (rnd(9) ? '{' : ''));
  // A regular expression outside of quotes is taken for a valid one.
  try { decomment(body); } catch (e) { if (/: Invalid regular expression$/.test(e.message)) return; }
  emit('decomment', body);
});

// ------------------------------------------------------------------ files that the app writes
const example = () => ({
  name: maybe('e'), description: described(), request: maybe({ url: 'u', method: maybe('PUT'), headers: some(1, header), params: some(1, () => ({ name: 'p', value: 'v', type: 'query' })), body: body() }),
  response: maybe({ status: pick([200, '404', undefined]), statusText: maybe('OK'), headers: some(1, () => ({ name: 'h', value: 'v' })), body: maybe({ type: pick(['json', undefined]), data: maybe('{}') }) })
});
const openApi = () => ({ sourceUrl: pick(['u', '']), groupBy: pick(['tags', 'x']), authPlacement: maybe('collection'), requestNameSource: maybe('path'), lastSyncDate: maybe('d'), specHash: maybe('h'), autoCheck: maybe(true), autoCheckInterval: maybe(5) });
/** Documents with the parts that only the app uses. */
const whole = {
  readRequest: () => ({ ...make.readRequest(), app: maybe({ enabled: maybe(true), code: maybe('x') }), examples: some(2, example) }),
  readFolder: make.readFolder,
  readCollection: () => {
    const { config, extensions, ...rest } = make.readCollection();
    const protobuf = maybe({ protoFiles: maybe([{ type: 'file', path: 'a.proto' }]), importPaths: maybe([{ path: 'b', disabled: maybe(true) }]) });
    return { ...rest, config: { ...config, protobuf }, extensions: { bruno: { ...extensions?.bruno, openapi: maybe([openApi(), 'x']) } } };
  }
};
each(count, () => { for (const fn of ['readRequest', 'readCollection']) emit(fn, YAML.stringify(bend(encode(whole[fn]())))); });

/** What the original reads from a file, without its random ids. Nothing for broken files. */
const readBack = (read, text, format) => {
  const saved = ['log', 'warn', 'error'].map((name) => [name, console[name]]);
  saved.forEach(([name]) => (console[name] = () => {}));
  try { return JSON.parse(JSON.stringify(read(text, { format }), (k, v) => (['uid', 'itemUid'].includes(k) ? undefined : v))); } catch { return null; } finally { saved.forEach(([name, print]) => (console[name] = print)); }
};
const bruFiles = walk(path.join(root, 'packages'), /\.bru$/).filter((f) => !/environments|bruno-lang/.test(f)).sort();
const bruTexts = (name) => bruFiles.filter((f) => name.test(path.basename(f))).map((f) => fs.readFileSync(f, 'utf8'));
const texts = { requests: bruTexts(/^(?!(collection|folder)\.bru$)/), folders: bruTexts(/^folder\.bru$/), collections: bruTexts(/^collection\.bru$/) };
const both = (write) => ['bru', 'yml'].forEach(write);
/** Texts that need quotes, blocks or escapes, in place of some of the others. */
const reword = (v) => {
  if (Array.isArray(v)) return v.map(reword);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, /^(type|mode|grantType|placement|sendIn|dataType|tokenPlacement|method|sourceUrl|seq)$/.test(k) ? x : reword(x)]));
  return typeof v === 'string' && v && !rnd(3) ? str().toWellFormed() : v;
};
each(count, (i) => {
  const from = (make, all, read) => (i % 3 ? readBack(read, YAML.stringify(encode(make())), 'yml') : readBack(read, pick(all), 'bru'));
  const item = from(whole.readRequest, texts.requests, store.parseRequest);
  if (item && typeof (item.fileContent ?? '') === 'string') both((format) => emit('writeRequest', i % 2 ? reword(item) : item, format));
  if (i % 2) return;
  const folder = from(whole.readFolder, texts.folders, store.parseFolder);
  if (folder) both((format) => emit('writeFolder', i % 4 ? reword(folder) : folder, format));
  const collection = readBack(store.parseCollection, YAML.stringify(encode(whole.readCollection())), 'yml');
  if (collection) both((format) => emit('writeCollection', reword(collection.collectionRoot), reword(collection.brunoConfig), format));
});

process.stdout.write([...lines].join('\n') + '\n');
