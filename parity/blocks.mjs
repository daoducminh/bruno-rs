// One of every block the language has, for the writers and rare branches that
// Bruno's own collections do not reach.
const kv = (keys) => keys.map((k) => `  ${k}: ${k}-value`).join('\n');
const oauth = ['access_token_url', 'refresh_token_url', 'callback_url', 'authorization_url', 'username', 'password', 'client_id', 'client_secret', 'scope', 'state', 'credentials_id', 'token_query_key', 'token_header_prefix'];
const extra = ['auth_req:headers', 'auth_req:queryparams', 'access_token_req:headers', 'access_token_req:queryparams', 'access_token_req:body', 'refresh_token_req:headers', 'refresh_token_req:queryparams', 'refresh_token_req:body']
  .map((p) => `auth:oauth2:additional_params:${p} {\n  one: 1\n  ~"two words": 2\n}\n`).join('\n');
const oauth1 = ['consumer_key', 'consumer_secret', 'access_token', 'token_secret', 'callback_url', 'verifier', 'signature_method', 'timestamp', 'nonce', 'version', 'realm', 'placement'];
const edge = ['accessToken', 'clientToken', 'clientSecret', 'nonce', 'timestamp', 'baseURL', 'headersToSign'];
export default [
  `auth:awsv4 {\n${kv(['accessKeyId', 'secretAccessKey', 'sessionToken', 'service', 'region', 'profileName'])}\n}`,
  `auth:wsse {\n${kv(['username', 'password'])}\n}`,
  `auth:digest {\n${kv(['username', 'password'])}\n}`,
  `auth:ntlm {\n${kv(['username', 'password', 'domain'])}\n}`,
  'auth:basic {\n  username: only\n}',
  'auth:bearer {\n}',
  `auth:apikey {\n${kv(['key', 'value', 'placement'])}\n}`,
  ...['5', '', 'abc', '1e3'].map((n) => `auth:akamai-edgegrid {\n${kv(edge)}\n  maxBodySize: ${n}\n}`),
  ...['@file(key.pem)', 'inline', "'''\n    line 1\n    line 2\n  '''"].map((k) => `auth:oauth1 {\n${kv(oauth1)}\n  private_key: ${k}\n  include_body_hash: true\n}`),
  ...['password', 'authorization_code', 'client_credentials', 'implicit', 'device_code', ''].flatMap((g) =>
    ['header', 'url', ''].map((p) => `auth:oauth2 {\n  grant_type: ${g}\n${kv(oauth)}\n  token_placement: ${p}\n  pkce: ${p ? 'true' : ''}\n  auto_fetch_token: ${p === 'url' ? 'false' : 'null'}\n  auto_refresh_token: true\n}\n\n${extra}`)),
  "body:grpc {\n  name: message 1\n  content: '''\n    {\"a\": 1}\n  '''\n}",
  'body:grpc {\n}',
  "body:ws {\n  name: m\n  type: json\n  selected: true\n  content: '''\n    {\n      \"a\": 1\n    }\n  '''\n}",
  'body:ws {\n  name: m\n}',
  'grpc {\n  url: grpc://example.com\n  method: /a.B/C\n  body: grpc\n  auth: none\n  protoPath: a.proto\n  methodType: unary\n}',
  'ws {\n  url: ws://example.com\n  body: ws\n  auth: none\n  methodType: x\n}',
  ...['get', 'post', 'put', 'delete', 'patch', 'options', 'head', 'connect', 'trace'].map((m) => `${m} {\n  url: https://example.com/${m}\n  body: none\n  auth: inherit\n}`),
  'http {\n  method: x-custom\n  url: https://example.com\n}',
  'http {\n  url: https://example.com\n}',
  "get {\n  url: '''\n    https://example.com\n    ?a=1\n  '''\n}",
  'body {\n  {"a": 1}\n}',
  'body:sparql {\n  SELECT ?s\n}',
  'body:xml {\n  <a/>\n}',
  'body:text {\n}',
  'body:json {\n\n  {\n    "a": 1\n  }\n\n}',
  'body:graphql {\n  { a }\n}\n\nbody:graphql:vars {\n  {"b": 1}\n}',
  "body:multipart-form {\n  a: 1\n  ~b: @file(x.txt|y.txt) @contentType(text/plain)\n  c: '''\n    l1\n    l2\n  ''' @contentType(text/html)\n  d: @file()\n  e: @contentType(a) b\n  f: v @contentType(a) x @contentType(b)\n}",
  'body:file {\n  file: @file(a.bin) @contentType(application/pdf)\n  ~file: @file(b.bin)\n  other: plain\n}',
  'body:form-urlencoded {\n  a: 1\n  ~b: 2\n  "c d": 3\n}',
  'vars:pre-request {\n  a: 1\n  @b: 2\n  ~c: 3\n  ~@d: 4\n  @number\n  n: 1e21\n  @boolean\n  t: true\n  @object\n  o: {"2": 1.50, "1": [1.0, 1e-7]}\n  @number\n  x: abc\n}',
  'vars:post-response {\n  a: res.body.x\n  @b: 2\n  ~c: 3\n  @number\n  ~@d: 4\n}',
  'assert {\n  res.status: eq 200\n  ~res.body.a b: isDefined\n  res("a.b[0]"): eq 1\n}',
  'settings {\n  encodeUrl: true\n  timeout: 12px\n  followRedirects: false\n  maxRedirects: 1e+21\n  keepAliveInterval: 5\n  forwardAuthorizationHeader: true\n  omitHeaders: [\n    Accept\n    User-Agent\n  ]\n}',
  'settings {\n  timeout: inherit\n  maxRedirects: -1\n  keepAliveInterval: x\n}',
  ...['before-call-start', 'before-message-send', 'after-message-receive', 'after-call-end'].map((x) => `script:grpc:${x} {\n  a();\n}`),
  'docs {\n  # Title\n    more\n}',
  'tests {\n  test("a", () => {});\n}',
  'script:pre-request {\n  a();\n}\n\nscript:post-response {\n  b();\n}',
  'headers {\n  A: 1\n  ~B: 2\n  A: 3\n}',
  'metadata {\n  a: 1\n  ~b: 2\n}',
  'query {\n  a: 1\n  ~b: 2\n}',
  'auth {\n  mode: basic\n}',
  'auth {\n}',
  'meta {\n  name: x\n  2: b\n  1: a\n}',
  'app {\n  code: x\n}',
];
