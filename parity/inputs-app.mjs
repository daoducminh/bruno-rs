// Prints the whole-program cases for `rust-anything app record --inputs`: one JSON object per line
// with the arguments, environment and files of one `bru` call. The requests go to the parity
// server (`cargo run --example parity-server`).
import zlib from 'node:zlib';

const HOST = 'http://localhost:48099';
const cases = [];
const out = ['--reporter-json', 'out.json', '--reporter-junit', 'out.xml'];

const config = (extra = {}) => JSON.stringify({ version: '1', name: 'parity', type: 'collection', ...extra }, null, 2);
const block = (name, body, [open, close] = ['{', '}']) =>
  `${name} ${open}\n${body.trim().split('\n').map((l) => `  ${l}`).join('\n')}\n${close}\n`;
let seq = 0;
/** One `.bru` request. `blocks` is a list of `[name, body]`. */
const bru = (name, { method = 'get', url = `${HOST}/echo`, body = 'none', auth = 'none', tags, at, blocks = [], type = 'http' } = {}) => {
  const meta = `name: ${name}\ntype: ${type}\nseq: ${at ?? ++seq}${tags ? `\ntags: [\n${tags.map((t) => `  ${t}`).join('\n')}\n]` : ''}`;
  return [block('meta', meta), block(method, `url: ${url}\nbody: ${body}\nauth: ${auth}`), ...blocks.map((b) => block(...b))].join('\n');
};
/** A `/reply` address answering with exactly this. */
const reply = ({ status, reason, headers = {}, body, b64, chunked } = {}) => {
  const q = [];
  const add = (k, v) => v !== undefined && q.push(`${k}=${encodeURIComponent(v)}`);
  add('status', status);
  add('reason', reason);
  for (const [k, v] of Object.entries(headers)) for (const one of [v].flat()) add('h', `${k}: ${one}`);
  add('body', body);
  add('b64', b64);
  add('chunked', chunked);
  return `${HOST}/reply?${q.join('&')}`;
};
const packed = (encoding, bytes) => reply({ headers: { 'Content-Encoding': encoding, 'Content-Type': 'application/json' }, b64: bytes.toString('base64') });
const json = (value) => reply({ headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(value) });
const add = (name, files, args = ['run'], rest = {}) => {
  seq = 0;
  const own = args[0] === 'run' && !rest.plain ? [...args, ...out] : args;
  delete rest.plain;
  cases.push({ name, args: own, files: files['bruno.json'] === null || files['opencollection.yml'] ? { ...files, 'bruno.json': undefined } : { 'bruno.json': config(), ...files }, ...rest });
};
/** A case of several requests given as `{name: options}`. */
const requests = (name, list, { files = {}, args, ...rest } = {}) =>
  add(name, { ...files, ...Object.fromEntries(Object.entries(list).map(([n, o]) => [`${n}.bru`, bru(n.split('/').pop(), o)])) }, args, rest);
const script = (code) => ['script:pre-request', code];
const after = (code) => ['script:post-response', code];
const tests = (code) => ['tests', code];
const env = (vars, extra = '') => `${block('vars', vars)}${extra}`;

