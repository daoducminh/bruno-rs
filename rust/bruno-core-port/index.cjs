// Loads the native module built by `rust-anything build`.
const native = require('./bruno_core_port.node')

// Structured values cross as JSON text. JSON has no `undefined`, NaN, -0, bigint, Date, Map, Set
// or bytes, and Rust strings no lone surrogates: those travel as one-key marker objects
// (`{"$undefined": true}`, `{"$num": "NaN"}`, `{"$map": [[k, v]]}`, `{"$bytes": [...]}`, a RegExp
// as `{"$regexp": {"source": "a+", "flags": "g"}}`, ...),
// the same markers recordings use. Plain marker-shaped objects are escaped under `$object`.
const MARKERS = ['$undefined', '$utf16', '$num', '$bigint', '$date', '$regexp', '$bytes', '$buffer', '$map', '$set', '$object']
const single = (v, key) => Object.keys(v).length === 1 && key in v
const looksLikeMarker = v => {
  const keys = Object.keys(v)
  return keys.length === 1 && MARKERS.includes(keys[0])
}
const enc = (v, key = '', skipToJson = false) => {
  if (v === undefined) return { $undefined: true }
  if (typeof v === 'bigint') return { $bigint: String(v) }
  if (typeof v === 'number') return Number.isFinite(v) && !Object.is(v, -0) ? v : { $num: Object.is(v, -0) ? '-0' : String(v) }
  if (typeof v === 'string' && !v.isWellFormed()) return { $utf16: Array.from({ length: v.length }, (_, i) => v.charCodeAt(i)) }
  if (v === null || typeof v !== 'object') return v
  if (Array.isArray(v)) return v.map((x, i) => enc(x, String(i)))
  if (v instanceof Date) return { $date: Number.isNaN(v.getTime()) ? 'Invalid' : v.toISOString() }
  if (v instanceof RegExp) return { $regexp: { source: v.source, flags: v.flags } }
  if (typeof Buffer !== 'undefined' && Buffer.isBuffer(v)) return { $buffer: Array.from(v) }
  if (v instanceof Uint8Array) return { $bytes: Array.from(v) }
  if (v instanceof Map) return { $map: [...v].map(([k, x]) => [enc(k), enc(x)]) }
  if (v instanceof Set) return { $set: [...v].map(x => enc(x)) }
  if (!skipToJson && typeof v.toJSON === 'function') return enc(v.toJSON(key), key, true)
  const plain = Object.fromEntries(
    Object.entries(v)
      .filter(([, x]) => typeof x !== 'function')
      .map(([k, x]) => [k, enc(x, k)])
  )
  return looksLikeMarker(plain) ? { $object: plain } : plain
}
const encode = v => JSON.stringify(enc(v))
const revive = v => Array.isArray(v) ? v.map(revive)
  : v !== null && typeof v === 'object'
    ? (single(v, '$object') && v.$object !== null && typeof v.$object === 'object' && !Array.isArray(v.$object)
        ? Object.fromEntries(Object.entries(v.$object).map(([k, x]) => [k, revive(x)]))
      : single(v, '$undefined') ? undefined
      : single(v, '$utf16') ? fromUnits(v.$utf16)
      : single(v, '$num') ? Number(v.$num)
      : single(v, '$bigint') ? BigInt(v.$bigint)
      : single(v, '$date') ? new Date(v.$date)
      : single(v, '$regexp') && v.$regexp !== null && typeof v.$regexp === 'object' ? new RegExp(v.$regexp.source, v.$regexp.flags)
      : single(v, '$bytes') ? Uint8Array.from(v.$bytes)
      : single(v, '$buffer') ? Buffer.from(v.$buffer)
      : single(v, '$map') ? new Map(v.$map.map(([k, x]) => [revive(k), revive(x)]))
      : single(v, '$set') ? new Set(v.$set.map(revive))
      : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, revive(x)])))
    : v
// Most results carry no marker: skip the walk unless the text has one.
const decode = text => {
  const value = JSON.parse(text)
  return text.includes('"$') ? revive(value) : value
}
const fromUnits = (units) => {
  let out = ''
  for (let i = 0; i < units.length; i += 8192)
    out += String.fromCharCode.apply(null, Array.prototype.slice.call(units, i, i + 8192))
  return out
}

