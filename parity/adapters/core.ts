// Plain-data entry points to the parts of Bruno's engine that only compute something: files,
// variables, logs, cookies, signatures and tokens. rust-anything records them and replays the
// recording against the Rust port.
//
// Fixed here: the time, and the random bytes of a digest. Not compared: the class of an error (its
// message is), and from the YAML files the random ids, whatever is empty, and the settings of
// protocols that only the desktop app speaks.
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const cli = createRequire(require.resolve('../../reference/bruno/packages/bruno-cli/package.json'));
const js = createRequire(require.resolve('../../reference/bruno/packages/bruno-js/package.json'));
const files = createRequire(require.resolve('../../reference/bruno/packages/bruno-filestore/package.json'));
const util = require('node:util');
const crypto = require('node:crypto');
const { addDigestInterceptor, addEdgeGridInterceptor, applyOAuth1ToRequest, cookies } = cli('@usebruno/requests');
const common = cli('@usebruno/common');
const { get } = js('@usebruno/query');
const { AxiosHeaders } = cli('axios');
const withoutComments = cli('decomment');
const { aws4Interceptor } = cli('aws4-axios');

const NOW = 1700000000123;
const RealDate = Date;
const PinnedDate: any = class extends RealDate {
  constructor(...args: any[]) {
    super(...((args.length ? args : [NOW]) as [any]));
  }
  static now() {
    return NOW;
  }
};
const consoles = ['log', 'debug', 'warn', 'error'] as const;

/** Runs the original at a fixed time and without its messages. */
const pinned = <T>(run: () => T): T => {
  const saved = [crypto.randomBytes, ...consoles.map((name) => console[name])];
  const restore = () => {
    globalThis.Date = RealDate;
    crypto.randomBytes = saved[0];
    consoles.forEach((name, i) => (console[name] = saved[i + 1]));
  };
  const plain = (e: any) => new Error(e instanceof Error ? e.message : String(e));
  globalThis.Date = PinnedDate;
  crypto.randomBytes = (size: number) => Buffer.alloc(size, 1);
  consoles.forEach((name) => (console[name] = () => {}));
  let result: any;
  try {
    result = run();
  } catch (e) {
    restore();
    throw plain(e);
  }
  if (typeof result?.then !== 'function') {
    restore();
    return result;
  }
  return result.then((v: any) => (restore(), v), (e: any) => {
    restore();
    throw plain(e);
  });
};

const unused = ['uid', 'itemUid'];
const clean = (v: any): any => {
  if (Array.isArray(v)) return v.map(clean);
  if (!v || typeof v !== 'object') return v;
  const kept = Object.entries(v).filter(([k, x]) => !unused.includes(k) && x != null && !(Array.isArray(x) && !x.length));
  return Object.fromEntries(kept.sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, clean(x)]));
};
const store = files('./dist/cjs/index.js');
const yml = { format: 'yml' };