// ------------------------------------------------------------------ arguments and exit codes
const ping = bru('ping', { at: 1, blocks: [tests('test("ok", () => expect(res.status).to.equal(200));')] });
add('cli-single', { 'ping.bru': ping }, ['run', 'ping.bru']);
add('cli-no-extension', { 'ping.bru': ping }, ['run', 'ping']);
add('cli-no-reports', { 'ping.bru': ping }, ['run', 'ping.bru'], { plain: true });
add('cli-outside-collection', { 'bruno.json': null, 'ping.bru': ping }, ['run', 'ping.bru'], { plain: true });
add('cli-missing-file', { 'ping.bru': ping }, ['run', 'nope.bru']);
add('cli-missing-folder', { 'ping.bru': ping }, ['run', 'nope']);
add('cli-invalid-file', { 'broken.bru': 'this is not a request' }, ['run', 'broken.bru']);
add('cli-invalid-among-valid', { 'broken.bru': 'meta {\n  name: x\n', 'ping.bru': ping }, ['run']);
add('cli-empty-collection', {});
add('cli-invalid-bruno-json', { 'bruno.json': '{ nope', 'ping.bru': ping });
add('cli-missing-env', { 'ping.bru': ping }, ['run', '--env', 'nope']);
add('cli-env-var-malformed', { 'ping.bru': ping }, ['run', '--env-var', 'novalue']);
add('cli-env-var-empty-name', { 'ping.bru': ping }, ['run', '--env-var', '=x']);
add('cli-global-env-var-malformed', { 'ping.bru': ping }, ['run', '--global-env-var', 'novalue']);
add('cli-env-file-invalid-json', { 'ping.bru': ping, 'e.json': '{ nope' }, ['run', '--env-file', 'e.json']);
add('cli-env-file-json-array', { 'ping.bru': ping, 'e.json': '[1]' }, ['run', '--env-file', 'e.json']);
add('cli-env-file-invalid-bru', { 'ping.bru': ping, 'environments/e.bru': 'vars {' }, ['run', '--env-file', 'environments/e.bru']);
add('cli-env-file-unknown-type', { 'ping.bru': ping, 'e.txt': 'a: b' }, ['run', '--env-file', 'e.txt']);
add('cli-global-env-no-workspace', { 'ping.bru': ping }, ['run', '--global-env', 'Prod']);
add('cli-workspace-missing', { 'ping.bru': ping }, ['run', '--global-env', 'Prod', '--workspace-path', 'nowhere']);
add('cli-format-unknown', { 'ping.bru': ping }, ['run', '--output', 'r.txt', '--format', 'csv'], { plain: true });
add('cli-output-json', { 'ping.bru': ping }, ['run', '--output', 'r.json'], { plain: true });
add('cli-output-junit', { 'ping.bru': ping }, ['run', '--output', 'r.xml', '--format', 'junit'], { plain: true });
add('cli-output-missing-folder', { 'ping.bru': ping }, ['run', '--output', 'no/where/r.json'], { plain: true });
add('cli-reporter-missing-folder', { 'ping.bru': ping }, ['run', '--reporter-junit', 'no/where/r.xml'], { plain: true });
add('cli-client-cert-missing', { 'ping.bru': ping }, ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-invalid-json', { 'ping.bru': ping, 'c.json': 'nope' }, ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-bad-shape', { 'ping.bru': ping, 'c.json': '{"enabled": true, "certs": {}}' }, ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-disabled', { 'ping.bru': ping, 'c.json': '{"enabled": false, "certs": []}' }, ['run', '--client-cert-config', 'c.json']);
add('cli-cacert-missing', { 'ping.bru': ping }, ['run', '--cacert', 'ca.pem']);
add('cli-verbose', { 'ping.bru': ping }, ['run', '--verbose']);
add('cli-insecure', { 'ping.bru': ping }, ['run', '--insecure']);
add('cli-equals-and-camel-case', { 'ping.bru': ping, 'environments/e.bru': env('a: 1') }, ['run', '--envFile=environments/e.bru', '--reporterSkipAllHeaders', '--no-verbose']);
add('cli-delay', { 'a.bru': bru('a'), 'b.bru': bru('b') }, ['run', '--delay', '5']);
add('cli-short-options', { 'ping.bru': ping }, ['run', 'ping.bru', '-o', 'r.xml', '-f', 'junit'], { plain: true });
add('cli-old-cache-option', { 'ping.bru': ping }, ['run', '--experimental-cache-modules']);
add('cli-sandbox-safe', { 'ping.bru': ping }, ['run', '--sandbox', 'safe']);
add('cli-insecure-and-cacert', { 'ping.bru': ping }, ['run', '--insecure', '--cacert', 'ca.pem']);
add('cli-cacert-folder', { 'ping.bru': ping, 'certs/readme.txt': 'not a certificate' }, ['run', '--cacert', 'certs']);
add('cli-delay-text', { 'a.bru': bru('a'), 'b.bru': bru('b') }, ['run', '--delay', 'soon']);
add('cli-delay-negative', { 'a.bru': bru('a'), 'b.bru': bru('b') }, ['run', '--delay=-5']);
const certificates = (certs) => ({ 'c.json': JSON.stringify({ enabled: true, certs }), 'nothing.bru': bru('nothing', { url: 'https://localhost:1/' }), 'ping.bru': ping });
add('cli-client-cert-unread', certificates([{ domain: 'localhost', type: 'cert', certFilePath: 'none.pem', keyFilePath: 'none.key', passphrase: '' }]), ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-pfx-unread', certificates([{ domain: 'local*', type: 'pfx', pfxFilePath: '{{folder}}/none.pfx', passphrase: 'x' }]), ['run', '--client-cert-config', 'c.json', '--env-var', 'folder=here']);
add('cli-client-cert-other-domain', certificates([{ domain: 'example.com', type: 'cert', certFilePath: 'none.pem', keyFilePath: 'none.key' }, { domain: '', type: 'cert' }, { disabled: true, domain: 'localhost' }]), ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-incomplete', certificates([{ domain: 'localhost' }]), ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-in-collection', { ...certificates([{ domain: 'localhost', certFilePath: 'second.pem', keyFilePath: 'second.key' }]), 'bruno.json': config({ clientCertificates: { enabled: true, certs: [{ domain: 'localhost', type: 'cert', certFilePath: 'first.pem', keyFilePath: 'first.key' }] } }) }, ['run', '--client-cert-config', 'c.json']);
add('cli-gen-flags', { 'ping.bru': ping }, ['run', '--disable-cookies', '--cache-ssl-session', '--cache-modules', '--ignore-truststore', '--noproxy', '--http-version', '1.1']);

const chain = (name, code) => bru(name, { blocks: [after(code)] });
add('flow-loop', { 'a.bru': chain('a', 'const n = (bru.getVar("n") ?? 0) + 1; bru.setVar("n", n); console.log(n)'), 'b.bru': chain('b', 'if (bru.getVar("n") < 3) bru.setNextRequest("a")'), 'c.bru': bru('c') });
add('flow-next', { 'a.bru': chain('a', 'bru.setNextRequest("c")'), 'b.bru': bru('b'), 'c.bru': bru('c') });
add('flow-next-null', { 'a.bru': chain('a', 'bru.setNextRequest(null)'), 'b.bru': bru('b') });
add('flow-next-missing', { 'a.bru': chain('a', 'bru.setNextRequest("zzz")'), 'b.bru': bru('b') });
add('flow-stop', { 'a.bru': bru('a', { blocks: [script('bru.runner.stopExecution()')] }), 'b.bru': bru('b') });
add('flow-stop-after', { 'a.bru': bru('a', { blocks: [after('bru.runner.stopExecution()')] }), 'b.bru': bru('b') });
add('flow-skip', { 'a.bru': bru('a', { blocks: [script('bru.runner.skipRequest()'), tests('test("no", () => {})')] }), 'b.bru': bru('b') });
add('flow-runner-next', { 'a.bru': bru('a', { blocks: [script('bru.runner.setNextRequest("c")')] }), 'b.bru': bru('b'), 'c.bru': bru('c') });
add('flow-run-request', {
  'a.bru': bru('a', { blocks: [after('const r = await bru.runRequest("sub/b"); console.log(r.status, r.data.url, Object.keys(r)); bru.setVar("got", r.status)'), tests('test("var", () => expect(bru.getVar("got")).to.equal(200))')] }),
  'sub/b.bru': bru('b', { url: `${HOST}/echo?x={{who}}`, blocks: [['vars:pre-request', 'who: me']] })
});
add('flow-run-request-missing', { 'a.bru': bru('a', { blocks: [after('try { const r = await bru.runRequest("nope"); console.log(r) } catch (e) { console.log(e.message) }')] }) });

const tagged = { 'a.bru': bru('a', { tags: ['x', 'y'], at: 1 }), 'b.bru': bru('b', { tags: ['y'], at: 2 }), 'c.bru': bru('c', { at: 3 }) };
add('tags-include', tagged, ['run', '--tags=x']);
add('tags-many', tagged, ['run', '--tags', 'x,y', '--exclude-tags', 'x']);
add('tags-exclude', tagged, ['run', '--exclude-tags=y']);
add('tags-none-match', tagged, ['run', '--tags', 'zzz']);

const failing = 'test("bad", () => expect(1).to.equal(2)); test("good", () => {});';
add('bail-test', { 'a.bru': bru('a', { blocks: [tests(failing)] }), 'b.bru': bru('b') }, ['run', '--bail']);
add('bail-assert', { 'a.bru': bru('a', { blocks: [['assert', 'res.status: eq 201']] }), 'b.bru': bru('b') }, ['run', '--bail']);
add('bail-error', { 'a.bru': bru('a', { url: 'http://localhost:1/' }), 'b.bru': bru('b') }, ['run', '--bail']);
add('bail-none', { 'a.bru': bru('a', { blocks: [tests(failing)] }), 'b.bru': bru('b') });
add('tests-only', { 'a.bru': bru('a'), 'b.bru': bru('b', { blocks: [tests('test("t", () => {})')] }), 'c.bru': bru('c', { blocks: [['assert', 'res.status: eq 200']] }), 'd.bru': bru('d', { blocks: [['assert', '~res.status: eq 200']] }) }, ['run', '--tests-only']);

const folders = {
  'z.bru': bru('z', { at: 2 }), 'y.bru': bru('y', { at: 1 }),
  'two/folder.bru': block('meta', 'name: Second\nseq: 2'), 'two/a.bru': bru('two a', { at: 2 }), 'two/b.bru': bru('two b', { at: 1 }),
  'one/folder.bru': block('meta', 'name: First\nseq: 1'), 'one/a.bru': bru('one a', { at: 1 }), 'one/deep/x.bru': bru('deep x', { at: 1 }),
  'unordered/a.bru': bru('unordered a', { at: 1 })
};
add('order-all', folders);
add('order-folder', folders, ['run', 'one']);
add('order-folder-recursive', folders, ['run', 'one', '-r']);
add('order-many-paths', folders, ['run', 'two', 'y.bru', 'one/deep']);
add('order-ignored', { ...folders, 'bruno.json': config({ ignore: ['one', 'node_modules'] }) });

const secret = { 'a.bru': bru('a', { method: 'post', body: 'json', blocks: [['headers', 'X-Secret: 1\nAuthorization: Basic abc'], ['body:json', '{"a": 1}']], url: json({ b: 2 }) }) };
for (const [name, flags] of Object.entries({
  'all-headers': ['--reporter-skip-all-headers'], headers: ['--reporter-skip-headers', 'Authorization', 'content-type'],
  'request-body': ['--reporter-skip-request-body'], 'response-body': ['--reporter-skip-response-body'], body: ['--reporter-skip-body']
})) add(`skip-${name}`, secret, ['run', ...flags]);

// ------------------------------------------------------------------ requests
for (const method of ['get', 'post', 'put', 'patch', 'delete', 'options', 'head']) {
  requests(`method-${method}`, {
    none: { method }, json: { method, body: 'json', blocks: [['body:json', '{\n  "a": "é", "n": 1.50\n}']] },
    text: { method, body: 'text', blocks: [['body:text', 'plain é']] }
  });
}
requests('method-custom', { custom: { method: 'http' } }, { files: { 'x.bru': `${block('meta', 'name: x\ntype: http\nseq: 1')}\n${block('http', `method: PURGE\nurl: ${HOST}/echo\nbody: none\nauth: none`)}` } });
requests('body-json', {
  comments: { method: 'post', body: 'json', blocks: [['body:json', '{\n  // first\n  "a": 1, /* second */\n  "url": "http://x/*y*/"\n}']] },
  broken: { method: 'post', body: 'json', blocks: [['body:json', '{ "a": ']] },
  variables: { method: 'post', body: 'json', blocks: [['body:json', '{ "a": "{{name}}", "n": {{number}}, "o": {{object}} }'], ['vars:pre-request', 'name: x"y\nnumber: 12\nobject: {"k": [1, 2]}']] },
  big: { method: 'post', body: 'json', blocks: [['body:json', '{ "id": 12345678901234567890, "f": 1.0, "e": 1e3 }']] },
  scalar: { method: 'post', body: 'json', blocks: [['body:json', '"text"']] },
  empty: { method: 'post', body: 'json' },
  typed: { method: 'post', body: 'json', blocks: [['headers', 'content-type: application/vnd.api+json'], ['body:json', '{"a": 1}']] }
});
requests('body-text', {
  text: { method: 'post', body: 'text', blocks: [['body:text', 'hello {{who}}\n  indented'], ['vars:pre-request', 'who: world']] },
  xml: { method: 'post', body: 'xml', blocks: [['body:xml', '<a>{{who}}</a>'], ['vars:pre-request', 'who: <b/>']] },
  sparql: { method: 'post', body: 'sparql', blocks: [['body:sparql', 'SELECT * WHERE { ?s ?p ?o }']] },
  typed: { method: 'post', body: 'text', blocks: [['headers', 'Content-Type: text/csv'], ['body:text', 'a,b']] },
  empty: { method: 'post', body: 'text' }
});
requests('body-form', {
  form: { method: 'post', body: 'formUrlEncoded', blocks: [['body:form-urlencoded', 'a: 1\nb: x y&z=é\n~off: no\na: 2\n"quoted key": q\nv: {{v}}\nempty: '], ['vars:pre-request', 'v: a+b']] },
  empty: { method: 'post', body: 'formUrlEncoded' },
  typed: { method: 'post', body: 'formUrlEncoded', blocks: [['headers', 'content-type: application/x-www-form-urlencoded; charset=utf-8'], ['body:form-urlencoded', 'a: 1']] }
});
requests('body-multipart', {
  form: { method: 'post', body: 'multipartForm', blocks: [['body:multipart-form', 'a: 1\nb: {"x": "é"} @contentType(application/json)\n~off: no\nfile: @file(up.txt)\ntyped: @file(up.txt) @contentType(text/csv)\ntwo: @file(up.txt|sub/other.json)'], script('req.setHeader("X-A", "1")')] },
  typed: { method: 'post', body: 'multipartForm', blocks: [['headers', 'content-type: multipart/mixed'], ['body:multipart-form', 'a: 1']] },
  missing: { method: 'post', body: 'multipartForm', blocks: [['body:multipart-form', 'a: @file(nope.txt)']] }
}, { files: { 'up.txt': 'uploaded', 'sub/other.json': '{"o": 1}' } });
requests('body-file', {
  file: { method: 'post', body: 'file', blocks: [['body:file', 'file: @file(up.txt) @contentType(text/plain)\n~file: @file(sub/other.json) @contentType(application/json)']] },
  second: { method: 'put', body: 'file', blocks: [['body:file', '~file: @file(up.txt) @contentType(text/plain)\nfile: @file(sub/other.json) @contentType(application/json)']] },
  missing: { method: 'post', body: 'file', blocks: [['body:file', 'file: @file(nope.txt)']] },
  none: { method: 'post', body: 'file' }
}, { files: { 'up.txt': 'uploaded', 'sub/other.json': '{"o": 1}' } });
requests('body-graphql', {
  plain: { method: 'post', type: 'graphql', body: 'graphql', blocks: [['body:graphql', 'query {\n  a(id: "{{id}}") { b }\n}'], ['vars:pre-request', 'id: 7']] },
  variables: { method: 'post', type: 'graphql', body: 'graphql', blocks: [['body:graphql', 'query Q($a: Int) { a(id: $a) }'], ['body:graphql:vars', '{ "a": {{id}} }'], ['vars:pre-request', 'id: 7']] },
  broken: { method: 'post', type: 'graphql', body: 'graphql', blocks: [['body:graphql', 'query { a }'], ['body:graphql:vars', '{ nope']] },
  get: { method: 'get', type: 'graphql', body: 'graphql', blocks: [['body:graphql', 'query { a }']] }
});
requests('url', {
  query: { url: `${HOST}/echo?a=1&b=x y&c={{v}}&d`, blocks: [['params:query', 'a: 1\nb: x y\nc: {{v}}\n~off: no'], ['vars:pre-request', 'v: é&=/']] },
  encoded: { url: `${HOST}/echo?a=x y&b=%20&c={{v}}`, blocks: [['settings', 'encodeUrl: true'], ['vars:pre-request', 'v: é&=/']] },
  raw: { url: `${HOST}/echo?a=x y&b=%20&c=[1]|"`, blocks: [['settings', 'encodeUrl: false']] },
  path: { url: `${HOST}/echo/:id/x/:id/:other?q=:id`, blocks: [['params:path', 'id: a b/{{v}}\nother: é'], ['vars:pre-request', 'v: 5']] },
  odata: { url: `${HOST}/echo/Things(:id)/Other(k=':k')`, blocks: [['params:path', 'id: 5\nk: v']] },
  fragment: { url: `${HOST}/echo?a=1#part` },
  bare: { url: 'localhost:48099/echo' },
  unknown: { url: `${HOST}/echo/{{missing}}` },
  invalid: { url: 'http://' },
  scheme: { url: 'ftp://localhost/x' },
  credentials: { url: 'http://user:pa%20ss@localhost:48099/echo' },
  unicode: { url: `${HOST}/écho/日本?x=😀` }
});
requests('headers', {
  many: { blocks: [['headers', 'X-One: 1\nx-one: 2\nX-Var: {{v}}\n~X-Off: no\naccept: text/html\nuser-agent: mine\nX-Empty: \nX-{{v}}: named\n"X-Quoted": q'], ['vars:pre-request', 'v: vee']] },
  collection: { blocks: [['headers', 'X-Shared: request']] },
  host: { blocks: [['headers', 'Host: other.example\nConnection: close\nContent-Length: 3']] },
  unicode: { blocks: [['headers', 'X-Text: é']] },
  invalid: { blocks: [['headers', 'X-Bad: 日本']] },
  spaces: { blocks: [['headers', '"X Name": a']] }
}, { files: { 'collection.bru': block('headers', 'X-Shared: collection\nX-Collection: yes\n~X-Off: 1').trimEnd() } });

// ------------------------------------------------------------------ responses
requests('response-types', {
  json: { url: json({ a: [1, { b: null }], big: 1.5e300, 10: 'x', 2: 'y' }) },
  'json-text': { url: reply({ headers: { 'Content-Type': 'text/plain' }, body: '{"b":1,"a":2}' }) },
  'json-broken': { url: reply({ headers: { 'Content-Type': 'application/json' }, body: '{"b":' }) },
  'json-bom': { url: reply({ headers: { 'Content-Type': 'application/json' }, body: '\ufeff{"b":1}' }) },
  number: { url: reply({ body: '12.50' }) }, string: { url: reply({ body: '"quoted"' }) }, empty: { url: reply() },
  html: { url: reply({ headers: { 'Content-Type': 'text/html' }, body: '<p>é</p>\n' }) },
  chunked: { url: reply({ chunked: 1, body: 'in several pieces' }) },
  binary: { url: reply({ headers: { 'Content-Type': 'image/png' }, b64: 'iVBORw0KGgr/AA==' }) },
  latin1: { url: reply({ headers: { 'Content-Type': 'text/plain; charset=ISO-8859-1' }, b64: '6Q==' }) },
  unknown: { url: reply({ headers: { 'Content-Type': 'text/plain; charset=nope' }, body: 'é' }) },
  gzip: { url: packed('gzip', zlib.gzipSync('{"packed":true}')) }, deflate: { url: packed('deflate', zlib.deflateSync('{"packed":true}')) },
  'deflate-raw': { url: packed('deflate', zlib.deflateRawSync('{"packed":true}')) }, brotli: { url: packed('br', zlib.brotliCompressSync('{"packed":true}')) },
  'gzip-broken': { url: packed('gzip', zlib.gzipSync('{"packed":true}').fill(0xff, 12, 20)) }, 'gzip-not': { url: packed('gzip', Buffer.from('plain text')) },
  'gzip-cut': { url: packed('gzip', zlib.gzipSync('{"packed":true}').subarray(0, 20)) }, 'gzip-empty': { url: packed('gzip', Buffer.alloc(0)) },
  'gzip-twice': { url: packed('gzip', Buffer.concat([zlib.gzipSync('{"packed":'), zlib.gzipSync('true}')])) }, 'gzip-more': { url: packed('gzip', Buffer.concat([zlib.gzipSync('{"packed":true}'), Buffer.from('more')])) },
  'deflate-cut': { url: packed('deflate', zlib.deflateSync('{"packed":true}').subarray(0, 12)) }, 'deflate-not': { url: packed('deflate', Buffer.from('plain text')) },
  'raw-cut': { url: packed('deflate', zlib.deflateRawSync('{"packed":true}').subarray(0, 12)) }, 'brotli-cut': { url: packed('br', zlib.brotliCompressSync('{"packed":true}').subarray(0, 12)) }, 'brotli-not': { url: packed('br', Buffer.from('plain text')) }, 'brotli-more': { url: packed('br', Buffer.concat([zlib.brotliCompressSync('{"packed":true}'), Buffer.from('more')])) },
  'gzip-padded': { url: packed('gzip', Buffer.concat([zlib.gzipSync('{"packed":true}'), Buffer.alloc(3)])) }, 'deflate-more': { url: packed('deflate', Buffer.concat([zlib.deflateSync('{"packed":true}'), Buffer.from('more')])) },
  'gzip-as-deflate': { url: packed('deflate', zlib.gzipSync('{"packed":true}')) }, 'deflate-as-gzip': { url: packed('gzip', zlib.deflateSync('{"packed":true}')) }, packing: { url: packed('zip', Buffer.from('x')) },
  duplicate: { url: reply({ headers: { 'X-A': ['1', '2'], 'Content-Type': ['text/plain', 'text/html'], 'Set-Cookie': ['a=1', 'b=2'] }, body: 'x' }) }
});
requests('response-status', {
  created: { url: reply({ status: 201, reason: 'Created' }) }, none: { url: reply({ status: 204, reason: 'No Content' }) },
  odd: { url: reply({ status: 299 }) }, missing: { url: reply({ status: 404, reason: 'Not Found', body: 'gone' }) },
  teapot: { url: reply({ status: 418, reason: '' }) }, broken: { url: reply({ status: 500, reason: 'Internal Server Error', headers: { 'Content-Type': 'application/json' }, body: '{"e":1}' }) },
  unmodified: { url: reply({ status: 304, reason: 'Not Modified' }) }
});
requests('errors', {
  refused: { url: 'http://localhost:1/' }, dropped: { url: `${HOST}/drop` },
  slow: { url: `${HOST}/wait?ms=400`, blocks: [['settings', 'timeout: 50']] }, patient: { url: `${HOST}/wait?ms=20`, blocks: [['settings', 'timeout: 5000']] },
  tested: { url: 'http://localhost:1/', blocks: [tests('test("never", () => {})'), ['assert', 'res.status: eq 200']] }
});
requests('redirects', {
  get: { url: reply({ status: 302, headers: { Location: '/echo?after=1' } }), blocks: [['headers', 'X-Kept: 1\nAuthorization: Bearer t']] },
  post302: { method: 'post', url: reply({ status: 302, headers: { Location: '/echo' } }), body: 'json', blocks: [['body:json', '{"a":1}']] },
  post303: { method: 'post', url: reply({ status: 303, headers: { Location: '/echo' } }), body: 'text', blocks: [['body:text', 'x']] },
  post307: { method: 'post', url: reply({ status: 307, headers: { Location: '/echo' } }), body: 'json', blocks: [['body:json', '{"a":1}']] },
  put301: { method: 'put', url: reply({ status: 301, headers: { Location: '/echo' } }), body: 'text', blocks: [['body:text', 'x']] },
  form307: { method: 'post', url: reply({ status: 307, headers: { Location: '/echo' } }), body: 'formUrlEncoded', blocks: [['body:form-urlencoded', 'a: b c']] },
  multipart307: { method: 'post', url: reply({ status: 307, headers: { Location: '/echo' } }), body: 'multipartForm', blocks: [['body:multipart-form', 'a: b']] },
  off: { url: reply({ status: 302, headers: { Location: '/echo' } }), blocks: [['settings', 'followRedirects: false']] },
  limited: { url: reply({ status: 302, headers: { Location: reply({ status: 302, headers: { Location: '/echo' } }) } }), blocks: [['settings', 'maxRedirects: 1']] },
  zero: { url: reply({ status: 302, headers: { Location: '/echo' } }), blocks: [['settings', 'maxRedirects: 0']] },
  script: { url: reply({ status: 302, headers: { Location: '/echo' } }), blocks: [script('req.setMaxRedirects(0)')] },
  'other-host': { url: reply({ status: 302, headers: { Location: 'http://127.0.0.1:48099/echo' } }), blocks: [['headers', 'Authorization: Bearer t\nCookie: own=1\nX-Kept: 1']] },
  forwarded: { url: reply({ status: 302, headers: { Location: 'http://127.0.0.1:48099/echo' } }), blocks: [['headers', 'Authorization: Bearer t'], ['settings', 'forwardAuthorizationHeader: true']] },
  nowhere: { url: reply({ status: 302, body: 'no location' }) },
  relative: { url: reply({ status: 301, headers: { Location: 'echo/é?x=a b' } }) }
});
requests('cookies', {
  '1-set': { url: reply({ headers: { 'Set-Cookie': ['a=1; Path=/', 'b=two; Path=/echo; HttpOnly', 'c=3; Path=/other', 'd=4; Domain=example.com', 'e=5; Max-Age=0', 'f=6; Secure', 'g=7; Expires=Wed, 21 Oct 2015 07:28:00 GMT', 'h=x=y'] } }) },
  '2-sent': {}, '3-merged': { blocks: [['headers', 'Cookie: a=own; z=26']] },
  '4-again': { url: reply({ headers: { 'Set-Cookie': 'a=9; Path=/' } }) }, '5-sent': {},
  '6-redirect': { url: reply({ status: 302, headers: { Location: '/echo', 'Set-Cookie': 'r=1; Path=/' } }) }, '7-host': { url: 'http://127.0.0.1:48099/echo' }
});
requests('cookies-off', { '1-set': { url: reply({ headers: { 'Set-Cookie': 'a=1; Path=/' } }) }, '2-sent': {} }, { args: ['run', '--disable-cookies'] });

// ------------------------------------------------------------------ authentication
const basic = ['auth:basic', 'username: us{{er}}\npassword: pä:ss'];
requests('auth-simple', {
  basic: { auth: 'basic', blocks: [basic, ['vars:pre-request', 'er: er']] },
  'basic-empty': { auth: 'basic', blocks: [['auth:basic', 'username: \npassword: ']] },
  bearer: { auth: 'bearer', blocks: [['auth:bearer', 'token: {{t}}'], ['vars:pre-request', 't: abc']] },
  'bearer-empty': { auth: 'bearer', blocks: [['auth:bearer', 'token: ']] },
  'bearer-own': { auth: 'bearer', blocks: [['headers', 'authorization: mine'], ['auth:bearer', 'token: abc']] },
  'key-header': { auth: 'apikey', blocks: [['auth:apikey', 'key: X-Key\nvalue: k 1\nplacement: header']] },
  'key-query': { auth: 'apikey', url: `${HOST}/echo?a=1`, blocks: [['auth:apikey', 'key: key\nvalue: k 1\nplacement: queryparams']] },
  wsse: { auth: 'wsse', blocks: [['auth:wsse', 'username: user\npassword: secret']] },
  none: { auth: 'none' }, missing: { auth: 'basic' }
});
requests('auth-digest', {
  auth: { auth: 'digest', url: `${HOST}/digest?q=1`, blocks: [['auth:digest', 'username: user\npassword: pass']] },
  post: { auth: 'digest', method: 'post', body: 'json', url: `${HOST}/digest`, blocks: [['auth:digest', 'username: user\npassword: pass'], ['body:json', '{"a":1}']] },
  sha: { auth: 'digest', url: `${HOST}/digest?challenge=${encodeURIComponent('Digest realm="r", nonce="n", algorithm=SHA-256, qop="auth"')}`, blocks: [['auth:digest', 'username: user\npassword: pass']] },
  bare: { auth: 'digest', url: `${HOST}/digest?challenge=${encodeURIComponent('Digest realm="r", nonce="n"')}`, blocks: [['auth:digest', 'username: user\npassword: pass']] },
  refused: { auth: 'digest', url: reply({ status: 401, headers: { 'WWW-Authenticate': 'Digest realm="r", nonce="n", qop="auth"' } }), blocks: [['auth:digest', 'username: user\npassword: pass']] },
  open: { auth: 'digest', blocks: [['auth:digest', 'username: user\npassword: pass']] },
  basic: { auth: 'digest', url: `${HOST}/digest?challenge=${encodeURIComponent('Basic realm="r"')}`, blocks: [['auth:digest', 'username: user\npassword: pass']] },
  'no-user': { auth: 'digest', url: `${HOST}/digest`, blocks: [['auth:digest', 'username: \npassword: pass']] },
  'no-nonce': { auth: 'digest', url: `${HOST}/digest?challenge=${encodeURIComponent('Digest realm="r"')}`, blocks: [['auth:digest', 'username: user\npassword: pass']] },
  unknown: { auth: 'digest', url: `${HOST}/digest?challenge=${encodeURIComponent('Digest realm="r", nonce="n", algorithm=WHAT')}`, blocks: [['auth:digest', 'username: user\npassword: pass']] }
});
requests('auth-ntlm', {
  ok: { auth: 'ntlm', url: `${HOST}/ntlm`, blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: PARITY']] },
  post: { auth: 'ntlm', method: 'post', body: 'text', url: `${HOST}/ntlm`, blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: '], ['body:text', 'x']] },
  open: { auth: 'ntlm', blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: ']] }
});
const aws = 'accessKeyId: AKID\nsecretAccessKey: SECRET\nsessionToken: {{session}}\nservice: execute-api\nregion: eu-west-1\nprofileName: ';
requests('auth-aws', {
  get: { auth: 'awsv4', url: `${HOST}/echo/a b?z=1&a=2&a=1`, blocks: [['auth:awsv4', aws], ['vars:pre-request', 'session: SESSION']] },
  post: { auth: 'awsv4', method: 'post', body: 'json', blocks: [['auth:awsv4', aws.replace('{{session}}', '')], ['body:json', '{"a":"é"}']] },
  s3: { auth: 'awsv4', method: 'put', body: 'text', url: `${HOST}/echo/a//b/%2F`, blocks: [['auth:awsv4', aws.replace('{{session}}', '').replace('execute-api', 's3')], ['body:text', 'x']] },
  incomplete: { auth: 'awsv4', blocks: [['auth:awsv4', 'accessKeyId: \nsecretAccessKey: \nsessionToken: \nservice: \nregion: \nprofileName: ']] },
  profile: { auth: 'awsv4', blocks: [['auth:awsv4', 'accessKeyId: \nsecretAccessKey: \nsessionToken: \nservice: execute-api\nregion: eu-west-1\nprofileName: parity']] },
  'profile-session': { auth: 'awsv4', blocks: [['auth:awsv4', `${aws}session`]] },
  'profile-missing': { auth: 'awsv4', blocks: [['auth:awsv4', `${aws}nope`]] },
  'profile-incomplete': { auth: 'awsv4', blocks: [['auth:awsv4', 'accessKeyId: \nsecretAccessKey: \nsessionToken: \nservice: \nregion: \nprofileName: half']] }
}, {
  files: { credentials: '[parity]\naws_access_key_id = AKIDPROFILE\naws_secret_access_key = MADEUP\n\n# with a session\n[session]\naws_access_key_id=AKIDSESSION\naws_secret_access_key=MADEUP2\naws_session_token=TOKEN\n[half]\naws_access_key_id = AKIDHALF\n', config: '[profile other]\nregion = eu-west-1\n' },
  env: { AWS_SHARED_CREDENTIALS_FILE: 'credentials', AWS_CONFIG_FILE: 'config' }
});
const edge = (nonce) => `access_token: akab-a\nclient_token: akab-c\nclient_secret: c2VjcmV0\n${nonce}base_url: ${HOST}\nheaders_to_sign: x-one,x-two\nmax_body_size: 131072`;
requests('auth-edgegrid', {
  get: { auth: 'akamaiEdgegrid', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['headers', 'X-One: 1']] },
  post: { auth: 'akamaiEdgegrid', method: 'post', body: 'json', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['body:json', '{"a":1}']] },
  generated: { auth: 'akamaiEdgegrid', blocks: [['auth:akamai-edgegrid', edge('')]] },
  'no-token': { auth: 'akamaiEdgegrid', blocks: [['auth:akamai-edgegrid', edge('').replace('akab-a', '')]] },
  'no-client': { auth: 'akamaiEdgegrid', blocks: [['auth:akamai-edgegrid', edge('').replace('akab-c', '')]] },
  'no-secret': { auth: 'akamaiEdgegrid', blocks: [['auth:akamai-edgegrid', edge('').replace('c2VjcmV0', '')]] },
  empty: { auth: 'akamaiEdgegrid', blocks: [['auth:akamai-edgegrid', 'access_token: \nclient_token: \nclient_secret: \nnonce: \ntimestamp: \nbase_url: \nheaders_to_sign: \nmax_body_size: ']] },
  'odd-size': { auth: 'akamaiEdgegrid', method: 'post', body: 'text', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('131072', '3')], ['body:text', 'longer than three']] }
});
const oauth1 = (o = {}) => ['auth:oauth1', Object.entries({ consumer_key: 'ck', consumer_secret: 'cs', access_token: 'at', token_secret: 'ts', callback_url: '', verifier: '', signature_method: 'HMAC-SHA1', private_key: '', timestamp: '1700000000', nonce: 'fixed', version: '1.0', realm: '', placement: 'header', include_body_hash: 'false', ...o }).map(([k, v]) => `${k}: ${v}`).join('\n')];
requests('auth-oauth1', {
  header: { auth: 'oauth1', url: `${HOST}/echo?b=2&a=x y`, blocks: [oauth1({ realm: 'here' })] },
  sha256: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'HMAC-SHA256', verifier: 'v', callback_url: 'http://example.com/cb' })] },
  sha512: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'HMAC-SHA512' })] },
  plaintext: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'PLAINTEXT', consumer_secret: 'c&s' })] },
  query: { auth: 'oauth1', url: `${HOST}/echo?a=1`, blocks: [oauth1({ placement: 'query' })] },
  body: { auth: 'oauth1', method: 'post', body: 'formUrlEncoded', blocks: [oauth1({ placement: 'body' }), ['body:form-urlencoded', 'x: 1\ny: a b']] },
  'body-json': { auth: 'oauth1', method: 'post', body: 'json', blocks: [oauth1({ placement: 'body' }), ['body:json', '{"a":1}']] },
  hash: { auth: 'oauth1', method: 'post', body: 'json', blocks: [oauth1({ include_body_hash: 'true' }), ['body:json', '{"a":1}']] },
  generated: { auth: 'oauth1', blocks: [oauth1({ timestamp: '', nonce: '', signature_method: 'PLAINTEXT' })] },
  rsa: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'RSA-SHA1', private_key: 'not a key' })] },
  minimal: { auth: 'oauth1', blocks: [oauth1({ access_token: '', token_secret: '' })] },
  'rsa-no-key': { auth: 'oauth1', blocks: [oauth1({ signature_method: 'RSA-SHA256' })] },
  'rsa-file': { auth: 'oauth1', blocks: [oauth1({ signature_method: 'RSA-SHA512', private_key: '@file(none.pem)' })] },
  unknown: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'HMAC-MD5' })] },
  'no-consumer': { auth: 'oauth1', blocks: [oauth1({ consumer_key: '', consumer_secret: '' })] }
});
const oauth2 = (o = {}) => ['auth:oauth2', Object.entries({ grant_type: 'client_credentials', access_token_url: `${HOST}/token`, refresh_token_url: '', client_id: 'id{{x}}', client_secret: 's&cret', scope: 'a b', credentials_placement: 'body', credentials_id: 'credentials', token_placement: 'header', token_header_prefix: 'Bearer', auto_fetch_token: 'true', auto_refresh_token: 'false', ...o }).map(([k, v]) => `${k}: ${v}`).join('\n')];
const password = { grant_type: 'password', username: 'user', password: 'p ä' };
requests('auth-oauth2', {
  client: { auth: 'oauth2', blocks: [oauth2(), ['vars:pre-request', 'x: 1']] },
  'client-basic': { auth: 'oauth2', blocks: [oauth2({ credentials_placement: 'basic_auth_header', scope: '' })] },
  password: { auth: 'oauth2', blocks: [oauth2(password)] },
  'password-basic': { auth: 'oauth2', blocks: [oauth2({ ...password, credentials_placement: 'basic_auth_header' })] },
  query: { auth: 'oauth2', url: `${HOST}/echo?a=1`, blocks: [oauth2({ token_placement: 'url', token_query_key: 'tok' })] },
  prefix: { auth: 'oauth2', blocks: [oauth2({ token_header_prefix: 'Token' })] },
  'no-prefix': { auth: 'oauth2', blocks: [oauth2({ token_header_prefix: '' })] },
  extra: { auth: 'oauth2', blocks: [oauth2(), ['auth:oauth2:additional_params:access_token_req:headers', 'X-Extra: 1\n~X-Off: 1'], ['auth:oauth2:additional_params:access_token_req:queryparams', 'q: a b'], ['auth:oauth2:additional_params:access_token_req:body', 'audience: me']] },
  code: { auth: 'oauth2', blocks: [oauth2({ grant_type: 'authorization_code', callback_url: 'http://localhost/cb', authorization_url: `${HOST}/authorize`, state: '', pkce: 'false' })] },
  implicit: { auth: 'oauth2', blocks: [oauth2({ grant_type: 'implicit', callback_url: 'http://localhost/cb', authorization_url: `${HOST}/authorize`, state: '' })] },
  failing: { auth: 'oauth2', blocks: [oauth2({ access_token_url: reply({ status: 400, headers: { 'Content-Type': 'application/json' }, body: '{"error":"invalid_client"}' }) })] },
  refused: { auth: 'oauth2', blocks: [oauth2({ access_token_url: 'http://localhost:1/' })] },
  'no-url': { auth: 'oauth2', blocks: [oauth2({ access_token_url: '' })] },
  'no-client': { auth: 'oauth2', blocks: [oauth2({ client_id: '' })] },
  'no-user': { auth: 'oauth2', blocks: [oauth2({ ...password, username: '' })] },
  'no-password': { auth: 'oauth2', blocks: [oauth2({ ...password, password: '' })] }, 'no-password-client': { auth: 'oauth2', blocks: [oauth2({ ...password, client_id: '' })] },
  'bad-url': { auth: 'oauth2', blocks: [oauth2({ access_token_url: 'not a url' }), ['auth:oauth2:additional_params:access_token_req:queryparams', 'q: 1']] },
  'bad-target': { auth: 'oauth2', url: '{{nowhere}}/x', blocks: [oauth2({ token_placement: 'url', token_query_key: 'tok' })] },
  'no-token': { auth: 'oauth2', blocks: [oauth2({ access_token_url: `${HOST}/token?reply=${encodeURIComponent('{"token":"x"}')}` })] },
  'text-token': { auth: 'oauth2', blocks: [oauth2({ access_token_url: reply({ body: 'hello' }) })] },
  'id-token': { auth: 'oauth2', blocks: [oauth2({ token_source: 'id_token', access_token_url: `${HOST}/token?reply=${encodeURIComponent('{"access_token":"a","id_token":"ID"}')}` })] },
  form: { auth: 'oauth2', blocks: [oauth2({ access_token_url: reply({ headers: { 'Content-Type': 'application/x-www-form-urlencoded' }, body: 'access_token=abc&token_type=bearer' }) })] },
  manual: { auth: 'oauth2', blocks: [oauth2({ auto_fetch_token: 'false' })] }
});
requests('auth-oauth2-reuse', {
  '1': { auth: 'oauth2', blocks: [oauth2({ access_token_url: `${HOST}/token?reply=${encodeURIComponent('{"access_token":"TOKEN","refresh_token":"r1","expires_in":0,"id_token":"i"}')}`, auto_refresh_token: 'true', refresh_token_url: `${HOST}/token?again=1` }), after('console.log(Object.keys(bru.getOauth2CredentialVar ? { ok: bru.getOauth2CredentialVar("$oauth2.credentials.id_token") } : {}), bru.getOauth2CredentialVar?.("$oauth2.credentials.id_token"))')] },
  '2': { auth: 'oauth2', blocks: [oauth2({ access_token_url: `${HOST}/token?reply=${encodeURIComponent('{"access_token":"TOKEN","refresh_token":"r1","expires_in":0,"id_token":"i"}')}`, auto_refresh_token: 'true', refresh_token_url: `${HOST}/token?again=1` })] },
  '3': { url: `${HOST}/echo?t={{$oauth2.credentials.id_token}}` }
});
add('auth-inherit', {
  'collection.bru': `${block('auth', 'mode: basic')}\n${block('auth:basic', 'username: coll\npassword: c')}`,
  'a.bru': bru('a', { auth: 'inherit' }), 'none.bru': bru('none'),
  'f/folder.bru': `${block('meta', 'name: f')}\n${block('auth', 'mode: bearer')}\n${block('auth:bearer', 'token: folder')}`, 'f/a.bru': bru('fa', { auth: 'inherit' }),
  'f/g/folder.bru': `${block('meta', 'name: g')}\n${block('auth', 'mode: inherit')}`, 'f/g/a.bru': bru('fga', { auth: 'inherit' }),
  'h/folder.bru': `${block('meta', 'name: h')}\n${block('auth', 'mode: none')}`, 'h/a.bru': bru('ha', { auth: 'inherit' }),
  'k/folder.bru': `${block('meta', 'name: k')}\n${block('auth', 'mode: apikey')}\n${block('auth:apikey', 'key: K\nvalue: v\nplacement: queryparams')}`, 'k/a.bru': bru('ka', { auth: 'inherit' }),
  'o/folder.bru': `${block('meta', 'name: o')}\n${block('auth', 'mode: oauth2')}\n${block(...oauth2())}`, 'o/a.bru': bru('oa', { auth: 'inherit' })
});