module.exports = { ...native }
const specs = {
  readYaml: [[0], 'json', false],
  readRequest: [[0], 'json', false],
  readFolder: [[0], 'json', false],
  readCollection: [[0], 'json', false],
  readEnvironment: [[0], 'json', false],
  writeEnvironment: [[1], 'raw', false],
  writeRequest: [[1, 0], 'raw', false],
  writeFolder: [[1, 0], 'raw', false],
  writeCollection: [[1, 1, 0], 'raw', false],
  parseJson: [[0], 'json', false],
  interpolate: [[0, 1], 'raw', false],
  query: [[1, 0, 1], 'json', false],
  formatLog: [[1, 0], 'raw', false],
  sendCookies: [[1, 0], 'raw', false],
  signOAuth1: [[1], 'json', false],
  signDigest: [[0, 0, 1, 0], 'raw', true],
  signEdgeGrid: [[1, 1], 'raw', true],
  signAws: [[1, 0, 0, 1, 0], 'json', true],
  signToken: [[1, 1, 1], 'raw', false],
  verifyToken: [[1, 1, 1], 'json', false],
  decodeToken: [[1, 1], 'json', false],
}
const classes = {

}
const convert = result => result === 'json' ? decode : result === 'units' ? fromUnits : x => x
// An omitted structured argument is `undefined`, not a missing value.
const prepare = (a, structured) => Array.from({ length: Math.max(a.length, structured.length) }, (_, i) => structured[i] ? encode(a[i]) : a[i])
// Functions: [structured arguments, result kind, async].
for (const [name, [structured, result, isAsync]] of Object.entries(specs)) {
  const call = native[name]
  const out = convert(result)
  module.exports[name] = isAsync
    ? async (...a) => out(await call(...prepare(a, structured)))
    : (...a) => out(call(...prepare(a, structured)))
}
// Classes: a JS class around the native one, converting arguments and results.
const INNER = Symbol('native')
for (const [name, [ctor, methods]] of Object.entries(classes)) {
  const Native = native[name]
  const Wrapped = { [name]: class { constructor(...a) { this[INNER] = new Native(...prepare(a, ctor)) } } }[name]
  for (const [method, [structured, result]] of Object.entries(methods)) {
    const out = convert(result)
    Wrapped.prototype[method] = function (...a) { return out(this[INNER][method](...prepare(a, structured))) }
  }
  module.exports[name] = Wrapped
}
const effects = {

}
const kindOf = v => Array.isArray(v) ? 'array' : v instanceof Map ? 'map' : v instanceof Set ? 'set'
  : v instanceof Date ? 'date' : ArrayBuffer.isView(v) ? 'typed'
  : v !== null && typeof v === 'object' ? 'object' : 'value'
const merge = (old, fresh) => kindOf(old) !== 'value' && kindOf(old) === kindOf(fresh) && copyBack(old, fresh) ? old : fresh
const copyBack = (target, source) => {
  switch (kindOf(target)) {
    case 'array':
      target.length = source.length
      for (let i = 0; i < source.length; i++) target[i] = merge(target[i], source[i])
      return true
    case 'object': {
      const keys = Object.keys(source)
      const same = Object.keys(target).length === keys.length && Object.keys(target).every((k, i) => k === keys[i])
      const old = { ...target }
      if (!same) for (const k of Object.keys(target)) delete target[k]
      for (const k of keys) target[k] = merge(old[k], source[k])
      return true
    }
    case 'map': {
      const old = new Map(target)
      target.clear()
      for (const [k, v] of source) target.set(k, merge(old.get(k), v))
      return true
    }
    case 'set':
      target.clear()
      for (const v of source) target.add(v)
      return true
    case 'date':
      target.setTime(source.getTime())
      return true
    case 'typed':
      if (target.length !== source.length) return false
      for (let i = 0; i < source.length; i++) target[i] = source[i]
      return true
  }
  return false
}
for (const [name, [structured, changed, isAsync]] of Object.entries(effects)) {
  const call = native[name]
  const finish = (a, text) => {
    const r = decode(text)
    for (const i of changed) if (r.after[i] !== undefined || String(i) in r.after) copyBack(a[i], r.after[i])
    if (r.stdout) process.stdout.write(r.stdout)
    if (r.error !== null) throw new Error(r.error)
    return r.ret
  }
  module.exports[name] = isAsync
    ? async (...a) => finish(a, await call(...prepare(a, structured)))
    : (...a) => finish(a, call(...prepare(a, structured)))
}