export function readYaml(text: string): any {
  return pinned(() => files('yaml').parse(text, { logLevel: 'error' }) ?? null);
}
export function readRequest(text: string): any {
  return pinned(() => clean(store.parseRequest(text, yml)));
}
export function readFolder(text: string): any {
  return pinned(() => clean(store.parseFolder(text, yml)));
}
export function readCollection(text: string): any {
  return pinned(() => clean(store.parseCollection(text, yml)));
}
export function readEnvironment(text: string): any {
  return pinned(() => clean(store.parseEnvironment(text, yml)));
}
export function writeEnvironment(environment: any): string {
  return store.stringifyEnvironment(environment, yml);
}
export function writeRequest(item: any, format: string): string {
  return pinned(() => store.stringifyRequest(item, { format }));
}
export function writeFolder(root: any, format: string): string {
  return pinned(() => store.stringifyFolder(root, { format }));
}
export function writeCollection(root: any, config: any, format: string): string {
  return pinned(() => store.stringifyCollection(root, config, { format }));
}
export function parseJson(text: string): any {
  return pinned(() => JSON.parse(text));
}
export function interpolate(text: string, variables: any): string {
  return common.interpolate(text, variables);
}
/** The result in a list, or an empty list for `undefined`. */
export function query(data: any, path: string, filters: any[]): any[] {
  const named: any = { all: () => true, none: () => false, same: (x: any) => x, pair: (x: any) => [x, [x]] };
  return pinned(() => {
    const found = get(data, path, ...filters.map((f) => named[f?.$fn] ?? f));
    return found === undefined ? [] : [JSON.parse(JSON.stringify(found))];
  });
}
/** What becomes of a JSON body before it is sent. */
export function decomment(body: string): string {
  return pinned(() => withoutComments(body));
}
const odd = /^\$(undefined|NaN|-?Infinity|-0|(0|-?[1-9]\d*)n|Symbol\(([a-z ]*)\))$/;
/** Values that JSON has no form for are given by name: `$NaN`, `$undefined`, `$10n` or `$Symbol(a)`. */
const unnamed = (v: any): any => {
  if (Array.isArray(v)) return v.map(unnamed);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, unnamed(x)]));
  const [, name, big, symbol] = (typeof v === 'string' && v.match(odd)) || [];
  if (name === undefined) return v;
  return symbol !== undefined ? Symbol(symbol) : big ? BigInt(big) : name === 'undefined' ? undefined : Number(name);
};
export function formatLog(values: any[], colors: boolean): string {
  return pinned(() => util.formatWithOptions({ colors }, ...values.map(unnamed)));
}
/** Receives `[url, Set-Cookie]` pairs and gives what is sent to each address. */
export function sendCookies(received: any[], urls: string[]): string[] {
  return pinned(() => {
    cookies.cookieJar.removeAllCookiesSync();
    for (const [url, header] of received) cookies.addCookieToJar(header, url);
    return urls.map((url) => cookies.getCookieStringForUrl(url));
  });
}
export function signOAuth1(request: any): any {
  return pinned(() => {
    const signed = structuredClone(request);
    applyOAuth1ToRequest(signed, '.');
    return signed;
  });
}
/** The header that answers a challenge, or an empty text. */
export async function signDigest(url: string, method: string, login: any, challenge: string): Promise<string> {
  return pinned(async () => {
    let answer: any;
    const send = async (config: any) => config.headers.Authorization;
    const interceptors = { response: { use: (_: any, refused: any) => (answer = refused) } };
    addDigestInterceptor(Object.assign(send, { interceptors }), { digestConfig: login, url, method });
    if (!answer) return '';
    const response = { status: 401, headers: { 'www-authenticate': challenge } };
    return answer({ config: { url, method, headers: {} }, response }).then((v: string) => v, () => '');
  });
}
export async function signEdgeGrid(config: any, request: any): Promise<string> {
  return pinned(async () => {
    let sign: any;
    addEdgeGridInterceptor({ interceptors: { request: { use: (f: any) => (sign = f) } } }, { edgeGridConfig: config });
    return (await sign(structuredClone(request))).headers.Authorization;
  });
}
/** All headers after signing, sorted by name. */
export async function signAws(config: any, method: string, url: string, headers: any, body: string): Promise<any> {
  return pinned(async () => {
    const { service, region, ...credentials } = config;
    const request: any = { url, method, data: body, headers: new AxiosHeaders(headers), transformRequest: [(d: any) => d] };
    await aws4Interceptor({ options: { region, service }, credentials })(request);
    const all = Object.entries(request.headers.toJSON()).map(([k, v]) => [k.toLowerCase(), String(v).trim()]);
    return Object.fromEntries(all.sort(([a], [b]) => (a < b ? -1 : 1)));
  });
}
export function signToken(payload: any, secret: any, options: any): string {
  return pinned(() => js('jsonwebtoken').sign(payload, secret, options));
}
export function verifyToken(token: any, secret: any, options: any): any {
  return pinned(() => JSON.parse(JSON.stringify(js('jsonwebtoken').verify(token, secret, options))));
}
export function decodeToken(token: any, options: any): any {
  return pinned(() => JSON.parse(JSON.stringify(js('jsonwebtoken').decode(token, options) ?? null)));
}