const keyed = { 'collection.bru': `${block('auth', 'mode: apikey')}\n${block('auth:apikey', 'key: key\nvalue: v w\nplacement: queryparams')}` };
requests('auth-inherit-key', { plain: { auth: 'inherit', url: `${HOST}/echo?a=1` }, variable: { auth: 'inherit', url: '{{host}}/echo?a=1' }, relative: { auth: 'inherit', url: 'echo' }, own: { auth: 'none' } }, { files: keyed, args: ['run', '--env-var', `host=${HOST}`] });

// ------------------------------------------------------------------ variables
const show = (names) => `${HOST}/echo?${names.map((n) => `${n}={{${n}}}`).join('&')}`;
add('vars-precedence', {
  'environments/Test.bru': env('a: env\nb: env\nc: env\nd: env\ne: env\nf: env'),
  'collection.bru': block('vars:pre-request', 'a: collection\nb: collection\nc: collection\nd: collection\n~e: collection'),
  'f/folder.bru': `${block('meta', 'name: f')}\n${block('vars:pre-request', 'b: folder\nc: folder\nd: folder')}`,
  'f/a.bru': bru('a', { url: show(['a', 'b', 'c', 'd', 'e', 'f', 'g']), blocks: [['vars:pre-request', 'c: request\nd: request\n@local: x'], script('bru.setVar("d", "runtime"); console.log(["a","b","c","d","e","f","g"].map((n) => [bru.getVar(n), bru.getEnvVar(n), bru.getCollectionVar(n), bru.getFolderVar(n), bru.getRequestVar(n)].join()).join("|"))')] })
}, ['run', '-r', '--env', 'Test', '--env-var', 'f=override', '--env-var', 'g=a=b']);
requests('vars-values', {
  nested: { url: show(['a']), blocks: [['vars:pre-request', 'a: <{{b}}>\nb: [{{c}}]\nc: sea']] },
  loop: { url: show(['a']), blocks: [['vars:pre-request', 'a: {{b}}\nb: {{a}}']] },
  paths: { method: 'post', body: 'text', blocks: [['body:text', '{{o}} {{o.k}} {{o.l[1]}} {{o.l.0.m}} {{o.none}} {{n}} {{t}} {{z}} {{ o.k }} {{}} {{o k}}'], script('bru.setVar("o", { k: "v", l: [{ m: 1 }, "two"] }); bru.setVar("n", 1.5); bru.setVar("t", true); bru.setVar("z", null)')] },
  dynamic: { method: 'post', body: 'text', blocks: [['body:text', '{{$randomNothing}} {{$notAThing}} {{process.env.PARITY}} {{process.env.NOPE}}']] },
  after: { url: json({ a: { b: [10, 20] }, s: 'text' }), blocks: [['vars:post-response', 'whole: res.body\nlast: res.body.a.b[1]\nstat: res.status\nhead: res.headers["content-type"]\ncalc: res.body.a.b.length + 1\nquery: $res.body.s\nbad: res.body.nope\n~off: 1\nfn: res("a.b[0]")'], after('console.log(["whole","last","stat","head","calc","query","bad","off","fn"].map((n) => JSON.stringify(bru.getVar(n))).join(" "))')] },
  used: { url: show(['last', 'stat', 'calc']) },
  prompt: { url: `${HOST}/echo?x={{?Ask me}}` }
}, { env: { PARITY: 'from the environment' } });
add('vars-typed', {
  'environments/Test.bru': env('@number\nn: 12\n@boolean\nb: true\n@object\no: {"k": [1]}\n@number\nbad: abc'),
  'a.bru': bru('a', { method: 'post', body: 'json', blocks: [['body:json', '{ "n": {{n}}, "b": {{b}}, "s": "{{n}}", "o": {{o}} }'], ['vars:pre-request', '@number\nx: 1.50\ny: 2'], script('console.log(bru.getEnvVar("n"), bru.getEnvVar("b"), bru.getEnvVar("o"), bru.getEnvVar("bad"), bru.getRequestVar("x"), bru.getRequestVar("y"))')] })
}, ['run', '--env', 'Test']);
add('vars-dotenv', { '.env': 'ONE=1\nTWO="two words" # note\nEXPORTED=\n', 'environments/Test.bru': env('v: {{process.env.ONE}}-{{process.env.TWO}}'), 'a.bru': bru('a', { url: show(['v', 'process.env.TWO', 'process.env.THREE']), blocks: [script('console.log(bru.getProcessEnv("ONE"), bru.getProcessEnv("THREE"), bru.getProcessEnv("NONE"))')] }) }, ['run', '--env', 'Test'], { env: { THREE: 'three' } });
add('vars-secret', { 'environments/Test.bru': env('a: 1', 'vars:secret [\n  token\n]\n'), 'a.bru': bru('a', { url: show(['a', 'token']) }) }, ['run', '--env', 'Test']);
add('vars-secret-given', { 'environments/Test.bru': env('a: 1', 'vars:secret [\n  token\n]\n'), 'a.bru': bru('a', { url: show(['a', 'token']) }) }, ['run', '--env', 'Test', '--env-var', 'token=t']);
add('env-file-bru', { 'environments/e.bru': env('a: file'), 'a.bru': bru('a', { url: show(['a']), blocks: [script('console.log(bru.getEnvName(), bru.getAllEnvVars())')] }) }, ['run', '--env-file', 'environments/e.bru']);
add('env-file-json', { 'e.json': JSON.stringify({ name: 'From JSON', variables: [{ name: 'a', value: 'json', enabled: true, type: 'text' }, { name: 'b', value: 'off', enabled: false }] }), 'a.bru': bru('a', { url: show(['a', 'b']), blocks: [script('console.log(bru.getEnvName(), bru.getAllEnvVars())')] }) }, ['run', '--env-file', 'e.json']);
add('env-and-env-file', { 'environments/e.bru': env('a: file'), 'environments/Test.bru': env('a: env\nb: env'), 'a.bru': bru('a', { url: show(['a', 'b']), blocks: [script('console.log(bru.getEnvName())')] }) }, ['run', '--env', 'Test', '--env-file', 'environments/e.bru']);
add('env-color', { 'environments/Test.bru': `${env('a: 1\n~b: 2')}color: #ff0000\n`, 'a.bru': bru('a', { url: show(['a', 'b']) }) }, ['run', '--env', 'Test']);