// The binary wire (see rust-anything's `wire.rs`): arguments are written into `wIn`, results read
// from `wOut`; both are registered with the native module once.
let wIn = new Uint8Array(1 << 16), wOut = new Uint8Array(1 << 16)
// Its own ArrayBuffer: Bun (JavaScriptCore) may relocate a small typed array whose `.buffer`
// nobody read, and Rust then reads a length of 0 and reports `wire data ended early`.
const wLen = new Uint32Array(new ArrayBuffer(8))
let iv = new DataView(wIn.buffer), ov = new DataView(wOut.buffer), at = 0, p = 0
native.rustAnythingWireInit(wIn, wOut, wLen)
const regrow = () => native.rustAnythingWireInit(wIn, wOut, wLen)
// Runs a wire function; a result larger than `wOut` is fetched once `wOut` has grown.
const wireCall = fn => {
  if (wLen[1] !== 1) regrow()
  wLen[0] = at
  const n = fn()
  if (Number.isNaN(n)) return false
  if (n === Infinity) {
    p = 0
    throw new Error(rStr())
  }
  if (n < 0) {
    wOut = new Uint8Array(Math.max(wOut.length * 2, -n))
    ov = new DataView(wOut.buffer)
    native.rustAnythingWireInit(wIn, wOut, wLen)
    native.rustAnythingWireFlush()
  }
  p = 0
  return true
}

let busy = false
const need = n => {
  if (at + n <= wIn.length) return
  const grown = new Uint8Array(Math.max(wIn.length * 2, at + n))
  grown.set(wIn)
  wIn = grown
  iv = new DataView(wIn.buffer)
  regrow()
}
const wU8 = v => { need(1); iv.setUint8(at++, v) }
const wU32 = v => { need(4); iv.setUint32(at, v, true); at += 4 }
const wF64 = v => { need(8); iv.setFloat64(at, v, true); at += 8 }
const wUnits = s => {
  need(4 + 2 * s.length)
  iv.setUint32(at, s.length, true)
  at += 4
  for (let i = 0; i < s.length; i++) { iv.setUint16(at, s.charCodeAt(i), true); at += 2 }
}
const wStr = s => { wU8(4); wUnits(s) }
// A bigint, RegExp, Map, Set or bytes has no tag of its own: it goes as the JSON text the JSON path sends
// for it (tag 8), so the rest of the call stays binary.
const wJson = v => { wU8(8); wUnits(JSON.stringify(enc(v))); return true }
// A Date goes as its time value (tag 9), and Rust gives the port the marker `enc` makes of it,
// `toISOString()` or 'Invalid'. Only while `getTime` and `toISOString` are V8's own, as they were
// when this file loaded: a Date whose methods were replaced goes as JSON text, through `enc`.
const ownCode = f => typeof f === 'function' && /\{\s*\[native code\]\s*\}$/.test(Function.prototype.toString.call(f))
const DATE_TIME = ownCode(Date.prototype.getTime) ? Date.prototype.getTime : null
const DATE_ISO = ownCode(Date.prototype.toISOString) ? Date.prototype.toISOString : null
const wDyn = v => {
  switch (typeof v) {
    case 'undefined': wU8(0); return true
    case 'boolean': wU8(v ? 3 : 2); return true
    case 'number': wU8(4); wF64(v); return true
    case 'string': wU8(5); wUnits(v); return true
    case 'bigint': return wJson(v)
    case 'object':
      if (v === null) { wU8(1); return true }
      if (Array.isArray(v)) {
        wU8(6); wU32(v.length)
        for (let i = 0; i < v.length; i++) if (!wDyn(v[i])) return false
        return true
      }
      if (v instanceof Date && v.getTime === DATE_TIME && v.toISOString === DATE_ISO) { wU8(9); wF64(v.getTime()); return true }
      if (v instanceof Date || v instanceof RegExp || v instanceof Map || v instanceof Set || v instanceof Uint8Array) return wJson(v)
      if (Object.getPrototypeOf(v) !== Object.prototype && Object.getPrototypeOf(v) !== null) return false
      {
        const keys = Object.keys(v)
        // A plain object shaped like a marker goes through JSON, which escapes it.
        if (keys.length === 1 && MARKERS.includes(keys[0])) return false
        wU8(7); wU32(keys.length)
        for (const k of keys) { wUnits(k); if (!wDyn(v[k])) return false }
        return true
      }
  }
  return false
}
const rU8 = () => ov.getUint8(p++)
const rU32 = () => { const v = ov.getUint32(p, true); p += 4; return v }
const rF64 = () => { const v = ov.getFloat64(p, true); p += 8; return v }
// ignoreBOM: a leading U+FEFF is part of the string, not a byte-order mark.
const utf16 = new TextDecoder('utf-16le', { ignoreBOM: true })
const rUnits = (wellFormed) => {
  const n = rU32()
  let s
  if (n > 24 && wellFormed) s = utf16.decode(wOut.subarray(p, p + 2 * n))
  else {
    s = ''
    for (let i = 0; i < n; i++) s += String.fromCharCode(ov.getUint16(p + 2 * i, true))
  }
  p += 2 * n
  return s
}
// Tag 1: a string from Rust (well-formed); 4: raw code units, lone surrogates included.
const rStr = () => rUnits(rU8() === 1)
const rDyn = () => {
  switch (rU8()) {
    case 0: return undefined
    case 1: return null
    case 2: return false
    case 3: return true
    case 4: return rF64()
    case 5: return rUnits(false)
    case 6: { const n = rU32(); const a = new Array(n); for (let i = 0; i < n; i++) a[i] = rDyn(); return a }
    case 7: { const n = rU32(); const o = {}; for (let i = 0; i < n; i++) { const k = rUnits(false); put(o, k, rDyn()) } return o }
    // A bigint, Date, Map, Set, bytes or escaped object: JSON text with its markers.
    case 8: return revive(JSON.parse(rStr()))
    // A Date whose marker text was `toISOString()` of this time value, or 'Invalid' (NaN). Rust
    // sends no other text this way: `revive` would have made `new Date(text)` of it, the same Date.
    case 9: return new Date(rF64())
  }
}
const put = (o, k, v) => {
  if (k === '__proto__') Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true })
  else o[k] = v
}

