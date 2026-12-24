// Builds crates/bruno-core/src/words.rs, the word lists and patterns behind `{{$randomCity}}` and the like,
// from the copy of Faker that Bruno uses. Each row is a list: its name and `word|word`. `{{name}}` in a word
// stands for a word of that list, `{{a/b}}` for one of these, and `{{0-99}}` for a number.
// Usage: node tools/bundle-words.mjs [Bruno checkout with node_modules installed]
import { createRequire } from 'node:module';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const load = createRequire(join(resolve(process.argv[2] ?? 'reference/bruno'), 'packages/bruno-common/package.json'));
const { faker } = load('@faker-js/faker');
const home = dirname(load.resolve('@faker-js/faker'));
const { version } = JSON.parse(readFileSync(join(home, '../package.json'), 'utf8'));

const simple = (pattern) =>
  pattern
    .replace(/\{\{number\.int\((\{.*?\})\)\}\}/g, (_, range) => `{{${JSON.parse(range).min}-${JSON.parse(range).max}}}`)
    .replace(/\{\{helpers\.arrayElement\((\[.*?\])\)\}\}/g, (_, list) => `{{${JSON.parse(list).join('/')}}}`)
    .replace(/\{\{(\w+)\}\}/g, '{{hacker.$1}}');
const lists = { 'system.semver': ['{{0-9}}.{{0-20}}.{{0-20}}'] };
lists['word.sample'] = Object.keys(faker.rawDefinitions.word).map((kind) => `{{word.${kind}}}`);
const wanted = `person.first_name person.last_name person.prefix person.suffix person.job_area person.job_descriptor
  person.job_type location.country location.city_name location.city_pattern location.city_prefix location.city_suffix
  location.street_name location.street_pattern location.street_suffix company.adjective company.buzz_adjective
  company.buzz_noun company.buzz_verb company.descriptor company.legal_entity_type company.name_pattern company.noun
  commerce.department commerce.product_name hacker lorem.word word internet.user_agent_pattern internet.domain_suffix
  internet.example_email internet.free_email finance.account_type finance.transaction_type database date.month
  date.weekday system.directory_path color.human`;
const add = (name, list) => {
  if (Array.isArray(list)) lists[name] = list.map(simple);
  else for (const [k, v] of Object.entries(list)) if (k !== 'abbr') add(`${name}.${k}`, v);
};
for (const name of wanted.split(/\s+/)) add(name, name.split('.').reduce((o, k) => o[k], faker.rawDefinitions));

const { location, finance, phone_number: phone, system } = faker.rawDefinitions;
lists['location.country_code'] = location.country_code.map((c) => c.alpha2);
lists['location.building_number'] = location.building_number.map((p) => `{{1${'0'.repeat(p.length - 1)}-${'9'.repeat(p.length)}}}`);
lists['phone_number.national'] = phone.format.national.map((p) => p.replace(/!/g, '{{2-9}}').replace(/#/g, '{{0-9}}'));
for (const part of ['code', 'name', 'symbol']) lists[`finance.currency.${part}`] = finance.currency.map((c) => c[part]).filter(Boolean);
const types = Object.keys(system.mime_type);
const extensions = (type) => system.mime_type[type].extensions;
lists['system.mime_type'] = types;
lists['system.file_type'] = [...new Set(types.map((t) => t.split('/')[0]))];
lists['system.file_ext'] = [...new Set(types.flatMap(extensions))];

// The other tables are not exported. `a4 n6` stands for four letters and six digits.
const code = readdirSync(home).filter((f) => f.endsWith('.cjs')).map((f) => readFileSync(join(home, f), 'utf8'))
  .find((c) => c.includes('iso3166:['));
lists['system.common_file_type'] = JSON.parse(/\["video","audio",[^\]]*\]/.exec(code)[0]);
lists['system.common_file_ext'] = JSON.parse(/\["application\/pdf",[^\]]*\]/.exec(code)[0]).map((t) =>
  extensions(t).length > 1 ? `{{${extensions(t).join('/')}}}` : extensions(t)[0]);
lists['finance.bic_country'] = JSON.parse(/iso3166:(\[.*?\])/.exec(code)[1]);
lists['finance.iban'] = [...code.matchAll(/\{country:"(..)",total:\d+,bban:\[(.*?)\]/g)].map(([, country, parts]) =>
  [country, ...[...parts.matchAll(/type:"(.)",count:(\d+)/g)].map(([, type, count]) => type + count)].join(' '));

const rows = Object.entries(lists).map(([name, words]) => {
  const odd = words.find((w) => typeof w !== 'string' || /[|\n]|\{\{(?!\d+-\d+\}|[\w.]+\}|[\w.-]+(\/[\w.-]+)+\})/.test(w));
  if (!words.length || odd !== undefined) throw new Error(`${name}: ${odd}`);
  for (const [, used] of words.join().matchAll(/\{\{([a-z][\w.]*)\}\}/g)) if (!lists[used]) throw new Error(`${name}: no list ${used}`);
  return `    (${JSON.stringify(name)}, ${JSON.stringify(words.join('|'))}),`;
});
const file = join(dirname(fileURLToPath(import.meta.url)), '../crates/bruno-core/src/words.rs');
writeFileSync(file, `//! The words of @faker-js/faker ${version}, MIT licence. Written by tools/bundle-words.mjs.

/// Each list of words with its name.
#[rustfmt::skip]
pub const LISTS: &[(&str, &str)] = &[
${rows.join('\n')}
];
`);
console.log(`${rows.length} lists, ${rows.join('\n').length} characters`);