// ------------------------------------------------------------------ saved variables
const settled = (name) => bru(name, { url: show(['a', 'b', 'token']), blocks: [script('console.log(bru.getEnvName(), bru.getAllEnvVars())')] });
const preset = (defaultEnvironment) => ({ 'bruno.json': config({ presets: { defaultEnvironment } }), 'a.bru': settled('a') });
add('env-default', { ...preset('Test'), 'environments/Test.bru': env('a: 1') });
add('env-default-unused', { ...preset('Test'), 'environments/Test.bru': env('a: 1'), 'environments/Other.bru': env('b: 2') }, ['run', '--env', 'Other']);
add('env-default-unused-file', { ...preset('Test'), 'environments/Test.bru': env('a: 1'), 'other.bru': env('b: 2') }, ['run', 'a.bru', '--env-file', 'other.bru']);
add('env-default-missing', preset('Nope'));
add('env-default-unsafe', { ...preset('../Test'), 'Test.bru': env('a: 1') }, ['run', 'a.bru']);
add('env-default-broken', { ...preset('Test'), 'environments/Test.bru': 'vars {' });
add('env-default-extends', { ...preset('Test'), 'environments/Test.bru': `${env('b: 2')}extends: Base\n`, 'environments/Base.bru': env('a: 1\nb: 1') });
add('env-broken', { 'environments/Test.bru': 'vars {', 'a.bru': bru('a') }, ['run', '--env', 'Test']);
const family = {
  'environments/Root.bru': `${env('a: root\nb: root\nc: root\n~off: root', 'vars:secret [\n  token\n]\n')}`,
  'environments/Base.bru': `${env('b: base\n~c: base\nd: {{a}}')}extends: Root\n`,
  'environments/Test.bru': `${env('c: own\n~d: own\ne: own')}extends: Base\n`,
  'a.bru': bru('a', { url: show(['a', 'b', 'c', 'd', 'e', 'off', 'token']), blocks: [script('console.log(bru.getEnvName(), bru.getAllEnvVars())'), after('bru.setEnvVar("a", "changed"); bru.setEnvVar("e", "changed"); bru.setEnvVar("new", "added"); bru.deleteEnvVar("b"); bru.deleteEnvVar("c")')] })
};
add('env-extends', family, ['run', '--env', 'Test']);
add('env-extends-override', family, ['run', '--env', 'Test', '--env-var', 'a=given', '--env-var', 'c=given']);
add('env-extends-same', { ...family, 'a.bru': bru('a', { blocks: [after('bru.setEnvVar("a", "root"); bru.setEnvVar("c", "own")')] }) }, ['run', '--env', 'Test']);
add('env-extends-by-file', family, ['run', '--env-file', 'environments/Test.bru']);
add('env-extends-with-file', { ...family, 'other.bru': env('a: file\nz: file') }, ['run', 'a.bru', '--env', 'Test', '--env-file', 'other.bru']);
add('env-extends-missing', { ...family, 'environments/Root.bru': undefined }, ['run', '--env', 'Test']);
add('env-extends-loop', { ...family, 'environments/Root.bru': `${env('a: root')}extends: Test\n` }, ['run', '--env', 'Test']);
add('env-extends-itself', { ...family, 'environments/Test.bru': `${env('c: own')}extends: Test\n` }, ['run', '--env', 'Test']);
add('env-extends-list', { ...family, 'environments/Test.bru': `${env('c: own')}extends [\n  Base,\n  Root\n]\n` }, ['run', '--env', 'Test']);
add('env-extends-broken', { ...family, 'environments/Base.bru': 'vars {' }, ['run', '--env', 'Test']);
const saving = (code) => ({ 'environments/Test.bru': env('a: 1\n~off: 2\nkeep: {{x}}', 'vars:secret [\n  token\n]\n'), 'a.bru': bru('a', { blocks: [after(code)] }) });
add('persist-env', saving('bru.setEnvVar("a", "changed"); bru.setEnvVar("new", 5); bru.setEnvVar("o", { k: 1 }); bru.deleteEnvVar("keep")'), ['run', '--env', 'Test']);
add('persist-env-secret', saving('bru.setEnvVar("token", "do not save"); bru.setEnvVar("a", "x")'), ['run', '--env', 'Test']);
add('persist-env-same', saving('bru.setEnvVar("a", "1")'), ['run', '--env', 'Test']);
add('persist-env-override', saving('bru.setEnvVar("b", "y")'), ['run', '--env', 'Test', '--env-var', 'a=9']);
add('persist-env-all', saving('bru.deleteAllEnvVars()'), ['run', '--env', 'Test']);
add('persist-env-json', { 'e.json': JSON.stringify({ name: 'J', variables: [{ name: 'a', value: 'json', enabled: true, type: 'text', secret: false }] }, null, 2), 'a.bru': bru('a', { blocks: [after('bru.setEnvVar("a", "x"); bru.setEnvVar("b", "y")')] }) }, ['run', '--env-file', 'e.json']);
add('persist-env-yml', { 'e.yml': 'name: Y\ncolor: red\nvariables:\n  - name: a\n    value: one\n  - name: off\n    value: two\n    disabled: true\n  - secret: true\n    name: token\n    description: from the vault\n  - name: count\n    value:\n      type: number\n      data: "3"\nexternalSecrets:\n  type: vault\n  variables:\n    - name: remote\n      path: a/b\n', 'a.bru': bru('a', { url: show(['a', 'off']), blocks: [after('bru.setEnvVar("a", "yes: no"); bru.setEnvVar("b", "multi\\nline"); bru.setEnvVar("n", 5)')] }) }, ['run', '--env-file', 'e.yml']);
add('persist-collection', { 'collection.bru': `${block('meta', 'name: parity')}\n${block('vars:pre-request', 'a: 1\n~off: 2')}\n${block('docs', 'text')}`, 'a.bru': bru('a', { blocks: [after('bru.setCollectionVar("a", "changed"); bru.setCollectionVar("b", "new"); console.log(bru.getAllCollectionVars(), bru.hasCollectionVar("b"))')] }) });
add('persist-collection-new', { 'a.bru': bru('a', { blocks: [after('bru.setCollectionVar("b", "new")')] }) });