// `readYaml`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.readYaml
const call = native.readYamlWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.readYaml = { ["readYaml"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of readYaml has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["readYaml"]
}

// `readRequest`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.readRequest
const call = native.readRequestWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.readRequest = { ["readRequest"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of readRequest has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["readRequest"]
}

// `readFolder`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.readFolder
const call = native.readFolderWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.readFolder = { ["readFolder"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of readFolder has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["readFolder"]
}

// `readCollection`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.readCollection
const call = native.readCollectionWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.readCollection = { ["readCollection"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of readCollection has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["readCollection"]
}

// `readEnvironment`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.readEnvironment
const call = native.readEnvironmentWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.readEnvironment = { ["readEnvironment"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of readEnvironment has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["readEnvironment"]
}

// `writeEnvironment`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.writeEnvironment
const call = native.writeEnvironmentWire
const encode = (a0) => {
at = 0
if (!wDyn(a0)) return false
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.writeEnvironment = { ["writeEnvironment"]: function (a0) {
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["writeEnvironment"]
}

// `writeRequest`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.writeRequest
const call = native.writeRequestWire
const encode = (a0, a1) => {
at = 0
if (!wDyn(a0)) return false
if (typeof a1 !== 'string') return false
wStr(a1)
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.writeRequest = { ["writeRequest"]: function (a0, a1) {
  if (illFormed(a1)) throw new TypeError('argument 2 of writeRequest has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 2 && !busy) {
      busy = true
      try {
        if (encode(a0, a1) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["writeRequest"]
}

// `writeFolder`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.writeFolder
const call = native.writeFolderWire
const encode = (a0, a1) => {
at = 0
if (!wDyn(a0)) return false
if (typeof a1 !== 'string') return false
wStr(a1)
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.writeFolder = { ["writeFolder"]: function (a0, a1) {
  if (illFormed(a1)) throw new TypeError('argument 2 of writeFolder has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 2 && !busy) {
      busy = true
      try {
        if (encode(a0, a1) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["writeFolder"]
}

// `writeCollection`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.writeCollection
const call = native.writeCollectionWire
const encode = (a0, a1, a2) => {
at = 0
if (!wDyn(a0)) return false
if (!wDyn(a1)) return false
if (typeof a2 !== 'string') return false
wStr(a2)
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.writeCollection = { ["writeCollection"]: function (a0, a1, a2) {
  if (illFormed(a2)) throw new TypeError('argument 3 of writeCollection has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 3 && !busy) {
      busy = true
      try {
        if (encode(a0, a1, a2) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["writeCollection"]
}

// `parseJson`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.parseJson
const call = native.parseJsonWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.parseJson = { ["parseJson"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of parseJson has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["parseJson"]
}

// `interpolate`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.interpolate
const call = native.interpolateWire
const encode = (a0, a1) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
if (!wDyn(a1)) return false
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.interpolate = { ["interpolate"]: function (a0, a1) {
  if (illFormed(a0)) throw new TypeError('argument 1 of interpolate has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 2 && !busy) {
      busy = true
      try {
        if (encode(a0, a1) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["interpolate"]
}

// `query`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.query
const call = native.queryWire
const encode = (a0, a1, a2) => {
at = 0
if (!wDyn(a0)) return false
if (typeof a1 !== 'string') return false
wStr(a1)
if (!Array.isArray(a2)) return false
wU8(1)
wU32(a2.length)
for (let i0 = 0; i0 < a2.length; i0++) {
const v0 = a2[i0]
if (!wDyn(v0)) return false
}
return true
}
const decode = () => {
let t
if (rU8() === 0) t = null
else {
const n0 = rU32()
const a0 = new Array(n0)
for (let i0 = 0; i0 < n0; i0++) {
let v0
v0 = rDyn()
a0[i0] = v0
}
t = a0
}
return t
}
module.exports.query = { ["query"]: function (a0, a1, a2) {
  if (illFormed(a1)) throw new TypeError('argument 2 of query has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 3 && !busy) {
      busy = true
      try {
        if (encode(a0, a1, a2) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["query"]
}

// `decomment`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.decomment
const call = native.decommentWire
const encode = (a0) => {
at = 0
if (typeof a0 !== 'string') return false
wStr(a0)
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.decomment = { ["decomment"]: function (a0) {
  if (illFormed(a0)) throw new TypeError('argument 1 of decomment has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["decomment"]
}

// `formatLog`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.formatLog
const call = native.formatLogWire
const encode = (a0, a1) => {
at = 0
if (!Array.isArray(a0)) return false
wU8(1)
wU32(a0.length)
for (let i0 = 0; i0 < a0.length; i0++) {
const v0 = a0[i0]
if (!wDyn(v0)) return false
}
if (typeof a1 !== 'boolean') return false
wU8(a1 ? 1 : 0)
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.formatLog = { ["formatLog"]: function (a0, a1) {
  try {
    if (arguments.length <= 2 && !busy) {
      busy = true
      try {
        if (encode(a0, a1) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["formatLog"]
}

// `sendCookies`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.sendCookies
const call = native.sendCookiesWire
const encode = (a0, a1) => {
at = 0
if (!Array.isArray(a0)) return false
wU8(1)
wU32(a0.length)
for (let i0 = 0; i0 < a0.length; i0++) {
const v0 = a0[i0]
if (!wDyn(v0)) return false
}
if (!Array.isArray(a1)) return false
wU8(1)
wU32(a1.length)
for (let i0 = 0; i0 < a1.length; i0++) {
const v0 = a1[i0]
if (typeof v0 !== 'string') return false
wStr(v0)
}
return true
}
const decode = () => {
let t
if (rU8() === 0) t = null
else {
const n0 = rU32()
const a0 = new Array(n0)
for (let i0 = 0; i0 < n0; i0++) {
let v0
v0 = rStr()
a0[i0] = v0
}
t = a0
}
return t
}
module.exports.sendCookies = { ["sendCookies"]: function (a0, a1) {
  if (illFormed(a1)) throw new TypeError('argument 2 of sendCookies has a lone surrogate, which a Rust String cannot hold')
  try {
    if (arguments.length <= 2 && !busy) {
      busy = true
      try {
        if (encode(a0, a1) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["sendCookies"]
}

// `signOAuth1`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.signOAuth1
const call = native.signOAuth1Wire
const encode = (a0) => {
at = 0
if (!wDyn(a0)) return false
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.signOAuth1 = { ["signOAuth1"]: function (a0) {
  try {
    if (arguments.length <= 1 && !busy) {
      busy = true
      try {
        if (encode(a0) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["signOAuth1"]
}

// `signToken`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.signToken
const call = native.signTokenWire
const encode = (a0, a1, a2) => {
at = 0
if (!wDyn(a0)) return false
if (!wDyn(a1)) return false
if (!wDyn(a2)) return false
return true
}
const decode = () => {
let t
t = rStr()
return t
}
module.exports.signToken = { ["signToken"]: function (a0, a1, a2) {
  try {
    if (arguments.length <= 3 && !busy) {
      busy = true
      try {
        if (encode(a0, a1, a2) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["signToken"]
}

// `verifyToken`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.verifyToken
const call = native.verifyTokenWire
const encode = (a0, a1, a2) => {
at = 0
if (!wDyn(a0)) return false
if (!wDyn(a1)) return false
if (!wDyn(a2)) return false
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.verifyToken = { ["verifyToken"]: function (a0, a1, a2) {
  try {
    if (arguments.length <= 3 && !busy) {
      busy = true
      try {
        if (encode(a0, a1, a2) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["verifyToken"]
}

// `decodeToken`: binary wire; the JSON version handles inputs of other shapes.
{
const json = module.exports.decodeToken
const call = native.decodeTokenWire
const encode = (a0, a1) => {
at = 0
if (!wDyn(a0)) return false
if (!wDyn(a1)) return false
return true
}
const decode = () => {
let t
t = rDyn()
return t
}
module.exports.decodeToken = { ["decodeToken"]: function (a0, a1) {
  try {
    if (arguments.length <= 2 && !busy) {
      busy = true
      try {
        if (encode(a0, a1) && wireCall(call)) return decode()
      } finally {
        busy = false
      }
    }
    return json(...arguments)
  } catch (e) {
    throw jsError(e)
  }
} }["decodeToken"]
}
const guards = {
  signDigest: [true, [0, 1, 3]],
  signEdgeGrid: [true, []],
  signAws: [true, [1, 2, 4]],
}
const guardedClasses = {

}
const JS_ERRORS = /^(Error|TypeError|RangeError|SyntaxError|ReferenceError|URIError|EvalError|AggregateError): ([\s\S]*)$/
const jsError = e => {
  const message = typeof e?.message === 'string' ? e.message : ''
  const typed = JS_ERRORS.exec(message)
  if (typed) return typed[1] === 'AggregateError' ? new AggregateError([], typed[2]) : new globalThis[typed[1]](typed[2])
  if (/Expected$/.test(e?.code)) return Object.assign(new TypeError(message), { code: e.code })
  if (message.startsWith('Rust panic:')) e.code = 'RUST_PANIC'
  return e
}
const illFormed = v => typeof v === 'string' ? !v.isWellFormed() : Array.isArray(v) && v.some(illFormed)
const checkLone = (label, strings, a) => {
  for (const i of strings) {
    if (illFormed(a[i])) throw new TypeError(`argument ${i + 1} of ${label} has a lone surrogate, which a Rust String cannot hold`)
  }
}
for (const [name, [isAsync, strings]] of Object.entries(guards)) {
  const f = module.exports[name]
  if (typeof f !== 'function') continue
  const check = a => checkLone(name, strings, a)
  module.exports[name] = isAsync
    ? { [name]: async function (...a) { check(a); try { return await f(...a) } catch (e) { throw jsError(e) } } }[name]
    : { [name]: function (...a) { check(a); try { return f(...a) } catch (e) { throw jsError(e) } } }[name]
}
// Classes: [constructor string arguments, { method: [async, string arguments] }]. The methods are
// guarded on the prototype and `new` through a proxy, so `instanceof` and subclasses still work.
for (const [name, [ctorStrings, methods]] of Object.entries(guardedClasses)) {
  const Native = module.exports[name]
  if (typeof Native !== 'function') continue
  for (const [method, [isAsync, strings]] of Object.entries(methods)) {
    const d = Object.getOwnPropertyDescriptor(Native.prototype, method)
    const f = d?.value
    if (typeof f !== 'function' || !(d.writable || d.configurable)) continue
    const label = `${name}.${method}`
    const value = isAsync
      ? { [method]: async function (...a) { checkLone(label, strings, a); try { return await f.apply(this, a) } catch (e) { throw jsError(e) } } }[method]
      : { [method]: function (...a) { checkLone(label, strings, a); try { return f.apply(this, a) } catch (e) { throw jsError(e) } } }[method]
    Object.defineProperty(Native.prototype, method, { ...d, value })
  }
  const guarded = new Proxy(Native, {
    construct(target, a, newTarget) {
      checkLone(`new ${name}`, ctorStrings, a)
      try { return Reflect.construct(target, a, newTarget === guarded ? target : newTarget) } catch (e) { throw jsError(e) }
    },
  })
  module.exports[name] = guarded
}
