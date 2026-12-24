// Plain-data entry points to Bruno's own language package, fetched by tools/fetch-original.sh.
// rust-anything records them and replays the recording against the Rust port.
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const lang = require('../../reference/bruno/packages/bruno-lang/src/index.js');

const quiet = <T>(run: () => T): T => {
  const saved = [console.log, console.error];
  console.log = console.error = () => {};
  try {
    return run();
  } finally {
    [console.log, console.error] = saved;
  }
};
/** What JSON keeps of a value, and `-0`. */
const plain = (v: any): any => {
  if (Array.isArray(v)) return v.map((x) => plain(x) ?? null);
  if (typeof v === 'number') return Number.isFinite(v) ? v : null;
  if (!v || typeof v !== 'object') return v;
  return Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).map(([k, x]) => [k, plain(x)]));
};

export function parseRequestFile(text: string): any {
  return plain(quiet(() => lang.bruToJsonV2(text)));
}
export function parseCollectionFile(text: string): any {
  return plain(quiet(() => lang.collectionBruToJson(text)));
}
export function parseEnvironmentFile(text: string): any {
  return plain(quiet(() => lang.bruToEnvJsonV2(text)));
}
export function parseDotEnvFile(text: string): any {
  return plain(lang.dotenvToJson(text));
}
export function writeRequestFile(json: any): string {
  return lang.jsonToBruV2(plain(json));
}
export function writeCollectionFile(json: any): string {
  return lang.jsonToCollectionBru(plain(json));
}
export function writeEnvironmentFile(json: any): string {
  return lang.envJsonToBruV2(plain(json));
}
