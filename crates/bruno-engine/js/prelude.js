// The API that Bruno scripts see: bru, req, res, test, require and friends.
// Runs inside QuickJS. `__host(op, json)` answers at once, `__start(id, op, json)`
// begins something slow that later calls `__settle`.
(() => {
  const G = globalThis;
  const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
  const parse = JSON.parse;
  const text = JSON.stringify;
  const define = (o, k, value) => Object.defineProperty(o, k, { value, writable: true, enumerable: true, configurable: true });

  // ------------------------------------------------------------------- engine
  // Bruno runs scripts in Bellard's QuickJS. This engine is a sibling of it, with
  // other words for some errors and with features that scripts must not find.
  const WORDS = [
    [/^([^\s']+) is not defined$/, "'$1' is not defined"],
    [/^Cannot convert undefined or null to object$/, 'cannot convert to object'],
    [/^BigInt are forbidden in JSON.stringify$/, 'Do not know how to serialize a BigInt'],
    [/^cannot convert BigInt to /, 'cannot convert bigint to '],
    [/^invalid BigInt literal$/, 'invalid bigint literal'],
    [/^BigInt operands are forbidden/, 'bigint operands are forbidden'],
    [/^toString\(\) radix argument/, 'radix'],
    [/^(G|S)etter must be a function$/, (_, c) => `invalid ${c.toLowerCase()}etter`],
    [/^Invalid property descriptor\. .*/, 'cannot have setter/getter and value or writable'],
    [/^(Property description must be an object|Object\.defineProperties called on non-object)$/, 'not an object'],
    [/^object prototype may only be an Object or null$/, 'not a prototype'],
    [/^'Immutable prototype object .*/, 'prototype is immutable'],
    [/^\.size is (undefined|not a legal size)$/, '.size is not a number'],
    [/^invalid typed array index$/, 'invalid array index'],
    [/^value has no property$/, 'cannot read property of undefined'],
    [/^missing initializer for variable$/, 'missing initializer for const variable'],
    [/^Duplicate parameter name not/, 'duplicate argument names not'],
    [/^Octal literals are not allowed/, 'octal literals are deprecated'],
    [/^Invalid (hexadecimal|Unicode) escape sequence$/, 'malformed escape sequence in string literal'],
    [/^Expected property name or '}' in JSON .*/, 'expecting property name'],
    [/^Expected (?:',' or )?('.') after .* in JSON .*/, 'expecting $1'],
    [/^Unexpected token '.*' in JSON$/, 'unexpected character'],
    [/ in JSON at position .*/, '']
  ];
  const NATIVE = [ReferenceError, TypeError, SyntaxError, RangeError].map((K) => K.prototype);
  Error.stackTraceLimit = 64;
  const isError = Error.isError;
  // The original names a property that cannot be read only where the code does so: in `a.b`, not in `a[b]`.
  // This engine tells which name in the code it used last before that, with a column that counts bytes.
  const script = { file: '', lines: [] };
  const TOKENS =
    /'(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*"|`(?:[^`\\$]|\\.|\$(?!\{))*`|\d[\w.]*|\.\s*([$\p{ID_Continue}]+)|([$\p{ID_Continue}]+)|[()[\]{}]/gu;
  const isNamed = (property, site) => {
    if (property.startsWith('Symbol.')) return true;
    if (!/^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u.test(property)) return false;
    if (site.getFileName() !== script.file) return true;
    const [line, ...more] = script.lines.slice(site.getLineNumber() - 1).slice(0, 50);
    let left = site.getColumnNumber() - 1;
    const signs = [...line];
    const start = signs.findIndex((c) => (left -= unescape(encodeURIComponent(c)).length) < 0);
    const code = [signs.slice(start).join(''), ...more].join('\n');
    // Another name ends the search, up to the end of the brackets it is in: it can be part of a function.
    let isOpen = [true];
    for (const { 0: token, 1: read, 2: name, index } of code.matchAll(TOKENS)) {
      if (index === 0) continue;
      if (read === property && isOpen.at(-1)) return true;
      if (name && !/^(this|null|true|false)$/.test(name)) isOpen[isOpen.length - 1] = false;
      if ('([{'.includes(token)) isOpen.push(isOpen.at(-1));
      if (')]}'.includes(token) && isOpen.length > 1) isOpen.pop();
      else if (')]}'.includes(token)) isOpen = [true];
    }
    return false;
  };
  Error.prepareStackTrace = (e, sites) => {
    // An error that is thrown again keeps the trace it has.
    if (!isError(e) || own(e, 'stack')) return '';
    const set = (k, value) => Object.defineProperty(e, k, { value, writable: true, enumerable: false, configurable: true });
    let place;
    if (own(e, 'message') && NATIVE.includes(Object.getPrototypeOf(e))) {
      place = /\(line (\d+) column (\d+)\)$/.exec(e.message);
      const words = WORDS.find(([pattern]) => pattern.test(e.message));
      if (words) set('message', e.message.replace(...words));
      const [, read, property, of] = /^(cannot read property) '([^]*)'( of \w+)$/.exec(e.message) || [];
      if (read && sites.length && !isNamed(property, sites[0])) set('message', read + of);
    }
    let stack = '';
    for (const [i, site] of sites.entries()) {
      const file = site.getFileName();
      if (file === 'bruno.js' || file === 'libs.js') continue;
      // `new Date()` goes through this file.
      if (site.getFunctionName() === 'construct' && sites[i + 1]?.getFileName() === 'bruno.js') continue;
      const [, line, column] = place || [0, site.getLineNumber(), site.getColumnNumber()];
      place = null;
      if (site.getFunction()) {
        stack += `    at ${site.getFunctionName() || '<anonymous>'} (${site.isNative() ? 'native' : `${file}:${line}:${column}`})\n`;
      } else {
        set('fileName', file);
        set('lineNumber', +line);
        set('columnNumber', +column);
        stack += `    at ${file}:${line}:${column}\n`;
      }
    }
    set('stack', stack);
    return stack;
  };
  const NEWER = [
    [G, 'AsyncDisposableStack Atomics DisposableStack DOMException SuppressedError atob btoa performance queueMicrotask'],
    [Array, 'fromAsync'],
    [ArrayBuffer.prototype, 'immutable sliceToImmutable transferToImmutable'],
    [Error, 'captureStackTrace prepareStackTrace stackTraceLimit'],
    [Error.prototype, 'stack'],
    [Iterator, 'zip zipKeyed'],
    [Iterator.prototype, 'chunks includes join windows'],
    [JSON, 'isRawJSON rawJSON'],
    [Uint8Array, 'fromBase64 fromHex'],
    [Uint8Array.prototype, 'setFromBase64 setFromHex toBase64 toHex']
  ];
  for (const [o, names] of NEWER) for (const name of names.split(' ')) delete o[name];

  // Texts that differ are as far apart as the first characters that do.
  const compare = String.prototype.localeCompare;
  const { localeCompare } = {
    localeCompare(that) {
      'use strict';
      const order = compare.call(this, that);
      if (order === 0) return order;
      const [a, b] = [this, that].map((s) => String(s).normalize());
      let at = 0;
      while (a.codePointAt(at) === b.codePointAt(at)) at += a.codePointAt(at) > 0xffff ? 2 : 1;
      return at < a.length && at < b.length ? a.codePointAt(at) - b.codePointAt(at) : order;
    }
  };
  Object.defineProperty(String.prototype, 'localeCompare', { value: localeCompare });

  // The original reads more forms of dates than this engine, `12/25/2024 4:30pm` for one.
  const NativeDate = Date;
  const MONTHS = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC'];
  const ZONES = {
    GMT: 0, UTC: 0, UT: 0, Z: 0, EDT: -4, EST: -5, CDT: -5, CST: -6, MDT: -6, MST: -7, PDT: -7, PST: -8,
    WET: 0, WEST: 1, CET: 1, CEST: 2, EET: 2, EEST: 3
  };
  const readDate = (date) => {
    const iso = /^(\d{4}|[+-]\d{6})(?:-(\d\d)(?:-(\d\d)|(?!-))|(?!-))(T(\d\d):(\d\d)(?::(\d\d)(?:[.,](\d{1,9}))?)?)?(?:Z|([+-])(\d\d):?(\d\d))?$/.exec(date);
    if (iso) {
      const [, year, month = 1, day = 1, time, hour = 0, minute = 0, second = 0, ms = '', sign, hours = 0, minutes = 0] = iso;
      const zone = (hours * 60 + +minutes) * (sign === '-' ? -1 : 1);
      if (year !== '-000000' && month > 0 && day > 0 && hours < 24 && minutes < 60) {
        return [+year, month, day, hour, minute, second, ms, time && !date.endsWith('Z') && !sign ? undefined : zone];
      }
    }
    let at = 0;
    const take = (pattern) => {
      pattern.lastIndex = at;
      const found = pattern.exec(date);
      if (found) at = pattern.lastIndex;
      return found;
    };
    const digits = () => {
      const start = at;
      const found = take(/\d+/y);
      if (found && found[0] < 1e9) return found[0];
      at = start;
    };
    const offset = () => {
      const start = at;
      const sign = take(/[+-]/y)[0];
      let hours = digits();
      let minutes = 0;
      if (hours) {
        let { length } = hours;
        for (; length > 4; length -= 2) hours = Math.trunc(hours / 100);
        if (length > 2) [hours, minutes] = [Math.trunc(hours / 100), hours % 100];
        else if (take(/:/y)) [minutes] = take(/\d\d/y) || [60];
        if (hours < 24 && minutes < 60) return (hours * 60 + +minutes) * (sign === '-' ? -1 : 1);
      }
      at = start;
    };
    const century = (n) => +n + (n < 100 ? 1900 : 0) + (n < 50 ? 100 : 0);
    const numbers = [];
    let year, month, time, zone;
    while ((take(/ */y), at < date.length)) {
      const start = at;
      const c = date[at];
      let found;
      if (c === '+' || c === '-') {
        const away = time && offset();
        if (away !== undefined) zone = away;
        else {
          at++;
          found = digits();
          if (found !== undefined) {
            if (c === '-' && +found === 0) return;
            year = +(c + found);
          }
        }
      } else if ((found = digits()) !== undefined) {
        if (take(/:/y)) {
          const [, minute, second, ms, open] = take(/(\d\d?)(?::(?:(\d\d?)(?:[.,](\d{1,9}))?|()))?/y) || [];
          if (!minute || open === '') return;
          time = [+found, minute, second ?? time?.[2] ?? 0, ms ?? time?.[3] ?? ''];
          if (/[+-]/.test(date[at])) zone = offset() ?? zone;
        } else if (year === undefined && (at - start > 2 || found < 1 || found > 31)) {
          year = at - start > 2 ? +found : century(found);
        } else if (numbers.push(+found) > 3) return;
      } else if (MONTHS.includes(date.substr(at, 3).toUpperCase())) {
        month = MONTHS.indexOf(date.substr(at, 3).toUpperCase()) + 1;
        at += 3;
        take(/[^0-9 \-/(]*/y);
      } else if (time && (found = take(/[AP]M/iy))) {
        if (/p/i.test(found) && time[0] < 12) time[0] += 12;
        else if (/a/i.test(found) && time[0] === 12) time[0] = 0;
        continue;
      } else if ((found = take(/GMT|UTC|UT|Z|EDT|EST|CDT|CST|MDT|MST|PDT|PST|WET|WEST|CET|CEST|EET|EEST/iy))) {
        zone = ZONES[found[0].toUpperCase()] * 60;
        continue;
      } else if (c === '(') {
        let level = 0;
        do level += { '(': 1, ')': -1 }[date[at++]] || 0;
        while (level && at < date.length);
        if (level) return;
      } else {
        if (c === ')' || year !== undefined || month || time || numbers.length) return;
        take(/[^ \-/(]*/y);
      }
      take(/[-/.,]*/y);
    }
    const [a, b, c] = numbers;
    if (numbers.length + (year !== undefined) + !!month > 3 || (!numbers.length && year === undefined)) return;
    let day = 1;
    if (numbers.length === 1) month ? (day = a) : (month = a);
    else if (numbers.length === 2 && year === undefined && month) [year, day] = [century(b), a];
    else if (numbers.length > 1) [month, day, year = 2001] = [a, b, c === undefined ? year : century(c)];
    return [year ?? 2001, month ?? 1, day, ...(time || [0, 0, 0, '']), zone];
  };
  const { parse: parseDate } = {
    parse(date) {
      const [text] = `${date}`.slice(0, 127).replace(/[^\0-\xff]/g, (c) => (c === '\u2212' ? '-' : 'x')).split('\0');
      const [year, month, day, hour, minute, second, ms, zone] = readDate(text) || [];
      if (!(month > 0 && month <= 12 && day > 0 && day <= 31 && hour <= 24 && minute < 60 && second < 60)) return NaN;
      const rest = +ms.slice(0, 3).padEnd(3, 0);
      if (hour > 23 && (+minute || +second || rest)) return NaN;
      const date1 = new NativeDate(0);
      date1.setUTCFullYear(year, month - 1, day);
      const at = date1.setUTCHours(hour, minute, second, rest);
      return at - (zone ?? -new NativeDate(at).getTimezoneOffset()) * 60000;
    }
  };
  Object.defineProperty(Date, 'parse', { value: parseDate });
  G.Date = new Proxy(Date, {
    construct: (Date, values, type) =>
      Reflect.construct(Date, values.length === 1 && typeof values[0] === 'string' ? [parseDate(values[0])] : values, type)
  });
  Object.defineProperty(Date.prototype, 'constructor', { value: Date });

  // Values cross between scripts and the host as copies, never by reference. Text ends at its first
  // NUL on the way: from a script when it stands alone, to a script also inside of lists and objects.
  const NUL = '\0';
  const ANY_NUL =
    /((?:^|[^\\])(?:\\\\)*)\\u0000(?!(?<="\\u0000)(?:NaN|-?Infinity|-?\d+n)")(?:[^"\\]|\\.)*/g;
  const cut = (json) => (json.includes('\\u0000') ? json.replace(ANY_NUL, '$1') : json);

  // Numbers that JSON has no form for, or not every writer of JSON. To the host and back they go as text
  // behind a NUL. Only negative zero has a form that the host reads.
  let odd = false; // whether there can be any
  const isOdd = (v) => typeof v === 'bigint' || (typeof v === 'number' && (!Number.isFinite(v) || Object.is(v, -0)));
  const name = (v) => (Object.is(v, -0) ? '-0' : typeof v === 'bigint' ? `${v}n` : String(v));
  const pack = (v, any = odd) =>
    any ? text(v, (_, x) => (isOdd(x) ? NUL + name(x) : x))?.replaceAll('"\\u0000-0"', '-0') : text(v);
  const revive = (_, v) => {
    const [, big, number] = (typeof v === 'string' && /^\0(?:(-?\d+)n|(NaN|-0|-?Infinity))$/.exec(v)) || [];
    return big ? BigInt(big) : number ? Number(number) : v;
  };
  const open = (json) => (json.includes('\\u0000') ? parse(json, revive) : parse(json));

  const copy = (v) => {
    odd ||= isOdd(v);
    if (typeof v === 'string' && v.includes(NUL)) return v.slice(0, v.indexOf(NUL));
    if (v === null || (typeof v !== 'object' && typeof v !== 'function')) return v;
    // Of a promise, the host sees how it stands.
    const [type, held] = G.__promise(v) ?? [];
    if (type === 'pending') return { type };
    if (type) return { type, [type === 'fulfilled' ? 'value' : 'error']: copy(held) };
    let s;
    try {
      s = text(v);
    } catch (e) {}
    try {
      if (s === undefined) return parse((s = String(v)));
    } catch (e) {
      return s ?? '';
    }
    const out = parse(s);
    if (out !== null && typeof out === 'object') {
      for (const k of ['name', 'message', 'stack', 'fileName', 'lineNumber']) {
        const more = own(out, k) ? undefined : text(v[k]);
        if (more !== undefined) out[k] = parse(more);
      }
    }
    return out;
  };

  // Bruno has no way to give a script a big integer.
  const given = (v, any) =>
    v !== null && typeof v === 'object' ? open(cut(pack(v, any))) : typeof v === 'bigint' ? undefined : copy(v);

  // The same for a map, which can also hold `undefined`.
  const isMap = (o) => o !== null && typeof o === 'object' && !Array.isArray(o);
  const fields = (o) => (isMap(o) ? Object.fromEntries(Object.entries(o).map(([k, v]) => [k, given(v)])) : given(o));

  const unpack = (r) => (r === undefined || r === '' ? undefined : open(cut(r)));
  // Errors from outside the engine arrive as plain ones that list what is known of them.
  const outside = (message, name) => {
    const e = new Error();
    const { stack } = e;
    delete e.stack;
    if (name !== undefined) e.name = name;
    if (message !== undefined) e.message = message;
    return Object.defineProperty(e, 'stack', { value: stack, writable: true, configurable: true });
  };
  // `v[k]` where Bruno reads it outside the engine.
  const read = (v, k) => {
    if (v === null || v === undefined) throw outside(`Cannot read properties of ${v} (reading '${k}')`, 'TypeError');
    return v[k];
  };
  // Bruno reads each argument that such a call declares and trips over one that is missing.
  const strict = (count, fn) => {
    const call = (...args) => {
      if (args.length < count) throw outside("Cannot read properties of undefined (reading 'owner')", 'TypeError');
      return fn(...args);
    };
    return count ? call : fn;
  };
  // Scripts that turn such a function into text see one of the engine, not the code in this file.
  const native = (name, fn) => Object.defineProperty(fn.bind(), 'name', { value: name, configurable: true });
  const strictly = (calls, except = []) => {
    for (const [name, fn] of Object.entries(calls)) {
      if (typeof fn === 'function' && !except.includes(name)) calls[name] = native(name, strict(fn.length, fn));
    }
    return calls;
  };
  const fail = (json) => {
    const e = parse(json);
    const words = (v) => (v === undefined || typeof v === 'string' ? v : '');
    return e !== null && typeof e === 'object' ? outside(words(e.message), words(e.name)) : outside(String(e));
  };
  const host = (op, ...args) => {
    const r = G.__host(op, pack(args));
    if (r[0] === '!') throw fail(r.slice(1));
    return unpack(r.slice(1));
  };
  const waiting = new Map();
  let nextId = 0;
  const later = (op, ...args) =>
    new Promise((resolve, reject) => {
      const id = ++nextId;
      waiting.set(id, { resolve, reject });
      G.__start(id, op, pack(args));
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
  const libs = {};
  const library = (name) => (libs[name] ??= G.__loadLib(name));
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
      throw outside(
        `Variable name: "${key}" contains invalid characters! Names must only contain alpha-numeric characters, "-", "_", "."`,
        'Error'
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
    if (!isObject) return out;
    try {
      return parse(out);
    } catch (e) {
      // Bruno reads this outside of the engine, where the errors have other words.
      return host('parseJson', out);
    }
  };
  // One family of getters and setters over a variable map.
  const variables = (scope, hidden, emptyName) => {
    const map = () => S[scope];
    const touch = () => (dirty[scope] = true);
    return {
      has: (key) => !(hidden === 'fully' && key === '__name__') && own(map(), key),
      get: (key) => (hidden === 'fully' && key === '__name__' ? undefined : given(interpolate(map()[key]))),
      set: (key, value) => {
        value = copy(value);
        if (!key) throw outside(`Creating a ${emptyName} without specifying a name is not allowed.`, 'Error');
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
        const out = fields(map());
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
  // Whole entries come through JSON, which knows neither `undefined` nor `NaN`.
  const entry = (v) => (v === undefined ? v : open(cut(text(v))));
  // Reading methods shared by header and cookie lists.
  const readable = (items, matches) => {
    const last = (name) => {
      const found = items().filter((i) => matches(i.key, name));
      return found.findLast((i) => !i.disabled) ?? found.at(-1);
    };
    const list = {
      get: (name) => given(last(name)?.value),
      has: (x, value) => {
        const name = x && typeof x === 'object' ? x.key : x;
        return items().some((i) => matches(i.key, name) && (value === undefined || i.value === value));
      },
      count: () => items().length,
      indexOf: (x) => {
        if (typeof x === 'string') return items().findIndex((i) => matches(i.key, x));
        if (!x || typeof x !== 'object') return -1;
        return items().findIndex((i) => matches(i.key, x.key) && i.value === x.value);
      },
      toObject: () => Object.fromEntries(items().map((i) => [i.key, given(i.value)])),
      toString: () => items().map((i) => `${i.key}=${i.value}`).join('; '),
      one: (name) => entry(last(name)),
      all: () => entry(items()),
      idx: (i) => entry(items()[i]),
      toJSON: () => list.all()
    };
    return list;
  };
  const iterable = (list) => Object.assign(list, {
    each: (fn, ctx) => list.all().forEach(bound(fn, ctx)),
    filter: (fn, ctx) => list.all().filter(bound(fn, ctx)),
    find: (fn, ctx) => list.all().find(bound(fn, ctx)),
    map: (fn, ctx) => list.all().map(bound(fn, ctx)),
    reduce: (fn, ...rest) => {
      const b = bound(fn, rest[1]);
      return rest.length ? list.all().reduce(b, rest[0]) : list.all().reduce(b);
    }
  });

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
        const keep = new Set(rows.map((r) => (read(r, 'key') || '').toLowerCase()));
        const all = live();
        Object.keys(source().headers).filter((k) => !keep.has(k.toLowerCase())).forEach(markRemoved);
        for (let i = all.length - 1; i >= 0; i--) if (!keep.has(all[i].key.toLowerCase())) all.splice(i, 1);
        project();
      }
    };
    for (const [name, fn] of Object.entries(writes)) {
      list[name] = (...args) => {
        // Bruno removes what a function chooses one by one, and has nothing to refuse when that is nothing.
        if (fixed && name === 'remove' && typeof args[0] === 'function' && !list.all().filter(args[0]).length) return;
        if (fixed) throw outside('HeaderList is read-only (response headers cannot be modified)', 'Error');
        fn(...args.map((a) => (typeof a === 'function' ? a : copy(a))));
      };
    }
    list.toObject = (skipDisabled, caseSensitive, firstWins, skipEmpty) => {
      const out = {};
      const all = items();
      for (const e of [...all.filter((e) => e.disabled), ...all.filter((e) => !e.disabled)]) {
        const key = caseSensitive === false ? e.key.toLowerCase() : e.key;
        if ((skipDisabled && e.disabled) || (skipEmpty && !key) || (firstWins && key in out)) continue;
        out[key] = given(e.value);
      }
      return out;
    };
    list.toString = () => items().filter((e) => !e.disabled).map((e) => `${e.key}: ${e.value}\n`).join('');
    return iterable(list);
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
      return u ? host('cookies', u).map(({ key, value = '', domain, path, secure = false, httpOnly = false, expires }) => {
        // A cookie that a script made without a date has the number Infinity there.
        expires = expires === undefined ? 'Infinity' : expires === 'Infinity' || expires instanceof Object ? null : expires;
        return { key, value, domain, path, secure, httpOnly, expires };
      }) : [];
    };
    // The date of a cookie from a script counts when moment can read it. Both read text like Node.js.
    const dated = (cookie) => {
      if (!cookie || typeof cookie !== 'object') return cookie;
      let { expires } = cookie;
      if (expires) {
        const { moment } = library('moment');
        const { suppressDeprecationWarnings, createFromInputFallback } = moment;
        const read = (text) => new Date(host('date', String(text)) ?? NaN);
        moment.suppressDeprecationWarnings = true;
        moment.createFromInputFallback = (config) => {
          config._d = read(config._i);
        };
        const date = typeof expires === 'number' ? new Date(expires) : read(expires);
        expires = moment(expires).isValid() && (Number.isNaN(date.getTime()) ? {} : date.getTime());
        Object.assign(moment, { suppressDeprecationWarnings, createFromInputFallback });
      }
      return { ...cookie, expires: expires || null };
    };
    const list = readable(items, (a, b) => typeof b === 'string' && a === b);
    // Errors that come with a promise are plain objects.
    const refused = (message, more) => {
      const name = more ? 'TypeError' : 'Error';
      return { name, message, stack: `${name}: ${message}`, ...more };
    };
    const run = async (op, u, arg) => {
      try {
        const out = host('jar', op, u ?? '', arg ?? null);
        return ['getCookie', 'getCookies', 'hasCookie'].includes(op) ? out : undefined;
      } catch (e) {
        const { message } = e;
        // Bruno does not get as far as the promise with this one.
        if (message.startsWith('Cookie has domain set')) throw e;
        const more = message === 'Invalid URL' ? { code: 'ERR_INVALID_URL', input: String(u) } : {};
        throw refused(message, message in { 'Invalid URL': 1, 'e.startsWith is not a function': 1 } ? more : undefined);
      }
    };
    const writer = (fn) => (...args) => {
      const cb = typeof args.at(-1) === 'function' ? args.pop() : undefined;
      return withCallback(async () => fn(...args.map(copy)), cb);
    };
    const set = writer(async (cookie) => {
      if (!cookie || typeof cookie !== 'object') throw refused('cookieObj must be a non-null object');
      if (url()) await run('setCookie', url(), dated(cookie));
    });
    const remove = writer(async (name) => {
      if (url() && name) await run('deleteCookie', url(), name);
    });
    Object.assign(list, {
      add: set,
      append: set,
      upsert: set,
      remove,
      clear: writer(async () => {
        if (url()) await run('deleteCookies', url());
      }),
      delete: remove
    });
    return Object.assign(iterable(list), {
      jar: () => {
        const at = (u) => copy(interpolate(copy(u)));
        return {
          getCookie: (u, name, cb) => withCallback(() => run('getCookie', at(u), copy(name)), cb),
          getCookies: (u, cb) => withCallback(() => run('getCookies', at(u)), cb),
          setCookie: (u, name, value, cb) => {
            if (typeof name === 'object' && name !== null) {
              return withCallback(() => run('setCookie', at(u), dated(copy(name))), typeof value === 'function' ? value : undefined);
            }
            const callback = typeof cb === 'function' ? cb : typeof value === 'function' ? value : undefined;
            const pair = [copy(name), typeof value === 'string' ? value : ''];
            return withCallback(() => run('setCookiePair', at(u), pair), callback);
          },
          setCookies: (u, cookies, cb) => {
            cookies = copy(cookies);
            return withCallback(() => run('setCookies', at(u), Array.isArray(cookies) ? cookies.map(dated) : cookies), cb);
          },
          clear: (cb) => withCallback(() => run('clear'), cb),
          deleteCookies: (u, cb) => withCallback(() => run('deleteCookies', at(u)), cb),
          deleteCookie: (u, name, cb) => withCallback(() => run('deleteCookie', at(u), copy(name)), cb),
          hasCookie: (u, name, cb) => withCallback(() => run('hasCookie', at(u), copy(name)), cb)
        };
      }
    });
  };

  // --------------------------------------------------------------------- bru
  const tally = (results, fields) => {
    const count = (s) => results.filter((r) => r.status === s).length;
    const [passed, failed] = [count('pass'), count('fail')];
    return given({
      summary: { total: results.length, passed, failed, skipped: results.length - passed - failed },
      results: results.map((r) => Object.fromEntries(fields.map((f) => [f, r[f]])))
    });
  };
  const makeBru = () => {
    const env = variables('env', 'protected', 'env variable');
    const global = variables('global', 'fully', 'env variable');
    const collection = variables('collection', '', 'variable');
    const runtime = variables('runtime', '', 'variable');
    const read = (scope) => (key) => given(interpolate(S[scope][key]));
    const missing = (name) => (_) => {
      throw outside(`bru.${name} is not a function`, 'TypeError');
    };
    const setNext = (name) => {
      S.nextRequest = copy(name) === undefined ? undefined : copy(name);
    };
    const bru = {
      cwd: () => S.cwd,
      getEnvName: () => S.env.__name__,
      getGlobalEnvName: () => S.globalName ?? undefined,
      getCollectionName: () => S.collectionName,
      isSafeMode: () => S.safe,
      getProcessEnv: (key) => S.process[key],
      interpolate: (v) => given(interpolate(copy(v))),
      hasEnvVar: env.has,
      getEnvVar: env.get,
      setEnvVar: env.set,
      deleteEnvVar: env.remove,
      getAllEnvVars: env.all,
      deleteAllEnvVars: env.clear,
      getGlobalEnvVar: global.get,
      getOauth2CredentialVar: read('oauth2'),
      resetOauth2Credential: (id) => {
        if (!id || typeof id !== 'string') throw outside('credentialId must be a non-empty string', 'Error');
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
      visualize: missing('visualize'),
      getSecretVar: missing('getSecretVar'),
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
        const answer = await later('runRequest', copy(path), state());
        // The called request shares this script's variables.
        for (const k of ['env', 'runtime', 'global']) {
          for (const key of Object.keys(S[k])) delete S[k][key];
          Object.assign(S[k], answer.state[k]);
        }
        return answer.response;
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
      }
    };
    strictly(bru.runner);
    return strictly(bru, ['sendRequest']);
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
      getPathParams: () => given(params()),
      setMethod: (method) => {
        r.method = copy(method);
      },
      getHeaders: () => fields(r.headers),
      setHeaders: (headers) => {
        r.headers = copy(headers);
      },
      deleteHeaders: (names) => copy(names).forEach(removeHeader),
      getHeader: (name) => given(r.headers[name]),
      setHeader: (name, value) => {
        define(r.headers, copy(name), copy(value));
      },
      deleteHeader: (name) => removeHeader(copy(name)),
      getBody: (options = {}) => {
        if (options.raw || !isJson(r.headers)) return given(r.data);
        return given(tryParse(r.data), odd || (typeof r.data === 'string' && r.data.includes('-0')));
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
      getTags: () => given(r.tags || []),
      setBody: (data, options = {}) => {
        if (data instanceof Uint8Array && data._isBuffer) {
          r.data = host('hexToBinary', hex(data));
          return;
        }
        data = copy(data);
        r.data = !options?.raw && isJson(r.headers) && data !== null && typeof data === 'object' ? text(data) : data;
      }
    };
    const snapshot = {
      url: r.url,
      method: r.method,
      body: req.getBody(),
      timeout: r.timeout,
      name: r.name,
      pathParams: params(),
      tags: given(r.tags || []),
      headers: given(r.headers),
      headerList: list
    };
    return Object.assign(snapshot, strictly(req, ['setBody']));
  };
  const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');

  // --------------------------------------------------------------------- res
  // `plain` is the smaller object that expressions in assertions get.
  const makeRes = (plain) => {
    const r = S.res;
    // Queries go to the body that this script started with, also after `setBody`.
    const { data: first } = r;
    const res = native('res', strict(1, (path, ...args) => {
      const kinds = args.map((a) => (typeof a === 'function' ? 'function' : text(copy(a)) ?? ''));
      const out = G.__query(pack(first) ?? '', text(copy(path)) ?? '', kinds, (i, item) => {
        try {
          return `=${text(copy(args[i](parse(cut(item))))) ?? ''}`;
        } catch (e) {
          return `!${text(copy(e)) ?? '{}'}`;
        }
      });
      if (out[0] === '!') throw fail(out.slice(1));
      return unpack(out.slice(1));
    }));
    const headers = r.headers || {};
    Object.assign(res, {
      status: r.status,
      statusText: r.statusText,
      body: given(r.data),
      responseTime: r.responseTime,
      url: r.url,
      headers: given(headers)
    });
    if (!plain) res.headerList = headerList(null, Object.entries(headers).map(([key, value]) => ({ key, value })));
    const calls = {
      getStatusText: () => r.statusText,
      getStatus: () => r.status,
      getHeader: (name) => (typeof name !== 'string' || !r.headers ? null : given(r.headers[name.toLowerCase()])),
      getHeaders: () => given(r.headers),
      getBody: () => given(r.data),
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
      const missing = () => {
        throw outside(`res.${name} is not a function`, 'TypeError');
      };
      res[name] = native(name, strict(fn.length, plain ? missing : fn));
    }
    return res;
  };

  // ----------------------------------------------------------------- console
  const printable = (v) => {
    if (typeof v === 'function') return `function ${copy(v.name) || 'anonymous'}() {\n    [native code]\n}`;
    if (v === null || typeof v !== 'object') return copy(v);
    const kind = v.constructor?.name;
    if (kind === 'Date' || kind === 'RegExp' || (typeof kind === 'string' && kind.endsWith('Error'))) {
      try {
        return copy(v.toString());
      } catch (e) {
        return copy(v);
      }
    }
    if (kind === 'Set' || kind === 'Map') return { __brunoType: kind, __brunoValue: copy(Array.from(v)) };
    return copy(v);
  };
  // Bruno prints what JSON makes of the values. JSON refuses big integers: with one of them, also in a
  // promise, all values are printed as they are.
  const isBig = (v) => typeof v === 'bigint' || (isMap(v) && (isBig(v.value) || isBig(v.error)));
  const raw = (v) => {
    if (typeof v === 'string') return v.startsWith(NUL) ? NUL + v : v;
    if (typeof v === 'symbol') return `${NUL}Symbol(${v.description})`;
    if (v === undefined || isOdd(v)) return NUL + name(v);
    if (v === null || typeof v !== 'object') return v;
    return Array.isArray(v) ? v.map(raw) : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, raw(x)]));
  };
  const print = (level, values) => {
    const big = values.some(isBig);
    const answer = G.__host('console', text([level, big ? values.map(raw) : values, big]));
    if (answer[0] === '!') throw fail(answer.slice(1));
  };
  const makeConsole = () => {
    const out = {};
    for (const level of ['log', 'debug', 'info', 'warn', 'error']) {
      out[level] = native(level, (...args) => print(level, args.map(printable)));
    }
    return out;
  };

  // ----------------------------------------------------------- npm libraries
  const makeAxios = () => {
    const send = (config) => later('http', 'axios', copy(config));
    const axios = (a, b) => send(typeof a === 'string' ? { ...copy(b), url: a } : a);
    for (const method of ['get', 'post', 'put', 'patch', 'delete']) {
      axios[method] = ['get', 'delete'].includes(method)
        ? (url, config) => send({ ...copy(config), url, method })
        : (url, data, config) => send({ ...copy(config), url, method, data });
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
      if (!validate(s)) throw outside('Invalid UUID', 'TypeError');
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
      if (ns?.length !== 16) throw outside('Namespace must be array-like (16 iterable integer values, 0-255)', 'TypeError');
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
        if (!validate(s)) throw outside('Invalid UUID', 'TypeError');
        return parseInt(s.slice(14, 15), 16);
      },
      parse: read,
      stringify: (b, offset = 0) => {
        const s = show(b.slice(offset));
        if (!validate(s)) throw outside('Stringified UUID is invalid', 'TypeError');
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
    const known = (options) => (typeof options === 'object' && options !== null ? copy(options) : {});
    const call = (op) => (value, secret, options, callback) => {
      if (typeof options === 'function') callback = options;
      const run = () => host('jwt', op, { value: copy(value), secret: copy(secret), options: known(options) });
      if (typeof callback !== 'function') return run();
      let answer;
      try {
        answer = [null, run()];
      } catch (e) {
        delete e.stack;
        answer = [e, undefined];
      }
      try {
        callback(...answer);
      } catch (e) {
        print('warn', [`[JWT SHIM][${op}.cb] callback invocation error:`, copy(e)]);
      }
    };
    return {
      sign: strict(2, call('sign')),
      verify: strict(2, call('verify')),
      decode: strict(1, (token, options) => host('jwt', 'decode', { value: copy(token), options: known(options) }))
    };
  };

  const makeCrypto = () => {
    const refuse = (message, name = 'Error') => {
      const e = outside(message);
      const { stack } = e;
      delete e.stack;
      return Object.defineProperty(Object.assign(e, { name }), 'stack', { value: stack, writable: true, configurable: true });
    };
    const kinds = 'Int8 Uint8 Uint8Clamped Int16 Uint16 Int32 Uint32 Float32 Float64'.split(' ').map((k) => `${k}Array`);
    return {
      randomBytes: (size) => {
        if (typeof size !== 'number') throw refuse('The "size" argument must be of type number', 'TypeError');
        size = Math.trunc(size);
        if (size < 0) throw refuse('The "size" argument must be >= 0', 'RangeError');
        if (size > 65536) throw refuse('The "size" argument is too large', 'RangeError');
        if (size !== size) {
          throw refuse('The value of "size" is out of range. It must be >= 0 && <= 2147483647. Received NaN', 'RangeError');
        }
        return G.Buffer.from(host('randomBytes', size));
      },
      getRandomValues: (array) => {
        const type = array.constructor.name;
        const items = Array.from(array);
        // Big integers do not survive the way out of the engine.
        if (items.some((v) => typeof v === 'bigint')) throw refuse('getRandomValues: Invalid typed array object', 'TypeError');
        if (!kinds.includes(type) && !type?.startsWith('Big')) {
          throw refuse(`getRandomValues: Invalid or unsupported typed array type: ${type}`, 'TypeError');
        }
        if (items.length > 65536) throw refuse('getRandomValues: ArrayBufferView byte length exceeds 65536');
        if (type.startsWith('Float') && items.length) {
          throw refuse('The data argument must be an integer-type TypedArray', 'TypeMismatchError');
        }
        const size = items.length * array.BYTES_PER_ELEMENT;
        if (size > 65536) throw refuse('The requested length exceeds 65,536 bytes', 'QuotaExceededError');
        new Uint8Array(array.buffer, array.byteOffset, size).set(host('randomBytes', size));
        return array;
      }
    };
  };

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
      const { Ajv, addFormats } = library('ajv');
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
      result = { description, status: 'fail', error: error.message || 'An unexpected error occurred.' };
    }
    S.results.push({ ...copy(result), uid: host('nanoid') });
  };

  // ------------------------------------------------------------------- setup
  const pathOf = (mod) => host('resolvePath', mod);
  // The parts count from the last one back to one that is absolute; Node.js only looks at those.
  const resolvePath = (...parts) => {
    parts = parts.map(copy);
    for (let i = parts.length - 1; i >= 0; i--) {
      const part = parts[i];
      if (typeof part !== 'string') {
        const kind = part === null || part === undefined ? part
          : typeof part === 'object' ? `an instance of ${part.constructor.name}`
          : `type ${typeof part} (${String(part)}${typeof part === 'bigint' ? 'n' : ''})`;
        throw outside(`The "paths[${i}]" argument must be of type string. Received ${kind}`, 'TypeError');
      }
      if (part.startsWith('/')) break;
    }
    return pathOf(parts.map((part) => (typeof part === 'string' ? part : '')));
  };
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

  G.__prepare = (json, mode, anyOdd, file, code) => {
    Object.assign(script, { file, lines: code.split('\n') });
    // After an expression nobody asks for the state again.
    S = open(mode === 'expression' ? cut(json) : json);
    odd = anyOdd;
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
    const lib = (file, name) => () => library(file)[name];
    const wanted = {
      chai: () => {
        const { chai } = library('chai');
        extendExpect(chai);
        return { expect: chai.expect, assert: chai.assert };
      },
      moment: lib('moment', 'moment'),
      buffer: () => ({ Buffer: G.Buffer }),
      btoa: lib('buffer', 'btoa'),
      atob: lib('buffer', 'atob'),
      'crypto-js': lib('crypto-js', 'cryptoJs'),
      tv4: lib('tv4', 'tv4'),
      ajv: lib('ajv', 'Ajv'),
      'ajv-formats': lib('ajv', 'addFormats'),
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
      Buffer: lib('buffer', 'Buffer'),
      tv4: wanted.tv4,
      Ajv: wanted.ajv,
      addFormats: wanted['ajv-formats'],
      axios: makeAxios,
      uuid: makeUuid,
      jwt: makeJwt,
      nanoid: () => ({ nanoid: () => host('nanoid') }),
      path: () => ({ resolve: resolvePath })
    });
    G.crypto = makeCrypto();
    G.require = makeRequire(known);
    G.test = makeTest();
  };

  G.__state = () => {
    // As a body such a number is sent like `null`.
    if (odd && isOdd(S.req.data) && S.req.data !== 0) S.req.data = null;
    return pack(state());
  };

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
  G.__describe = (e) => {
    e = copy(e);
    if (typeof e?.message !== 'string') {
      const message = typeof e === 'object' && e !== null && 'message' in e ? String(e.message) : String(e);
      return { name: 'QuickJSUnwrapError', message, stack: '' };
    }
    return { name: typeof e.name === 'string' ? e.name : 'QuickJSUnwrapError', message: e.message, stack: String(e.stack ?? '') };
  };

  // Expression results keep the values JSON cannot carry.
  G.__tag = (v) => {
    v = copy(v);
    if (v === undefined) return '{"kind":"undefined"}';
    if (typeof v === 'symbol') return '{"kind":"symbol"}';
    if (isOdd(v)) return text({ kind: typeof v, value: name(v) });
    return text({ kind: 'json', value: v });
  };
  const untag = (t) => (['number', 'bigint'].includes(t.kind) ? revive('', NUL + t.value) : t.value);

  // --------------------------------------------------------------- assertions
  let chaiForAsserts;
  const assertionChai = () => {
    if (chaiForAsserts) return chaiForAsserts;
    const { chai, chaiString } = library('chai');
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