// ------------------------------------------------------------------ workspaces and global environments
const workspace = {
  'bruno.json': null,
  'workspace.yml': 'opencollection: 1.0.0\ninfo:\n  name: "W"\n  type: workspace\ncollections:\n  - name: "c"\n    path: "c"\n',
  'environments/Global.yml': 'name: Global\nvariables:\n  - name: g\n    value: global\n  - name: shared\n    value: global\n  - name: off\n    value: x\n    disabled: true\n',
  'c/bruno.json': config(),
  'c/environments/Test.bru': env('shared: env')
};
const globalUse = bru('a', { at: 1, url: show(['g', 'shared', 'off', 'extra']), blocks: [script('console.log(bru.getGlobalEnvName(), bru.getGlobalEnvVar("g"), bru.getAllGlobalEnvVars())'), after('bru.setGlobalEnvVar("g", "changed"); bru.setGlobalEnvVar("h", "new")')] });
const nested = (name, args) => cases.push({ name, args: ['run', 'c/a.bru', ...args], files: { ...workspace, 'bruno.json': undefined, 'c/a.bru': globalUse } });
nested('global-run-from-workspace', ['--global-env', 'Global']);
cases.push({ name: 'global-workspace-path', args: ['run', '--global-env', 'Global', '--global-env-var', 'extra=1', '--workspace-path', 'w', ...out], files: { 'bruno.json': config(), 'a.bru': globalUse, 'w/workspace.yml': workspace['workspace.yml'], 'w/environments/Global.yml': workspace['environments/Global.yml'], 'environments/Test.bru': env('shared: env') } });
cases.push({ name: 'global-with-env', args: ['run', '--env', 'Test', '--global-env', 'Global', '--workspace-path', 'w', ...out], files: { 'bruno.json': config(), 'a.bru': globalUse, 'w/workspace.yml': workspace['workspace.yml'], 'w/environments/Global.yml': workspace['environments/Global.yml'], 'environments/Test.bru': env('shared: env') } });
cases.push({ name: 'global-missing', args: ['run', '--global-env', 'Nope', '--workspace-path', 'w', ...out], files: { 'bruno.json': config(), 'a.bru': globalUse, 'w/workspace.yml': workspace['workspace.yml'], 'w/environments/Global.yml': workspace['environments/Global.yml'] } });

