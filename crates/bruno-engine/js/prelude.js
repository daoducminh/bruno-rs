// The API that Bruno scripts see: bru, req, res, test, require and friends.
// Runs inside QuickJS. `__host(op, json)` answers at once, `__start(id, op, json)`
// begins something slow that later calls `__settle`.
(() => {
  const G = globalThis;
  // Newer engines have these; scripts for Bruno do not expect them.
  for (const name of ['AsyncDisposableStack', 'Atomics', 'DisposableStack', 'DOMException', 'SuppressedError', 'performance', 'queueMicrotask']) delete G[name];
  const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
  const parse = JSON.parse;
  const text = JSON.stringify;
  const define = (o, k, value) => Object.defineProperty(o, k, { value, writable: true, enumerable: true, configurable: true });

  const wording = (m) => String(m).replace(/^([A-Za-z_$][\w$]*) is not defined$/, "'$1' is not defined");
  const errorInfo = (e) => {
    const info = { name: e.name, message: wording(e.message), stack: e.stack };
    for (const k of Object.keys(e)) if (!(k in info)) info[k] = e[k];
    return info;
  };

  // Values cross between scripts and the host as copies, never by reference.
  const copy = (v) => {
    if (typeof v === 'function') return String(v);
    if (v === null || typeof v !== 'object') return v;
    if (v instanceof Error) return errorInfo(v);
    try {
      const s = text(v);
      return s === undefined ? undefined : parse(s);
    } catch (e) {
      return String(v);
    }
  };

  const unpack = (r) => (r === undefined || r === '' ? undefined : parse(r));
  const fail = (e) => {
    const info = parse(e);
    const Kind = { TypeError, RangeError, SyntaxError }[info.name] || Error;
    return Object.assign(new Kind(info.message), info.extra || {});
  };
  const host = (op, ...args) => {
    const r = G.__host(op, text(args));
    if (r[0] === '!') throw fail(r.slice(1));
    return unpack(r.slice(1));
  };
  const waiting = new Map();
  let nextId = 0;
  const later = (op, ...args) =>
    new Promise((resolve, reject) => {
      const id = ++nextId;
      waiting.set(id, { resolve, reject });
      G.__start(id, op, text(args));
    });
  G.__settle = (id, ok, json) => {
    const w = waiting.get(id);
    waiting.delete(id);
    if (ok) w.resolve(unpack(json));
    else w.reject(unpack(json));
  };

  let S; // everything the host knows about this run
  const dirty = {};

  // ---------------------------------------------------------------- libraries
  let libs;
  const library = () => {
    if (!libs) {
      libs = G.__loadLibs();
    }
    return libs;
  };
  const lazy = (names) => {
    for (const [name, get] of Object.entries(names)) {
      Object.defineProperty(G, name, {
        configurable: true,
        enumerable: true,
        get() {
          const v = get();
          define(G, name, v);
          return v;
        },
        set(v) {
          define(G, name, v);
        }
      });
    }
  };

  // ---------------------------------------------------------------- variables
  const validName = (key) => {
    if (!/^[\w-.]*$/.test(key)) {
      throw new Error(
        `Variable name: "${key}" contains invalid characters! Names must only contain alpha-numeric characters, "-", "_", "."`
      );
    }
  };
  const same = (a, b) => {
    if (a === b || (a !== a && b !== b)) return true;
    if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false;
    const keys = Object.keys(a);
    return keys.length === Object.keys(b).length && keys.every((k) => own(b, k) && same(a[k], b[k]));
  };
  const interpolate = (v) => {
    if (!v) return v;
    const isObject = typeof v === 'object';
    const s = isObject ? text(v) : v;
    if (typeof s !== 'string') return s;
    if (!s.includes('{{')) return isObject ? parse(s) : s;
    const all = {
      ...S.global, ...S.collection, ...S.env, ...S.folder, ...S.request, ...S.oauth2, ...S.runtime, ...S.prompt,
      process: { env: S.process }
    };
    const out = host('interpolate', s, all);
    return isObject ? parse(out) : out;
  };
  // One family of getters and setters over a variable map.
  const variables = (scope, hidden, emptyName) => {
    const map = () => S[scope];
    const touch = () => (dirty[scope] = true);
    return {
      has: (key) => !(hidden === 'fully' && key === '__name__') && own(map(), key),
      get: (key) => (hidden === 'fully' && key === '__name__' ? undefined : copy(interpolate(map()[key]))),
      set: (key, value) => {
        value = copy(value);
        if (!key) throw new Error(`Creating a ${emptyName} without specifying a name is not allowed.`);
        validName(key);
        if (hidden === 'fully' && key === '__name__') return;
        if (!own(map(), key) || !same(map()[key], value)) {
          define(map(), key, value);
          touch();
        }
      },
      remove: (key) => {
        if ((hidden && key === '__name__') || !own(map(), key)) return;
        delete map()[key];
        touch();
      },
      all: () => {
        const out = copy(map());
        if (hidden) delete out.__name__;
        return out;
      },
      clear: () => {
        for (const key of Object.keys(map())) {
          if (hidden && key === '__name__') continue;
          delete map()[key];
          touch();
        }
      }
    };
  };

  // ------------------------------------------------------------------- lists
  const bound = (fn, ctx) => (ctx !== undefined ? fn.bind(ctx) : fn);
  // Reading methods shared by header and cookie lists.
  const readable = (items, matches) => {
    const list = {
      one: (name) => {
        const found = items().filter((i) => matches(i.key, name));
        return copy(found.findLast((i) => !i.disabled) ?? found.at(-1));
      },
      get: (name) => list.one(name)?.value,
      all: () => copy(items()),
      idx: (i) => copy(items()[i]),
      toJSON: () => list.all(),
      count: () => items().length,
      indexOf: (x) => {
        if (typeof x === 'string') return items().findIndex((i) => matches(i.key, x));
        if (!x || typeof x !== 'object') return -1;
        return items().findIndex((i) => matches(i.key, x.key) && i.value === x.value);
      },
      has: (x, value) => {
        const name = x && typeof x === 'object' ? x.key : x;
        return items().some((i) => matches(i.key, name) && (value === undefined || i.value === value));
      },
      toObject: () => Object.fromEntries(items().map((i) => [i.key, i.value])),
      toString: () => items().map((i) => `${i.key}=${i.value}`).join('; '),
      each: (fn, ctx) => list.all().forEach(bound(fn, ctx)),
      filter: (fn, ctx) => list.all().filter(bound(fn, ctx)),
      find: (fn, ctx) => list.all().find(bound(fn, ctx)),
      map: (fn, ctx) => list.all().map(bound(fn, ctx)),
      reduce: (fn, ...rest) => {
        const b = bound(fn, rest[1]);
        return rest.length ? list.all().reduce(b, rest[0]) : list.all().reduce(b);
      }
    };
    return list;
  };

  const sameHeader = (a, b) => typeof a === 'string' && typeof b === 'string' && a.toLowerCase() === b.toLowerCase();

  // `source()` is the request whose headers are edited, or null for a fixed list.
  const headerList = (source, fixed) => {
    const live = () => {
      const r = source();
      r.headers ??= {};
      const kept = (r.headerEntries ??= []);
      for (let i = kept.length - 1; i >= 0; i--) {
        if (kept[i].disabled) continue;
        if (own(r.headers, kept[i].key)) kept[i].value = r.headers[kept[i].key];
        else kept.splice(i, 1);
      }
      for (const key of Object.keys(r.headers)) {
        if (!kept.some((e) => !e.disabled && e.key === key)) kept.push({ key, value: r.headers[key] });
      }
      return kept;
    };
    const items = fixed
      ? () => fixed
      : () => {
          const all = live();
          const on = all.filter((e) => !e.disabled);
          return [...all.filter((e) => e.disabled), ...Object.keys(source().headers).map((k) => on.find((e) => e.key === k))];
        };
    const list = readable(items, sameHeader);
    // Copies the enabled entries back into the plain headers object.
    const project = () => {
      const r = source();
      const on = r.headerEntries.filter((e) => !e.disabled);
      for (const e of on) if (!own(r.headers, e.key) || r.headers[e.key] !== e.value) define(r.headers, e.key, e.value);
      for (const key of Object.keys(r.headers)) if (!on.some((e) => e.key === key)) delete r.headers[key];
    };
    const removed = () => (source().__headersToDelete ??= []);
    const markRemoved = (name) => {
      if (!removed().includes(name)) removed().push(name);
    };
    const enabledKey = (key) => Object.keys(source().headers).find((k) => sameHeader(k, key));
    const dropEnabled = (key) => {
      const all = live();
      const name = enabledKey(key);
      if (!name) return;
      all.splice(all.findIndex((e) => !e.disabled && e.key === name), 1);
      markRemoved(name);
      project();
    };
    const dropDisabled = (key) => {
      const all = live();
      for (let i = all.length - 1; i >= 0; i--) if (all[i].disabled && sameHeader(all[i].key, key)) all.splice(i, 1);
    };
    const split = (line) => {
      const i = line.indexOf(':');
      return i === -1 ? null : { key: line.slice(0, i).trim(), value: line.slice(i + 1).trim() };
    };
    const upsert = (item, value) => {
      if (typeof item === 'string') item = { key: item, value };
      if (!item || typeof item !== 'object' || !item.key) return;
      const all = live();
      const old = enabledKey(item.key);
      if (old !== undefined && old !== item.key) {
        all.splice(all.findIndex((e) => !e.disabled && e.key === old), 1);
        markRemoved(old);
      }
      const existing = all.find((e) => !e.disabled && e.key === item.key);
      if (existing) existing.value = item.value;
      else all.push({ key: item.key, value: item.value });
      const i = removed().findIndex((n) => sameHeader(n, item.key));
      if (i !== -1) removed().splice(i, 1);
      project();
    };
    const add = (item, value) => {
      if (typeof item === 'string') item = value !== undefined ? { key: item, value } : split(item);
      upsert(item);
    };
    const clear = () => {
      const all = live();
      Object.keys(source().headers).forEach(markRemoved);
      all.length = 0;
      project();
    };
    const populate = (rows) => {
      if (typeof rows === 'string') rows = rows.split(/\r?\n/).filter((l) => l.trim()).map(split);
      for (const row of Array.isArray(rows) ? rows : []) if (row && row.key && !list.has(row.key)) add(row);
    };
    const drop = (x) => {
      const key = typeof x === 'string' ? x : x && typeof x === 'object' ? x.key : undefined;
      if (key === undefined || (typeof x === 'object' && !key)) return;
      dropEnabled(key);
      dropDisabled(key);
    };
    const writes = {
      add,
      upsert,
      remove: (x) => {
        if (typeof x === 'function') list.all().filter(x).forEach((h) => drop(h.key));
        else drop(x);
      },
      clear,
      populate,
      repopulate: (rows) => {
        clear();
        populate(rows);
      },
      assimilate: (rows, prune) => {
        rows = Array.isArray(rows) ? rows : [];
        rows.forEach((r) => add(r));
        if (!prune || !rows.length) return;
        const keep = new Set(rows.map((r) => (r.key || '').toLowerCase()));
        const all = live();
        Object.keys(source().headers).filter((k) => !keep.has(k.toLowerCase())).forEach(markRemoved);
        for (let i = all.length - 1; i >= 0; i--) if (!keep.has(all[i].key.toLowerCase())) all.splice(i, 1);
        project();
      }
    };
    for (const [name, fn] of Object.entries(writes)) {
      list[name] = (...args) => {
        if (fixed) throw new Error('HeaderList is read-only (response headers cannot be modified)');
        fn(...args.map((a) => (typeof a === 'function' ? a : copy(a))));
      };
    }
    list.toObject = (skipDisabled, caseSensitive, firstWins, skipEmpty) => {
      const out = {};
      const all = list.all();
      for (const e of [...all.filter((e) => e.disabled), ...all.filter((e) => !e.disabled)]) {
        const key = caseSensitive === false ? e.key.toLowerCase() : e.key;
        if ((skipDisabled && e.disabled) || (skipEmpty && !key) || (firstWins && key in out)) continue;
        out[key] = e.value;
      }
      return out;
    };
    list.toString = () => items().filter((e) => !e.disabled).map((e) => `${e.key}: ${e.value}\n`).join('');
    return list;
  };

  // Lets a promise-returning call also take a Node-style callback.
  const withCallback = async (run, callback) => {
    if (!callback) return await run();
    let result;
    try {
      result = await run();
    } catch (err) {
      await callback(err, null);
      return;
    }
    await callback(null, result);
  };

  const cookieApi = () => {
    const url = () => interpolate(S.requestUrl);
    const items = () => {
      const u = url();
      return u ? host('cookies', u).map(({ key, value, domain, path, secure = false, httpOnly = false, expires = 'Infinity' }) => ({ key, value, domain, path, secure, httpOnly, expires })) : [];
    };
    const list = readable(items, (a, b) => typeof b === 'string' && a === b);
    const run = async (op, u, arg) => host('jar', op, u ?? '', arg ?? null);
    const writer = (fn) => (...args) => {
      const cb = typeof args.at(-1) === 'function' ? args.pop() : undefined;
      return withCallback(async () => fn(...args.map(copy)), cb);
    };
    const set = writer(async (cookie) => {
      if (!cookie || typeof cookie !== 'object') throw new Error('cookieObj must be a non-null object');
      if (url()) await run('setCookie', url(), cookie);
    });
    const remove = writer(async (name) => {
      if (url() && name) await run('deleteCookie', url(), name);
    });
    Object.assign(list, {
      add: set,
      append: set,
      upsert: set,
      remove,
      delete: remove,
      clear: writer(async () => {
        if (url()) await run('deleteCookies', url());
      }),
      jar: () => {
        const at = (u) => copy(interpolate(copy(u)));
        return {
          getCookie: (u, name, cb) => withCallback(() => run('getCookie', at(u), copy(name)), cb),
          getCookies: (u, cb) => withCallback(() => run('getCookies', at(u)), cb),
          setCookie: (u, name, value, cb) => {
            if (typeof name === 'object' && name !== null) {
              return withCallback(() => run('setCookie', at(u), copy(name)), typeof value === 'function' ? value : undefined);
            }
            const callback = typeof cb === 'function' ? cb : typeof value === 'function' ? value : undefined;
            const pair = [copy(name), typeof value === 'string' ? value : ''];
            return withCallback(() => run('setCookiePair', at(u), pair), callback);
          },
          setCookies: (u, cookies, cb) => withCallback(() => run('setCookies', at(u), copy(cookies)), cb),
          clear: (cb) => withCallback(() => run('clear'), cb),
          deleteCookies: (u, cb) => withCallback(() => run('deleteCookies', at(u)), cb),
          deleteCookie: (u, name, cb) => withCallback(() => run('deleteCookie', at(u), copy(name)), cb),
          hasCookie: (u, name, cb) => withCallback(() => run('hasCookie', at(u), copy(name)), cb)
        };
      }
    });
    return list;
  };

  // --------------------------------------------------------------------- bru
  const tally = (results, fields) => {
    const count = (s) => results.filter((r) => r.status === s).length;
    const [passed, failed] = [count('pass'), count('fail')];
    return copy({
      summary: { total: results.length, passed, failed, skipped: results.length - passed - failed },
      results: results.map((r) => Object.fromEntries(fields.map((f) => [f, r[f]])))
    });
  };
  const makeBru = () => {
    const env = variables('env', 'protected', 'env variable');
    const global = variables('global', 'fully', 'env variable');
    const collection = variables('collection', '', 'variable');
    const runtime = variables('runtime', '', 'variable');
    const read = (scope) => (key) => copy(interpolate(S[scope][key]));
    const unsupported = (name) => () => {
      throw new TypeError('not a function');
    };
    const setNext = (name) => {
      S.nextRequest = copy(name) === undefined ? undefined : copy(name);
    };
    const bru = {
      cwd: () => S.cwd,
      getEnvName: () => S.env.__name__,
      getGlobalEnvName: () => S.globalName,
      getCollectionName: () => S.collectionName,
      isSafeMode: () => S.safe,
      getProcessEnv: (key) => S.process[key],
      interpolate: (v) => copy(interpolate(copy(v))),
      hasEnvVar: env.has,
      getEnvVar: env.get,
      setEnvVar: env.set,
      deleteEnvVar: env.remove,
      getAllEnvVars: env.all,
      deleteAllEnvVars: env.clear,
      getGlobalEnvVar: global.get,
      getOauth2CredentialVar: read('oauth2'),
      resetOauth2Credential: (id) => {
        if (!id || typeof id !== 'string') throw new Error('credentialId must be a non-empty string');
        if (!S.resets.includes(id)) S.resets.push(id);
        for (const key of Object.keys(S.oauth2)) if (key.startsWith(`$oauth2.${id}.`)) delete S.oauth2[key];
      },
      setGlobalEnvVar: global.set,
      deleteGlobalEnvVar: global.remove,
      getAllGlobalEnvVars: global.all,
      hasGlobalEnvVar: global.has,
      deleteAllGlobalEnvVars: global.clear,
      hasVar: runtime.has,
      getVar: (key) => {
        validName(key);
        return runtime.get(key);
      },
      setVar: runtime.set,
      deleteVar: runtime.remove,
      deleteAllVars: runtime.clear,
      getAllVars: runtime.all,
      setNextRequest: setNext,
      visualize: unsupported(),
      getSecretVar: unsupported(),
      getRequestVar: read('request'),
      getFolderVar: read('folder'),
      getCollectionVar: collection.get,
      setCollectionVar: collection.set,
      hasCollectionVar: collection.has,
      deleteCollectionVar: collection.remove,
      deleteAllCollectionVars: collection.clear,
      getAllCollectionVars: collection.all,
      getTestResults: async () => {
        // Results of tests that just finished arrive a moment later.
        await later('now');
        return tally(S.results, ['status', 'description', 'expected', 'actual', 'error']);
      },
      getAssertionResults: async () => {
        // Bruno only has a list here once assertions have run.
        if (!Array.isArray(S.assertionResults)) return { message: 'results.forEach is not a function' };
        return tally(S.assertionResults, ['status', 'lhsExpr', 'rhsExpr', 'operator', 'rhsOperand', 'error']);
      },
      runRequest: async (path) => {
        const answer = await later('runRequest', copy(path), copy(state()));
        // The called request shares this script's variables.
        for (const k of ['env', 'runtime', 'global']) {
          for (const key of Object.keys(S[k])) delete S[k][key];
          Object.assign(S[k], answer.state[k]);
        }
        return answer.response;
      },
      sendRequest: async (config, callback) => {
        const send = () => later('http', 'sendRequest', copy(config));
        if (!callback) return await send();
        let response;
        try {
          response = await send();
        } catch (error) {
          await callback(parse(text(error)), null);
          return;
        }
        await callback(null, response);
        return response;
      },
      sleep: (ms) => later('sleep', String(ms)),
      cookies: cookieApi(),
      runner: {
        skipRequest: () => {
          S.skipRequest = true;
        },
        stopExecution: () => {
          S.stopExecution = true;
        },
        setNextRequest: setNext
      }
    };
    return bru;
  };

  // --------------------------------------------------------------------- req
  const isJson = (headers) => {
    const type = headers?.['Content-Type'] || headers?.['content-type'] || '';
    return String(type).split(';')[0].trim().toLowerCase().includes('json');
  };
  const tryParse = (s) => {
    try {
      return parse(s);
    } catch (e) {
      return s;
    }
  };
  const makeReq = () => {
    const r = S.req;
    const urlPart = (part) => {
      try {
        return host('parseUrl', r.url)[part];
      } catch (e) {
        return '';
      }
    };
    const list = headerList(() => S.req);
    const removeHeader = (name) => {
      delete r.headers[name];
      r.__headersToDelete ??= [];
      if (!r.__headersToDelete.includes(name)) r.__headersToDelete.push(name);
    };
    const params = () => (Array.isArray(r.pathParams) ? r.pathParams : []).map(({ name, value, type }) => ({ name, value, type }));
    const req = {
      getUrl: () => r.url,
      setUrl: (url) => {
        r.url = copy(url);
      },
      getHost: () => urlPart('host'),
      getPath: () => {
        const path = urlPart('pathname');
        if (!Array.isArray(r.pathParams)) return path;
        return path
          .split('/')
          .map((segment) => {
            if (!segment.startsWith(':')) return segment;
            const p = r.pathParams.find((p) => p.name === segment.slice(1));
            const usable = p && p.enabled !== false && p.value !== null && p.value !== undefined
              && (typeof p.value !== 'string' || p.value.trim() !== '');
            return usable ? p.value : segment;
          })
          .join('/');
      },
      getQueryString: () => urlPart('queryString'),
      getMethod: () => r.method,
      setMethod: (method) => {
        r.method = copy(method);
      },
      getAuthMode: () => {
        const auth = r.headers?.Authorization;
        if (r.oauth2) return 'oauth2';
        if (r.oauth1config) return 'oauth1';
        if (auth?.startsWith('Bearer')) return 'bearer';
        if (auth?.startsWith('Basic') || r.auth?.username) return 'basic';
        if (r.apiKeyAuthValueForQueryParams) return 'apikey';
        if (r.apiKeyHeaderName && r.headers?.[r.apiKeyHeaderName] !== undefined) return 'apikey';
        if (r.awsv4) return 'awsv4';
        if (r.digestConfig) return 'digest';
        if (r.headers?.['X-WSSE']) return 'wsse';
        return 'none';
      },
      getName: () => r.name,
      getPathParams: () => copy(params()),
      getHeaders: () => copy(r.headers),
      setHeaders: (headers) => {
        r.headers = copy(headers);
      },
      deleteHeaders: (names) => copy(names).forEach(removeHeader),
      getHeader: (name) => copy(r.headers[name]),
      setHeader: (name, value) => {
        define(r.headers, copy(name), copy(value));
      },
      deleteHeader: (name) => removeHeader(copy(name)),
      getBody: (options = {}) => copy(!options.raw && isJson(r.headers) ? tryParse(r.data) : r.data),
      setBody: (data, options = {}) => {
        if (data instanceof Uint8Array) {
          r.data = host('hexToBinary', hex(data));
          return;
        }
        data = copy(data);
        r.data = !options?.raw && isJson(r.headers) && data !== null && typeof data === 'object' ? text(data) : data;
      },
      setMaxRedirects: (n) => {
        r.maxRedirects = copy(n);
      },
      getTimeout: () => r.timeout,
      setTimeout: (n) => {
        r.timeout = copy(n);
      },
      disableParsingResponseJson: () => {
        r.__brunoDisableParsingResponseJson = true;
      },
      getExecutionMode: () => r.__bruno__executionMode,
      getTags: () => copy(r.tags || [])
    };
    const snapshot = {
      url: r.url,
      method: r.method,
      body: req.getBody(),
      timeout: r.timeout,
      name: r.name,
      pathParams: params(),
      tags: copy(r.tags || []),
      headers: copy(r.headers),
      headerList: list
    };
    return Object.assign(snapshot, req);
  };
  const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');

  // --------------------------------------------------------------------- res
  // `plain` is the smaller object that expressions in assertions get.
  const makeRes = (plain) => {
    const r = S.res;
    const res = (path, ...args) => {
      const filters = args.map((a) => (typeof a === 'function' ? (item) => copy(a(item)) : copy(a)));
      const out = G.__query(text(r.data) ?? '', String(path), args.map((a) => (typeof a === 'function' ? 'f' : text(copy(a)) ?? 'null')), (i, item) => {
        const v = filters[i](parse(item));
        return text(v) ?? '';
      });
      if (out[0] === '!') throw fail(out.slice(1));
      return unpack(out.slice(1));
    };
    const headers = r.headers || {};
    Object.assign(res, {
      status: r.status,
      statusText: r.statusText,
      body: copy(r.data),
      responseTime: r.responseTime,
      url: r.url,
      headers: copy(headers)
    });
    const calls = {
      getStatusText: () => r.statusText,
      getStatus: () => r.status,
      getHeader: (name) => (typeof name !== 'string' || !r.headers ? null : copy(r.headers[name.toLowerCase()])),
      getHeaders: () => copy(r.headers),
      getBody: () => copy(r.data),
      getResponseTime: () => r.responseTime,
      getUrl: () => r.url,
      setBody: (data) => {
        r.data = copy(data);
        r.changed = true;
      },
      getSize: () => {
        const bytes = (s) => host('byteLength', s);
        const body = !r.changed ? r.size : r.data == null ? 0 : bytes(typeof r.data === 'string' ? r.data : text(r.data));
        const lines = [`HTTP/1.1 ${r.status} ${r.statusText}`];
        for (const [k, v] of Object.entries(headers)) for (const one of Array.isArray(v) ? v : [v]) lines.push(`${k}: ${one}`);
        const header = bytes([...lines, '', ''].join('\r\n'));
        return { header, body, total: header + body };
      }
    };
    for (const [name, fn] of Object.entries(calls)) {
      res[name] = plain
        ? () => {
            throw new TypeError('not a function');
          }
        : fn;
    }
    if (!plain) res.headerList = headerList(null, Object.entries(headers).map(([key, value]) => ({ key, value })));
    return res;
  };

  // ----------------------------------------------------------------- console
  const printable = (v) => {
    if (typeof v === 'function') return `function ${v.name || 'anonymous'}() {\n    [native code]\n}`;
    if (v === null || typeof v !== 'object') return v;
    const kind = v.constructor?.name;
    if (kind === 'Date' || kind === 'RegExp') return v.toString();
    if (v instanceof Error || String(kind).endsWith('Error')) return `${v.name}${v.message ? ': ' + wording(v.message) : ''}`;
    if (kind === 'Set' || kind === 'Map') return { __brunoType: kind, __brunoValue: copy(Array.from(v)) };
    return copy(v);
  };
  const makeConsole = () => {
    const out = {};
    for (const level of ['log', 'debug', 'info', 'warn', 'error']) {
      out[level] = (...args) => {
        G.__host('console', text([level, args.map(printable).map((v) => (typeof v === 'bigint' ? `${v}n` : v))]));
      };
    }
    return out;
  };

  // ----------------------------------------------------------- npm libraries
  const makeAxios = () => {
    const send = (config) => later('http', 'axios', copy(config));
    const axios = (a, b) => send(typeof a === 'string' ? { ...copy(b), url: a } : a);
    for (const method of ['get', 'delete']) axios[method] = (url, config) => send({ ...copy(config), url, method });
    for (const method of ['post', 'put', 'patch']) {
      axios[method] = (url, data, config) => send({ ...copy(config), url, method, data });
    }
    return axios;
  };

  const makeUuid = () => {
    const bytes = (n) => host('randomBytes', n);
    const pattern = /^(?:[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}|0{8}-0{4}-0{4}-0{4}-0{12}|f{8}-f{4}-f{4}-f{4}-f{12})$/i;
    const validate = (s) => typeof s === 'string' && pattern.test(s);
    const show = (b) => {
      const h = hex(b.slice(0, 16));
      return [h.slice(0, 8), h.slice(8, 12), h.slice(12, 16), h.slice(16, 20), h.slice(20)].join('-');
    };
    const read = (s) => {
      if (!validate(s)) throw new TypeError('Invalid UUID');
      return s.replace(/-/g, '').match(/../g).map((x) => parseInt(x, 16));
    };
    const stamp = (b, version) => {
      b[6] = (b[6] & 0x0f) | (version << 4);
      b[8] = (b[8] & 0x3f) | 0x80;
      return show(b);
    };
    const named = (version, hash) => (name, space) => {
      const n = typeof name === 'string' ? host('utf8', name) : name;
      const ns = typeof space === 'string' ? read(space) : space;
      if (ns?.length !== 16) throw new TypeError('Namespace must be array-like (16 iterable integer values, 0-255)');
      return stamp(host('hash', hash, [...ns, ...n]).slice(0, 16), version);
    };
    const v1 = () => {
      const ticks = BigInt(Date.now()) * 10000n + 122192928000000000n + BigInt((bytes(2)[0] * 256 + bytes(1)[0]) % 10000);
      const h = ticks.toString(16).padStart(16, '0');
      const node = bytes(8);
      node[2] |= 1;
      return stamp([...(h.slice(8) + h.slice(4, 8) + h.slice(0, 4)).match(/../g).map((x) => parseInt(x, 16)), ...node], 1);
    };
    const v1ToV6 = (id) => {
      const h = hex(typeof id === 'string' ? read(id) : id);
      const time = h.slice(13, 16) + h.slice(8, 12) + h.slice(0, 8);
      const out = (time.slice(0, 12) + '6' + time.slice(12) + h.slice(16)).match(/../g).map((x) => parseInt(x, 16));
      return typeof id === 'string' ? show(out) : out;
    };
    const v6ToV1 = (id) => {
      const h = hex(typeof id === 'string' ? read(id) : id);
      const time = h.slice(0, 12) + h.slice(13, 16);
      const out = (time.slice(7) + time.slice(3, 7) + '1' + time.slice(0, 3) + h.slice(16)).match(/../g).map((x) => parseInt(x, 16));
      return typeof id === 'string' ? show(out) : out;
    };
    return {
      version: (s) => {
        if (!validate(s)) throw new TypeError('Invalid UUID');
        return parseInt(s.slice(14, 15), 16);
      },
      parse: read,
      stringify: (b, offset = 0) => {
        const s = show(b.slice(offset));
        if (!validate(s)) throw new TypeError('Stringified UUID is invalid');
        return s;
      },
      v1,
      v1ToV6,
      v3: named(3, 'md5'),
      v4: () => stamp(bytes(16), 4),
      v5: named(5, 'sha1'),
      v6: () => v1ToV6(v1()),
      v6ToV1,
      v7: () => {
        const time = Date.now().toString(16).padStart(12, '0').match(/../g).map((x) => parseInt(x, 16));
        return stamp([...time, ...bytes(10)], 7);
      },
      validate
    };
  };

  const makeJwt = () => {
    const span = (v, name) => {
      if (Number.isInteger(v)) return v;
      const m = /^(-?(?:\d+)?\.?\d+) *(milliseconds?|msecs?|ms|seconds?|secs?|s|minutes?|mins?|m|hours?|hrs?|h|days?|d|weeks?|w|years?|yrs?|y)?$/i.exec(v);
      if (!m) throw new Error(`"${name}" should be a number of seconds or string representing a timespan eg: "1d", "20h", 60`);
      const unit = (m[2] || 'ms').toLowerCase();
      const seconds = unit.startsWith('ms') || unit.startsWith('mil') ? 0.001 : { s: 1, m: 60, h: 3600, d: 86400, w: 604800, y: 31557600 }[unit[0]];
      return Math.floor(parseFloat(m[1]) * seconds);
    };
    const now = () => Math.floor(Date.now() / 1000);
    const claims = { audience: 'aud', issuer: 'iss', subject: 'sub', jwtid: 'jti' };
    const sign = (payload, secret, options = {}) => {
      const isObject = typeof payload === 'object' && payload !== null;
      const header = { alg: options.algorithm || 'HS256', typ: isObject ? 'JWT' : undefined, kid: options.keyid, ...options.header };
      if (!secret && header.alg !== 'none') throw new Error('secretOrPrivateKey must have a value');
      if (payload === undefined) throw new Error('payload is required');
      let body = payload;
      if (isObject) {
        body = { ...payload };
        const issued = body.iat || now();
        if (options.noTimestamp) delete body.iat;
        else body.iat = issued;
        if (options.notBefore !== undefined) body.nbf = issued + span(options.notBefore, 'notBefore');
        if (options.expiresIn !== undefined) {
          if (body.exp !== undefined) throw new Error('Bad "options.expiresIn" option the payload already has an "exp" property.');
          body.exp = issued + span(options.expiresIn, 'expiresIn');
        }
        for (const [option, claim] of Object.entries(claims)) {
          if (options[option] === undefined) continue;
          if (body[claim] !== undefined) throw new Error(`Bad "options.${option}" option. The payload already has an "${claim}" property.`);
          body[claim] = options[option];
        }
      }
      const part = (v) => host('base64url', typeof v === 'string' ? v : text(v));
      const input = `${part(header)}.${part(body)}`;
      return `${input}.${host('jwtSign', header.alg, String(secret), input)}`;
    };
    const decode = (token, options = {}) => {
      const parts = String(token).split('.');
      if (parts.length !== 3) return null;
      let header;
      let payload;
      try {
        header = parse(host('fromBase64url', parts[0]));
        payload = host('fromBase64url', parts[1]);
      } catch (e) {
        return null;
      }
      payload = tryParse(payload);
      return options.complete ? { header, payload, signature: parts[2] } : payload;
    };
    const verify = (token, secret, options = {}) => {
      if (!token) throw new Error('jwt must be provided');
      if (typeof token !== 'string') throw new Error('jwt must be a string');
      if (token.split('.').length !== 3) throw new Error('jwt malformed');
      const all = decode(token, { complete: true });
      if (!all) throw new Error('invalid token');
      const { header, payload, signature } = all;
      if (!signature && secret) throw new Error('jwt signature is required');
      if (signature && !secret) throw new Error('secret or public key must be provided');
      const allowed = options.algorithms || (/BEGIN (PUBLIC KEY|CERTIFICATE|RSA PUBLIC KEY)/.test(secret) ? ['RS256', 'RS384', 'RS512'] : ['HS256', 'HS384', 'HS512']);
      if (!allowed.includes(header.alg)) throw new Error('invalid algorithm');
      const input = token.slice(0, token.lastIndexOf('.'));
      if (!host('jwtVerify', header.alg, String(secret), input, signature)) throw new Error('invalid signature');
      const at = options.clockTimestamp || now();
      const slack = options.clockTolerance || 0;
      if (payload.nbf !== undefined && !options.ignoreNotBefore) {
        if (typeof payload.nbf !== 'number') throw new Error('invalid nbf value');
        if (payload.nbf > at + slack) throw new Error('jwt not active');
      }
      if (payload.exp !== undefined && !options.ignoreExpiration) {
        if (typeof payload.exp !== 'number') throw new Error('invalid exp value');
        if (at >= payload.exp + slack) throw new Error('jwt expired');
      }
      const list = (v) => (Array.isArray(v) ? v : [v]);
      if (options.audience && !list(options.audience).some((a) => list(payload.aud).includes(a))) {
        throw new Error(`jwt audience invalid. expected: ${list(options.audience).join(' or ')}`);
      }
      if (options.issuer && !list(options.issuer).includes(payload.iss)) throw new Error(`jwt issuer invalid. expected: ${options.issuer}`);
      if (options.subject && payload.sub !== options.subject) throw new Error(`jwt subject invalid. expected: ${options.subject}`);
      if (options.jwtid && payload.jti !== options.jwtid) throw new Error(`jwt jwtid invalid. expected: ${options.jwtid}`);
      if (options.maxAge !== undefined) {
        if (typeof payload.iat !== 'number') throw new Error('iat required when maxAge is specified');
        if (at >= payload.iat + span(options.maxAge, 'maxAge') + slack) throw new Error('maxAge exceeded');
      }
      return options.complete ? all : payload;
    };
    const either = (fn) => (a, secret, options, callback) => {
      if (typeof options === 'function') [callback, options] = [options, undefined];
      const run = () => copy(fn(copy(a), copy(secret), copy(options) || {}));
      if (typeof callback !== 'function') return run();
      let result;
      try {
        result = run();
      } catch (e) {
        callback(e, undefined);
        return;
      }
      callback(null, result);
    };
    return { sign: either(sign), verify: either(verify), decode: (t, options) => copy(decode(copy(t), copy(options) || {})) };
  };

  const makeCrypto = () => ({
    randomBytes: (size) => {
      if (typeof size !== 'number') throw new TypeError('The "size" argument must be of type number');
      size = Math.trunc(size);
      if (size < 0) throw new RangeError('The "size" argument must be >= 0');
      if (size > 65536) throw new RangeError('The "size" argument is too large');
      return G.Buffer.from(host('randomBytes', size));
    },
    getRandomValues: (array) => {
      if (!ArrayBuffer.isView(array)) throw new TypeError('getRandomValues: Invalid typed array object');
      if (array.length > 65536) throw new Error('getRandomValues: ArrayBufferView byte length exceeds 65536');
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(host('randomBytes', array.byteLength));
      return array;
    }
  });

  // Bruno's own additions to chai, as scripts see them.
  const extendExpect = (chai) => {
    const proto = Object.getPrototypeOf(chai.expect(null));
    Object.defineProperty(proto, 'json', {
      configurable: true,
      get() {
        this.assert(isPlainJson(this._obj), 'expected #{this} to be JSON', 'expected #{this} not to be JSON');
        return this;
      }
    });
    proto.jsonSchema = function (schema, options) {
      const versions = ['http://json-schema.org/draft-07/schema#', 'http://json-schema.org/draft-07/schema'];
      if (schema && schema.$schema && !versions.includes(schema.$schema)) {
        this.assert(
          false,
          `Unsupported JSON Schema version: "${schema.$schema}". Bruno currently only supports Draft-07 (http://json-schema.org/draft-07/schema#). Please update your schema to be Draft-07 compatible and remove the $schema property.`,
          `Unsupported JSON Schema version: "${schema.$schema}".`
        );
      }
      const { Ajv, addFormats } = library();
      const ajv = new Ajv({ allErrors: true, ...options });
      addFormats(ajv);
      let validate;
      try {
        validate = ajv.compile(schema);
      } catch (e) {
        this.assert(false, 'JSON schema compile error: ' + e.message, 'JSON schema compile error: ' + e.message);
      }
      const ok = validate(this._obj);
      let shown;
      try {
        shown = text(this._obj);
      } catch (e) {
        shown = '[unserializable value]';
      }
      this.assert(
        ok,
        `expected ${shown} to match JSON schema, validation errors: ${validate.errors ? text(validate.errors) : 'none'}`,
        `expected ${shown} to not match JSON schema`
      );
      return this;
    };
    proto.jsonBody = function (...args) {
      const obj = this._obj;
      if (!args.length) {
        this.assert(typeof obj === 'object' && obj !== null, 'expected value to be a JSON body (object or array)', 'expected value not to be a JSON body');
      } else if (args.length === 1 && typeof args[0] === 'object' && args[0] !== null) {
        this.assert(same(obj, args[0]), 'expected body to deeply equal given object', 'expected body to not deeply equal given object');
      } else {
        const found = nested(obj, String(args[0]));
        const [ok, tail] = args.length === 1 ? [found, ''] : [found && same(found.value, args[1]), ' equal to given value'];
        this.assert(
          !!ok,
          `expected body to have nested property '${args[0]}'${tail}`,
          `expected body to not have nested property '${args[0]}'${tail}`
        );
      }
      return this;
    };
  };
  const isPlainJson = (v) =>
    typeof v === 'object' && v !== null && (Array.isArray(v) || Object.prototype.toString.call(v) === '[object Object]');
  // Follows `a.b[0]['c.d']`.
  const nested = (value, path) => {
    const key = /\[(?:'((?:\\'|[^'])*)'|"((?:\\"|[^"])*)")\]?|\[([^\]]*)\]?|([^.[]+)|\./y;
    for (let m; key.lastIndex < path.length && (m = key.exec(path)); ) {
      if (m[0] === '.') continue;
      const k = m[1] !== undefined ? m[1].replace(/\\'/g, "'") : m[2] !== undefined ? m[2].replace(/\\"/g, '"') : m[3] ?? m[4];
      if (value === null || value === undefined || !own(Object(value), k)) return undefined;
      value = value[k];
    }
    return { value };
  };

  const makeTest = () => async (description, callback) => {
    let result;
    try {
      await callback();
      result = { description, status: 'pass' };
    } catch (error) {
      result = { description, status: 'fail', error: wording(error.message || '') || 'An unexpected error occurred.' };
    }
    S.results.push({ ...copy(result), uid: host('nanoid') });
  };

  // ------------------------------------------------------------------- setup
  const pathOf = (mod) => host('resolvePath', mod);
  const makeRequire = (known) => {
    const isPath = (m) => m?.startsWith('.') || m?.startsWith(S.cwd);
    const require = (mod) => {
      const lib = known[mod];
      if (lib) return lib;
      if (!isPath(mod)) throw new Error('Cannot find module ' + mod);
      const code = host('readModule', mod);
      const module = { exports: {} };
      const inner = (sub) => require(isPath(sub) ? pathOf([S.cwd, mod, '..', sub]) : sub);
      new Function('module', 'exports', 'require', code)(module, module.exports, inner);
      known[mod] = module.exports;
      return known[mod];
    };
    return require;
  };

  const state = () => ({ ...S, dirty });

  G.__prepare = (json, mode) => {
    S = parse(json);
    G.bru = makeBru();
    G.req = makeReq();
    if (S.res) G.res = makeRes(mode === 'expression');
    if (mode === 'expression') {
      for (const [k, v] of Object.entries(S.names || {})) if (!['bru', 'req', 'res'].includes(k)) define(G, k, v);
      return;
    }
    G.console = makeConsole();
    const known = {};
    G.requireObject = known;
    const lib = (name) => () => library()[name];
    const wanted = {
      chai: () => {
        const { chai } = library();
        extendExpect(chai);
        return { expect: chai.expect, assert: chai.assert };
      },
      moment: lib('moment'),
      buffer: () => ({ Buffer: G.Buffer }),
      btoa: lib('btoa'),
      atob: lib('atob'),
      'crypto-js': lib('cryptoJs'),
      tv4: lib('tv4'),
      ajv: lib('Ajv'),
      'ajv-formats': lib('addFormats'),
      axios: () => G.axios,
      nanoid: () => G.nanoid,
      uuid: () => G.uuid,
      path: () => G.path,
      jsonwebtoken: () => G.jwt
    };
    for (const [name, get] of Object.entries(wanted)) {
      Object.defineProperty(known, name, {
        configurable: true,
        enumerable: true,
        get() {
          const v = get();
          define(known, name, v);
          return v;
        },
        set: (v) => define(known, name, v)
      });
    }
    lazy({
      expect: () => known.chai.expect,
      assert: () => known.chai.assert,
      moment: wanted.moment,
      btoa: wanted.btoa,
      atob: wanted.atob,
      Buffer: lib('Buffer'),
      tv4: wanted.tv4,
      Ajv: wanted.ajv,
      addFormats: wanted['ajv-formats'],
      axios: makeAxios,
      uuid: makeUuid,
      jwt: makeJwt,
      nanoid: () => ({ nanoid: () => host('nanoid') }),
      path: () => ({ resolve: (...parts) => pathOf(parts.map(copy)) })
    });
    G.crypto = makeCrypto();
    G.require = makeRequire(known);
    G.test = makeTest();
  };

  G.__state = () => text(state());

  // How a script ended, as the host wants to hear it.
  G.__outcome = undefined;
  G.__watch = (promise) => {
    const done = (error) => {
      G.__outcome = text(error === null ? {} : { error });
    };
    promise.then(
      () => done(null),
      (e) => done(G.__describe(e))
    );
  };
  G.__describe = (e) =>
    e !== null && typeof e === 'object' && typeof e.message === 'string'
      ? { name: String(e.name ?? 'QuickJSUnwrapError'), message: wording(e.message), stack: String(e.stack ?? '') }
      : { name: 'QuickJSUnwrapError', message: String(e !== null && typeof e === 'object' ? copy(e) : e), stack: '' };

  // Expression results keep the values JSON cannot carry.
  G.__tag = (v) => {
    v = copy(v);
    if (v === undefined) return '{"kind":"undefined"}';
    if (typeof v === 'number' && !Number.isFinite(v)) return text({ kind: 'number', value: String(v) });
    if (typeof v === 'bigint') return text({ kind: 'bigint', value: String(v) });
    return text({ kind: 'json', value: v });
  };
  const untag = (t) =>
    t.kind === 'undefined' ? undefined : t.kind === 'number' ? Number(t.value) : t.kind === 'bigint' ? BigInt(t.value) : t.value;

  // --------------------------------------------------------------- assertions
  let chaiForAsserts;
  const assertionChai = () => {
    if (chaiForAsserts) return chaiForAsserts;
    const { chai, chaiString } = library();
    chai.use(chaiString);
    chai.use((chai, utils) => {
      const show = utils.inspect;
      chai.Assertion.addProperty('json', function () {
        this.assert(isPlainJson(this._obj), `expected ${show(this._obj)} to be JSON`, `expected ${show(this._obj)} not to be JSON`);
      });
      chai.Assertion.addMethod('match', function (regex) {
        const obj = this._obj;
        this.assert(
          obj !== undefined && regex.test(obj),
          `expected ${show(obj)} to match ${regex}`,
          `expected ${show(obj)} not to match ${regex}`
        );
      });
    });
    return (chaiForAsserts = chai);
  };
  const checks = {
    eq: (e, r) => e.to.equal(r),
    neq: (e, r) => e.to.not.equal(r),
    gt: (e, r) => e.to.be.greaterThan(r),
    gte: (e, r) => e.to.be.greaterThanOrEqual(r),
    lt: (e, r) => e.to.be.lessThan(r),
    lte: (e, r) => e.to.be.lessThanOrEqual(r),
    in: (e, r) => e.to.be.oneOf(r),
    notIn: (e, r) => e.to.not.be.oneOf(r),
    contains: (e, r) => e.to.include(r),
    notContains: (e, r) => e.to.not.include(r),
    length: (e, r) => e.to.have.lengthOf(r),
    matches: (e, r) => e.to.match(new RegExp(r)),
    notMatches: (e, r) => e.to.not.match(new RegExp(r)),
    startsWith: (e, r) => e.to.startWith(r),
    endsWith: (e, r) => e.to.endWith(r),
    between: (e, [min, max]) => e.to.be.within(min, max),
    isEmpty: (e) => e.to.be.empty,
    isNotEmpty: (e) => e.to.not.be.empty,
    isNull: (e) => e.to.be.null,
    isUndefined: (e) => e.to.be.undefined,
    isDefined: (e) => e.to.not.be.undefined,
    isTruthy: (e) => e.to.be.true,
    isFalsy: (e) => e.to.be.false,
    isJson: (e) => e.to.be.json,
    isNumber: (e) => e.to.be.a('number'),
    isString: (e) => e.to.be.a('string'),
    isBoolean: (e) => e.to.be.a('boolean'),
    isArray: (e) => e.to.be.a('array')
  };
  // Returns the failure message, or an empty string.
  G.__check = (operator, lhs, rhs) => {
    const right = parse(rhs).map(untag);
    try {
      checks[operator](assertionChai().expect(untag(parse(lhs))), ['in', 'notIn', 'between'].includes(operator) ? right : right[0]);
      return '';
    } catch (e) {
      return '!' + e.message;
    }
  };
})();
