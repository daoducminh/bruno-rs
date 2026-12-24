// Prints the whole-program cases for `rust-anything app record --inputs`: one JSON object per line
// with the arguments, environment and files of one `bru` call. The requests go to the parity
// server (`cargo run --example parity-server`).
import fs from 'node:fs';
import zlib from 'node:zlib';

const HOST = 'http://localhost:18099';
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
const requests = (name, list, { files = {}, args, ...rest } = {}) => {
  const asked = Object.fromEntries(Object.entries(list).map(([n, o]) => [`${n}.bru`, bru(n.split('/').pop(), o)]));
  const taken = Object.keys(asked).find((file) => file in files || /(^|\/)(collection|folder)\.bru$/.test(file));
  if (taken) throw new Error(`${name}: ${taken} is not free for a request`);
  add(name, { ...files, ...asked }, args, rest);
};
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
const certificates = (certs) => ({ 'c.json': JSON.stringify({ enabled: true, certs }), 'nothing.bru': bru('nothing', { url: 'https://127.0.0.1:1/' }), 'ping.bru': ping });
add('cli-client-cert-unread', certificates([{ domain: '127.0.0.1', type: 'cert', certFilePath: 'none.pem', keyFilePath: 'none.key', passphrase: '' }]), ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-pfx-unread', certificates([{ domain: '127.*', type: 'pfx', pfxFilePath: '{{folder}}/none.pfx', passphrase: 'x' }]), ['run', '--client-cert-config', 'c.json', '--env-var', 'folder=here']);
add('cli-client-cert-other-domain', certificates([{ domain: 'example.com', type: 'cert', certFilePath: 'none.pem', keyFilePath: 'none.key' }, { domain: '', type: 'cert' }, { disabled: true, domain: '127.0.0.1' }]), ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-incomplete', certificates([{ domain: '127.0.0.1' }]), ['run', '--client-cert-config', 'c.json']);
add('cli-client-cert-in-collection', { ...certificates([{ domain: '127.0.0.1', certFilePath: 'second.pem', keyFilePath: 'second.key' }]), 'bruno.json': config({ clientCertificates: { enabled: true, certs: [{ domain: '127.0.0.1', type: 'cert', certFilePath: 'first.pem', keyFilePath: 'first.key' }] } }) }, ['run', '--client-cert-config', 'c.json']);
// Options in every form that yargs accepts, and values that the command does not expect.
{
  const headers = [['headers', 'X-One: 1\nX-Two: 2']];
  const files = {
    'a.bru': bru('a', { at: 1, url: `${HOST}/echo?n={{n}}&g={{g}}`, tags: ['x'], blocks: headers }),
    'b.bru': bru('b', { at: 2, tags: ['y'] }),
    'environments/e.bru': env('n: env'),
    'e.json': '{}',
    'f.json': '{}'
  };
  const lines = {
    'words-after-dashes': ['a.bru', '--', 'b.bru', '--bogus'],
    'tags-twice': ['--tags', 'x', '--tags', 'y'],
    'tags-empty': ['--tags='],
    'env-twice': ['a.bru', '--env', 'e', '--env', 'e'],
    'env-in-quotes': ['a.bru', "--env='e'"],
    'env-empty': ['a.bru', '--env'],
    'env-file-twice': ['a.bru', '--env-file', 'e.json', '--env-file', 'f.json'],
    'env-var-empty': ['a.bru', '--env-var'],
    'env-var-twice': ['a.bru', '--env-var', 'n=1', '--env-var', 'g=2', '--envVar=n=3'],
    'env-var-dotted': ['a.bru', '--env-var.n', '1'],
    'global-env-var-dotted': ['a.bru', '--global-env-var.g', '1'],
    'format-empty': ['a.bru', '--format='],
    'format-twice': ['a.bru', '-f', 'json', '-f', 'json'],
    'path-number': ['5'],
    'path-option': ['--paths', 'a.bru'],
    'path-twice': ['a.bru', '--paths', 'b.bru'],
    'path-empty': [''],
    'delay-half': ['--delay', '62.5'],
    'delay-endless': ['--delay', 'Infinity'],
    'delay-twice': ['--delay', '5', '--delay', '6'],
    'skip-headers-many': ['a.bru', '--reporter-skip-headers', 'X-One', 'HOST', '--reporter-skip-headers=x-two'],
    'skip-headers-number': ['a.bru', '--reporter-skip-headers', '5'],
    'flags-off': ['a.bru', '--no-reporter-skip-all-headers', '--reporter-skip-body=false', '--bail', 'false'],
    'cacert-twice': ['a.bru', '--cacert', 'ca.pem', '--cacert', 'cb.pem'],
    'client-cert-config-number': ['a.bru', '--client-cert-config', '5'],
    'client-cert-config-folder': ['a.bru', '--client-cert-config', 'environments']
  };
  for (const [name, line] of Object.entries(lines)) add(`cli-line-${name}`, files, ['run', ...line]);
  add('cli-line-output-twice', files, ['run', 'a.bru', '--output', 'r.json', '--output', 's.json'], { plain: true });
  add('cli-line-letters', files, ['run', 'a.bru', '-rfo', 'r.json'], { plain: true });
}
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
add('bail-error', { 'a.bru': bru('a', { url: 'http://127.0.0.1:1/' }), 'b.bru': bru('b') }, ['run', '--bail']);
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
  bare: { url: 'localhost:18099/echo' },
  unknown: { url: `${HOST}/echo/{{missing}}` },
  invalid: { url: 'http://' },
  scheme: { url: 'ftp://localhost/x' },
  credentials: { url: 'http://user:pa%20ss@localhost:18099/echo' },
  unicode: { url: `${HOST}/écho/日本?x=😀` }
});
const typed = (type, body, block, more = []) => ({ method: 'post', body, blocks: [['headers', `Content-Type: ${type}`], ...(block ? [block] : []), ...more] });
const rows = { json: ['body:json', '{"a": "{{v}}", "b": [1, 2]}'], text: ['body:text', 'a={{v}}&b=x y'], formUrlEncoded: ['body:form-urlencoded', 'a: {{v}}\nb: x y\na: again\n~off: 1\nempty: '], multipartForm: ['body:multipart-form', 'a: {{v}}\nb: x y\nf: @file(up.bin)\nj: {"k":1} @contentType(application/json)\n~off: 1'], file: ['body:file', 'file: @file(up.bin)'], xml: ['body:xml', '<a>{{v}}</a>'], sparql: ['body:sparql', 'SELECT * {{v}}'], graphql: ['body:graphql', 'query { a(v: "{{v}}") }'] };
const types = ['application/json', 'application/x-www-form-urlencoded', 'multipart/form-data', 'multipart/mixed; boundary=XX', 'multipart/related', 'text/plain', 'application/vnd.api+json; charset=utf-8', 'APPLICATION/JSON', 'odd'];
for (const [name, block] of Object.entries(rows)) {
  requests(`body-typed-${name.toLowerCase()}`, Object.fromEntries(types.map((t, i) => [`${i}-${t.replace(/\W+/g, '-')}`, typed(t, name, block, [['vars:pre-request', 'v: "é"']])])), { files: { 'up.bin': 'some bytes' } });
}
requests('body-odd', {
  'none-typed': typed('application/json', 'none'), 'json-empty': typed('application/json', 'json', ['body:json', '']), 'form-none': typed('application/x-www-form-urlencoded', 'formUrlEncoded'), 'multipart-none': typed('multipart/form-data', 'multipartForm'),
  'json-missing': { method: 'post', body: 'json' }, 'text-missing': { method: 'post', body: 'text' }, 'graphql-missing': { method: 'post', body: 'graphql' }, 'file-missing': { method: 'post', body: 'file' }, unknown: { method: 'post', body: 'nope', blocks: [['body:text', 'x']] },
  'file-none': { method: 'post', body: 'file', blocks: [['body:file', 'file: @file(none.bin)']] }, 'file-two': { method: 'post', body: 'file', blocks: [['body:file', '~file: @file(none.bin)\nfile: @file(up.bin) @contentType(text/x-up)']] },
  'multipart-missing-file': { method: 'post', body: 'multipartForm', blocks: [['body:multipart-form', 'f: @file(none.bin)']] }, 'multipart-many-files': { method: 'post', body: 'multipartForm', blocks: [['body:multipart-form', 'f: @file(up.bin|b.txt)\ne: @file()']] },
  comments: { method: 'post', body: 'json', blocks: [['body:json', '{\n  // a comment\n  "a": 1, /* other */\n  "url": "http://example.com/*x*/",\n  "b": "// kept"\n}']] },
  'json-variables': { method: 'post', body: 'json', blocks: [['body:json', '{"quoted": "{{q}}", "number": {{n}}, "object": {{o}}, "missing": "{{none}}"}'], ['vars:pre-request', 'q: say "hi"\\\nn: 5\no: {"x": 1}']] },
  'script-form': { method: 'post', body: 'formUrlEncoded', blocks: [rows.formUrlEncoded, script('req.setBody({ a: 1, b: [1, "x y"], c: { d: 1 }, e: null, f: true });')] },
  'script-form-text': { method: 'post', body: 'formUrlEncoded', blocks: [rows.formUrlEncoded, script('req.setBody("already=encoded&v={{v}}");'), ['vars:pre-request', 'v: 1']] },
  'script-multipart-object': { method: 'post', body: 'multipartForm', blocks: [rows.multipartForm, script('req.setBody({ a: 1, b: { name: "x", type: "text", value: "y" } });')] },
  'script-multipart-rows': { method: 'post', body: 'multipartForm', blocks: [rows.multipartForm, script('req.setBody([{ name: "x", type: "text", value: ["1", "2"] }, { name: "n", type: "text", value: 5 }, { name: "f", type: "file", value: ["up.bin", " b.txt "] }, { name: "plain", value: "no type" }]);')] },
  'script-form-odd': { method: 'post', body: 'formUrlEncoded', blocks: [rows.formUrlEncoded, script(`req.setBody({ "a b": "!'()*~", l: [], o: {}, n: [{ x: 1, y: [true, null] }], u: undefined, "é": "ü" });`)] },
  'script-multipart-text': { method: 'post', body: 'multipartForm', blocks: [rows.multipartForm, script('req.setBody("--x\\r\\nraw {{v}}\\r\\n--x--");'), ['vars:pre-request', 'v: 1']] }
}, { files: { 'up.bin': 'some bytes', 'b.txt': 'text' } });
// What each kind of body makes of every shape of value a script can give it.
const shapes = {
  bool: '[{ name: "x", type: "text", value: true }]', object: '[{ name: "x", type: "text", value: { a: 1 } }]', empty: '[{ name: "x", type: "text", value: null }, { name: "y", type: "text" }]',
  null: '[null]', list: '[{ name: "x", type: "text", value: [1, null, true] }]', names: '[{ type: "text", value: "v" }, { name: 5, type: "text", value: "v", contentType: 7 }]',
  'file-text': '[{ name: "f", type: "file", value: "up.bin" }]', 'file-missing': '[{ name: "f", type: "file" }, 5, "text"]', 'file-number': '[{ name: "f", type: "file", value: [5] }]', 'file-null': '[{ name: "f", type: "file", value: [null] }]',
  number: '5', true: 'true', nothing: 'null', undefined: 'undefined', rows: '[]', plain: '{}', type: '[{ name: "x", type: "text", value: "v", contentType: "" }]', escapes: '[{ name: "a\\"b\\r\\nc", type: "text", value: "v\\r\\n" }]',
  mixed: '[{ name: "a", value: { b: 1 } }, { value: 1 }, { name: null, value: "x" }, { name: "l", value: [1, 2] }]', loose: '[5, "text", null]'
};
for (const [name, body, method] of [['multipart', 'multipartForm', 'post'], ['form', 'formUrlEncoded', 'post'], ['json', 'json', 'post'], ['text', 'text', 'post'], ['none', 'none', 'post'], ['get', 'none', 'get']]) {
  requests(`body-shapes-${name}`, Object.fromEntries(Object.entries(shapes).map(([n, value]) => [n, { method, body, blocks: [script(`req.setBody(${value});`)] }])), { files: { 'up.bin': 'some bytes' } });
}
const uploads = ['a.json', 'README', 'png', 'x.tar.gz', 'b.JS', 'c.ts', 'd.docm', 'e.flac', 'f.unknown', '.gitignore', 'h.h', 'é.svg'];
requests('body-upload-types', {
  a: { method: 'post', body: 'multipartForm', blocks: [['body:multipart-form', [...uploads.map((n, i) => `f${i}: @file(up/${n})`), 't: text @contentType(text/x-own)', 'u: @file(up/a.json) @contentType(application/x-own)'].join('\n')]] }
}, { files: Object.fromEntries(uploads.map((n) => [`up/${n}`, 'x'])) });
requests('url-path-params', Object.fromEntries([
  ['plain', 'localhost:18099/echo/:id/x', 'id: 5'], ['missing', `${HOST}/echo/:id/:other/`, 'id: 5'], ['empty', `${HOST}/echo/:id/x`, 'id: '], ['encoded', `${HOST}/echo/:id?q=:id`, 'id: a b/c?d&é'], ['variable', `${HOST}/echo/:id`, 'id: {{v}}'], ['twice', `${HOST}/echo/:id//:id/`, 'id: 1'],
  ['odata-key', `${HOST}/echo/Items(:id)`, 'id: 7'], ['odata-quoted', `${HOST}/echo/Items(':id')/Name`, 'id: seven'], ['odata-many', `${HOST}/echo/Items(A=:a,B=:b)/f(x=:a)`, 'a: 1\nb: 2'], ['odata-missing', `${HOST}/echo/Items(:none)`, 'id: 7'], ['disabled', `${HOST}/echo/:id`, '~id: 5'],
  ['no-host', 'http://', 'id: 5'], ['broken', 'http://a b/:id', 'id: 5'], ['fragment', `${HOST}/echo/:id#frag`, 'id: 5'], ['root', HOST.replace('http://', ''), 'id: 5'], ['duplicate', `${HOST}/echo/:id`, 'id: first\nid: second'], ['upper', `HTTP://LOCALHOST:18099/echo/:id`, 'id: 5'], ['long', `${HOST}/echo/:id.json/:idx`, 'id: 5\nidx: 6']
].map(([name, url, params]) => [name, { url, blocks: [['params:path', params], ['vars:pre-request', 'v: from var']] }])));
requests('vars-post-errors', {
  names: { url: json({ a: { b: 1 } }), blocks: [['vars:post-response', 'good: res.body.a.b\nbad name: 1\nthrows: nope.x\nsyntax: res.body.\nworse{: 2\nmissing: res.body.x\ndeep: res.body.x.y'], tests('console.log(bru.getAllVars())')] },
  one: { url: json({ a: 1 }), blocks: [['vars:post-response', 'only bad: 1']] },
  after: { blocks: [tests('console.log(bru.getAllVars())')] }
});
requests('headers', {
  many: { blocks: [['headers', 'X-One: 1\nx-one: 2\nX-Var: {{v}}\n~X-Off: no\naccept: text/html\nuser-agent: mine\nX-Empty: \nX-{{v}}: named\n"X-Quoted": q'], ['vars:pre-request', 'v: vee']] },
  shared: { blocks: [['headers', 'X-Shared: request']] },
  host: { method: 'post', body: 'text', blocks: [['body:text', 'abc'], ['headers', 'Host: other.example\nConnection: close\nContent-Length: 3']] },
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
  refused: { url: 'http://127.0.0.1:1/' }, dropped: { url: `${HOST}/drop` },
  slow: { url: `${HOST}/wait?ms=400`, blocks: [['settings', 'timeout: 50']] }, patient: { url: `${HOST}/wait?ms=20`, blocks: [['settings', 'timeout: 5000']] },
  tested: { url: 'http://127.0.0.1:1/', blocks: [tests('test("never", () => {})'), ['assert', 'res.status: eq 200']] }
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
  'other-host': { url: reply({ status: 302, headers: { Location: 'http://127.0.0.1:18099/echo' } }), blocks: [['headers', 'Authorization: Bearer t\nCookie: own=1\nX-Kept: 1']] },
  forwarded: { url: reply({ status: 302, headers: { Location: 'http://127.0.0.1:18099/echo' } }), blocks: [['headers', 'Authorization: Bearer t'], ['settings', 'forwardAuthorizationHeader: true']] },
  nowhere: { url: reply({ status: 302, body: 'no location' }) },
  relative: { url: reply({ status: 301, headers: { Location: 'echo/é?x=a b' } }) }
});
requests('cookies', {
  '1-set': { url: reply({ headers: { 'Set-Cookie': ['a=1; Path=/', 'b=two; Path=/echo; HttpOnly', 'c=3; Path=/other', 'd=4; Domain=example.com', 'e=5; Max-Age=0', 'f=6; Secure', 'g=7; Expires=Wed, 21 Oct 2015 07:28:00 GMT', 'h=x=y'] } }) },
  '2-sent': {}, '3-merged': { blocks: [['headers', 'Cookie: a=own; z=26']] },
  '4-again': { url: reply({ headers: { 'Set-Cookie': 'a=9; Path=/' } }) }, '5-sent': {},
  '6-redirect': { url: reply({ status: 302, headers: { Location: '/echo', 'Set-Cookie': 'r=1; Path=/' } }) }, '7-host': { url: 'http://127.0.0.1:18099/echo' }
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
  'blank-user': { auth: 'digest', url: `${HOST}/digest`, blocks: [['auth:digest', 'username: {{blank}}\npassword: pass'], script('bru.setVar("blank", " ");')] },
  'undefined-password': { auth: 'digest', url: `${HOST}/digest`, blocks: [['auth:digest', 'username: user\npassword: undefined']] },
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
  files: { '.aws/credentials': '[parity]\naws_access_key_id = AKIDPROFILE\naws_secret_access_key = MADEUP\n\n# with a session\n[session]\naws_access_key_id=AKIDSESSION\naws_secret_access_key=MADEUP2\naws_session_token=TOKEN\n[half]\naws_access_key_id = AKIDHALF\n', '.aws/config': '[profile other]\nregion = eu-west-1\n' },
  env: { HOME: '.' }
});
const other = (more = {}) => reply({ status: 307, headers: { Location: 'http://127.0.0.1:18099/echo', ...more } });
requests('redirects-other-host', {
  kept: { url: other(), blocks: [['headers', 'Authorization: Bearer t\nProxy-Authorization: Basic x\nX-Amz-Mine: 1']] },
  dropped: { url: other(), blocks: [['headers', 'Authorization: Bearer t\nProxy-Authorization: Basic x'], ['settings', 'forwardAuthorizationHeader: false']] },
  'dropped-same-host': { url: reply({ status: 307, headers: { Location: '/echo' } }), blocks: [['headers', 'Authorization: Bearer t'], ['settings', 'forwardAuthorizationHeader: false']] },
  'dropped-basic': { auth: 'basic', url: other(), blocks: [['auth:basic', 'username: u\npassword: p'], ['settings', 'forwardAuthorizationHeader: false']] },
  'user-in-url': { url: other().replace('http://', 'http://user:p%40ss@') }, 'user-in-location': { url: reply({ status: 302, headers: { Location: 'http://user:pw@127.0.0.1:18099/echo' } }) },
  aws: { auth: 'awsv4', url: other(), blocks: [['auth:awsv4', aws.replace('{{session}}', 'S')]] },
  'aws-same-host': { auth: 'awsv4', url: reply({ status: 302, headers: { Location: '/echo?z=1' } }), blocks: [['auth:awsv4', aws.replace('{{session}}', 'S')]] },
  digest: { auth: 'digest', url: reply({ status: 302, headers: { Location: '/digest' } }), blocks: [['auth:digest', 'username: user\npassword: pass']] },
  key: { auth: 'apikey', url: other(), blocks: [['auth:apikey', 'key: X-Key\nvalue: v\nplacement: header'], ['settings', 'forwardAuthorizationHeader: false']] },
  file: { method: 'put', body: 'file', url: other(), blocks: [['body:file', 'file: @file(up.bin) @contentType(text/x-up)']] },
  multipart: { method: 'post', body: 'multipartForm', url: reply({ status: 308, headers: { Location: other() } }), blocks: [['body:multipart-form', 'a: b\nf: @file(up.bin)']] },
  '1-cookie': { url: reply({ status: 302, headers: { Location: '/echo', 'Set-Cookie': 'here=1; Path=/' } }) }, '2-cookie-carried': { url: other() }, '3-cookie-own': { url: other(), blocks: [['headers', 'Cookie: own=1']] },
  'auth-in-url': { url: reply({ status: 302, headers: { Location: '/echo' } }).replace('http://', 'http://user:pw@'), blocks: [['headers', 'Authorization: Bearer mine']] },
  ntlm: { auth: 'ntlm', url: `${HOST}/ntlm?to=${encodeURIComponent('/ntlm?second=1')}`, blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: PARITY']] },
  'ntlm-other-host': { auth: 'ntlm', url: `${HOST}/ntlm?to=${encodeURIComponent('http://127.0.0.1:18099/ntlm?second=1')}`, blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: PARITY']] },
  'ntlm-not-forwarded': { auth: 'ntlm', url: `${HOST}/ntlm?to=${encodeURIComponent('http://127.0.0.1:18099/ntlm?second=1')}`, blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: PARITY'], ['settings', 'forwardAuthorizationHeader: false']] },
  'ntlm-later': { auth: 'ntlm', url: reply({ status: 302, headers: { Location: '/ntlm' } }), blocks: [['auth:ntlm', 'username: user\npassword: pass\ndomain: PARITY']] },
  scheme: { url: reply({ status: 302, headers: { Location: 'ftp://127.0.0.1/x' } }) }, broken: { url: reply({ status: 302, headers: { Location: 'http://' } }) }, 'no-slash': { url: reply({ status: 302, headers: { Location: '//127.0.0.1:18099/echo' } }) },
  negative: { url: reply({ status: 302, headers: { Location: '/echo' } }), blocks: [['settings', 'maxRedirects: -1']] }, 'text-limit': { url: reply({ status: 302, headers: { Location: '/echo' } }), blocks: [['settings', 'maxRedirects: many']] }
}, { files: { 'up.bin': 'some bytes' } });
const edge = (nonce) => `accessToken: akab-a\nclientToken: akab-c\nclientSecret: c2VjcmV0\n${nonce}baseURL: ${HOST}\nheadersToSign: x-one,x-two\nmaxBodySize: 131072`;
requests('auth-edgegrid', {
  get: { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['headers', 'X-One: 1']] },
  post: { auth: 'akamai-edgegrid', method: 'post', body: 'json', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['body:json', '{"a":1}']] },
  generated: { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('')]] },
  'no-token': { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('').replace('akab-a', '')]] },
  'no-client': { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('').replace('akab-c', '')]] },
  'no-secret': { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('').replace('c2VjcmV0', '')]] },
  empty: { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', 'accessToken: \nclientToken: \nclientSecret: \nnonce: \ntimestamp: \nbaseURL: \nheadersToSign: \nmaxBodySize: ']] },
  'odd-size': { auth: 'akamai-edgegrid', method: 'post', body: 'text', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('131072', '3')], ['body:text', 'longer than three']] },
  'text-size': { auth: 'akamai-edgegrid', method: 'post', body: 'text', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('131072', 'all')], ['body:text', 'some text']] },
  signed: { auth: 'akamai-edgegrid', url: `${HOST}/echo/a b/%C3%A9?z=1&a=é`, blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('x-one,x-two', ' X-Two , x-one,x-none')], ['headers', 'X-One:   a   b  \nx-two: é']] },
  elsewhere: { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace(/baseURL: .*/, 'baseURL: https://example.com/base/')]] },
  'odd-base': { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace(/baseURL: .*/, 'baseURL: nowhere')]] },
  variables: { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('nonce: {{n}}\ntimestamp: 20240101T00:00:00+0000\n').replace('akab-a', '{{token}}')], ['vars:pre-request', 'n: n2\ntoken: akab-v']] },
  form: { auth: 'akamai-edgegrid', method: 'post', body: 'formUrlEncoded', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['body:form-urlencoded', 'a: 1\nb: é']] },
  'zero-size': { auth: 'akamai-edgegrid', method: 'post', body: 'text', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('131072', '0')], ['body:text', 'some text']] },
  'negative-size': { auth: 'akamai-edgegrid', method: 'post', body: 'text', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('131072', '-2')], ['body:text', 'some text']] },
  'bad-base': { auth: 'akamai-edgegrid', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace(/baseURL: .*/, "baseURL: http://it's bad")]] },
  'bad-url': { auth: 'akamai-edgegrid', url: 'http://a b', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')]] },
  redirect: { auth: 'akamai-edgegrid', url: reply({ status: 307, headers: { Location: '/echo?after=1' } }), blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')]] },
  file: { auth: 'akamai-edgegrid', method: 'post', body: 'file', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['body:file', 'file: @file(up.bin) @contentType(application/x-thing)']] },
  known: { auth: 'akamai-edgegrid', method: 'post', body: 'json', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n').replace('x-one,x-two', 'accept,content-type,user-agent,host,accept-encoding,content-length,connection')], ['body:json', '{}']] },
  put: { auth: 'akamai-edgegrid', method: 'put', body: 'json', blocks: [['auth:akamai-edgegrid', edge('nonce: n1\ntimestamp: 20240101T00:00:00+0000\n')], ['body:json', '{"a":1}']] }
}, { files: { 'up.bin': 'some bytes' } });
const oauth1 = (o = {}) => ['auth:oauth1', Object.entries({ consumer_key: 'ck', consumer_secret: 'cs', access_token: 'at', token_secret: 'ts', callback_url: '', verifier: '', signature_method: 'HMAC-SHA1', private_key: '', timestamp: '1700000000', nonce: 'fixed', version: '1.0', realm: '', placement: 'header', include_body_hash: 'false', ...o }).map(([k, v]) => `${k}: ${v}`).join('\n')];
requests('auth-oauth1', {
  header: { auth: 'oauth1', url: `${HOST}/echo?b=2&a=x y`, blocks: [oauth1({ realm: 'here' })] },
  sha256: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'HMAC-SHA256', verifier: 'v', callback_url: 'http://example.com/cb' })] },
  sha512: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'HMAC-SHA512' })] },
  plaintext: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'PLAINTEXT', consumer_secret: 'c&s' })] },
  query: { auth: 'oauth1', url: `${HOST}/echo?a=1`, blocks: [oauth1({ placement: 'query' })] },
  body: { auth: 'oauth1', method: 'post', body: 'formUrlEncoded', blocks: [oauth1({ placement: 'body' }), ['body:form-urlencoded', 'x: 1\ny: a b']] },
  'body-json': { auth: 'oauth1', method: 'post', body: 'json', blocks: [oauth1({ placement: 'body' }), ['body:json', '{"a":1}']] },
  'hash-file': { auth: 'oauth1', method: 'post', body: 'file', blocks: [oauth1({ include_body_hash: 'true' }), ['body:file', 'file: @file(up.bin) @contentType(application/x-thing)']] },
  'hash-none': { auth: 'oauth1', method: 'post', blocks: [oauth1({ include_body_hash: 'true' })] },
  hash: { auth: 'oauth1', method: 'post', body: 'json', blocks: [oauth1({ include_body_hash: 'true' }), ['body:json', '{"a":1}']] },
  generated: { auth: 'oauth1', blocks: [oauth1({ timestamp: '', nonce: '', signature_method: 'PLAINTEXT' })] },
  rsa: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'RSA-SHA1', private_key: 'not a key' })] },
  minimal: { auth: 'oauth1', blocks: [oauth1({ access_token: '', token_secret: '' })] },
  'rsa-no-key': { auth: 'oauth1', blocks: [oauth1({ signature_method: 'RSA-SHA256' })] },
  'rsa-file': { auth: 'oauth1', blocks: [oauth1({ signature_method: 'RSA-SHA512', private_key: '@file(none.pem)' })] },
  unknown: { auth: 'oauth1', blocks: [oauth1({ signature_method: 'HMAC-MD5' })] },
  'no-consumer': { auth: 'oauth1', blocks: [oauth1({ consumer_key: '', consumer_secret: '' })] }
}, { files: { 'up.bin': 'some bytes' } });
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
  refused: { auth: 'oauth2', blocks: [oauth2({ access_token_url: 'http://127.0.0.1:1/' })] },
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
add('persist-env-null', saving('bru.setEnvVar("a", null); bru.setEnvVar("keep", NaN); bru.setEnvVar("new", 1 / 0); bru.setEnvVar("none", undefined)'), ['run', '--env', 'Test']);
add('persist-env-all', saving('bru.deleteAllEnvVars()'), ['run', '--env', 'Test']);
add('persist-env-json', { 'e.json': JSON.stringify({ name: 'J', variables: [{ name: 'a', value: 'json', enabled: true, type: 'text', secret: false }] }, null, 2), 'a.bru': bru('a', { blocks: [after('bru.setEnvVar("a", "x"); bru.setEnvVar("b", "y")')] }) }, ['run', '--env-file', 'e.json']);
add('persist-env-yml', { 'e.yml': 'name: Y\ncolor: red\nvariables:\n  - name: a\n    value: one\n  - name: off\n    value: two\n    disabled: true\n  - secret: true\n    name: token\n    description: from the vault\n  - name: count\n    value:\n      type: number\n      data: "3"\nexternalSecrets:\n  type: vault\n  variables:\n    - name: remote\n      path: a/b\n', 'a.bru': bru('a', { url: show(['a', 'off']), blocks: [after('bru.setEnvVar("a", "yes: no"); bru.setEnvVar("b", "multi\\nline"); bru.setEnvVar("n", 5)')] }) }, ['run', '--env-file', 'e.yml']);
add('persist-collection', { 'collection.bru': `${block('meta', 'name: parity')}\n${block('vars:pre-request', 'a: 1\n~off: 2')}\n${block('docs', 'text')}`, 'a.bru': bru('a', { blocks: [after('bru.setCollectionVar("a", "changed"); bru.setCollectionVar("b", "new"); console.log(bru.getAllCollectionVars(), bru.hasCollectionVar("b"))')] }) });
add('persist-collection-new', { 'a.bru': bru('a', { blocks: [after('bru.setCollectionVar("b", "new"); bru.setCollectionVar("c", null)')] }) });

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
  read: { url: reply({ status: 201, reason: 'Made', headers: { 'X-One': '1', 'Content-Type': 'application/json' }, body: '{"a":{"b":[{"c":1},{"c":2}]},"s":"é"}' }), blocks: [after(`for (const f of ["getStatus","getStatusText","getHeaders","getBody","getUrl","getSize","getDataBuffer"]) try { console.log(f, res[f]()); } catch (e) { console.log(f, e.message); }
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
await bru.sendRequest({ url: "http://127.0.0.1:1/" }).catch((e) => console.log(e.message, e.code));
await bru.sendRequest({ url: "${HOST}/reply?body=cb" }, (err, res) => console.log(err, res.data));`)] }
}, { env: { PARITY: 'yes' } });
requests('script-jwt', {
  callbacks: { blocks: [script(`const jwt = require("jsonwebtoken"); const say = (n) => (...a) => console.log(n, a.map((x) => x instanceof Error ? [x.name, x.message] : typeof x === "string" ? x.split(".").length : x));
jwt.sign({ a: 1 }, "s", say("sign")); jwt.sign({ a: 1 }, "s", { algorithm: "HS512" }, say("options")); jwt.sign({ a: 1 }, "", say("no secret")); jwt.sign({ a: 1 }, "s", { algorithm: "nope" }, say("bad algorithm"));
const token = jwt.sign({ a: 1, iat: 1 }, "s", { noTimestamp: false }); jwt.verify(token, "s", say("verify")); jwt.verify(token, "s", { algorithms: ["HS256"], complete: true }, say("complete")); jwt.verify(token, "x", say("wrong secret")); jwt.verify("nope", "s", say("malformed")); jwt.verify(token, "s", { algorithms: ["RS256"] }, say("wrong algorithm"));
await bru.sleep(20);`)] },
  thrown: { blocks: [script(`${'const t = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, e.name, e.message, e instanceof Error); } };'}
const jwt = require("jsonwebtoken"); t("exported", () => Object.keys(jwt)); t("sign", () => jwt.sign({ a: 1, iat: 1 }, "s")); t("no secret", () => jwt.sign({ a: 1 })); t("verify", () => jwt.verify(jwt.sign({ a: 1, iat: 1 }, "s"), "s")); t("wrong", () => jwt.verify(jwt.sign({ a: 1 }, "s"), "x")); t("expired", () => jwt.verify(jwt.sign({ a: 1, exp: 5 }, "s"), "s")); t("early", () => jwt.verify(jwt.sign({ a: 1, nbf: 4e9 }, "s"), "s")); t("malformed", () => jwt.verify("a.b.c", "s")); t("none", () => jwt.verify()); t("decode", () => jwt.decode(jwt.sign({ a: 1, iat: 1 }, "s"))); t("decode complete", () => jwt.decode(jwt.sign({ a: 1, iat: 1 }, "s"), { complete: true }).header); t("decode bad", () => jwt.decode("nope")); t("decode none", () => jwt.decode()); t("text", () => jwt.verify(jwt.sign("just text", "s"), "s")); t("claims", () => jwt.sign({ iat: 1 }, "s", { expiresIn: "1h", audience: "a", issuer: "i", subject: "s", jwtid: "j", keyid: "k", header: { x: 1 } }));`)] }
});
const attempt = 'const t = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, "threw", e?.message ?? e); } };\n';
const attempts = 'const a = async (name, f) => { try { console.log(name, await f()); } catch (e) { console.log(name, "threw", e?.message ?? e); } };\n';
const reads = (l) => `${attempt}const l = ${l};
t("count", () => l.count()); t("all", () => l.all()); t("toJSON", () => l.toJSON()); t("toObject", () => l.toObject()); t("toString", () => l.toString()); t("text", () => JSON.stringify(l));
for (const k of ["x-a", "X-A", "x-off", "none", "", undefined, null, 5, {}, { key: "X-A" }, { key: "x-a", value: "1" }, { key: "X-A", value: "2" }]) for (const f of ["get", "has", "one", "indexOf"]) t(f + " " + JSON.stringify(k), () => l[f](k));
t("has value", () => [l.has("X-A", "1"), l.has("x-a", "2"), l.has("X-A", undefined), l.has("X-A", null)]);
for (const i of [0, 1, -1, 99, "0", "x", undefined, null, 0.5]) t("idx " + i, () => l.idx(i));
t("each", () => l.each((h, i) => console.log(i, h.key))); t("each this", () => l.each(function (h) { console.log(this.n, h.key); }, { n: 1 }));
t("filter", () => l.filter((h) => h.value === "1")); t("find", () => l.find((h) => h.value === "1")); t("find none", () => l.find(() => false)); t("map", () => l.map((h) => h.key)); t("reduce", () => l.reduce((n, h) => n + h.key, ""));
t("reduce bare", () => l.reduce((n, h) => typeof n)); t("each nothing", () => l.each()); t("map text", () => l.map("x"));\n`;
const headed = [['headers', 'X-A: 1\nX-B: b c\n~X-Off: off\nX-A: 1b\nx-empty: ']];
requests('script-header-list', {
  read: { blocks: [...headed, script(reads('req.headerList'))] },
  add: { blocks: [...headed, script(`${attempt}const l = req.headerList; const show = () => console.log(l.all(), req.getHeaders());
for (const v of [{ key: "X-New", value: "n" }, { key: "x-a", value: "other" }, "X-Text: from text", "no colon", ": empty name", "", undefined, null, 5, {}, { key: "" }, { key: "X-No-Value" }, { key: "X-Null", value: null }, { key: "X-Number", value: 5 }, { key: "X-Dis", value: "d", disabled: true }, { key: "x-off", value: "on now" }, ["X-Array", "1"], { name: "X-Name", value: "1" }]) { t("add " + JSON.stringify(v), () => l.add(v)); } show();`)] },
  upsert: { blocks: [...headed, script(`${attempt}const l = req.headerList; const show = () => console.log(l.all(), req.getHeaders());
for (const v of [{ key: "x-b", value: "new" }, "X-Text: from text", "X-A: again", "no colon", undefined, null, 5, {}, { key: "X-Off", value: "on" }, { key: "X-Dis", value: "d", disabled: true }]) { t("upsert " + JSON.stringify(v), () => l.upsert(v)); } t("two", () => l.upsert("X-Two", "2")); t("two odd", () => l.upsert("X-Odd", { a: 1 })); show();`)] },
  remove: { blocks: [...headed, script(`${attempt}const l = req.headerList; const show = () => console.log(l.all(), req.getHeaders());
t("name", () => l.remove("x-b")); show(); t("off", () => l.remove("X-OFF")); show(); t("function", () => l.remove((h) => h.value === "")); show(); t("object", () => l.remove({ key: "X-A" })); show(); for (const v of [undefined, null, 5, "", {}, [], "none"]) t("remove " + JSON.stringify(v), () => l.remove(v)); show(); l.add({ key: "X-B", value: "back" }); show();`)] },
  clear: { blocks: [...headed, script(`${attempt}const l = req.headerList; t("clear", () => l.clear()); console.log(l.all(), l.count(), l.toString(), req.getHeaders()); l.add("X-After: 1");`)] },
  populate: { blocks: [...headed, script(`${attempt}const l = req.headerList; const show = () => console.log(l.all(), req.getHeaders());
t("text", () => l.populate("X-A: ignored\\r\\nX-P: 1\\n\\nbroken\\nX-Q: a:b\\n")); show(); t("array", () => l.populate([{ key: "X-R", value: "r" }, { key: "x-b", value: "ignored" }, null, { value: "no key" }, "X-S: text", { key: "X-D", value: "d", disabled: true }])); show(); for (const v of [undefined, null, 5, {}]) t("populate " + v, () => l.populate(v)); show();`)] },
  repopulate: { blocks: [...headed, script(`${attempt}const l = req.headerList; const show = () => console.log(l.all(), req.getHeaders()); t("repopulate", () => l.repopulate("X-Only: 1\\nX-Two: 2")); show(); t("list", () => l.repopulate([{ key: "X-A", value: "back" }])); show(); t("nothing", () => l.repopulate()); show();`)] },
  assimilate: { blocks: [...headed, script(`${attempt}const l = req.headerList; const show = () => console.log(l.all(), req.getHeaders()); t("list", () => l.assimilate([{ key: "x-a", value: "over" }, { key: "X-Z", value: "z" }])); show(); t("prune", () => l.assimilate([{ key: "X-Z", value: "zz" }, { key: "X-Off", value: "o" }], true)); show(); for (const v of [undefined, null, 5, "X-T: 1", {}, [null], [{}], []]) t("assimilate " + JSON.stringify(v), () => l.assimilate(v, true)); show(); t("own", () => l.assimilate(l)); show();`)] },
  mixed: { blocks: [...headed, script('req.setHeader("X-Set", "1"); req.deleteHeader("X-B"); req.headerList.add("x-late: 2"); console.log(req.headerList.all()); req.setHeaders({ "X-Whole": "w" }); console.log(req.headerList.all(), req.getHeaders()); req.deleteHeaders(["x-whole"]); console.log(req.headerList.count(), req.headers);')] },
  response: { url: reply({ headers: { 'X-A': '1', 'X-B': 'b c', 'Set-Cookie': ['one=1; Path=/', 'two=2; Path=/'] } }), blocks: [after(`${reads('res.headerList').replace('t("all", () => l.all()); t("toJSON", () => l.toJSON());', 't("names", () => l.all().map((h) => h.key).sort());').replace(/t\("(toObject|toString|text|reduce)".*?;(?= t\(|\n)/g, '')}
for (const f of ["add", "upsert", "remove", "clear", "populate", "repopulate", "assimilate"]) t(f, () => l[f]({ key: "X-N", value: "1" }));`)] }
}, { files: { 'collection.bru': block('headers', 'X-Collection: c\n~X-Collection-Off: o') } });
requests('script-cookie-list', {
  '1-set': { url: reply({ headers: { 'Set-Cookie': ['a=1; Path=/', 'b=2; Path=/; HttpOnly', 'x-a=1; Path=/', 'deep=3; Path=/deep', 'secure=4; Secure; Path=/'] } }) },
  '2-read': { blocks: [script(reads('bru.cookies').replace(/ t\("text".*?;(?=\n)/, ''))] },
  '3-write': { blocks: [script(`${attempts}const l = bru.cookies; const show = () => console.log(l.all());
for (const v of [{ key: "c", value: "3" }, { key: "a", value: "changed" }, { name: "n", value: "by name" }, { key: "p", value: "p", path: "/echo" }, { key: "h", value: "h", httpOnly: true, secure: true }, { key: "novalue" }, {}, null, 5, "text=1"]) await a("add " + JSON.stringify(v), () => l.add(v)); show();
await a("append", () => l.append({ key: "ap", value: "1" })); await a("upsert", () => l.upsert({ key: "ap", value: "2" })); await a("callback", () => l.add({ key: "cb", value: "1" }, (...x) => console.log("called", x))); await a("callback fails", () => l.add({ key: "cb2", value: "1" }, () => { throw new Error("in callback"); })); show();
await a("remove", () => l.remove("ap")); await a("remove none", () => l.remove("none")); await a("remove object", () => l.remove({ key: "cb" })); await a("delete", () => l.delete("a")); await a("delete callback", () => l.delete("b", (...x) => console.log("called", x))); show();`)] },
  '4-sent': {},
  '5-clear': { blocks: [script(`${attempts}await a("clear", () => bru.cookies.clear()); console.log(bru.cookies.all(), bru.cookies.count()); await a("clear callback", () => bru.cookies.clear((...x) => console.log("called", x)));`)] },
  '6-jar': { url: `${HOST}/echo/deep`, blocks: [script(`${attempts}const jar = bru.cookies.jar(); await a("set", () => jar.setCookie("${HOST}/echo/deep", "d", "1")); await a("get", async () => (await jar.getCookie("${HOST}/echo/deep", "d"))?.value); await a("has", () => jar.hasCookie("${HOST}/echo/deep", "d")); await a("callback", () => jar.getCookie("${HOST}/echo/deep", "d", (e, c) => console.log("called", e, c?.value)));
await a("set callback", () => jar.setCookie("${HOST}", "e", "5", (...x) => console.log("called", x))); await a("cookies callback", () => jar.getCookies("${HOST}", (e, c) => console.log("called", e, c.map((x) => x.key)))); await a("delete all", () => jar.deleteCookies("${HOST}")); await a("left", async () => (await jar.getCookies("${HOST}")).length); await a("clear", () => jar.clear()); await a("clear callback", () => jar.clear((...x) => console.log("called", x))); await a("delete callback", () => jar.deleteCookies("${HOST}", (...x) => console.log("called", x)));`)] },
  '7-own': { blocks: [['headers', 'Cookie: mine=1'], script(`${attempts}await a("set", () => bru.cookies.add({ key: "jar", value: "1" }));`)] },
  '8-dates': { blocks: [script(`${attempts}await bru.cookies.clear(); const dates = [new Date("2099-01-01T03:04:05.678Z"), "2099-01-01T03:04:05Z", "2099-01-01", "Thu, 01 Jan 2099 03:04:05 GMT", "01 Jan 2099 03:04:05 +0200", "2099", "2099-13-45", "", null, 0, 1, -1, 4070908800000, 1e20, "2001-01-01"];
for (let i = 0; i < dates.length; i++) await a(JSON.stringify(dates[i]), async () => { const key = "k" + i; await bru.cookies.add({ key, value: "v", expires: dates[i] }); return [bru.cookies.one(key)?.expires, (await bru.cookies.jar().getCookie("${HOST}/echo", key))?.expires]; });
const jar = bru.cookies.jar(); await jar.setCookies("${HOST}/echo", [{ key: "last", value: "1", creation: "2098-01-01T00:00:00Z" }, { key: "first", value: "2", creation: "2001-01-01T00:00:00Z", lastAccessed: "2001-01-01T00:00:00Z" }, { key: "text", value: "3", expires: "2098-02-03T04:05:06Z" }]); console.log((await jar.getCookies("${HOST}/echo")).map((c) => c.key).join(" "));`)] },
  '9-expired': { blocks: [script(`${attempts}const soon = new Date(Date.now() + 1000); await bru.cookies.add({ key: "soon", value: "1", expires: soon }); console.log(bru.cookies.has("soon")); await bru.sleep(1200); console.log(bru.cookies.has("soon"));`)] },
  '91-variable-url': { url: '{{base}}/echo', blocks: [['vars:pre-request', `base: ${HOST}`], script('console.log(bru.cookies.all().map((c) => c.key), bru.cookies.count());')] }
});
requests('script-utils', {
  sleep: { blocks: [script('const at = Date.now(); console.log(await bru.sleep(20)); console.log(Date.now() - at >= 15, await bru.sleep("5"), await bru.sleep(-1), await bru.sleep("x"), await bru.sleep(null));')] },
  shared: { blocks: [script(`${attempt}t("all", () => bru.getAllCollectionVars?.()); t("has", () => [bru.hasCollectionVar("one"), bru.hasCollectionVar("no")]); t("set", () => bru.setCollectionVar("two", { a: 1 })); t("empty", () => bru.setCollectionVar("", 1)); t("get", () => [bru.getCollectionVar("one"), bru.getCollectionVar("two")]); t("delete", () => bru.deleteCollectionVar("one")); t("delete none", () => bru.deleteCollectionVar("no")); t("after", () => [bru.hasCollectionVar("one"), bru.getCollectionVar("one"), bru.interpolate("{{one}} {{two}}")]); t("clear", () => bru.deleteAllCollectionVars()); t("cleared", () => [bru.hasCollectionVar("two"), bru.interpolate("{{two}}")]); t("again", () => bru.deleteAllCollectionVars());`)] },
  global: { blocks: [script(`${attempt}t("name", () => bru.getGlobalEnvName()); t("all", () => bru.getAllGlobalEnvVars()); t("has", () => [bru.hasGlobalEnvVar("g"), bru.hasGlobalEnvVar("no"), bru.hasGlobalEnvVar("__name__")]); t("reserved", () => bru.getGlobalEnvVar("__name__")); t("empty", () => bru.setGlobalEnvVar("", 1)); t("bad", () => bru.setGlobalEnvVar("a b", 1)); t("set", () => bru.setGlobalEnvVar("h", [1])); t("get", () => [bru.getGlobalEnvVar("g"), bru.getGlobalEnvVar("h")]); t("delete", () => bru.deleteGlobalEnvVar("g")); t("delete none", () => [bru.deleteGlobalEnvVar("no"), bru.deleteGlobalEnvVar("__name__")]); t("after", () => bru.getAllGlobalEnvVars()); t("clear", () => bru.deleteAllGlobalEnvVars()); t("cleared", () => [bru.getAllGlobalEnvVars(), bru.getGlobalEnvName()]); t("again", () => bru.deleteAllGlobalEnvVars());`)] },
  environment: { blocks: [script(`${attempt}t("name", () => bru.getEnvName()); t("all", () => bru.getAllEnvVars()); t("has", () => [bru.hasEnvVar("e"), bru.hasEnvVar("no"), bru.hasEnvVar("__name__")]); t("reserved", () => bru.getEnvVar("__name__")); t("reserved set", () => bru.setEnvVar("__name__", "x")); t("set", () => bru.setEnvVar("f", { a: "{{e}}" })); t("persist", () => bru.setEnvVar("p", 5, { persist: true })); t("get", () => [bru.getEnvVar("e"), bru.getEnvVar("f"), bru.interpolate("{{f.a}} {{f}}")]); t("delete", () => bru.deleteEnvVar("e")); t("delete none", () => [bru.deleteEnvVar("no"), bru.deleteEnvVar("__name__")]); t("after", () => bru.getAllEnvVars()); t("clear", () => bru.deleteAllEnvVars()); t("cleared", () => [bru.getAllEnvVars(), bru.getEnvName()]); t("again", () => bru.deleteAllEnvVars());`)] },
  runtime: { blocks: [script(`${attempt}t("reserved", () => bru.setVar("__name__", 1)); t("undefined", () => bru.setVar("u", undefined)); t("function", () => bru.setVar("fn", () => 1)); t("date", () => bru.setVar("d", new Date(0))); t("nested", () => bru.setVar("n", { a: { b: [1, "{{u}}"] } })); t("all", () => bru.getAllVars()); t("types", () => ["u", "fn", "d", "n"].map((k) => typeof bru.getVar(k))); t("in text", () => bru.interpolate("{{u}}|{{fn}}|{{d}}|{{n}}|{{n.a.b[0]}}|{{n.a.b[1]}}")); t("delete none", () => bru.deleteVar("no")); t("secret", () => bru.getSecretVar?.("x")); t("folder", () => bru.getFolderVar("x")); t("request", () => bru.getRequestVar("r"));`), ['vars:pre-request', 'r: own']] },
  oauth2: { auth: 'oauth2', blocks: [oauth2(), after(`${attempt}t("token", () => bru.getOauth2CredentialVar("$oauth2.credentials.access_token")); t("in text", () => bru.interpolate("{{$oauth2.credentials.access_token}}")); t("none", () => bru.getOauth2CredentialVar("none")); for (const v of ["credentials", "none", "", undefined, null, 5]) t("reset " + JSON.stringify(v), () => bru.resetOauth2Credential(v)); t("gone", () => bru.getOauth2CredentialVar("$oauth2.credentials.access_token")); t("all", () => bru.getAllOauth2CredentialVars?.());`)] },
  'oauth2-again': { auth: 'oauth2', blocks: [oauth2(), tests('console.log(req.getAuthMode()); test("token", () => expect(bru.getOauth2CredentialVar("$oauth2.credentials.access_token")).to.be.a("string"));')] }
}, { files: { 'collection.bru': block('vars:pre-request', 'one: 1'), 'environments/e.bru': env('e: env'), 'w/workspace.yml': 'name: w\n', 'w/environments/Global.yml': 'name: Global\nvariables:\n  - name: g\n    value: global\n    enabled: true\n' }, args: ['run', '--env', 'e', '--global-env', 'Global', '--workspace-path', 'w'] });
requests('script-request-parts', {
  odd: { url: '{{nowhere}}', blocks: [script(`${attempt}for (const u of ["${HOST}/a/b?x=1#h", "no scheme/x", "http://", "{{host}}/p?q", "", "http://h:1", "mailto:a@example.com"]) { req.setUrl(u); for (const f of ["getUrl", "getHost", "getPath", "getQueryString"]) t(f + " " + u, () => req[f]()); } req.setUrl("${HOST}/echo");`)] },
  modes: { blocks: [script(`${attempt}for (const h of [["Authorization", "Bearer x"], ["authorization", "Basic x"], ["Authorization", "Other x"], ["X-WSSE", "x"]]) { req.setHeader(h[0], h[1]); t(h.join(" "), () => req.getAuthMode()); req.deleteHeader(h[0]); } t("none", () => req.getAuthMode()); t("mode", () => req.getExecutionMode());`)] },
  body: { method: 'post', body: 'text', blocks: [['body:text', 'x'], script(`${attempt}for (const v of [{ a: 1 }, [1], "text", 5, true, null, undefined, new Uint8Array([1, 2]), new Date(0), () => 1]) { t("set", () => req.setBody(v)); t("get", () => req.getBody()); t("raw", () => req.getBody({ raw: true })); } req.setBody(new Uint8Array([104, 105]));`)] },
  json: { method: 'post', body: 'json', blocks: [['body:json', '{"a": {{n}}, "b": "{{s}}"}'], ['vars:pre-request', 'n: 5\ns: text'], script(`${attempt}t("get", () => req.getBody()); t("raw", () => req.getBody({ raw: true })); req.setBody('{"typed": "text"}'); t("text", () => req.getBody()); req.setBody("{broken"); t("broken", () => req.getBody()); req.setBody({ x: "{{s}}", y: ["{{n}}"] });`)] },
  settings: { url: reply({ status: 302, headers: { Location: '/echo' } }), blocks: [script(`${attempt}for (const v of [0, "3", -1, null, undefined, "x"]) t("redirects " + v, () => req.setMaxRedirects(v)); t("timeout", () => req.getTimeout()); req.setMaxRedirects(0); for (const v of [1500, 0, null, undefined]) { req.setTimeout(v); t("timeout " + v, () => req.getTimeout()); }`)] }
}, { env: { NOTHING: '1' } });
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
// What the script engine makes of dates that are not in the standard form.
const dates = ['2020-02-03', '2020-02', '2020', '2020-2-3', '2020-02-03T04:05', '2020-02-03T04:05Z', '2020-02-03T04:05:06.789123Z', '2020-02-03T04:05:06,7+02:00', '2020-02-03T04:05:06+0200', '2020-02-03T04:05:06+02', '2020-02-03T24:00Z', '2020-02-03T24:01Z', '2020-02-30', '2020-02-32', '2020-13-01', '2020-00-01', '2020-02-03T4:05Z', '2020-02-03t04:05:06z', '+002020-02-03T04:05:06Z', '-000001-02-03T04:05:06Z', '-000000-02-03T04:05:06Z', '2020-02-03 04:05', '2020-02-03 04:05:06', '2020-02-03 04:05:06.7', '2020-02-03 04:05:06+00', '2020-02-03 04:05+02:00', '2020-02-03 04:05Z', '2020-02-03 4:05pm', '12/25/2024', '12/25/2024 4:30pm', '12/25/2024 4:30 PM', '12/25/2024, 12:30:15 AM', '12/25/2024 13:30 AM', '25/12/2024', '12-25-2024', '12.25.2024', '12/25/24', '12/25/51', 'Dec 25, 2024', 'Dec 25, 2024 4:30pm', 'December 25 2024 16:30 GMT+2', '25 Dec 2024', '25-Dec-2024', '25 dec 24 10:00 EST', 'Wed, 25 Dec 2024 10:00:00 GMT', 'Wed Dec 25 2024 10:00:00 GMT-0500 (Eastern Standard Time)', 'Wednesday, December 25, 2024', 'Dec 2024', '10:30', '10:30 Dec 25 2024', '2024 Dec 25 10:30 PDT', '2024/12/25', '2024/12/25 10:30', '20241225', '1735120800', '1735120800000', 'Dec 25 2024 10:30\u221205:30', 'Dec\u00a025 2024', '32 1', '0 1', '12', '', ' ', 'now', 'Dec', '(note) Dec 25 2024 (again (and again))', 'Dec 25 2024 (open', 'Dec 25 2024)', '99', '0099-01-02', '99-01-02', '32-1-2', '2024-1-2-3', '+275760-09-13T00:00:00Z', '+275760-09-13T00:00:01Z', 'Feb 31 2024', '10:60', '25:00 Dec 25 2024', '10:30:60 Dec 25 2024'];
requests('script-dates', {
  read: { blocks: [script(`for (const text of ${JSON.stringify(dates)}) console.log(JSON.stringify(text), Date.parse(text), new Date(text).getTime());`)] },
  objects: { blocks: [script(`${attempt}class Day extends Date { next() { return new Day(this.getTime() + 864e5); } }
t("own", () => [new Day("Dec 25, 2024 4:30pm").next().toISOString(), new Day(5) instanceof Date, new Day(5).constructor === Day, new Date(5).constructor === Date]);
t("now", () => [new Date(), new Day(), new Date(Date.now()), Reflect.construct(Date, [])].map((d) => Math.abs(d.getTime() - Date.now()) < 5000));
t("names", () => [Date.name, Date.length, String(Date), Date.parse.name, Date.parse.length, Object.prototype.toString.call(new Date(5)), typeof Date()]);
t("numbers", () => [new Date(2020, 1).toISOString(), new Date(99, 0, 31, 25, 61, 61, 1001).toISOString(), new Date("2020", 1).toISOString(), new Date(null).getTime(), new Date(true).getTime(), Date.UTC(2020), Date.UTC(2020, 12, 32)]);
t("others", () => [new Date(new Date(7)).getTime(), new Date([2020]).getTime(), new Date({}).getTime(), new Date(undefined).getTime(), new Date(NaN).toJSON()]);
t("texts", () => { const d = new Date("2/3/2020 4:05:06 am"); return [String(d), d.toDateString(), d.toTimeString(), d.toUTCString(), d.toLocaleString(), d.toLocaleDateString(), d.toLocaleTimeString(), JSON.stringify({ d })]; });
t("symbol", () => new Date(Symbol("x"))); t("big", () => new Date(1n)); t("parse", () => Date.parse(Symbol("x"))); t("nothing", () => Date.parse()); t("invalid", () => new Date("x").toISOString()); t("call", () => Date.prototype.getTime.call({}));
bru.setVar("when", new Date("12/25/2024 4:30pm")); console.log(bru.getVar("when"), new Date("12/25/2024 4:30pm"));`)] }
});
// Values that differ in every run: scripts check them against the clock, and random ones for their form.
const uuid4 = '[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}', domain = '[a-z]+(-[a-z]+)+\\.(biz|com|info|name|net|org)', user = "[A-Z][\\w.-]+";
const sentence = '[A-Z][a-z]*( [a-z]+){2,9}\\.', paragraph = `${sentence}( ${sentence}){2}`, paragraphs = `${paragraph}(\\n${paragraph}){2}`, phone = '\\([2-9]\\d\\d\\) [2-9]\\d\\d-\\d{4}';
const prefix = '(Dr\\.|Miss|Mr\\.|Mrs\\.|Ms\\.)', suffix = '(Jr\\.|Sr\\.|I{1,3}|IV|V|MD|DDS|PhD|DVM)', common = '(pdf|mp2a?|mp3|mpga|m[23]a|wav|png|gif|jpe|jpe?g|mp4v?|mpg4|mpe|mpe?g|m[12]v|html?|shtml)', dir = '(/[\\w+]+)+';
const forms = {
  'guid randomUUID': uuid4, timestamp: '\\d{10}', isoTimestamp: '20\\d\\d-\\d\\d-\\d\\dT\\d\\d:\\d\\d:\\d\\d\\.\\d{3}Z', randomNanoId: '[\\w-]{21}', randomAlphaNumeric: '[0-9A-Za-z]', randomBoolean: 'true|false',
  randomInt: '\\d{1,3}|1000', randomColor: '[a-z]+( green| blue)?', randomHexColor: '#[0-9a-f]{6}', randomAbbreviation: '[A-Z\\d]{2,5}', randomIP: '(\\d{1,3}\\.){3}\\d{1,3}|([0-9a-f]{4}:){7}[0-9a-f]{4}', randomIPV4: '(\\d{1,3}\\.){3}\\d{1,3}',
  randomIPV6: '([0-9a-f]{4}:){7}[0-9a-f]{4}', randomMACAddress: '([0-9a-f]{2}:){5}[0-9a-f]{2}', randomPassword: '\\w{15}', 'randomLocale randomCountryCode': '[A-Z]{2}', randomUserAgent: '(Mozilla/5\\.0 \\(|Googlebot/2\\.1 \\(|FakerBot/\\d).+',
  randomProtocol: 'https?', randomSemver: '\\d(\\.[12]?\\d){2}', randomFirstName: "[A-Z][A-Za-z']+", randomLastName: "[A-Z][A-Za-z'-]+", randomFullName: `(${prefix} )?[A-Z][A-Za-z']+ [A-Z][A-Za-z'-]+( ${suffix})?`, randomNamePrefix: prefix, randomNameSuffix: suffix,
  'randomJobArea randomJobDescriptor randomJobType randomMonth randomDepartment': '[A-Z][a-z]+', randomJobTitle: '[A-Z][a-z]+( [A-Z][a-z]+){2}', randomPhoneNumber: phone, randomPhoneNumberExt: `${phone} x\\d{3}`, randomCity: "[A-Z][A-Za-z.'()/ -]+", randomStreetName: "[A-Z\\d][\\w.' -]+",
  randomStreetAddress: "[1-9]\\d{2,4} [A-Z\\d][\\w.' -]+", randomCountry: "[A-Z][A-Za-z,.'()& -]+", randomLatitude: '-?\\d{1,2}(\\.\\d{1,4})?', randomLongitude: '-?1?\\d{1,2}(\\.\\d{1,4})?',
  randomAvatarImage: 'https://(avatars\\.githubusercontent\\.com/u/\\d+|cdn\\.jsdelivr\\.net/gh/faker-js/assets-person-portrait/(fe)?male/512/\\d\\d?\\.jpg)', randomImageUrl: 'https://(loremflickr\\.com(/\\d{1,4}){2}\\?lock=\\d+|picsum\\.photos/seed/[0-9A-Za-z]{5,10}(/\\d{1,4}){2})',
  ...Object.fromEntries(['Abstract', 'Animals', 'Business', 'Cats', 'City', 'Food', 'Nightlife', 'Fashion', 'People', 'Nature', 'Sports', 'Transport'].map((kind) => [`random${kind}Image`, `https://loremflickr\\.com(/\\d{1,4}){2}/${kind.toLowerCase()}\\?lock=\\d+`])),
  randomImageDataUri: 'data:image/svg\\+xml;(charset=UTF-8,%3Csvg%20xmlns%3D.+%3C%2Ftext%3E%3C%2Fsvg%3E|base64,PHN2ZyB4bWxucz0[\\w+/]+={0,2})', randomBankAccount: '\\d{8}', randomBankAccountName: '[A-Z][a-z]+( [A-Z][a-z]+)? Account', randomCreditCardMask: '[A-Z]{2}\\d\\d\\*{9,30}[0-9A-Z]{2}',
  randomBankAccountBic: '[A-Z]{6}[0-9A-Z]{2}([0-9A-Z]{3})?', randomBankAccountIban: '[A-Z]{2}\\d\\d[0-9A-Z]{11,32}', randomTransactionType: 'deposit|invoice|payment|withdrawal', randomCurrencyCode: '[A-Z]{3}', randomCurrencyName: "[A-Z][A-Za-zí.'() -]+", randomCurrencySymbol: '\\S{1,4}',
  randomBitcoin: '[13][1-9A-HJ-NP-Za-km-z]{25,33}|bc1([02-9ac-hj-np-z]{39}|p[02-9ac-hj-np-z]{58})', 'randomCompanyName randomCompanySuffix': "[A-Z][A-Za-z']+( - [A-Z][A-Za-z']+| (Inc|LLC|Group|and Sons)|, [A-Z][A-Za-z']+ and [A-Z][A-Za-z']+)",
  'randomBs randomCatchPhrase': '[\\w/-]+( [\\w/-]+){2,7}', 'randomBsAdjective randomBsBuzz randomBsNoun randomCatchPhraseAdjective randomCatchPhraseDescriptor randomCatchPhraseNoun': '[\\w/-]+( [\\w/-]+){0,2}', 'randomDatabaseColumn randomDatabaseType randomDatabaseCollation randomDatabaseEngine': '\\w+',
  randomWeekday: '[A-Z][a-z]+day', randomDomainName: domain, randomDomainSuffix: 'biz|com|info|name|net|org', randomDomainWord: '[a-z]+(-[a-z]+)+', randomEmail: `${user}@(gmail|hotmail|yahoo)\\.com`, randomExampleEmail: `${user}@example\\.(com|net|org)`, randomUserName: user, randomUrl: `https://${domain}/?`,
  randomFileName: '\\w+\\.\\w+', 'randomFileType randomCommonFileType': 'application|audio|font|image|text|video', randomFileExt: '\\w+', randomCommonFileName: `\\w+\\.${common}`, randomCommonFileExt: common, randomFilePath: `${dir}/\\w+\\.\\w+`, randomDirectoryPath: dir, randomMimeType: '[a-z]+/[a-z\\d.+-]+',
  randomPrice: '[1-9]\\d{0,2}\\.\\d\\d|1000\\.00', 'randomProduct randomProductAdjective randomProductMaterial': '[A-Z][a-z]+', randomProductName: '[A-Z][a-z]+( [A-Z][a-z]+){2}', 'randomNoun randomVerb randomIngverb randomAdjective randomWord': '[\\w-]+( [a-z]+)?', randomPhrase: "[\\w',! -]+!",
  'randomWords randomLoremWords': '[a-z]+( [a-z]+){2}', randomLoremWord: '[a-z]+', randomLoremSentence: sentence, randomLoremSentences: `${sentence}( ${sentence}){1,5}`, randomLoremParagraph: paragraph, randomLoremParagraphs: paragraphs, randomLoremText: `${sentence}([ \\n]${sentence}){0,8}`, randomLoremSlug: '[a-z]+(-[a-z]+){2}', randomLoremLines: `${sentence}(\\n${sentence}){0,4}`
};
const header = 'const CryptoJS = require("crypto-js"), near = (ms) => Math.abs(ms - Date.now()) < 30000, header = (name) => res.getBody().headers.find((line) => line.toLowerCase().startsWith(name + ": ")).slice(name.length + 2);';
requests('script-now', {
  clock: { blocks: [script(`${attempt}const jwt = require("jsonwebtoken"), uuid = require("uuid"), moment = require("moment"), now = () => Date.now() / 1000;
const near = (seconds) => Math.abs(seconds - now()) < 30, value = (name) => bru.interpolate("{{$" + name + "}}"), day = 86400;
t("clocks", () => [Date.now() / 1000, new Date() / 1000, moment().unix(), moment.utc().valueOf() / 1000, +value("timestamp"), Date.parse(value("isoTimestamp")) / 1000].map(near));
t("signed", () => { const { iat, nbf, exp } = jwt.decode(jwt.sign({}, "s", { expiresIn: "1h", notBefore: 5 })); return [near(iat), nbf - iat, exp - iat]; });
for (const claims of [{ exp: now() - 5 }, { exp: now() + 60 }, { nbf: now() + 60 }, { nbf: now() - 5 }]) t(Object.keys(claims) + "", () => typeof jwt.verify(jwt.sign(claims, "s"), "s"));
const hex = (id, parts) => parseInt(parts.map((i) => id.split("-")[i]).join(""), 16), ticks = (text) => parseInt(text, 16) / 1e7 - 12219292800;
t("ids", () => { const [a, b, c] = uuid.v1().split("-"), [d, e, f] = uuid.v6().split("-"); return [ticks(c.slice(1) + b + a), ticks(d + e + f.slice(1)), hex(uuid.v7(), [0, 1]) / 1000].map(near); });
for (const [name, from, to] of [["randomDateFuture", 0, 366 * day], ["randomDatePast", -366 * day, 0], ["randomDateRecent", -day - 60, 0]]) t(name, () => Array.from({ length: 40 }, () => Date.parse(value(name)) / 1000 - now()).every((away) => away > from && away < to));`)] },
  forms: { blocks: [script(`for (const [names, form] of Object.entries(${JSON.stringify(forms)})) for (const name of names.split(" ")) {
  const drawn = Array.from({ length: 40 }, () => bru.interpolate("{{$" + name + "}}")), whole = new RegExp("^(" + form + ")$");
  console.log(name, drawn.find((value) => !whole.test(value)) ?? "as expected");
}
for (const name of ["guid", "randomNanoId", "randomPassword", "randomFullName", "randomEmail", "randomExampleEmail", "randomUserName", "randomStreetAddress", "randomBankAccountIban", "randomBitcoin", "randomImageUrl", "randomFilePath", "randomUrl", "randomLoremSlug"]) console.log(name, new Set(Array.from({ length: 40 }, () => bru.interpolate("{{$" + name + "}}"))).size > 35);`)] },
  sent: { method: 'post', body: 'json', blocks: [['headers', 'x-id: {{$guid}}'], ['body:json', '{ "text": "{{$randomLoremParagraphs}}", "agent": "{{$randomUserAgent}}", "id": "{{$guid}}", "n": {{$randomInt}}, "b": {{$randomBoolean}} }'],
    after(`const { text, agent, id, n, b } = JSON.parse(res.getBody().body), form = new RegExp(${JSON.stringify(`^${uuid4}$`)}); ${header}
console.log(text.split("\\n").length, agent.length > 10, form.test(id), form.test(header("x-id")), id !== header("x-id"), typeof n, typeof b);`)] },
  wsse: { auth: 'wsse', blocks: [['auth:wsse', 'username: u\npassword: p'], after(`${header} const [, digest, nonce, created] = header("x-wsse").match(/^UsernameToken Username="u", PasswordDigest="(.+)", Nonce="([0-9a-f]{32})", Created="(.+)"$/);
console.log(near(Date.parse(created)), Buffer.from(digest, "base64").toString() === CryptoJS.SHA1(nonce + created + "p").toString());`)] },
  digest: { auth: 'digest', url: `${HOST}/digest?q=1`, blocks: [['auth:digest', 'username: u\npassword: p'], after(`${header} const sent = header("authorization"), MD5 = (text) => CryptoJS.MD5(text).toString(), [nonce, response, nc, cnonce] = ["nonce", "response", "nc", "cnonce"].map((k) => sent.match(new RegExp(" " + k + '="?([^",]+)'))[1]);
console.log(cnonce.length, response === MD5([MD5("u:parity:p"), nonce, nc, cnonce, "auth", MD5("GET:/digest?q=1")].join(":")));`)] },
  oauth1: { auth: 'oauth1', url: `${HOST}/echo?a=1`, blocks: [oauth1({ timestamp: '', nonce: '' }), after(`${header} const sent = Object.fromEntries([...header("authorization").slice(6).split(", ")].map((pair) => pair.split("=")).map(([k, v]) => [k, decodeURIComponent(v.slice(1, -1))]));
const { realm, oauth_signature, ...signed } = { ...sent, a: "1" }, list = Object.keys(signed).sort().map((k) => k + "=" + encodeURIComponent(signed[k])).join("&");
console.log(Object.keys(sent).join(), near(sent.oauth_timestamp * 1000), sent.oauth_nonce.length, oauth_signature === CryptoJS.HmacSHA1(["GET", "${HOST}/echo", list].map(encodeURIComponent).join("&"), "cs&ts").toString(CryptoJS.enc.Base64));`)] },
  edgegrid: { auth: 'akamai-edgegrid', url: `${HOST}/echo?q=1`, blocks: [['auth:akamai-edgegrid', edge('nonce: \ntimestamp: \n')], after(`${header} const [, start, date, nonce, signature] = header("authorization").match(/^(EG1-HMAC-SHA256 client_token=akab-c;access_token=akab-a;)timestamp=([^;]+);nonce=([^;]+);signature=(.+)$/), { HmacSHA256, enc: { Base64 } } = CryptoJS;
const signed = ["GET", "http", "localhost:18099", "/echo?q=1", "", "", start + "timestamp=" + date + ";nonce=" + nonce + ";"].join("\\t");
console.log(near(Date.parse(date.replace(/(....)(..)(..T.+)\\+0000/, "$1-$2-$3Z"))), new RegExp(${JSON.stringify(`^${uuid4}$`)}).test(nonce), signature === HmacSHA256(signed, HmacSHA256(date, "c2VjcmV0").toString(Base64)).toString(Base64));`)] },
  aws: { auth: 'awsv4', blocks: [['auth:awsv4', 'accessKeyId: AK\nsecretAccessKey: SK\nsessionToken: \nservice: s3\nregion: eu-west-1\nprofileName: '], after(`${header} const sent = header("authorization"), date = header("x-amz-date"), day = date.slice(0, 8), names = sent.match(/SignedHeaders=([^,]+)/)[1], { SHA256, HmacSHA256 } = CryptoJS;
const request = ["GET", "/echo", "", ...names.split(";").map((k) => k + ":" + header(k)), "", names, SHA256("")].join("\\n"), key = [day, "eu-west-1", "s3", "aws4_request"].reduce((key, part) => HmacSHA256(part, key), "AWS4SK");
console.log(near(Date.parse(date.replace(/(....)(..)(..T..)(..)/, "$1-$2-$3:$4:"))), names, sent.endsWith("Signature=" + HmacSHA256(["AWS4-HMAC-SHA256", date, day + "/eu-west-1/s3/aws4_request", SHA256(request)].join("\\n"), key)));`)] }
}, { args: ['run'], plain: true });
// Where the original's engine names the property that cannot be read, and other words of its own.
requests('script-engine-errors', {
  reads: { blocks: [script(`const key = "k", o = { a: {}, f: (x) => x, l: [] }, nil = null, g = () => undefined;\n${tried(['o.b.c', 'o.b["c"]', 'o.b[key]', 'o.b[0]', 'o["b"].c', 'o[key].c', 'o[key][key]', 'o.b.c.d', 'o.a.b.c()', 'o.a.b[0]()', 'g().x', 'g()[key]', 'g("a b").x', 'g(o.a).x', 'o.f(o.b).x', 'o.f(o.b)[key]', '(o.a ?? 5).x.y', 'o.l[0].x', 'o.l[0][0]', 'o.l.find((x) => x.a).x', 'o?.b.c', 'o.b?.c.d', 'nil.x', 'nil[key]', 'nil[0]', 'nil.x()', 'o.b.c = 1', 'o.b[key] = 1', 'nil.x = 1', 'o.b.c++', 'delete o.b.c', 'delete o.b[key]', '`${o.b.c}`', '[...o.b]', '(({ x }) => x)(undefined)', '(({ x: { y } }) => y)({})', '(([x]) => x)()', 'new o.b.C()', 'Object.keys(o.b)', 'JSON.parse("{}").a.b', 'o /* .z */ . b\n.c', 'o.b[`c`]', 'o[Symbol.iterator].x'])}`)] },
  objects: { blocks: [script(`const frozen = Object.freeze({ a: 1 });\n${tried(['(() => { "use strict"; frozen.a = 2; })()', '(() => { "use strict"; delete frozen.a; })()', '(() => { "use strict"; frozen.b = 2; })()', 'Object.defineProperty({}, "a", { get() {}, value: 1 })', 'Object.defineProperty({}, "a", 5)', 'Object.defineProperty({}, "a", { get: 5 })', 'Object.defineProperty({}, "a", { set: 5 })', 'Object.create(5)', 'Object.setPrototypeOf({}, 5)', 'Object.setPrototypeOf(Object.prototype, {})', 'Object.assign(null)', 'Object.fromEntries(5)', 'Object.fromEntries([5])', '({}).x()', '5()', '({ ...null })', '"x" in 5', '({}) instanceof 5', 'Symbol() + ""', 'class A { constructor() { this.x = 1; } }\n&& A()', '[].reduce((a) => a)', 'new Array(-1)', 'Array.from(5)', '"a".repeat(-1)', '(5).toFixed(101)', '(5).toString(1)', '"a".normalize("x")', '1n + 1', 'BigInt(1.5)', 'BigInt("x")', 'JSON.stringify({ a: 1n })', 'JSON.parse("{a}")', 'JSON.parse("[1,]")', 'JSON.parse("")', 'decodeURIComponent("%")', 'new RegExp("(")', 'new RegExp("a", "gg")', '"a".matchAll(/a/)', 'new Map([1])', 'new Set(5)', 'new Set([1]).union(5)', 'new Set([1]).union({})', 'new WeakMap().set(1, 1)', 'new Proxy({}, null)', 'new Uint8Array(-1)', 'structuredClone({})', 'nope', 'nope()', 'Promise()', 'new Promise()', 'Reflect.ownKeys(5)'])}`)] },
  texts: { blocks: [script(`const words = ["a", "B", "b", "A", "é", "e\\u0301", "z", "Z", "ä", "10", "9", "", "😀", "ß", "ss"];
console.log(words.map((a) => words.map((b) => a.localeCompare(b)).join()), [...words].sort(), [...words].sort((a, b) => a.localeCompare(b)));
for (const [p, f, s] of [["(\\\\d+)-(?<n>\\\\w)", "g", "12-a 3-b"], ["(?<=\\\\$)\\\\d+", "", "a$42"], ["^\\\\p{Lu}\\\\p{L}*$", "u", "Élan"], ["σ", "i", "Σς"], ["\\\\w", "iu", "ſ"], ["[^a-c]", "g", "abcd"], ["(a)|(b)", "g", "ab"], ["a{2,3}?", "", "aaaa"], ["(?i:a)b", "", "Ab"], ["\\\\bfoo\\\\b", "", "a foo"], ["(a)\\\\1", "", "aa"], [".", "gu", "😀a"], [".", "g", "😀"], ["^b$", "m", "a\\nb"], ["a.b", "s", "a\\nb"], ["[\\\\p{L}--[a-z]]", "v", "aÉ"], ["a", "y", "ba"], ["a", "d", "ba"]]) { const x = new RegExp(p, f); console.log(p, JSON.stringify([s.match(x), s.replace(x, "[$&|$1|$<n>]"), s.split(x), x.exec(s)?.indices, x.lastIndex])); }`)] }
});
requests('script-timeouts', Object.fromEntries(['33.33', '"33.99"', '-5', '"-7.5"', '-0.5', 'NaN', '"5e1"', '" 40 "', '"abc"', '[40]', 'null', 'true', 'Infinity'].map((v, i) => [`${String(i).padStart(2, '0')}`, { url: `${HOST}/wait?ms=400`, blocks: [script(`req.setTimeout(${v}); console.log(req.getTimeout());`)] }])));
requests('script-tests', {
  many: { url: sample, blocks: [tests(`test("equal", () => expect(res.body.n).to.equal(6));
test("deep", () => expect(res.body.o).to.deep.equal({ k: "w" }));
test("type", () => expect(res.body.s).to.be.a("number"));
test("include", () => expect(res.body.l).to.include(9));
test("message", () => expect(1, "why").to.equal(2));
test("throws", () => { throw new Error("plain"); });
test("async", async () => { await new Promise((r) => setTimeout(r, 200)); expect(true).to.be.false; });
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
const uuid = require("uuid"); console.log(uuid.v4().length, uuid.validate("x"), uuid.v5("a", "6ba7b811-9dad-11d1-80b4-00c04fd430c8"), uuid.v5.URL, uuid.NIL);
const path = require("path"); console.log(Object.keys(path), path.resolve("/a", "..", "b"), path.resolve("/x", "./y//z/"), typeof path.join);
console.log(btoa("héllo".normalize("NFD").replace(/[^a-z]/g, "")), atob("aGk="), Buffer.from("é").toString("hex"), Buffer.from("aGk=", "base64").toString());
const jwt = require("jsonwebtoken"); const signed = jwt.sign({ a: 1, iat: 5 }, "secret"); console.log(signed, jwt.verify(signed, "secret"), jwt.decode(signed));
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
  local: { blocks: [script('const m = require("./lib/m"); console.log(m.double(4), m.name, require("./lib/m.js") === m);')] }, data: { blocks: [script('require("./data.json")')] },
  outside: { blocks: [script('require("../outside")')] }, missing: { blocks: [script('require("./lib/none")')] },
  broken: { blocks: [script('require("./lib/broken")')] }, throwing: { blocks: [script('require("./lib/throws")')] }
}, { files: { 'lib/m.js': 'const { base } = require("./base");\nmodule.exports = { double: (n) => n * base, name: "m" };\n', 'lib/base.js': 'exports.base = 2;\n', 'data.json': '{"d": 1}', 'lib/broken.js': 'module.exports = {{;\n', 'lib/throws.js': '\nthrow new Error("while loading");\n' } });
const parts = (list) => `for (const [name, v] of Object.entries(${list})) console.log(name, typeof v, Object.keys(v).filter((k) => !k.startsWith("_")).join());`;
requests('script-parts', { a: { method: 'post', body: 'json', blocks: [
  ['body:json', '{"a": 1}'], script(`${parts('{ req, headers: req.headerList, bru, cookies: bru.cookies, jar: bru.cookies.jar(), runner: bru.runner, console, axios: require("axios"), uuid: require("uuid"), test }')}\nconsole.log(req);`),
  after(`${parts('{ res, headers: res.headerList, req }')}\nconsole.log(res);`), tests(`${parts('{ res, req, expect }')}\ntest("x", () => {});`),
] } });
requests('script-timers', { all: { blocks: [script('const order = []; setTimeout(() => order.push("late"), 200); setTimeout(() => order.push("early"), 100); setTimeout(() => order.push("first"), 1); await new Promise((r) => setTimeout(r, 400)); console.log(order); setTimeout(() => console.log("after the script"), 1);')] }, cleared: { blocks: [script('const c = setTimeout(() => console.log("never"), 20); clearTimeout(c);')] }, interval: { blocks: [script('setInterval(() => {}, 5)')] } });
requests('script-onfail', { refused: { url: 'http://127.0.0.1:1/', blocks: [script('req.onFail((e) => { console.log("failed", e.message); bru.setVar("failed", "yes") })'), tests('test("never", () => {})')] }, next: { url: show(['failed']) }, bad: { blocks: [script('req.onFail("no function")')] } });
requests('script-globals', { all: { blocks: [script(`console.log(typeof process, typeof global, typeof globalThis, typeof window, typeof fetch, typeof URL, typeof URLSearchParams, typeof TextEncoder, typeof structuredClone, typeof crypto, typeof __dirname, typeof module, typeof exports, typeof eval, typeof WebAssembly, typeof queueMicrotask, typeof setImmediate, typeof Intl);
console.log(new Date(Date.UTC(2020, 0, 2)).toISOString(), (1234.5).toLocaleString(), [3, 1, 2].toSorted?.(), "abc".at(-1), Object.groupBy ? "groupBy" : "none");
console.log(JSON.stringify({ d: new Date(0), u: undefined, n: NaN, nested: [undefined] }), [1, 2, 3].includes(2), "é".normalize("NFD").length, "a-b".replaceAll("-", "+"));`)] } });

// ------------------------------------------------------------------ proxies
const proxied = { 'a.bru': bru('a', { url: 'http://example.com/x?y=1' }), 'local.bru': bru('local') };
const sent = (url) => script(`const r = await bru.sendRequest(${JSON.stringify(url)}); console.log(r.status, r.data);`);
// The frames of a trace name files of the original.
const trace = 'const shown = (n, e) => console.log(n, "|", e.name, "|", e.message, "|", e.code, "|", e.status, "|", Object.keys(e).join(), "|", String(e.stack).split("\\n").filter((l) => !/^ {4}at /.test(l)).join(" / "));';
const refusing = (list) => script(`${trace}\nfor (const [n, r] of Object.entries(${JSON.stringify(list)})) { try { console.log(n, (await bru.sendRequest(r)).status); } catch (e) { shown(n, e); } }`);
const to = (location) => `${HOST}/reply?status=302&h=Location:%20${encodeURIComponent(location)}`;
requests('script-send-errors', {
  '1-status': { blocks: [refusing({ missing: `${HOST}/reply?status=404`, broken: { url: `${HOST}/reply?status=500`, method: 'POST', data: { a: 1 } }, unchanged: `${HOST}/reply?status=304` })] },
  '2-options': { blocks: [refusing({ slow: { url: `${HOST}/wait?ms=1500`, timeout: 100 }, odd: { url: `${HOST}/echo`, timeout: 'x' }, scheme: 'ftp://x/y', address: 'nonsense', space: 'http://a b/', none: { method: 'GET' } })] },
  '3-network': { blocks: [refusing({ refused: 'http://127.0.0.1:1/x', unknown: 'http://parity.invalid/', plain: 'https://localhost:18099/', dropped: `${HOST}/drop`, garbled: `${HOST}/reply?body=x&h=Content-Encoding:%20gzip`, short: `${HOST}/reply?status=99` })] },
  '4-uncaught': { blocks: [sent('http://127.0.0.1:1/x')] },
  '5-uncaught-status': { blocks: [sent(`${HOST}/reply?status=404`)] },
});
requests('script-send-redirects', {
  '1-limits': { blocks: [refusing({ loop: to('#x'), one: { url: to('/echo'), maxRedirects: 1 }, none: { url: to('/echo'), maxRedirects: 0 }, scheme: to('ftp://x/'), refused: to('http://127.0.0.1:1/'), address: to('http://a b/') })] },
  '2-headers': { blocks: [script(`const headers = { Authorization: 'Basic eDp5', Cookie: 'a=1', 'X-A': '1', 'Proxy-Authorization': 'p' };
const go = async (url, more) => { try { const { data } = await bru.sendRequest({ url, headers: { ...headers, ...more }, ...(more?.config) }); console.log(...(data.headers ? [data.method, data.url, data.headers.join('; ')] : [data])); } catch (e) { console.log(e.name, e.message, e.code); } };
for (const url of ${JSON.stringify(['/echo', 'echo?x', '//localhost:18099/z', `${HOST}/q`, 'http://127.0.0.1:18099/echo', 'http://LOCALHOST:18099/echo', 'mailto:x', '?body=seen', HOST].map(to))}) await go(url);
await go('${to('/echo')}', { Host: '127.0.0.1:18099' });
await go('${to('/echo')}', { host: 'a b' });
await go('${to(`${HOST}/echo`)}', { host: '127.0.0.1:18099' });`)] },
  '3-body': { blocks: [script(`for (const method of ['POST', 'PUT', 'DELETE']) for (const status of [301, 303, 307]) { const { data } = await bru.sendRequest({ url: '${HOST}/reply?h=Location:%20/echo&status=' + status, method, data: { a: 1 }, auth: { username: 'u', password: 'p' } }); console.log(status, data.method, data.headers.join('; '), data.body); }`)] },
});
const proxy = (config, extra = {}) => ({ proxy: { inherit: false, config: { protocol: 'http', hostname: 'localhost', port: 18099, auth: { username: 'u', password: 'p w', disabled: true }, bypassProxy: '', ...config }, ...extra } });
add('proxy-collection', { ...proxied, 'bruno.json': config(proxy({})) });
add('proxy-collection-auth', { ...proxied, 'bruno.json': config(proxy({ auth: { username: 'u', password: 'p w' } })) });
add('proxy-collection-bypass', { ...proxied, 'bruno.json': config(proxy({ bypassProxy: 'localhost,*.example.org' })) });
add('proxy-collection-off', { 'local.bru': bru('local'), 'bruno.json': config(proxy({ port: 1 }, { disabled: true })) });
add('proxy-legacy', { ...proxied, 'bruno.json': config({ proxy: { enabled: true, protocol: 'http', hostname: 'localhost', port: 18099, auth: { enabled: true, username: 'u', password: 'p' }, bypassProxy: '' } }) });
add('proxy-noproxy-flag', { 'local.bru': bru('local'), 'bruno.json': config(proxy({ port: 1 })) }, ['run', '--noproxy']);
add('proxy-environment', { ...proxied, 'bruno.json': config({ proxy: { inherit: true, config: {} } }) }, ['run'], { env: { http_proxy: 'http://localhost:18099', no_proxy: 'localhost' } });
add('proxy-environment-user', proxied, ['run'], { env: { HTTP_PROXY: 'http://me:se%20cret@localhost:18099' } });
const far = 'http://parity.invalid/x?y=1';
const places = env('protocol: http\nhost: localhost\nport: 18099\nuser: me\nsecret: s:e c\nskip: parity.invalid');
const filled = { protocol: '{{protocol}}', hostname: '{{host}}', port: '{{port}}', auth: { username: '{{user}}', password: '{{secret}}' } };
add('proxy-variables', { 'far.bru': bru('far', { url: far }), 'sent.bru': bru('sent', { blocks: [sent(far)] }), 'environments/E.bru': places, 'bruno.json': config(proxy(filled)) }, ['run', '--env', 'E']);
add('proxy-variables-legacy', { 'far.bru': bru('far', { url: far }), 'environments/E.bru': places, 'bruno.json': config({ proxy: { enabled: true, ...filled, auth: { enabled: true, ...filled.auth } } }) }, ['run', '--env', 'E']);
// Variables in the list of exceptions count for `bru.sendRequest` only.
add('proxy-variables-bypass', { 'far.bru': bru('far', { url: far }), 'environments/E.bru': places, 'bruno.json': config(proxy({ bypassProxy: '{{skip}}' })) }, ['run', '--env', 'E']);
for (const [name, gaps] of Object.entries({
  'no-auth': { auth: undefined }, 'half-auth': { auth: { username: 'only' } }, 'no-port': { hostname: '255.255.255.255', port: null }, 'port-text': { port: 'x' },
  'no-protocol': { protocol: '' }, 'unknown-protocol': { protocol: 'gopher' }, 'no-host': { hostname: '' }, 'host-missing': { hostname: undefined },
})) {
  add(`proxy-gaps-${name}`, { 'far.bru': bru('far', { url: far }), 'sent.bru': bru('sent', { blocks: [sent(far)] }), 'bruno.json': config(proxy({ auth: { disabled: true }, ...gaps })) });
}
// Scripts choose their proxy by the beginning of the address as it is written.
const written = { http: 'http://far.test/x', caps: 'HTTP://far.test/x', blank: ' http://far.test/x', secure: 'https://far.test/x', caps2: 'HTTPS://far.test/x', based: { baseURL: 'http://far.test', url: '/x' }, based2: { baseURL: 'https://far.test', url: '/x' }, only: { baseURL: 'http://far.test' }, both: { baseURL: 'https://near.test', url: 'http://far.test/x' }, moved: to('https://far.test/x'), back: to('http://far.test/x') };
for (const [name, given] of Object.entries({ http: { http_proxy: HOST }, https: { https_proxy: HOST }, all: { http_proxy: HOST, https_proxy: HOST, no_proxy: 'localhost' } })) add(`proxy-scripts-${name}`, { 'a.bru': bru('a', { url: `${HOST}/echo`, blocks: [refusing(written)] }) }, ['run'], { env: given });
add('proxy-tunnel-refused', { 'a.bru': bru('a', { url: 'https://example.com/' }) }, ['run'], { env: { https_proxy: 'http://localhost:18099' } });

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
// What a collection's own file holds besides the variables that scripts change stays in it.
const whole = `${opencollection.trimEnd()} # a comment\n  version: "2"\nconfig:\n  proxy:\n    inherit: true\n    config:\n      protocol: http\n      hostname: ""\n      port: ""\n      auth:\n        username: ""\n        password: ""\n      bypassProxy: ""\nrequest:\n  headers:\n    - name: X-Base\n      value: "1"\n  auth:\n    type: bearer\n    token: t\n  variables:\n    - name: old\n      value: a\n    - name: off\n      value: b\n      disabled: true\n  scripts:\n    - type: before-request\n      code: |-\n        const x = 1;\n        // two\ndocs:\n  content: |\n    # Hello\n  type: text/markdown\nbundled: false\nextensions:\n  bruno:\n    ignore:\n      - node_modules\n      - .git\n`;
const ymlScript = (code) => yml('a', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - type: after-response\n      code: ${JSON.stringify(code)}\n`);
add('yml-persist-collection', { 'opencollection.yml': whole, 'a.yml': ymlScript('bru.setCollectionVar("old", 5); bru.setCollectionVar("fresh", { a: [1, "x"] }); bru.setCollectionVar("none", null); console.log(bru.getAllCollectionVars())') });
add('yml-persist-collection-new', { 'opencollection.yml': opencollection, 'a.yml': ymlScript('bru.setCollectionVar("fresh", "yes")') });
add('yml-persist-collection-delete', { 'opencollection.yml': whole, 'a.yml': ymlScript('bru.deleteAllCollectionVars()') });
add('yml-broken', { 'opencollection.yml': opencollection, 'a.yml': 'info:\n  name: a\n', 'c.yml': 'info:\n  name: c\n  type: other\n', 'b.yml': yml('b', `http:\n  method: GET\n  url: ${HOST}/echo\n`) });
// Files that are not YAML, and unusual ones that are.
const wrongYml = {
  quote: 'info:\n  name: "a\n  type: http\n', variable: yml('b', 'http:\n  method: GET\n  url: {{host}}/echo\n'), column: 'info:\n  name: c\n type: http\n', tab: 'info:\n\tname: d\n', twice: 'info:\n  name: e\n  name: e\n',
  bracket: 'info: [a, b\nhttp: c\n', documents: 'info: 1\n---\ninfo: 2\n', alias: 'info: *f\n', compact: 'info: name: g\n', long: `info:\n  name: h\ndocs: ${'long text '.repeat(9)}: x${' more'.repeat(9)}\n`, start: 'info:\n  type: http\n  - name: i\n', escape: 'info:\n  name: "\\j"\n'
};
add('yml-syntax-errors', { 'opencollection.yml': opencollection, ...Object.fromEntries(Object.entries(wrongYml).map(([name, text]) => [`${name}.yml`, text])), 'z.yml': yml('z', `http:\n  method: GET\n  url: ${HOST}/echo\n`) });
add('yml-unusual', {
  'opencollection.yml': `%YAML 1.2\n# first\n---\n${opencollection}...\n`,
  'a.yml': `{info: {name: 'it''s a', "type": http, seq: 0x1}, http: {method: &m GET, url: "${HOST}/echo\\\n  ?q=\\u00e9", headers: [{name: X-M, value: *m}, {name: X-B, value: a b\n c}]}}`,
  'b.yml': `# comment\ninfo: # another\n    name: >-\n        folded\n        name\n    type: !!str http\n    seq: 2\n? http\n:   method: POST\n    url: ${HOST}/echo\n    body:\n        type: text\n        data: |2+\n              indented\n            text\n\n\nruntime:\n    variables:\n    - name: plain\n      value: one\n        two\n\n        three\n    - {name: number, value: 1.50}\n    - {name: truth, value: True}\n    - {name: nothing, value: ~}\n    - {name: braces, value: {{braces}}}\n    scripts:\n    -   type: tests\n        code: >\n            console.log(["plain", "number", "truth",\n            "nothing", "braces"].map((n) => bru.getRequestVar(n)))\n`,
  'c.yml': '\ufeff' + yml('c', `http:\n  method: GET\n  url: ${HOST}/echo\n`, 3).replaceAll('\n', '\r\n')
});
add('yml-script-errors', {
  'opencollection.yml': opencollection,
  'before.yml': yml('before', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - type: before-request\n      code: |-\n        const a = 1;\n        nope.call();\n`, 1),
  'after.yml': yml('after', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - type: before-request\n      code: "true"\n    # the one that fails\n    - code: |\n\n        const b = 1;\n        throw new Error("after")\n      type: after-response\n`, 2),
  'tests.yml': yml('tests', `http:\n  method: GET\n  url: ${HOST}/echo\nruntime:\n  scripts:\n    - { type: 'tests', code: 'undefined.x' }\n`, 3)
});
add('yml-persist-env', { 'opencollection.yml': opencollection, 'environments/Test.yml': 'name: Test\nvariables:\n  - name: a\n    value: one\n', 'a.yml': yml('a', `http:\n  method: GET\n  url: ${HOST}/echo?a={{a}}\nruntime:\n  scripts:\n    - type: after-response\n      code: bru.setEnvVar("a", "two"); bru.setEnvVar("b", "three")\n`) }, ['run', '--env', 'Test']);

// ------------------------------------------------------------------ other item types
add('other-types', { 'g.bru': `${block('meta', 'name: g\ntype: grpc\nseq: 1')}\n${block('grpc', 'url: 127.0.0.1:1\nmethod: /a.B/C\nbody: grpc\nauth: none')}`, 'w.bru': `${block('meta', 'name: w\ntype: ws\nseq: 2')}\n${block('ws', 'url: ws://127.0.0.1:1\nbody: ws\nauth: none')}`, 'a.bru': bru('a', { at: 3 }), 'lib.js': 'nothing', 'notes.txt': 'x' });

// ------------------------------------------------------------------ broken files around the requests
const plain = { 'a.bru': bru('a', { at: 1 }), 'f/b.bru': bru('b', { at: 2 }) };
add('broken-collection-bru', { ...plain, 'collection.bru': 'headers {' });
add('broken-collection-and-requests', { ...plain, 'a.bru': 'meta {', 'f/folder.bru': 'headers {', 'f/c.bru': 'get {', 'collection.bru': 'vars {' }, ['run', '-r']);
add('broken-folder-bru', { ...plain, 'f/folder.bru': 'headers {' }, ['run', '-r']);
add('broken-folder-elsewhere', { ...plain, 'f/folder.bru': 'headers {' }, ['run', 'a.bru']);
const ymlPlain = { 'opencollection.yml': opencollection, 'a.yml': yml('a', `http:\n  method: GET\n  url: ${HOST}/echo\n`), 'f/b.yml': yml('b', `http:\n  method: GET\n  url: ${HOST}/echo\n`) };
add('yml-broken-collection', { ...ymlPlain, 'opencollection.yml': '- not\n- a map\n' });
add('yml-empty-collection', { ...ymlPlain, 'opencollection.yml': '# nothing\n' });
add('yml-broken-folder', { ...ymlPlain, 'f/folder.yml': 'just text\n' }, ['run', '-r']);
add('yml-empty-folder', { ...ymlPlain, 'f/folder.yml': '' }, ['run', '-r']);
add('yml-broken-environment', { ...ymlPlain, 'environments/Test.yml': 'just text\n' }, ['run', '--env', 'Test']);
add('yml-wrong-collection', { ...ymlPlain, 'opencollection.yml': `${opencollection}  "x: 1\n` });
add('yml-wrong-folder', { ...ymlPlain, 'f/folder.yml': 'info: {name: F\n' }, ['run', '-r']);
add('yml-wrong-environment', { ...ymlPlain, 'environments/Test.yml': 'name: Test\nvariables:\n- name: a\n value: b\n' }, ['run', '--env', 'Test']);
add('yml-empty-environment', { ...ymlPlain, 'environments/Test.yml': '' }, ['run', '--env', 'Test']);
add('yml-broken-env-file', { ...ymlPlain, 'e.yml': '[1, 2]\n' }, ['run', '--env-file', 'e.yml']);
const elsewhere = { 'bruno.json': config(), 'a.bru': globalUse };
const inWorkspace = (name, files) => cases.push({ name, args: ['run', '--global-env', 'Global', '--workspace-path', 'w', ...out], files: { ...elsewhere, ...files } });
inWorkspace('global-no-workspace-file', { 'w/readme.txt': 'nothing' });
inWorkspace('global-broken', { 'w/workspace.yml': workspace['workspace.yml'], 'w/environments/Global.yml': 'just text\n' });
inWorkspace('global-empty', { 'w/workspace.yml': workspace['workspace.yml'], 'w/environments/Global.yml': '' });
add('proxy-environment-invalid', { 'a.bru': bru('a') }, ['run'], { env: { http_proxy: ':::bad' } });
requests('empty-url', { empty: { url: '', blocks: [script('for (const f of ["getUrl", "getHost", "getPath", "getQueryString", "getPathParams"]) { try { console.log(f, req[f]()) } catch (e) { console.log(f, e.name, e.message) } }')] }, spaces: { url: '   ' }, slashes: { url: '//' }, next: {} });
const example = (body) => `${bru('a', { at: 1 })}\n${body}`;
add('examples', { 'a.bru': example('example {\n  name: One\n  description: d\n\n  request: {\n    url: http://localhost/x\n    method: get\n    mode: none\n  }\n\n  response: {\n    status: {\n      code: 200\n      text: OK\n    }\n\n    body: {\n      type: json\n      content: \'\'\'\n        {}\n      \'\'\'\n    }\n  }\n}\n') });
add('examples-empty', { 'a.bru': example('example {\n}\n') });

// ------------------------------------------------------------------ unusual requests
{
  /** Sends each request and prints what the server got, or how it failed. */
  const sending = (list) => script(`const list = ${JSON.stringify(list, null, 1)};
  for (const [name, one] of Object.entries(list)) {
    try {
      const { status, data, headers, config } = await bru.sendRequest(typeof one === 'string' ? one : { url: '${HOST}/echo', ...one });
      const got = data?.method && [data.method, data.url, data.headers.filter((h) => !/^(accept-encoding|connection|host: localhost)/i.test(h)), data.body];
      console.log(name, status, JSON.stringify(got ?? data), JSON.stringify(config.headers));
    } catch (e) {
      console.log(name, e.name, e.code ?? '', e.message, e.status ?? '', Object.keys(e).sort().join(), JSON.stringify(e.config?.headers));
    }
  }`);
  const named = (list) => Object.fromEntries(list.map((one, i) => [i + 1, one]));
  const onward = (status, where) => reply({ status, headers: { Location: where } });
  // (After `Trailer` without chunks the original leaves a connection open and never ends.)
  add('send-headers', { 'a.bru': bru('a', { blocks: [sending(named([
    { 'X-A': 1, 'x-a': 2, b: null, c: false, d: true, e: ['1', 2, null, false, ['3', '4']], g: '', h: { a: 1 }, i: [] },
    { common: { Accept: 'x', B: 1 }, GET: { accept: 'y' }, 'X-A': 1 }, { common: null, a: 1 }, { get: null, put: { a: 1 }, a: 2 },
    { Accept: null, 'User-Agent': false, 'accept-encoding': 'x' }, { 'X-A': 1, 'x-a': null }, { ' x ': ' a\tb\r\n c ', '': 'x', set: 'y' }, { a: 'é日本😀', b: '日本' },
    'A: 1\na: 2\r\nset-cookie: x\nSet-Cookie: y\nhost: mine\nhost: other', 'abc', 'Authorization: 1\nauthorization: 2', null, 5, [], [['a', 1], ['a', 2], ['a', 3], ['A', 4]], [['a']], ['ab'], [['Host', 'x']],
    { 'bad name': 'x' }, { Host: ['a', 'b'] }, { Host: '' }, { Cookie: ['a=1', 'b=2'] }
  ].map((headers) => ({ headers }))))] }) });
  // (A body longer than its `Content-Length` makes the answer depend on who is faster.)
  add('send-framing', { 'a.bru': bru('a', { blocks: [sending(named(['POST', 'GET'].flatMap((method) => ['abc', undefined].flatMap((data) => [
    { 'Content-Length': null }, { 'Transfer-Encoding': 'chunked' }, { 'transfer-encoding': ['gzip', 'chunked'] }, { 'Transfer-Encoding': 'gzip, chunked', 'content-length': 3 }, { Trailer: 'X', 'Transfer-Encoding': 'chunked' }
  ].map((headers) => ({ method, data, headers })))).concat([307, 303].flatMap((status) => [
    { url: onward(status, '/echo'), method: 'POST', data: { a: 1 }, headers: { 'X-A': ['1', '2'], 'Transfer-Encoding': 'chunked' } }, { url: onward(status, '/echo'), method: 'PUT', data: 'x', headers: { 'content-length': null } }
  ]))))] }) });
  const nested = { a: [1, 2], b: { c: [3, { d: null, e: true }], 'f{}': { g: 1 } }, 'h{}': [1], 'i[]': [1, [2]], 'j"\n': 'é' };
  add('send-bodies', { 'a.bru': bru('a', { blocks: [sending(named([
    ...[nested, { ...nested, 'i[]': [1, null, false, 1.50, 1e21], k: true }, {}, [], [1, [2]], 'text', '', 5].map((data) => ({ data, headers: { 'Content-Type': 'multipart/form-data' } })),
    ...[{ indexes: null }, { indexes: true }, { dots: true }, { metaTokens: false }, {}].map((formSerializer) => ({ data: nested, formSerializer, headers: { 'Content-Type': 'application/x-www-form-urlencoded' } })),
    { data: { a: 1 }, transformRequest: null }, { data: 'abc', transformRequest: [] }, { data: 'abc', maxBodyLength: 3 }, { data: 'abc', maxBodyLength: '2' }, { data: 'abc', maxBodyLength: null }, { method: 'A B' }, { method: 'custom', data: { a: 1 } }
  ].map((one) => ({ method: 'POST', ...one }))))] }) });
  add('send-parameters', { 'a.bru': bru('a', { blocks: [sending(named([
    ...[{ indexes: null }, { indexes: true }, { dots: true, indexes: true }, { metaTokens: false }, {}].map((paramsSerializer) => ({ params: nested, paramsSerializer })),
    { url: `${HOST}/echo?a#b`, params: { q: "a'b é" } }, { url: `${HOST}/echo?`, params: { q: 1 } }, { params: 'a=1' }, { params: 5 }, { url: `${HOST}/a/../echo?x='&y="`, params: { a: '..' } },
    { baseURL: `${HOST}/echo/`, url: '/x' }, { baseURL: `${HOST}/echo`, url: '' }, { baseURL: `${HOST}/echo?q=1`, url: 'x' }, { baseURL: `${HOST}/echo`, url: `${HOST}/other`, allowAbsoluteUrls: false }, { baseURL: `${HOST}/echo`, url: '//x' }, { baseURL: 'mailto:x', url: 'y' }
  ])) ] }) });
  add('send-odd-addresses', { 'a.bru': bru('a', { blocks: [sending(named(['https:example.com/a', 'http:localhost:18099/echo', 'HTTP://LOCALHOST:18099/echo', 'http:\\\\localhost:18099\\echo', ' http://localhost:18099/echo ', 'http://', 'https://', 'localhost:18099/echo', '//localhost:18099/echo', '/echo', 'http://local host/echo', 'http://[::1/echo', 'http:x?token=abc&api_key=1#frag', 'ftp:x', 'foo-bar://x', '', 'http:é?ü=1']))] }) });
  add('send-answers', { 'a.bru': bru('a', { blocks: [sending(named([
    ...['arraybuffer', 'text', 'json', 'odd'].flatMap((responseType) => [{ url: json({ a: 1 }), responseType }, { url: reply({ status: 404, body: 'no' }), responseType }]),
    ...['utf8', 'UTF-8', 'latin1', 'ascii', 'hex', 'base64', 'base64url', 'utf16le', 'odd'].map((responseEncoding) => ({ url: reply({ b64: Buffer.from('\ufeff\ufeff{"a":"é€"}').toString('base64') }), responseEncoding })),
    { url: reply({ body: '5' }), transitional: { forcedJSONParsing: false } }, { url: reply({ body: '{"a":}' }), responseType: 'json', transitional: { silentJSONParsing: false } }, { url: json([1]), transformResponse: null }, { url: json([1]), transformResponse: [] },
    { url: reply({ body: '12345' }), maxContentLength: 5 }, { url: reply({ status: 404, body: '123456' }), maxContentLength: '5' }, { url: reply({ body: '' }), maxContentLength: 0 }, { url: reply({ status: 404, body: 'x' }), validateStatus: null },
    { url: packed('gzip', zlib.gzipSync('{"a":1}')) }, { url: packed('x-odd', Buffer.from('abc')), decompress: false }, { url: `${HOST}/wait?ms=600`, timeout: 100, timeoutErrorMessage: 'slow' }, { url: `${HOST}/wait?ms=600`, timeout: '100', transitional: { clarifyTimeoutError: true } }
  ])) ] }) });
  /** An address that answers with these very bytes and hangs up. */
  const raw = (text) => `${HOST}/raw?b64=${encodeURIComponent(Buffer.from(text, 'latin1').toString('base64'))}`;
  const ok = (lines, body = 'hi', length = body.length) => `HTTP/1.1 200 OK\r\n${lines}Content-Length: ${length}\r\n\r\n${body}`;
  const chunked = (body, encoding = 'chunked', lines = '') => `HTTP/1.1 200 OK\r\n${lines}Transfer-Encoding: ${encoding}\r\n\r\n${body}`;
  const chunk = '2\r\nhi\r\n0\r\n\r\n';
  // (Damaged and cut off at once, the original reports whichever it notices first.)
  const packedReplies = [ok('Content-Encoding: gzip\r\n'), ok('Content-Encoding: gzip\r\n', zlib.gzipSync('{"a": 1}').toString('latin1').slice(0, 14), 99)];
  const both = [chunked(chunk, 'chunked', 'Content-Length: 1\r\n'), chunked('hi', 'gzip', 'Content-Length: 1\r\n'), chunked(chunk, 'chunked\r\nContent-Length: 1')];
  const answers = [
    ...['HTTP/1.1 200', 'HTTP/1.1 200 ', 'HTTP/1.1 200 Tout é b\x01en', 'HTTP/1.0 200 OK', 'HTTP/0.9 200 OK', 'HTTP/2.0 200 OK', 'RTSP/1.0 200 OK', 'HTTP/1.1 099 Low', 'HTTP/1.1 999 High', '\r\n\nHTTP/1.1 200 OK'].map((line) => `${line}\r\n\r\nhi`),
    ...['HTTP/2 200 OK', 'HTTP/1.3 200 OK', 'HTTP/x.1 200', 'HTTP/1.x 200', 'HTTP/1.1  200 OK', 'HTTP/1.1\t200 OK', 'HTTP/1.1 20 OK', 'HTTP/1.1 2000 OK', 'http/1.1 200 OK', 'hello', 'HTTP/1.1 200 OK\r\n X: 1', 'HTTP/1.1 200 OK\rX: 1', 'HTTP/1.1 200 OK\nX: 1'].map((line) => `${line}\r\n\r\nhi`),
    '', 'HTTP/1.1 200 OK', 'HTTP/1.1 200 OK\r\nX: 1\r\n', 'HTTP/1.1 200 OK\r\nX: 1\r\n\n',
    ...['X: a\tb\t \r\n', 'X:a\r\nX:\r\nx: \t\r\n', 'X: é ÿ\r\n', '__proto__: a\r\nconstructor: b\r\nhas: c, \r\n', 'Set-Cookie: a \r\nset-cookie: b\r\nAge: 1\r\nage: 2\r\nCookie: a\r\ncookie: b\r\n', "x!#$%&'*+-.^_`|~9: 1\r\n", 'Connection: upgrade\r\nUpgrade: x\r\n'].map((lines) => ok(lines)),
    ...['X: a\x01b\r\n', 'X: a\x7fb\r\n', 'X Y: a\r\n', 'X : a\r\n', 'Connection : a\r\n', ': a\r\n', 'nope\r\n', 'Xé: a\r\n', 'X: a\r\n b\r\n', 'X:\r\n b\r\n', 'X:\n', 'X: a\n', 'X: a\rb\r\n', 'X:\rb\r\n', 'Content-Length: 2\r\n', `X: ${'a'.repeat(17000)}\r\n`].map((lines) => ok(lines)),
    ...['x', '-1', '+2', '2 2', '', '2 \t', '99999999999999999999999', '2\x01'].map((length) => ok('', 'hi', length)),
    ...[chunk, '2;a;b=c;d="e\\"f"\r\nhi\r\n0\r\nX: 1\r\n\r\n', '02\r\nhi\r\nA\r\n0123456789\r\n0\r\n\r\n', '2 \r\nhi', 'zz\r\nhi', '2\nhi', '2\r\nhi!', '2\r\nhi\n', '2\r\nhi\r!', '10000000000000000\r\nhi', '2; a\r\nhi', '2;a b\r\nhi', '2;a="b"c\r\nhi', '2;a="\x01"\r\nhi', '2;a=é\r\nhi', '2;a\nhi', '2\r\nhi\r\n0\r\nX\r\n\r\n'].map((body) => chunked(body)),
    ...['Chunked \t', 'gzip, chunked', 'chunked\r\nTransfer-Encoding: chunked'].map((encoding) => chunked(chunk, encoding)), ...['chunked, gzip', 'chunkedx', 'identity', ''].map((encoding) => chunked('hi', encoding)), ...both,
    ok('', 'hi', 5), chunked('5\r\nhi'), chunked('2\r\nhi\r\n'), ...packedReplies, ok('') + '\r\n\n', ok('') + ' there', ok('Connection: x, close\r\n') + ' there', ok('') + ok(''), ok('') + ok('') + '!', 'HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nhi!',
    ...['HTTP/1.1 100 Continue', 'HTTP/1.1 103 Hints\r\nLink: x', 'HTTP/1.0 100 Continue', 'HTTP/1.1 101 Switching'].map((lines) => `${lines}\r\n\r\n${ok('')}`), 'HTTP/1.1 204 No\r\nContent-Length: 2\r\n\r\nhi', 'HTTP/1.1 304 No\r\n\r\n'
  ];
  const reading = (list, call) => script(`const list = ${JSON.stringify(list.map(raw))};
  for (const [i, url] of list.entries()) {
    try {
      const { status, statusText, data, headers } = await ${call}(url);
      console.log(i + 1, status, JSON.stringify([statusText, data, headers]));
    } catch (e) {
      console.log(i + 1, e.code, e.message, e.status);
    }
  }`);
  // (A `101` with `Upgrade` makes the original stop without a word.)
  add('replies-malformed', { 'a.bru': bru('a', { blocks: [reading(answers, 'bru.sendRequest')] }), 'b.bru': bru('b', { blocks: [reading([ok(''), ...both, ok('', 'hi', 5), ok('X Y: 1\r\n')], "require('axios').get")] }) });
  add('replies-malformed-requests', Object.fromEntries([ok('X: a\tb \r\n'), ok('X: a\x01\r\n'), ok('', 'hi', 5), chunked('5\r\nhi'), ...packedReplies, ok('') + ' there', both[0], `HTTP/1.1 100 Continue\r\n\r\n${ok('')}`, ''].map((text, i) => [`${i}.bru`, bru(`r${i}`, { url: raw(text), blocks: [after('console.log(res.getStatus(), JSON.stringify([res.getBody(), res.getHeaders()]));')] })])));
  const proxied = { host: 'localhost', port: 18099 };
  add('send-through-proxy', { 'a.bru': bru('a', { blocks: [sending(named([
    { proxy: proxied, params: { a: 1 }, headers: { Host: 'mine' } }, { url: 'http://u:p@nowhere.example:81/a?b=1#c', proxy: { hostname: 'localhost', port: '18099', protocol: 'http:', auth: 'a:b' } }, { url: onward(302, 'http://other.example/x'), proxy: { ...proxied, username: 'ü', password: 'a:b' } },
    { proxy: { ...proxied, auth: {} } }, { proxy: { ...proxied, auth: { username: 'u' } }, auth: { username: 5, password: 'y' } }, { url: 'https://secure.example/x', proxy: proxied }, { proxy: { host: '127.0.0.1', port: 1 } }, { proxy: false },
    ...['http://a.example/x', 'https://a.example/x'].flatMap((url) => [{ auth: 'abc' }, { auth: ':' }, { auth: 5 }, { port: 99999 }, { port: 'x' }, { protocol: 'socks5' }, { protocol: 5 }, { host: 'a b' }].map((more) => ({ url, proxy: { ...proxied, ...more } })))
  ])) ] }) });
  add('send-redirects', { 'a.bru': bru('a', { blocks: [sending(named([0, 1, 2, '1', '0', -1, null, 1.5].map((maxRedirects) => ({ url: onward(302, onward(301, `${HOST}/echo`)), maxRedirects }))))] }) });
  const seen = after('console.log(JSON.stringify(res.getBody()));');
  const sentWith = (list) => Object.fromEntries(Object.entries(list).map(([name, blocks], i) => [`${i + 1}-${name}`, { method: 'post', body: 'text', blocks: [...blocks, ['body:text', 'abc'], seen] }]));
  requests('headers-odd', sentWith({
    letters: [['headers', 'a: é\nb: 日本\nc: x日y\nd: a\tb\ne: a\u0001b\nf: a\u007fb\nset: g']], chunked: [['headers', 'Transfer-Encoding: chunked']], both: [['headers', 'Transfer-Encoding: gzip, chunked\nContent-Length: 3']], trailer: [['headers', 'Trailer: X']], name: [['headers', 'bad name: x']],
    lists: [script('req.setHeader("e", ["1", "日2", null, ["x", "y"]]); req.setHeader("Cookie", ["a=1", "b=2"]); req.setHeader("n", 5); req.setHeader("f", false); req.setHeader("o", { a: 1 }); req.setHeader("l", "a\\r\\n b ")')],
    unsized: [script('req.setHeader("Content-Length", null)')], removed: [script('req.deleteHeader("Content-Length"); req.deleteHeader("Accept")')], encoding: [script('req.setHeader("Accept-Encoding", false); req.setHeader("Host", "")')], host: [script('req.setHeader("Host", ["a", "b"])')],
    undefined: [script('req.setHeader("X-U", undefined); req.setHeader("X-N", null); console.log(req.getHeaders(), Object.keys(req.getHeaders()));')], colon: [script('req.deleteHeader("X-New: 5"); req.deleteHeader("x-b: 6"); req.setHeader("X-B", "1"); req.deleteHeader("User-Agent: 6");')]
  }));
  const user = ['auth:digest', 'username: user\npassword: pass'];
  const challenged = (value) => ({ auth: 'digest', url: `${HOST}/digest?challenge=${encodeURIComponent(value)}`, blocks: [user, seen] });
  requests('digest-odd-challenges', {
    '1-second': challenged('Basic realm="r", Digest realm="r", nonce="n"'), '2-spaced': challenged('  digest   realm = "r" , nonce = "n" '), '3-word': challenged('Digestive realm="r", nonce="n"'), '4-twice': challenged('Digest realm="r", nonce="n", Digest realm="s", nonce="m"'), '5-only': challenged('Digest'),
    ...Object.fromEntries(['AUTHORIZATION: x', 'Authorization: x', 'authorization: x', 'Authorization: '].map((own, i) => [`${i + 6}-own`, { auth: 'digest', url: `${HOST}/digest`, blocks: [['headers', own], user] }]))
  });
  const jarCalls = ['getCookie(U, "a")', 'getCookies(U)', 'hasCookie(U, "a")', 'setCookie(U, "a", "b")', 'setCookie(U, "__Host-a", "b")', 'setCookie(U, { key: "a", value: "1" })', 'setCookies(U, [{ key: "a", value: "1" }])', 'setCookies(U, [])', 'deleteCookies(U)', 'deleteCookie(U, "a")'];
  const ownCalls = ['get("a")', 'has("a")', 'toObject()', 'toString()', 'add({ key: "a", value: "1" })', 'remove("a")', 'clear()', 'add({})'];
  const trying = (calls) => calls.map((call) => `try { console.log(${JSON.stringify(call)}, JSON.stringify(await ${call}, (k, v) => (/creation|lastAccessed/.test(k) ? 'T' : v))); } catch (e) { console.log(${JSON.stringify(call)}, e?.name, e?.message ?? e); }`).join('\n');
  requests('cookies-odd-addresses', {
    '1-jar': { blocks: [script(['nope', 'http://ex mple.com/', 'file:///x', 'http://a.com/%zz', '//a.com', ' http://a.com/ '].map((u) => `{ const U = ${JSON.stringify(u)}; const jar = bru.cookies.jar(); console.log(U);\n${trying(jarCalls.map((c) => `jar.${c}`))} }`).join('\n'))] },
    '2-own': { url: 'localhost:18099/echo', blocks: [script(trying(ownCalls.map((c) => `bru.cookies.${c}`)))] }, '3-own': { url: '{{none}}/echo', blocks: [script(trying(ownCalls.map((c) => `bru.cookies.${c}`)))] }
  });
  requests('oauth2-odd-addresses', Object.fromEntries(['https:example.com/token', 'http:localhost:18099/token', 'http:u:p@h/x?token=1', 'mailto:x', 'nope', 'http://h h/'].map((address, i) => [`${i + 1}`, { auth: 'oauth2', blocks: [['auth:oauth2', `grant_type: client_credentials\naccess_token_url: ${address}\nclient_id: a\nclient_secret: b\nscope: \ncredentials_placement: body\ncredentials_id: credentials\ntoken_placement: header\ntoken_header_prefix: Bearer\nauto_fetch_token: true\nauto_refresh_token: false`]] }])));
  // A negative zero is not the zero that `eql` expects.
  add('negative-zero', { 'a.bru': bru('a', { method: 'post', url: reply({ body: '{"a":-0,"b":-0.0e+10,"c":[-0.0,-1e-400,0]}' }), body: 'json', blocks: [
    ['body:json', '{"x": -0.0e+10, "y": -0, "z": [-0.0, 1e400]}'],
    ['vars:post-response', 'first: res.body.a\nall: res.body'],
    ['assert', 'res.body.a: eq 0\nres.body.b: eq -0\nres.body.c: contains 0\nres.body.c[0]: neq 0\nres.body.a: isNumber\nres.body.a: in 0,1'],
    after(`const isNegative = (name, x) => console.log(name, Object.is(x, -0));
for (const [name, value] of Object.entries({ body: res.body.b, query: res('b'), item: res('c')[0], getBody: res.getBody().b, request: req.getBody().x, first: bru.getVar('first'), all: bru.getVar('all').a })) isNegative(name, value);
bru.setVar('set', -0); isNegative('set', bru.getVar('set')); console.log(res.body, JSON.stringify(res.body), String(res.body.a));`),
    tests(`test('eql', () => expect(res.getBody().a).to.eql(0)); test('deep', () => expect(res.body).to.eql({ a: 0, b: 0, c: [0, 0, 0] })); test('equal', () => expect(res.body.a).to.equal(0)); test('jsonBody', () => expect(res).to.have.jsonBody('a', 0));`)
  ] }) });
  const dates = ['2031-01-02', '2031-01-02T03:04Z', '2031-01-02T24:00:00Z', '2031-01-02T03:04:05.678901+02:00', 'Mon, 14 Nov 2033 22:13:20 GMT', '2031-W01-1', '2031-001T00:00Z', '20310102', '2031-13-01', '', 0, null, 1900000000000, [2031, 1, 2], { year: 2031 }];
  add('cookies-dates', { 'a.bru': bru('a', { blocks: [script(`const jar = bru.cookies.jar();
for (const [i, expires] of ${JSON.stringify(dates)}.entries()) {
  await jar.setCookie('http://a.com/', { key: 'k' + i, value: 'v', expires });
  const { expires: kept } = (await jar.getCookie('http://a.com/', 'k' + i)) ?? {};
  console.log(JSON.stringify(expires), typeof kept, typeof kept === 'string' ? kept.replaceAll(':', '.') : JSON.stringify(kept));
}`)] }) });
  // Text ends at its first NUL on the way into and out of the script engine.
  requests('text-with-nul', {
    '1-answer': { url: json({ a: 'x\0y', 'k\0l': ['\0', '\\\0z', 'q"\0"', '\\u0000'] }), blocks: [
      ['vars:post-response', 'whole: res.body\npart: res("a")'], ['assert', 'res.body.a: eq x\nres.getBody().a: eq x'],
      after(`console.log(JSON.stringify([res.body, res.getBody(), res('a'), res('..a[?]', (x) => x.length < 2), bru.getAllVars()])); res.setBody({ a: 'x\\0y' }); console.log(JSON.stringify([res.getBody(), res.getSize()]));`)
    ] },
    '2-request': { method: 'post', body: 'json', blocks: [['body:json', '{"a":"x\\u0000y"}'], script(`console.log('a\\0b', { a: 'a\\0b' }, ['\\0'], /\\0/); bru.setVar('s', 'a\\0b'); bru.setVar('o', { a: 'a\\0b' }); console.log(JSON.stringify([bru.getVar('s'), bru.getVar('o'), bru.interpolate('{{o}}|{{s}}'), req.getBody()]), req.getBody({ raw: true }));
req.setBody({ a: 'x\\0y', o: '{{o}}' }); req.setHeader('X-A', 'a\\0b'); const { data } = await bru.sendRequest({ url: '${HOST}/echo', method: 'POST', data: { a: 'x\\0y' } }); console.log(JSON.stringify([req.getBody(), req.getHeader('X-A'), data.body]));`), seen] },
    '3-binary': { url: reply({ b64: Buffer.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10, 0, 0, 0, 13, 0x49, 0xff]).toString('base64'), headers: { 'Content-Type': 'image/png' } }), blocks: [after('console.log(JSON.stringify([res.body, res.body.length, res.getSize()]));')] }
  });
  const onwards = (left) => (left ? onward(302, onwards(left - 1)) : `${HOST}/echo`);
  requests('numbers-odd', {
    '1-variables': { method: 'post', body: 'text', blocks: [
      ['body:text', '{{nan}} {{inf}} {{zero}}'], script("bru.setVar('nan', parseInt('x')); bru.setVar('inf', 1 / 0); bru.setVar('zero', -0); console.log(bru.interpolate('{{nan}} {{inf}} {{zero}}'), Object.values(bru.getAllVars()).map(String).join());"),
      after("console.log(res.body.body, String(bru.getVar('nan')), Object.is(bru.getVar('zero'), -0)); res.setBody(NaN); console.log(String(res.getBody()));"), tests("test('nan', () => expect(res.getBody()).to.be.NaN);")
    ] },
    '2-expressions': { url: json({ a: 1 }), blocks: [['vars:post-response', 'n: res.body.none / res.body.a\ni: 1 / 0\nm: n + 1'], after("console.log(['n', 'i', 'm'].map((k) => String(bru.getVar(k))).join());"), ['assert', 'bru.getVar("n"): isNull\n0 / 0: isNumber\n1 / 0: gt 5\n-0: eq 0']] },
    '3-request': { method: 'post', body: 'json', blocks: [['body:json', '{}'], script("req.setBody(Infinity); req.setHeader('X-N', NaN); console.log(String(req.getBody()), String(req.getHeader('X-N')));"), seen] },
    '4-redirects': { url: onwards(7), blocks: [script('req.setMaxRedirects(Infinity);'), seen] }
  });
  // A script sees the fields that have the expected type. The others are kept, and count.
  const fields = ['value: 5', 'value: 0', 'value: ""', 'value: null', 'value: { a: 1 }', 'value: ["a", 1]', 'value: "a;b"', 'secure: 1', 'httpOnly: "x"', 'hostOnly: true', 'pathIsDefault: false', 'extensions: ["a=b"]', 'extensions: "x"', 'sameSite: "Lax"', 'sameSite: 5',
    'maxAge: 1.5', 'maxAge: "5"', 'maxAge: 0', 'domain: ".example.com"', 'domain: "Example.COM"', 'domain: "example.com"', 'domain: "com"', 'domain: null', 'path: "a"', 'path: "/a"', 'path: "/x"', 'path: 5', 'key: 5', 'key: ""', 'key: "", name: "n"'];
  requests('cookies-fields', {
    '1-jar': { blocks: [script(`const jar = bru.cookies.jar(); const url = 'https://www.example.com/a/b/c';
${fields.map((field) => `try { await jar.setCookie(url, { key: 'k', value: 'v', ${field} }); } catch (e) { console.log(e.name, e.message); }
console.log(${JSON.stringify(field)}, JSON.stringify((await jar.getCookies(url)).map(({ creation, lastAccessed, ...c }) => c))); await jar.clear();`).join('\n')}`)] },
    '2-sent': { blocks: [script(`const jar = bru.cookies.jar(); const url = '${HOST}/echo'; for (const [i, value] of [5, 0, null, { a: 1 }, [1, 2], true].entries()) await jar.setCookie(url, { key: 'k' + i, value });
await jar.setCookie(url, 'p', 5); await jar.setCookie(url, { key: 'd', value: 'x', domain: '.localhost' }); await bru.cookies.add({ key: 'own', value: 7 });
console.log(JSON.stringify(bru.cookies.all()), bru.cookies.toString(), JSON.stringify(bru.cookies.toObject()), bru.cookies.has('k0', 5), bru.cookies.has('k0', '5'));`), seen] }
  });
  requests('script-odd-calls', { a: { url: reply({ headers: { 'X-A': '1' } }), blocks: [
    script(`bru.setVar('q', 'a"b'); bru.setVar('l', [1, 2]); ${trying(['bru.interpolate({ a: "{{q}}" })', 'bru.interpolate({ a: "{{l}}" })', 'bru.interpolate(["{{l}}", "{{q}}"])', 'bru.getGlobalEnvName()'])}`),
    after(`${trying(['res.headerList.remove((h) => h.key === "none")', 'res.headerList.remove((h) => h.key === "x-a")', 'res.headerList.remove("none")'])} res.setBody({ a: 1 }); console.log(res('a'), res.body, res.getBody());`)
  ] } });
  requests('servers-with-special-names', {
    '1-test': { url: 'http://test:18099/echo', blocks: [script('try { console.log(bru.cookies.all()); } catch (e) { console.log(e.name, e.message); } console.log(await bru.cookies.jar().setCookie("http://test/", "a", "b"));')] }, '2-example': { url: 'https://EXAMPLE/x' }, '3-below': { url: `${HOST}/echo`, blocks: [script('console.log(await bru.cookies.jar().getCookies("http://a.test/"));')] }
  });
  requests('addresses-of-files', { '1-file': { url: 'file:///etc/hostname' }, '2-redirected': { url: to('file:///etc/hostname') }, '3-ftp': { url: 'ftp://localhost/x' } });
}

requests('body-json-comments', Object.fromEntries(Object.entries({
  'open-string': '{\n  "a: 1, // note\n  "b": 2\n}',
  'open-template': '{ "a": `x, "b": 2 } // note',
  'open-comment': '{ "a": 1 } /* note',
  'open-regex': '{ "a": 1 / 2, "b": /x } // note',
  regex: '[/[/*]"/g, 4 / 2] // note',
  numbers: '[1a] // note',
  'odd-sign': '{ "a": 1 # 2 } // note',
  'odd-escape': '{ "a": "\\u12" } // note',
  nested: '{\n  "a": 1, // it\'s "here"\n  /* "b" */\n  "c": "\\"// kept", // {{v}}\n\n  // alone\n  "d": \'/* kept */\'\n}',
  'line-ends': '{\r\n  // alone\r\n  "a": 1, // note\r\n  "b": 2\r\n}',
  markup: '<a>\n  <!-- note -->\n  <b>// kept</b><!-- note -->\n</a>',
  html: '{ "a": 1 <!-- note\n--> note\n}',
  only: '// note',
  values: '{ "a": {{v}} // note\n}'
}).map(([name, text]) => [name, { method: 'post', body: 'json', blocks: [['body:json', text], ['vars:pre-request', 'v: "é // kept"']] }])));
requests('body-graphql-variables', Object.fromEntries(Object.entries({
  comments: '{ "a": 1, // note\n  "b": "// kept" }', open: '{ "a: 1 }', text: 'nope // note', list: '[1, 2] /* note */', markup: '<a/>', blank: '// note'
}).map(([name, text]) => [name, { method: 'post', type: 'graphql', body: 'graphql', blocks: [['body:graphql', 'query { a }'], ['body:graphql:vars', text]] }])));
{
  // Requests without a name or an address.
  const bare = (at, { url = `${HOST}/echo`, blocks = [] } = {}) =>
    [block('meta', `type: http\nseq: ${at}`), block('get', `${url && `url: ${url}\n`}body: none\nauth: none`), ...blocks.map((b) => block(...b))].join('\n');
  const show = script('console.log(typeof req.getName(), req.getName(), typeof req.getUrl(), req.getUrl(), Object.keys(req).slice(0, 9).join());');
  const nameless = {
    'a.bru': bare(1, { blocks: [show, after('bru.setNextRequest("")')] }), 'b.bru': bare(2, { blocks: [show, tests('test("no", () => expect(1).to.equal(2));')] }),
    'c.bru': bare(3, { blocks: [after('bru.runner.setNextRequest(req.getName())')] }), 'd.bru': bare(4)
  };
  add('no-name', nameless);
  add('no-name-bail', nameless, ['run', '--bail']);
  const lost = { 'a.bru': bare(1, { url: '', blocks: [show] }), 'b.bru': bare(2, { url: '', blocks: [['params:path', 'id: 1'], show] }), 'c.bru': bare(3, { url: '', blocks: [script(`req.setUrl("${HOST}/echo")`)] }), 'd.bru': bru('d', { at: 4 }) };
  add('no-address', lost);
  add('no-address-bail', lost, ['run', '--bail']);
  add('no-address-certificate', { ...lost, 'bruno.json': config({ clientCertificates: { enabled: true, certs: [{ domain: 'localhost', type: 'cert', certFilePath: 'a.pem', keyFilePath: 'b.pem' }] } }) });
}

// ------------------------------------------------------------------ the order of folders and requests
{
  // (No names that differ only in case, which some file systems cannot hold.)
  const names = ['beta', 'Alpha', 'alpha 2', 'alpha_2', 'alpha-2', 'alpha.2', 'alpha2', 'Alpha 10', "alpha's", 'alpha (copy)', 'alpha [old]', 'alpha, 3', 'alpha+4', '10 last', '9 before', '02 second', '#1', '$', '~x', 'ete', 'été', 'etf', 'Đăng nhập', 'dang ky', 'đăng ký', 'dz', 'åker', 'aker', 'zebra', 'ödla', 'odla', 'Straße', 'strasse 2', 'страница', 'Абзац', '用户', 'ω'];
  const files = Object.fromEntries(names.map((name, i) => [`${name}/r.bru`, bru(`r${i}`, { url: 'http://127.0.0.1:1/', at: 1 })]));
  add('order-of-folders', files, ['run', '-r'], { plain: true });
  for (const [name, env] of Object.entries({ swedish: { LANG: 'sv_SE.UTF-8' }, vietnamese: { LANG: 'C', LC_ALL: 'vi_VN' }, unknown: { LANG: 'nonsense' } })) add(`order-of-folders-${name}`, files, ['run', '-r'], { plain: true, env });
  // A request without a number counts as equal to all others, so the order depends on how the original sorts.
  const numbered = (i) => ({ [i % 4 ? 'seq' : 'other']: (i * 37) % 101 });
  const few = (i) => [block('meta', `name: r${i}\ntype: http\n${Object.entries(numbered(i)).map(([k, v]) => `${k}: ${v}`)}`), block('get', 'url: http://127.0.0.1:1/')].join('\n');
  for (const n of [20, 100]) add(`order-without-numbers-${n}`, Object.fromEntries(Array.from({ length: n }, (_, i) => [`r${String(i).padStart(3, '0')}.bru`, few(i)])), ['run'], { plain: true });
}

// ------------------------------------------------------------------ when nobody answers
const logins = { ntlm: 'username: u\npassword: p\ndomain: d', digest: 'username: u\npassword: p', basic: 'username: u\npassword: p' };
const nowhere = { refused: 'http://127.0.0.1:1/x', unknown: 'http://{{nothing}}/x', dropped: `${HOST}/drop`, address: 'http://' };
requests('nobody-answers', Object.fromEntries(Object.entries(nowhere).flatMap(([name, url]) => ['none', ...Object.keys(logins)].map((auth) => [`${name}-${auth}`, { url, auth, blocks: auth === 'none' ? [] : [[`auth:${auth}`, logins[auth]]] }]))));

// ------------------------------------------------------------------ prompts, which are listed in the order of the original
{
  const asks = (word) => `{{?${word}}}`;
  const rows = (names) => names.split(' ').map((name) => `${name}: ${asks(name)}`).join('\n');
  const oauth2 = (grant) => ['oauth2', [['auth:oauth2', `grant_type: ${grant}\n${rows('callback_url access_token_url refresh_token_url username password client_id client_secret scope credentials_id token_header_prefix')}\ncredentials_placement: body\ntoken_placement: header\nauto_fetch_token: true`], ['auth:oauth2:additional_params:access_token_req:headers', `h: ${asks('more')}`]]];
  const simple = (mode, names, rest = '') => [mode, [[`auth:${mode}`, rows(names) + rest]]];
  const all = {
    basic: simple('basic', 'username password'), bearer: simple('bearer', 'token'), digest: simple('digest', 'username password'), ntlm: simple('ntlm', 'username password domain'), wsse: simple('wsse', 'username password'),
    apikey: simple('apikey', 'key value', '\nplacement: header'), aws: simple('awsv4', 'accessKeyId secretAccessKey sessionToken service region profileName'),
    oauth1: simple('oauth1', 'consumer_key consumer_secret access_token token_secret callback_url verifier timestamp nonce realm', '\nsignature_method: HMAC-SHA1\nversion: 1.0\nplacement: header'),
    edgegrid: simple('akamai-edgegrid', 'access_token client_token client_secret nonce timestamp base_url headers_to_sign', '\nmax_body_size: 5'),
    client: oauth2('client_credentials'), password: oauth2('password'), code: oauth2('authorization_code'), implicit: oauth2('implicit'),
  };
  const headers = (where) => ['headers', `${where}: ${asks(where)}\n~off-${where}: ${asks(`off-${where}`)}`];
  const vars = (where) => ['vars:pre-request', `v-${where}: ${asks(`v-${where}`)}\n~o-${where}: ${asks(`o-${where}`)}\nsame: ${asks(`same-${where}`)}\n7: ${asks(`seven-${where}`)}\n3: ${asks(`three-${where}`)}`];
  const text = (blocks) => blocks.map((b) => block(...b)).join('\n');
  const inherit = ['auth', 'mode: inherit'];
  const request = (auth, blocks) => bru('a', { method: 'post', url: `http://127.0.0.1:1/${asks('url')}/:pa?q=${asks('query')}`, body: 'json', auth, blocks: [['params:query', `q: ${asks('query')}\n~z: ${asks('off-query')}`], ['params:path', `pa: ${asks('path')}`], headers('request'), ...blocks, ['body:json', `{"a": "${asks('body')}"}`], vars('request'), ['assert', `res.status: eq ${asks('assert')}`], script(`// ${asks('script')}`), tests(`// ${asks('tests')}`), ['docs', asks('docs')]] });
  const folder = ([mode, blocks] = [], name = 'f') => text([['meta', `name: ${name}`], headers('folder'), mode ? ['auth', `mode: ${mode}`] : inherit, ...(blocks ?? []), vars('folder')]);
  const collection = ([mode, blocks] = ['none', []]) => text([headers('collection'), ['auth', `mode: ${mode}`], ...blocks, vars('collection')]);
  const around = { 'environments/E.bru': env(`ev: ${asks('env')}\nsame: ${asks('same-env')}\n5: ${asks('five-env')}\nout: {{process.env.OUTER}}`), '.env': `OUTER=${asks('process')}\nOTHER=${asks('other')}\n` };
  const args = ['run', '-r', '--env', 'E', '--env-var', `over=${asks('over')}`];
  add('prompts-request', { 'collection.bru': collection(), 'f/folder.bru': folder(), ...Object.fromEntries(Object.entries(all).map(([name, [mode, blocks]]) => [`f/${name}.bru`, request(mode, blocks)])), ...around }, args);
  add('prompts-folder', { 'collection.bru': collection(), ...Object.fromEntries(Object.entries(all).flatMap(([name, auth]) => [[`${name}/folder.bru`, folder(auth, name)], [`${name}/a.bru`, request('inherit', [])]])), ...around }, args);
  for (const name of ['aws', 'code']) add(`prompts-collection-${name}`, { 'collection.bru': collection(all[name]), 'f/folder.bru': folder(), 'f/a.bru': request('inherit', []), ...around }, args);
}

// ------------------------------------------------------------------ unusual paths of files
{
  // (What leads out of the collection would show where the case ran.)
  const paths = { through: 'a/../b.pem', dots: './c//d.pem', slash: 'e.pem/', dot: '.', absolute: '/nope/../x/./y.pem', slashes: '//nope//x.pem', empty: '', space: ' up.bin ', real: 'f/../up.bin', realslash: 'up.bin/', inside: 'f', insideslash: 'f/', deep: '../'.repeat(20) + 'nope', long: 'x'.repeat(300), quote: "it's.pem", accents: 'é/../ü.pem' };
  const files = { 'up.bin': 'bytes', 'f/x.txt': 'x' };
  const each = (make) => Object.fromEntries(Object.entries(paths).map(([name, path]) => [name, make(path, name)]));
  const secure = (name) => `https://127.0.0.1:1/${name}/`;
  const certs = (make) => JSON.stringify({ enabled: true, certs: Object.entries({ ...paths, zero: 'a\0b' }).map(([name, path]) => ({ domain: `127.0.0.1:1/${name}/`, ...make(path) })) });
  const kinds = { cert: (path) => ({ type: 'cert', certFilePath: path, keyFilePath: 'none.key' }), key: (path) => ({ type: 'cert', certFilePath: 'up.bin', keyFilePath: path }), pfx: (path) => ({ type: 'pfx', pfxFilePath: path }) };
  for (const [kind, make] of Object.entries(kinds)) requests(`paths-${kind}`, { ...each((_, name) => ({ url: secure(name) })), zero: { url: secure('zero') }, script: { blocks: [refusing(Object.fromEntries([...Object.keys(paths), 'zero'].map((name) => [name, secure(name)])))] } }, { files: { ...files, 'c.json': certs(make) }, args: ['run', '--client-cert-config', 'c.json'] });
  requests('paths-body', each((path) => ({ method: 'post', body: 'file', blocks: [['body:file', `file: @file(${path}) @contentType(text/plain)`]] })), { files });
  // (The size of a folder is that of its file system.)
  const forms = Object.entries(each((path) => ({ method: 'post', body: 'multipartForm', blocks: [['body:multipart-form', `f: @file(${path})`]] })));
  requests('paths-form', Object.fromEntries(forms.filter(([name]) => !['dot', 'inside', 'insideslash'].includes(name))), { files });
}

// ------------------------------------------------------------------ client certificates that cannot be used
{
  const keys = new URL('../crates/bruno-core/tests/keys/', import.meta.url);
  const read = (name) => fs.readFileSync(new URL(name, keys), 'utf8');
  const [cert, key] = [read('cert.pem'), read('key.pem')];
  const lines = cert.trimEnd().split('\n');
  const line = (i, text) => lines.with(i, text).join('\n');
  const certs = { good: cert, twice: cert + cert, crlf: cert.replaceAll('\n', '\r\n'), mark: `\ufeff${cert}`, before: `Bag Attributes\n${cert}`, old: cert.replaceAll('CERT', 'X509 CERT'), key, empty: '', text: 'just text', blank: line(2, ''), colon: line(2, 'a: b'), letters: line(2, '***'), short: lines.toSpliced(2, 1).join('\n'), cut: lines.slice(0, 4).join('\n'), end: line(lines.length - 1, '-----END X-----'), indented: cert.replaceAll(/^/gm, ' '), literal: cert.replaceAll('\n', '\\n'), second: `${cert}${line(2, '***')}`, inside: '-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n' };
  const locked = read('locked.pem'), older = read('locked-traditional.pem');
  const all = {
    ...Object.fromEntries(Object.entries(certs).map(([name, text]) => [`cert-${name}`, [text, key, '']])),
    'key-locked': [cert, locked, 'password'], 'key-scrypt': [cert, read('locked-scrypt.pem'), 'password'], 'key-older': [cert, older, 'password'], 'key-wrong': [cert, locked, 'wrong'], 'key-none': [cert, older, ''],
    'key-cipher': [cert, older.replace('AES-128', 'DES'), 'password'], 'key-second': [cert, `${cert}${key}`, ''], 'key-text': [cert, 'just text', ''], 'key-cert': [cert, cert, ''], 'key-cut': [cert, key.slice(0, 100), ''],
    'key-half': [cert, key.replace(/\n.*\n-----END/, '\n-----END'), ''],
  };
  const list = Object.entries(all).map(([name, [certificate, own, passphrase]]) => ({ name, passphrase, url: `https://127.0.0.1:1/${name}/`, files: { [`${name}.pem`]: certificate, [`${name}.key`]: own } }));
  const files = { ...Object.assign({}, ...list.map((one) => one.files)), 'c.json': JSON.stringify({ enabled: true, certs: list.map(({ name, passphrase }) => ({ domain: `127.0.0.1:1/${name}/`, type: 'cert', certFilePath: `${name}.pem`, keyFilePath: `${name}.key`, passphrase })) }) };
  const asked = Object.fromEntries(list.map(({ name, url }) => [name, { url }]));
  for (const flag of ['--insecure', '--ignore-truststore']) requests(`certificates${flag.slice(1)}`, { ...asked, script: { blocks: [refusing(Object.fromEntries(list.map(({ name, url }) => [name, url])))] } }, { files, args: ['run', '--client-cert-config', 'c.json', flag] });
}

// ------------------------------------------------------------------ what scripts log
{
  const all = `const values = { nan: NaN, inf: Infinity, low: -Infinity, zero: -0, big: 10n, symbol: Symbol('s'), unnamed: Symbol(), undef: undefined, nul: null, yes: true, no: false, s: 'text', empty: '', num: 1.5, large: 1e21, small: 1e-7, date: new Date(0), bad: new Date(NaN), re: /a/g, err: new TypeError('x'), fn: function named() {}, arrow: () => 1, cls: class A {}, arr: [], obj: {}, map: new Map([['a', 1]]), set: new Set([1, 'b']), weak: new WeakMap(), bytes: new Uint8Array([1, 2, 3]), buffer: new ArrayBuffer(3), promise: Promise.resolve(1), number: new Number(5), string: new String('q'), boolean: new Boolean(false), args: (function () { return arguments; })(1, 'b'), bare: Object.assign(Object.create(null), { a: 1 }), made: new (class Foo { constructor() { this.x = 1; } })(), gen: (function* () {})(), proxy: new Proxy({ a: 1 }, {}), sparse: [1, , 3], nested: { a: { b: { c: { d: 1 } } } }, listed: [[[[1]]]] };`;
  const print = (values) => `for (const [k, v] of Object.entries(values)) try { console.log(${values}); } catch (e) { console.log(k, 'threw', e.message); }`;
  const formats = "for (const f of ['%s', '%d', '%i', '%f', '%j', '%o', '%O', '%c', '%%', '%x', '%'])";
  const log = (...lines) => ({ blocks: [script(lines.join('\n'))] });
  const only = { args: ['run'], plain: true };
  requests('log-values', { a: log(all, print('k, v'), print('k, { v }, [v]'), `${formats} ${print("`${k} ${f}|`, v, 'rest'")}`) }, only);
  requests('log-odd-values', { a: log(
    "console.log(Symbol(), Symbol(''), Symbol('a b'), Symbol.for('g'), Symbol.iterator, 1n, -5n, 123456789012345678901234567890n);",
    "console.log({ a: '\\0NaN', b: 'x\\0y' }, '\\0abc', 1n);", "console.log({ a: '\\0NaN', b: 'x\\0y' }, '\\0abc');",
    ...['s', 'd', 'i', 'f', 'o', 'O', 'c'].map((c) => `console.log('${Array(7).fill(`%${c}`).join('|')}', NaN, -0, undefined, Symbol('q'), 5n, Infinity, '5.7x');`),
    "console.log('%j|%j|%j|%j|%j', NaN, -0, undefined, Symbol('q'), Infinity, 5n);",
    "console.log('%i %d %s', '0x1Fg', '-0', { a: { b: 1 }, c: [1, [2]] });",
    "for (const v of [5n, [Symbol('q')]]) for (const c of ['%j', '%d', '%s']) try { console.log(c, v, 5n); } catch (e) { console.log(c, e.name, e.message); }",
    "console.log(['中文', 'a', 'bb', '👍🏽', 'e\\u0301', '한국어', '±', 'xyz'], [1, 22, 333, 4444, 5, 6, 7, 8.5, -9]);",
    "console.log('%j', 5n);",
  ) }, only);
  requests('log-promises', { a: log(
    'class Late extends Promise {}', "const bad = Promise.reject([undefined, 'x']);", 'bad.catch(() => {});',
    "console.log(Promise.resolve(), Promise.resolve([undefined, NaN]), Promise.resolve(() => 1), Promise.resolve('x\\0y'), bru.sleep(1));",
    'console.log(new Late(() => {}), Late.resolve(1), new Proxy(Promise.resolve(1), {}), { then(f) { f(1); } }, [Promise.resolve(1)]);',
    'console.log(5n, Promise.resolve(NaN), Promise.resolve([undefined, 5n]));', 'console.log(NaN, Promise.resolve(7n));', 'console.log(NaN, [5n]);',
    'console.log(bad); console.log(5n, bad);',
    "bru.setVar('p', Promise.resolve(5));", "console.log(bru.getVar('p'));", "bru.setVar('q', bru.sleep(1));", "console.log(bru.getVar('q'), bru.getVar('p').type);",
  ), b: log("console.log(bru.getVar('p'), bru.getVar('q'));") }, only);
  // Whatever looks like an error begins with its name and message in some places, but not in others.
  const errorLike = "{ z: 1, stack: 's', message: 'm', name: 'n', 5: 'five', in: [{ stack: 's', y: 2, message: 'm' }] }";
  const address = json({ z: 1, stack: 's', message: 'm', name: 'n', in: [{ stack: 's', y: 2, message: 'm' }] });
  const refused = address.replace('?', '?status=404&');
  const show = 'const show = (...v) => console.log(v.map((x) => JSON.stringify(x)).join(" "));';
  requests('log-error-like', {
    a: { url: address, blocks: [script([
      show, `const odd = ${errorLike};`, 'console.log(odd, [odd], { odd });', 'console.log(odd, 5n);', "console.log({ message: 'm', stack: 5, name: 'n' }, { stack: 's', name: 'n' });",
      "bru.setVar('odd', odd);", "bru.setEnvVar('list', [odd]);", "show(bru.getVar('odd'), bru.getEnvVar('list'));",
      `show((await axios.get('${address}')).data, (await bru.sendRequest({ url: '${address}' })).data);`,
      `for (const call of [axios.get, bru.sendRequest]) try { await call('${refused}'); } catch (e) { show(e.message, e.response && e.response.data); }`,
    ].join('\n')), after(`${show}\nshow(res.body, res.getBody());`)] },
    b: log(show, "show(bru.getVar('odd'), bru.getEnvVar('list'));", `bru.setVar('odd', ${errorLike});`, "bru.setVar('big', 5n);"),
    c: log(show, "show(bru.getVar('odd'));", 'console.log(typeof bru.getVar("big"));'),
  }, only);
}

// ------------------------------------------------------------------ colours
{
  const painted = {
    a: { blocks: [
      script(`console.log({ a: 1, 'b-c': 'x', list: [1, 22, 333, 4444, 55555, 6, 7], deep: { er: { and: { deeper: 1 } } }, none: null, yes: true, 'quo"te': "it's" }, 'text', 5, null, undefined);
console.warn([1.5, 'two', null, [], {}], 'text'); console.error({ long: 'x'.repeat(90) + '\\n' + 'y'.repeat(20) }, new Array(102).fill(0));
console.info('%s %d %O %o|', 'a', 1, { a: '1' }, [1, null], { b: ['中文', 'a', 'b', '👍🏽', 'c', 'd', 'e'] }); console.debug(10n, undefined, Symbol('s'), NaN, -0, [undefined], { __proto__: null, ['__proto__']: 1 });`),
      tests("test('passes', () => {}); test('fails', () => expect({ a: 1 }).to.deep.equal({ a: 2 })); test('lines', () => { throw new Error('one\\ntwo\\r\\nthree'); }); test('painted', () => { throw new Error('a \\x1b[31mred\\x1b[39m b'); });"),
      ['assert', 'res.status: eq 200\nres.status: eq 404'],
    ] },
    b: { blocks: [script("console.log('before'); nope();")] },
    c: { url: 'http://127.0.0.1:1/' },
    d: { blocks: [script("bru.runner.skipRequest();")] },
    e: { blocks: [tests("test('last', () => {}); bru.runner.setNextRequest('nowhere');")] },
  };
  const files = { 'broken.bru': 'meta {', 'g.bru': bru('g', { type: 'grpc', at: 9 }), 'environments/e.bru': env('v: 1') };
  const paint = (name, variables, args = []) => requests(`colors-${name}`, painted, { files, args: ['run', ...args], env: variables, plain: true });
  paint('16', { FORCE_COLOR: '1', TERM: 'dumb' });
  paint('256', { FORCE_COLOR: '2', TERM: 'xterm' }, ['--bail']);
  paint('all', { FORCE_COLOR: '3' }, ['--env', 'e', '--delay', '1']);
  paint('empty', { FORCE_COLOR: '', TERM: 'xterm-256color' });
  paint('off', { FORCE_COLOR: 'false', TERM: 'xterm-256color', COLORTERM: 'truecolor' });
  // Two of these only count for the program's own words, not for the values that scripts log.
  paint('odd', { FORCE_COLOR: 'odd', TERM: 'xterm-256color' }, ['--bail']);
  paint('true-color', { FORCE_COLOR: '10', COLORTERM: 'truecolor', TERM: 'xterm' }, ['--bail']);
  paint('ci', { FORCE_COLOR: '1', CI: 'true', GITHUB_ACTIONS: 'true', TERM: 'xterm-256color' }, ['--bail']);
  paint('no-terminal', { TERM: 'xterm-256color', COLORTERM: 'truecolor' }, ['--env', 'nope']);
}

for (const c of cases) process.stdout.write(`${JSON.stringify(c)}\n`);