// ------------------------------------------------------------------ assertions
const sample = json({ n: 5, s: 'text', t: true, f: false, z: null, l: [1, 2, 3], o: { k: 'v' }, e: '', el: [], eo: {}, j: '{"a":1}', d: '12' });
const operators = ['res.body.n: eq 5', 'res.body.n: neq 5', 'res.body.n: gt 4', 'res.body.n: gte 5', 'res.body.n: lt 4', 'res.body.n: lte 5', 'res.body.n: in 1,5', 'res.body.n: in [1, 5]', 'res.body.s: notIn a,b', 'res.body.s: contains ex', 'res.body.s: notContains ex', 'res.body.l: length 3', 'res.body.s: length 3', 'res.body.s: matches ^t.*t$', 'res.body.s: matches /TEXT/i', 'res.body.s: notMatches x', 'res.body.s: startsWith te', 'res.body.s: endsWith te', 'res.body.n: between 1,6', 'res.body.n: between 6,9', 'res.body.e: isEmpty', 'res.body.s: isEmpty', 'res.body.el: isEmpty', 'res.body.eo: isNotEmpty', 'res.body.z: isNull', 'res.body.s: isNull', 'res.body.none: isUndefined', 'res.body.n: isUndefined', 'res.body.n: isDefined', 'res.body.t: isTruthy', 'res.body.f: isTruthy', 'res.body.f: isFalsy', 'res.body.o: isJson', 'res.body.j: isJson', 'res.body.n: isNumber', 'res.body.d: isNumber', 'res.body.s: isString', 'res.body.t: isBoolean', 'res.body.l: isArray', 'res.body.o: isArray', '~res.body.n: eq 1', 'res.status: 200', 'res.status: nonsense 200', 'res.body.s: eq "text"', "res.body.s: eq 'text'", 'res.body.t: eq true', 'res.body.z: eq null', 'res.body.none: eq undefined', 'res.body.n: eq {{five}}', 'res.body.x.y: eq 1', 'res.body.o: eq v', 'res("l[1]"): eq 2', 'res.headers["content-type"]: eq application/json', 'req.method: eq GET', 'bru.getVar("five"): eq 5', 'res.responseTime: lt 5000', 'res.body.l[0] + 1: eq 2', 'res.body.l.map(x => x * 2): contains 4'];
requests('assertions', { all: { url: sample, blocks: [['vars:pre-request', 'five: 5'], script('bru.setVar("five", 5)'), ['assert', operators.join('\n')]] } });

// ------------------------------------------------------------------ scripts
const phases = (who) => [['script:pre-request', `console.log("${who} before", req.getHeader("x-by")); req.setHeader("X-By", "${who}")`], ['script:post-response', `console.log("${who} after", res.getStatus())`], ['tests', `test("${who}", () => expect(res.status).to.equal(200)); console.log("${who} tests")`]].map((b) => block(...b)).join('\n');
for (const order of ['sandwich', 'sequential', undefined]) {
  add(`script-order-${order ?? 'default'}`, {
    'bruno.json': config(order ? { scripts: { flow: order } } : {}), 'collection.bru': phases('collection'),
    'f/folder.bru': `${block('meta', 'name: f')}\n${phases('folder')}`, 'f/g/folder.bru': `${block('meta', 'name: g')}\n${phases('inner')}`,
    'f/g/a.bru': `${bru('a')}\n${phases('request')}`
  }, ['run', '-r']);
}
requests('script-console', {
  values: { blocks: [script(`console.log("s", 1, -0, 1.5, 1e21, NaN, true, null, undefined);
console.log({ a: 1, b: { c: { d: { e: 1 } } }, "k-1": [1, "two", null, undefined] }, [], {}, [[1, [2, [3, [4]]]]]);
console.log("%s is %d and %j %o %%", "x", 5, { a: 1 }, [1]);
console.info("info"); console.warn("warn"); console.error("error"); console.debug("debug");
console.log(new Date(0), /re/gi, new Error("boom").message, () => 1, function named() {}, Symbol("s"));
console.log(new Map([["a", 1]]), new Set([1, 2]), 10n, "multi\\nline", ["it's", 'say "hi"', \`tick\`]);
console.log(); console.log("");
console.log({ long: "x".repeat(90), list: Array.from({ length: 30 }, (_, i) => i) });
console.log(Array.from({ length: 101 }, (_, i) => i));`)] }
});
requests('script-req', {
  read: { method: 'post', url: `${HOST}/echo/:id?a=1&b=x y`, body: 'json', auth: 'basic', tags: ['t1', 't2'], blocks: [['params:path', 'id: 5'], ['headers', 'X-One: 1'], basic, ['body:json', '{"a": 1}'], script(`for (const f of ["getUrl","getHost","getPath","getQueryString","getMethod","getAuthMode","getHeaders","getBody","getTimeout","getExecutionMode","getName","getPathParams","getTags"]) console.log(f, req[f]());
console.log(req.getHeader("x-one"), req.getHeader("X-ONE"), req.getHeader("nope"), req.getBody({ raw: true }), typeof req.getBody());
console.log(req.url, req.method, req.headers, req.body, req.timeout, req.name, req.tags, req.pathParams);`)] },
  change: { method: 'post', body: 'json', blocks: [['body:json', '{"a": 1}'], script(`req.setUrl("${HOST}/echo?changed=1"); req.setMethod("PUT"); req.setHeaders({ "X-A": "1", "Content-Type": "application/json" }); req.setHeader("x-a", "2"); req.setBody({ b: [1, 2] }); req.setTimeout(3000); req.deleteHeader("nothing");`)] },
  'change-fields': { blocks: [script(`req.url = "${HOST}/echo?field=1"; req.method = "POST"; req.headers = { "X-F": "1" }; req.body = "text"; req.timeout = 100;`)] },
  'delete-headers': { blocks: [['headers', 'X-A: 1\nX-B: 2\nX-C: 3'], script('req.deleteHeaders(["x-a", "X-B"]); req.deleteHeader("User-Agent"); req.deleteHeader("accept")')] },
  'body-raw': { method: 'post', body: 'json', blocks: [['body:json', '{"a": 1}'], script('req.setBody("{\\"raw\\":true}", { raw: true })')] },
  'body-types': { method: 'post', body: 'text', blocks: [['body:text', 'x'], script('req.setBody(12)')] },
  'timeout-text': { blocks: [script('req.setTimeout("x")')] }, 'timeout-digits': { blocks: [script('req.setTimeout("5000ms")')] },
  'body-null': { method: 'post', body: 'json', blocks: [['body:json', '{"a":1}'], script('req.setBody(null)')] },
  'form-body': { method: 'post', body: 'formUrlEncoded', blocks: [['body:form-urlencoded', 'a: 1\nb: 2'], script('console.log(req.getBody()); req.setBody([{ name: "c", value: "3" }])')] },
  'keep-text': { url: json({ a: 1 }), blocks: [script('req.disableParsingResponseJson()'), after('console.log(typeof res.getBody(), res.getBody())')] },
  'list-api': { blocks: [['headers', 'X-A: 1\nX-B: 2'], script(`const l = req.headerList; if (l) { for (const f of ["count", "all", "toObject"]) console.log(f, typeof l[f] === "function" ? l[f]() : typeof l[f]); l.add({ key: "X-C", value: "3" }); l.remove("X-A"); console.log(l.get("x-b"), l.has("X-C")); }`)] },
  variables: { blocks: [script('req.setHeader("X-V", "{{later}}"); req.setUrl(req.getUrl() + "?v={{later}}"); bru.setVar("later", "now")')] }
});
requests('script-res', {
  read: { url: reply({ status: 201, reason: 'Made', headers: { 'X-One': '1', 'Content-Type': 'application/json' }, body: '{"a":{"b":[{"c":1},{"c":2}]},"s":"é"}' }), blocks: [after(`for (const f of ["getStatus","getStatusText","getHeaders","getBody","getUrl","getSize","getDataBuffer"]) console.log(f, res[f]());
console.log(res.getHeader("x-one"), res.getHeader("X-One"), typeof res.getResponseTime(), Object.keys(res), res.status, res.statusText, res.headers, res.body, res.url);
console.log(res("a.b[0].c"), res("a..c"), res("a.b[?].c", (i) => i.c > 1), res("nope.x"), res("a.b.c"), res("s"));`), tests('test("status", () => { expect(res.getStatus()).to.equal(201); expect(res.body).to.have.property("a"); })')] },
  change: { url: json({ a: 1 }), blocks: [after('res.setBody({ changed: true }); console.log(res.getBody(), res.body)'), tests('test("changed", () => expect(res.getBody()).to.deep.equal({ changed: true }))'), ['assert', 'res.body.changed: eq true']] },
  'change-text': { url: json({ a: 1 }), blocks: [after('res.setBody("now text")')] }
});
requests('script-bru', {
  '1-variables': { blocks: [script(`bru.setVar("a", 1); bru.setVar("b-1", { x: [1] }); bru.setVar("c.d", "dot");
console.log(bru.hasVar("a"), bru.hasVar("z"), bru.getVar("a"), bru.getVar("z"), bru.getVar("b-1"), bru.getAllVars());
for (const bad of ["", "a b", undefined, "a{"]) { try { bru.setVar(bad, 1); console.log("ok", bad) } catch (e) { console.log(e.message) } }
bru.deleteVar("a"); console.log(bru.getAllVars()); bru.setVar("kept", "yes");
console.log(bru.interpolate("{{kept}} {{b-1.x[0]}} {{none}}"), bru.interpolate({ a: "{{kept}}" }), bru.interpolate(5));
console.log(bru.cwd(), bru.getEnvName(), bru.getGlobalEnvName(), bru.getCollectionName(), bru.isSafeMode(), bru.getProcessEnv("PARITY"));
for (const f of ["hasEnvVar", "getEnvVar", "getGlobalEnvVar", "getCollectionVar", "getFolderVar", "getRequestVar"]) console.log(f, bru[f]("nope"));`)] },
  '2-kept': { url: show(['kept', 'a']), blocks: [script('const t = Date.now(); await bru.sleep(30); console.log(Date.now() - t >= 25); bru.deleteAllVars(); console.log(bru.getAllVars())')] },
  '3-env': { blocks: [script('for (const f of [() => bru.setEnvVar("", 1), () => bru.setEnvVar("a b", 1), () => bru.setEnvVar("x", 1), () => bru.setGlobalEnvVar("x", 1), () => bru.setCollectionVar("bad name", 1)]) { try { console.log(f()) } catch (e) { console.log(e.message) } } console.log(bru.getEnvVar("x"), bru.getGlobalEnvVar("x"), bru.getAllEnvVars())')] },
  '4-cookies': { blocks: [script(`const jar = bru.cookies.jar(); await jar.setCookie("${HOST}", "one", "1"); await jar.setCookie("${HOST}", { key: "two", value: "2", path: "/echo", httpOnly: true });
await jar.setCookies("${HOST}", [{ name: "three", value: "3" }, { key: "gone", value: "4" }]); await jar.deleteCookie("${HOST}", "gone");
const strip = (c) => c && Object.fromEntries(Object.entries(c).filter(([k]) => !["creation", "lastAccessed"].includes(k)));
console.log(strip(await jar.getCookie("${HOST}", "one")), await jar.getCookie("${HOST}", "none"), (await jar.getCookies("${HOST}/echo")).map((c) => c.key), await jar.hasCookie("${HOST}", "three"));
for (const f of [() => jar.setCookie("", "a", "b"), () => jar.setCookie("${HOST}", "", "b"), () => jar.setCookies("${HOST}", {}), () => jar.getCookies("not a url"), () => jar.getCookie("", "a")]) { try { console.log(await f()) } catch (e) { console.log(e.message) } }`)] },
  '5-send': { blocks: [script(`const r = await bru.sendRequest({ url: "${HOST}/echo?sent=1", method: "POST", headers: { "X-S": "1" }, data: { a: 1 } }); console.log(r.status, r.statusText, r.data, Object.keys(r));
const t = await bru.sendRequest("${HOST}/reply?body=short"); console.log(t.data, t.headers);
await bru.sendRequest({ url: "${HOST}/reply?status=404&body=x" }).catch((e) => console.log(e.message, e.status ?? null, e.response?.status ?? null));
await bru.sendRequest({ url: "http://localhost:1/" }).catch((e) => console.log(e.message, e.code));
await bru.sendRequest({ url: "${HOST}/reply?body=cb" }, (err, res) => console.log(err, res.data));`)] }
}, { env: { PARITY: 'yes' } });
requests('script-errors', {
  before: { blocks: [script('const a = 1;\n\nnope.call();\n'), tests('test("runs?", () => {})')] },
  after: { blocks: [after('throw new Error("after failed");'), tests('test("still", () => {})')] },
  tests: { blocks: [tests('test("first", () => {});\nundefined.x;\ntest("never", () => {});')] },
  syntax: { blocks: [script('let let = 5 +;')] },
  thrown: { blocks: [script('throw "just text"')] },
  object: { blocks: [script('throw { code: 5 }')] },
  rejected: { blocks: [script('await Promise.reject(new TypeError("rejected"))')] },
  typed: { blocks: [after('class Mine extends Error { constructor(m) { super(m); this.name = "Mine"; } }\nthrow new Mine("custom")')] },
  fn: { blocks: [script('function deep() {\n  throw new RangeError("inside");\n}\ndeep();')] },
  unknown: { blocks: [script('require("no-such-module")')] },
  assertion: { blocks: [['assert', 'res.body.a(: eq 1\nnope.x: eq 1']] },
  silent: { blocks: [script('throw new Error()')] },
  lines: { blocks: [after('throw new Error("one\\n  two\\n\\nthree")')] },
  api: { blocks: [script('const set = () => bru.setVar("a b", 1);\nset();')] },
  missing: { blocks: [tests('bru.getVar();')] }
});
const thrown = ['""', '5', 'null', 'undefined', '() => 1', '{ message: "m" }', '{ message: "m", name: "N" }', '{ message: 5 }', '[1, 2]', 'Object.assign(new Error("x"), { stack: "" })', 'Object.assign(new Error("x"), { name: "" })'];
requests('script-errors-thrown', Object.fromEntries(thrown.flatMap((v, i) => [[`before-${i}`, { blocks: [script(`throw ${v}`)] }], [`tests-${i}`, { blocks: [tests(`throw ${v}`)] }]])));
// Calls that fail: what a script sees of the error.
const tried = (calls) => `const line = (label, e) => {
  if (e === null || typeof e !== "object") return console.log(label, "!", String(e));
  const { stack, ...rest } = e;
  console.log(label, "!", JSON.stringify(rest), Object.prototype.toString.call(e), e instanceof TypeError, e instanceof Error, Object.getOwnPropertyNames(e).join(), String(e));
};
${calls.map((c) => `try { console.log(${JSON.stringify(c)}, "=>", JSON.stringify(await (${c}))); } catch (e) { line(${JSON.stringify(c)}, e); }`).join('\n')}`;
requests('script-api-errors', {
  '1-variables': { blocks: [script(tried(['bru.setVar("a b", 1)', 'bru.setVar("", 1)', 'bru.setVar("a")', 'bru.getVar()', 'bru.setEnvVar(undefined, 1)', 'bru.setGlobalEnvVar("a b", 1)', 'bru.hasEnvVar()', 'bru.deleteVar()', 'bru.interpolate()', 'bru.getProcessEnv()', 'bru.getOauth2CredentialVar()', 'bru.resetOauth2Credential()', 'bru.resetOauth2Credential(5)', 'bru.visualize("x")', 'bru.visualize()', 'bru.getSecretVar("x")', 'bru.setCollectionVar("x")', 'bru.sleep()', 'bru.nope()', 'bru.runRequest("nope")']))] },
  '2-request': { blocks: [script(tried(['req.getHeader()', 'req.setHeader("a")', 'req.deleteHeader()', 'req.getHeader(5)', 'req.headerList.add()', 'req.headerList.add(5)', 'req.headerList.get()', 'req.headerList.upsert({})', 'req.headerList.remove()', 'req.headerList.each()', 'req.nope()', 'req.setMethod()', 'req.setMaxRedirects()', 'req.setTimeout()']))] },
  '3-modules': { blocks: [script(tried(['require("nope")', 'require("./nope")', 'require("../../nope")', 'require()', 'require(null)', 'uuid.version("x")', 'uuid.parse("x")', 'uuid.v5("a", "x")', 'uuid.v5("a", [1])', 'uuid.stringify([1, 2])', 'path.resolve(5)', 'path.resolve(undefined)', 'path.resolve(null)', 'path.resolve({ a: 1 }, "b")', 'path.resolve(5, "/a", "b")', 'path.resolve([1])', 'path.resolve(true)', 'path.resolve("/a", "../b")', 'nanoid()', 'crypto.randomBytes("x")', 'crypto.randomBytes(-1)', 'crypto.randomBytes(1e6)', 'crypto.randomBytes(NaN)', 'crypto.getRandomValues()', 'crypto.getRandomValues([1])', 'crypto.getRandomValues(new Float32Array(2))', 'crypto.getRandomValues(new Uint8Array(70000))', 'crypto.getRandomValues(new Uint32Array(20000))', 'crypto.getRandomValues(new BigInt64Array(2))', 'crypto.getRandomValues({})']))] },
  '4-tokens': { blocks: [script(tried(['jwt.sign({})', 'jwt.sign({ a: 1 }, "")', 'jwt.sign(undefined, "x")', 'jwt.sign(null, "x")', 'jwt.sign([1], "x")', 'jwt.sign("text", "x")', 'jwt.sign("text", "x", { expiresIn: 5, issuer: "i" })', 'jwt.sign({ a: 1, iat: 5 }, "s", { expiresIn: "2 days", notBefore: "-1h", audience: ["a", "b"], issuer: "i", subject: "s", jwtid: "j", keyid: "k", algorithm: "HS512", header: { x: "é" } })', 'jwt.sign({ a: 1 }, "s", { noTimestamp: true, algorithm: "none" })', 'jwt.sign({ a: 1 }, "s", { expiresIn: "soon" })', 'jwt.sign({ a: 1 }, "s", { expiresIn: "" })', 'jwt.sign({ a: 1 }, "s", { algorithm: "nope" })', 'jwt.sign({ a: 1 }, "s", { algorithm: "RS256" })', 'jwt.sign({ a: 1 }, "s", { nope: 1 })', 'jwt.sign({ exp: 1 }, "s", { expiresIn: 1 })', 'jwt.sign({ exp: "x" }, "s")', 'jwt.sign({ iss: 1 }, "s", { issuer: "i" })', 'jwt.sign({ a: 1 }, 5)', 'jwt.verify("x.y", "s")', 'jwt.verify("", "s")', 'jwt.verify(5, "s")', 'jwt.verify("x.y.z", "s")', 'jwt.verify(jwt.sign({ a: 1 }, "s"), "t")', 'jwt.verify(jwt.sign({ a: 1 }, "s"), "s", { algorithms: ["HS512"] })', 'jwt.verify(jwt.sign({ a: 1, exp: 5 }, "s"), "s")', 'jwt.verify(jwt.sign({ a: 1, nbf: 9e9 }, "s"), "s")', 'jwt.verify(jwt.sign({ a: 1, iat: 5 }, "s"), "s", { maxAge: "1h" })', 'jwt.verify(jwt.sign({ a: 1, iat: 5 }, "s"), "s", { clockTimestamp: 6, maxAge: "1h", complete: true })', 'jwt.verify(jwt.sign({ aud: "a", iat: 5 }, "s"), "s", { audience: ["b", "c"] })', 'jwt.verify(jwt.sign({ iss: "a", iat: 5 }, "s"), "s", { issuer: "b" })', 'jwt.verify(jwt.sign({ a: 1 }, "s"), "s", { nonce: "" })', 'jwt.verify("x")', 'jwt.decode("x")', 'jwt.decode()', 'jwt.decode(jwt.sign({ a: 1, iat: 5 }, "s"), { complete: true })']) + `
await new Promise((done) => jwt.sign({ a: 1, iat: 5 }, "x", (e, t) => { console.log("signed", e, t); done(); }));
await new Promise((done) => jwt.verify("a.b.c", "x", {}, (e, t) => { console.log("refused", Object.getOwnPropertyNames(e).join(), e.stack, e.message, e instanceof Error, t); done(); }));`)] },
  '5-cookies': { blocks: [script(`const jar = bru.cookies.jar();\n${tried(['jar.getCookie()', 'jar.getCookies()', 'jar.setCookie()', 'jar.setCookie("nope", "a", "b")', 'jar.setCookie("http://a.example", {})', 'jar.setCookie("http://a.example", 5)', 'jar.setCookies("http://a.example", 5)', 'jar.setCookies("http://a.example", [{}])', 'jar.hasCookie()', 'jar.deleteCookie()', 'jar.deleteCookies()', 'bru.cookies.add({})', 'bru.cookies.remove("none")', 'bru.cookies.get()'])}`)] },
  '6-sending': { blocks: [script(tried(['bru.sendRequest()', 'bru.sendRequest(5)', 'bru.sendRequest({})', 'bru.sendRequest("nope")', 'bru.sendRequest({ url: "ftp://a.example" }).catch((e) => e.message)', 'axios()', 'axios.get()', 'axios.get("nope")', 'axios(5)', 'axios("ftp://a.example").catch((e) => [e.message, e.code])', `axios.get("${HOST}/echo", { timeout: "x" }).catch((e) => [e.message, e.code])`]))] },
  '7-response': { url: json({ a: null, b: [1, null, { c: 2 }] }), blocks: [after(tried(['res()', 'res(5)', 'res(null)', 'res("b.c")', 'res("b[?]")', 'res("b[?]", 5)', 'res("b[?]", () => { throw new RangeError("own") })', 'res("b[?]", () => { throw 5 })', 'res("b[?]", () => { throw null })', 'res("b[?]", () => { throw undefined })', 'res("b[?]", () => { throw { a: 1 } })', 'res("b[?]", () => { throw { message: 5 } })', 'res("b[?]", (x) => x.nope.y)', 'res("b[?].c", (x) => x.c)', 'res("b[?]", { c: 2 })', 'res("nope.deep")', 'res.getHeader()', 'res.getHeader(5)', 'res.setBody()', 'res.headerList.add("a", "b")', 'res.headerList.clear()', 'res.headerList.get("content-type")']))] }
});
requests('script-tests', {
  many: { url: sample, blocks: [tests(`test("equal", () => expect(res.body.n).to.equal(6));
test("deep", () => expect(res.body.o).to.deep.equal({ k: "w" }));
test("type", () => expect(res.body.s).to.be.a("number"));
test("include", () => expect(res.body.l).to.include(9));
test("message", () => expect(1, "why").to.equal(2));
test("throws", () => { throw new Error("plain"); });
test("async", async () => { await new Promise((r) => setTimeout(r, 5)); expect(true).to.be.false; });
test("fine", async () => { await bru.sleep(1); });
test("assert", () => assert.strictEqual(1, 2));
test("strings", () => expect("abc").to.startWith("b"));
test("schema", () => expect(res.body).to.have.jsonSchema({ type: "object", required: ["missing"] }));
test("json body", () => expect(res).to.have.jsonBody("o.k", "v"));
test("long", () => expect(res.body).to.equal({}));
test("undefined", () => expect(undefined).to.exist);
test("", () => {});
test("nested", () => { test("inner", () => expect(1).to.equal(1)); });
expect(1).to.equal(1);`)] },
  results: { blocks: [tests('test("a", () => {}); test("b", () => expect(1).to.equal(2)); console.log(await bru.getTestResults(), await bru.getAssertionResults())'), ['assert', 'res.status: eq 200\nres.status: eq 1']] },
  phases: { blocks: [script('test("pre", () => expect(req.getMethod()).to.equal("GET")); test("pre bad", () => expect(1).to.equal(2))'), after('test("post", () => {}); test("post bad", () => expect("x").to.equal("y"))')] }
});
const libraries = `const moment = require("moment"); console.log(moment.utc(0).format("YYYY-MM-DD"), moment.duration(90, "s").humanize());
const _ = require("lodash"); console.log(_.chunk([1, 2, 3], 2), _.get({ a: { b: 1 } }, "a.b"));
const CryptoJS = require("crypto-js"); console.log(CryptoJS.SHA256("x").toString(), CryptoJS.HmacSHA1("a", "b").toString(CryptoJS.enc.Base64));
const { nanoid } = require("nanoid"); console.log(nanoid().length, nanoid(5).length);
const uuid = require("uuid"); console.log(uuid.v4().length, uuid.validate("x"), uuid.v5("a", uuid.v5.URL));
const path = require("path"); console.log(path.join("a", "..", "b"), path.basename("/x/y.txt", ".txt"), path.extname("a.b.c"));
console.log(btoa("héllo".normalize("NFD").replace(/[^a-z]/g, "")), atob("aGk="), Buffer.from("é").toString("hex"), Buffer.from("aGk=", "base64").toString());
const jwt = require("jsonwebtoken"); const signed = jwt.sign({ a: 1, iat: 0 }, "secret"); console.log(signed, jwt.verify(signed, "secret"), jwt.decode(signed));
try { jwt.verify(signed, "wrong") } catch (e) { console.log(e.name, e.message) }
const Ajv = require("ajv"); const check = new Ajv().compile({ type: "integer" }); console.log(check(5), check("x"), check.errors);
const tv4 = require("tv4"); console.log(tv4.validate(1, { type: "string" }), tv4.error.message);
const xml2js = require("xml2js"); xml2js.parseString("<a x='1'><b>t</b><b/></a>", (e, r) => console.log(e, JSON.stringify(r)));
const cheerio = require("cheerio"); console.log(cheerio.load("<p class='x'>hi</p>")(".x").text());
const qs = (() => { try { return require("qs") } catch (e) { return e.message } })(); console.log(typeof qs, typeof qs === "string" ? qs.split("\\n")[0] : "");
const axios = require("axios"); const r = await axios.get("${HOST}/echo?ax=1", { headers: { "X-Ax": "1" } }); console.log(r.status, r.data);
await axios.post("${HOST}/reply?status=500", { a: 1 }).catch((e) => console.log(e.message, e.response?.status));
console.log((await axios({ url: "/echo", baseURL: "${HOST}", method: "put", data: "x", params: { q: "a b", l: [1, 2] } })).data);`;
requests('script-libraries', Object.fromEntries(libraries.split('\n').reduce((all, line) => {
  if (/^(const \{? ?\w+|console)/.test(line) && !/^const (signed)/.test(line)) all.push([line]); else all.at(-1).push(line);
  return all;
}, []).map((lines, i) => [`${String(i).padStart(2, '0')}`, { blocks: [script(lines.join('\n'))] }])));
requests('script-modules', {
  local: { blocks: [script('const m = require("./lib/m"); console.log(m.double(4), m.name, require("./lib/m.js") === m, require("./data.json"));')] },
  outside: { blocks: [script('require("../outside")')] }, missing: { blocks: [script('require("./lib/none")')] },
  broken: { blocks: [script('require("./lib/broken")')] }, throwing: { blocks: [script('require("./lib/throws")')] }
}, { files: { 'lib/m.js': 'const { base } = require("./base");\nmodule.exports = { double: (n) => n * base, name: "m" };\n', 'lib/base.js': 'exports.base = 2;\n', 'data.json': '{"d": 1}', 'lib/broken.js': 'module.exports = {{;\n', 'lib/throws.js': '\nthrow new Error("while loading");\n' } });
requests('script-timers', { all: { blocks: [script('const order = []; setTimeout(() => order.push("late"), 20); setTimeout(() => order.push("early"), 5); const c = setTimeout(() => order.push("never"), 1); clearTimeout(c); await new Promise((r) => setTimeout(r, 40)); console.log(order); setTimeout(() => console.log("after the script"), 1);')] }, interval: { blocks: [script('setInterval(() => {}, 5)')] } });
requests('script-onfail', { refused: { url: 'http://localhost:1/', blocks: [script('req.onFail((e) => { console.log("failed", e.message); bru.setVar("failed", "yes") })'), tests('test("never", () => {})')] }, next: { url: show(['failed']) }, bad: { blocks: [script('req.onFail("no function")')] } });
requests('script-globals', { all: { blocks: [script(`console.log(typeof process, typeof global, typeof globalThis, typeof window, typeof fetch, typeof URL, typeof URLSearchParams, typeof TextEncoder, typeof structuredClone, typeof crypto, typeof __dirname, typeof module, typeof exports, typeof eval, typeof WebAssembly, typeof queueMicrotask, typeof setImmediate, typeof Intl);
console.log(new Date(Date.UTC(2020, 0, 2)).toISOString(), (1234.5).toLocaleString(), [3, 1, 2].toSorted?.(), "abc".at(-1), Object.groupBy ? "groupBy" : "none");
console.log(JSON.stringify({ d: new Date(0), u: undefined, n: NaN, nested: [undefined] }), [1, 2, 3].includes(2), "é".normalize("NFD").length, "a-b".replaceAll("-", "+"));`)] } });

// ------------------------------------------------------------------ proxies
const proxied = { 'a.bru': bru('a', { url: 'http://example.com/x?y=1' }), 'local.bru': bru('local') };
const proxy = (config, extra = {}) => ({ proxy: { inherit: false, config: { protocol: 'http', hostname: 'localhost', port: 48099, auth: { username: 'u', password: 'p w', disabled: true }, bypassProxy: '', ...config }, ...extra } });
add('proxy-collection', { ...proxied, 'bruno.json': config(proxy({})) });
add('proxy-collection-auth', { ...proxied, 'bruno.json': config(proxy({ auth: { username: 'u', password: 'p w' } })) });
add('proxy-collection-bypass', { ...proxied, 'bruno.json': config(proxy({ bypassProxy: 'localhost,*.example.org' })) });
add('proxy-collection-off', { 'local.bru': bru('local'), 'bruno.json': config(proxy({ port: 1 }, { disabled: true })) });
add('proxy-legacy', { ...proxied, 'bruno.json': config({ proxy: { enabled: true, protocol: 'http', hostname: 'localhost', port: 48099, auth: { enabled: true, username: 'u', password: 'p' }, bypassProxy: '' } }) });
add('proxy-noproxy-flag', { 'local.bru': bru('local'), 'bruno.json': config(proxy({ port: 1 })) }, ['run', '--noproxy']);
add('proxy-environment', { ...proxied, 'bruno.json': config({ proxy: { inherit: true, config: {} } }) }, ['run'], { env: { http_proxy: 'http://localhost:48099', no_proxy: 'localhost' } });
add('proxy-environment-user', proxied, ['run'], { env: { HTTP_PROXY: 'http://me:se%20cret@localhost:48099' } });
add('proxy-tunnel-refused', { 'a.bru': bru('a', { url: 'https://example.com/' }) }, ['run'], { env: { https_proxy: 'http://localhost:48099' } });

// ------------------------------------------------------------------ OpenCollection files
const yml = (name, body, at = 1) => `info:\n  name: ${name}\n  type: http\n  seq: ${at}\n\n${body}`;
const opencollection = 'opencollection: "1.0.0"\ninfo:\n  name: parity-yml\n';
add('yml-basic', {
  'opencollection.yml': `${opencollection}request:\n  headers:\n    - name: X-Collection\n      value: "1"\n  auth:\n    type: basic\n    username: u\n    password: p\n  variables:\n    - name: v\n      value: collection\n  scripts:\n    - type: before-request\n      code: console.log("collection")\n`,
  'environments/Test.yml': 'name: Test\nvariables:\n  - name: e\n    value: env\n  - name: off\n    value: no\n    disabled: true\n',
  'a.yml': yml('a', `http:\n  method: POST\n  url: "${HOST}/echo/:id?q={{v}}&e={{e}}"\n  params:\n    - name: q\n      value: "{{v}}"\n      type: query\n    - name: id\n      value: "7"\n      type: path\n  headers:\n    - name: X-A\n      value: b\n    - name: X-Off\n      value: b\n      disabled: true\n  body:\n    type: json\n    data: |-\n      {"a": "{{v}}"}\n  auth: inherit\n\nruntime:\n  variables:\n    - name: v\n      value: request\n  scripts:\n    - type: before-request\n      code: console.log("before")\n    - type: after-response\n      code: console.log("after")\n    - type: tests\n      code: |-\n        test("ok", () => expect(res.status).to.equal(200));\n  assertions:\n    - expression: res.status\n      operator: eq\n      value: "200"\n  actions:\n    - type: set-variable\n      phase: after-response\n      selector:\n        expression: res.body.method\n        method: jsonq\n      variable:\n        name: got\n        scope: runtime\n\nsettings:\n  encodeUrl: true\n  timeout: 0\n`),
  'f/folder.yml': 'info:\n  name: Folder\n  type: folder\n  seq: 2\nrequest:\n  headers:\n    - name: X-Folder\n      value: "1"\n  auth:\n    type: bearer\n    token: "{{v}}"\n',
  'f/b.yml': yml('b', `http:\n  method: GET\n  url: ${HOST}/echo?got={{got}}\n  auth: inherit\n`)
}, ['run', '-r', '--env', 'Test']);
add('yml-bodies', {
  'opencollection.yml': opencollection, 'up.txt': 'uploaded',
  'form.yml': yml('form', `http:\n  method: POST\n  url: ${HOST}/echo\n  body:\n    type: form-urlencoded\n    data:\n      - name: a\n        value: b c\n      - name: off\n        value: x\n        disabled: true\n`, 1),
  'multi.yml': yml('multi', `http:\n  method: POST\n  url: ${HOST}/echo\n  body:\n    type: multipart-form\n    data:\n      - name: a\n        type: text\n        value: b\n      - name: f\n        type: file\n        value:\n          - up.txt\n`, 2),
  'file.yml': yml('file', `http:\n  method: POST\n  url: ${HOST}/echo\n  body:\n    type: file\n    data:\n      - filePath: up.txt\n        contentType: text/plain\n        selected: true\n`, 3),
  'text.yml': yml('text', `http:\n  method: POST\n  url: ${HOST}/echo\n  body:\n    type: text\n    data: some text\n`, 4),
  'xml.yml': yml('xml', `http:\n  method: POST\n  url: ${HOST}/echo\n  body:\n    type: xml\n    data: <a/>\n`, 5),
  'graphql.yml': `info:\n  name: graphql\n  type: graphql\n  seq: 6\n\ngraphql:\n  method: POST\n  url: ${HOST}/echo\n  body:\n    query: "query { a }"\n    variables: '{"v": 1}'\n`
});
add('yml-broken', { 'opencollection.yml': opencollection, 'a.yml': 'info:\n  name: a\n', 'c.yml': 'info:\n  name: c\n  type: other\n', 'b.yml': yml('b', `http:\n  method: GET\n  url: ${HOST}/echo\n`) });
add('yml-script-errors', {
  'opencollection.yml': opencollection,
  'before.yml': yml('before', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - type: before-request\n      code: |-\n        const a = 1;\n        nope.call();\n`, 1),
  'after.yml': yml('after', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - type: before-request\n      code: "true"\n    # the one that fails\n    - code: |\n\n        const b = 1;\n        throw new Error("after")\n      type: after-response\n`, 2),
  'tests.yml': yml('tests', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - { type: 'tests', code: 'undefined.x' }\n`, 3)
});
add('yml-persist-env', { 'opencollection.yml': opencollection, 'environments/Test.yml': 'name: Test\nvariables:\n  - name: a\n    value: one\n', 'a.yml': yml('a', `http:\n  method: GET\n  url: ${HOST}/echo?a={{a}}\nruntime:\n  scripts:\n    - type: after-response\n      code: bru.setEnvVar("a", "two"); bru.setEnvVar("b", "three")\n`) }, ['run', '--env', 'Test']);

// ------------------------------------------------------------------ other item types
add('other-types', { 'g.bru': `${block('meta', 'name: g\ntype: grpc\nseq: 1')}\n${block('grpc', 'url: localhost:1\nmethod: /a.B/C\nbody: grpc\nauth: none')}`, 'w.bru': `${block('meta', 'name: w\ntype: ws\nseq: 2')}\n${block('ws', 'url: ws://localhost:1\nbody: ws\nauth: none')}`, 'a.bru': bru('a', { at: 3 }), 'lib.js': 'nothing', 'notes.txt': 'x' });

for (const c of cases) process.stdout.write(`${JSON.stringify(c)}\n`);
