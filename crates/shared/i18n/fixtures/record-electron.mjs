// Records what the app shows: every text in every language through the app's own Lingui, and every
// number, list, date and relative time through Electron's own Intl.
//
//   node crates/shared/i18n/fixtures/record-electron.mjs            what 0.74.0 shows
//   node crates/shared/i18n/fixtures/record-electron.mjs --newer    the texts that only locales/ of this crate has, and those it alone translates
//
// The second one reads the PO files beside this folder and writes newer/ids.json and newer/texts.json alone. Play it
// after you added a text or translated one that 0.74.0 shows in English.
//
// This does not go through scripts/port-record.mjs, for two reasons. That one runs in Node, and
// Node's Intl does not answer like Electron's. At the same ICU version it writes `AM` where Electron
// writes `오전`, and another space in a Traditional Chinese date. It also cannot read a PO file.
// So this script starts itself again inside Electron, running as plain Node with no window, and
// writes recordings of the same shape. scripts/port-check.mjs does not check that they are up to
// date. src/ is frozen, so they go stale only when Electron changes, and those in newer/ when a text is added.
//
// It also writes src/browser_data.rs, the date, relative time and percent patterns taken apart with
// `formatToParts`. The recordings come from `format`, on other moments than the patterns.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const fixtures = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(fixtures, '..');
const root = path.resolve(crate, '../../..');

if (!process.versions.electron) {
  const { default: electron } = await import('electron');
  const { status } = spawnSync(electron, [fileURLToPath(import.meta.url), ...process.argv.slice(2)], {
    cwd: root,
    stdio: 'inherit',
    env: { ...process.env, ELECTRON_RUN_AS_NODE: '1', NODE_ENV: 'production', TZ: 'UTC' },
  });
  process.exit(status ?? 1);
}

const isNewer = process.argv.includes('--newer');
const fromRoot = (file) => import(pathToFileURL(path.join(root, file)).href);
const { APP_LOCALES } = await fromRoot('src/shared/i18n/locales.ts');

function encode(value) {
  if (value === undefined) return { $js: 'undefined' };
  if (typeof value === 'number' && !Number.isFinite(value)) return { $js: 'number', value: String(value) };
  if (Array.isArray(value)) return value.map(encode);
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, encode(member)]));
  return value;
}

function write(name, sources, cases) {
  const lines = cases.map(({ input, output }) => `    ${JSON.stringify({ input: encode(input), output: encode(output) })}`);
  fs.mkdirSync(path.dirname(path.join(fixtures, name)), { recursive: true });
  fs.writeFileSync(path.join(fixtures, `${name}.json`), `{\n  "sources": ${JSON.stringify(sources)},\n  "cases": [\n${lines.join(',\n')}\n  ]\n}\n`);
  console.log(`${name}: ${cases.length} cases`);
}

// ---- Texts, the way @lingui/vite-plugin and `lingui compile` load them ----

const { getConfig } = await import('@lingui/conf');
const { getCatalogs } = await import('@lingui/cli/api');
const { setupI18n } = await import('@lingui/core');
const { compileMessageOrThrow, compileMessage } = await import('@lingui/message-utils/compileMessage');

const config = getConfig({ cwd: root });
/** What the PO files themselves say: id -> its text in each language, and nothing where it is not translated. */
async function written(list) {
  const texts = new Map();
  for (const locale of APP_LOCALES) {
    for (const catalog of list) {
      for (const [id, entry] of Object.entries((await catalog.read(locale)) ?? {})) texts.set(id, [...(texts.get(id) ?? []), entry.translation]);
    }
  }
  return texts;
}
/** The texts of 0.74.0, for a run that records only what came after it. */
let known = new Map();
if (isNewer) {
  known = await written(await getCatalogs(config));
  config.catalogs = config.catalogs.map((catalog) => ({ ...catalog, path: catalog.path.replace('/src/locales/', '/crates/shared/i18n/locales/') }));
}
const catalogs = await getCatalogs(config);
/** id -> { message, context } */
const english = new Map();
const translators = {};
for (const locale of APP_LOCALES) {
  const messages = {};
  for (const catalog of catalogs) {
    for (const [id, entry] of Object.entries((await catalog.read(locale)) ?? {})) {
      if (locale === 'en') english.set(id, { message: entry.message, context: entry.context ?? null });
    }
    const translated = await catalog.getTranslations(locale, { fallbackLocales: config.fallbackLocales, sourceLocale: config.sourceLocale });
    for (const [id, text] of Object.entries(translated.messages)) messages[id] = compileMessageOrThrow(text);
  }
  translators[locale] = setupI18n({ locale, messages: { [locale]: messages } });
}

const COUNTS = [0, 1, 2, 3, 5, 11, 21, 22, 1234, 1000000, 1.5];
// Text that would break a careless replace: quotes, braces, a Windows path, an emoji, a `$&`.
const WORDS = ["it's {odd} # $&", 'C:\\build\\x64', 'Zoë 🚀', 'plain'];

/** What each placeholder of a compiled message is: a plain value, a count, or a choice. */
function placeholders(tokens, found = new Map()) {
  for (const token of tokens) {
    if (typeof token === 'string') continue;
    const [name, type, cases] = token;
    if (!type) {
      if (!found.has(name)) found.set(name, { type: 'plain' });
      continue;
    }
    const options = Object.keys(cases).filter((key) => key !== 'offset');
    found.set(name, { type, options: [...new Set([...(found.get(name)?.options ?? []), ...options])] });
    for (const option of options) if (Array.isArray(cases[option])) placeholders(cases[option], found);
  }
  return found;
}

/** Sample values for one message: every count for a plural, every option for a choice. */
function samples(message) {
  const found = [...placeholders(compileMessage(message))];
  if (found.length === 0) return [undefined];
  const choices = found.filter(([, { type }]) => type === 'select');
  const counts = found.some(([, { type }]) => type === 'plural') ? COUNTS : [undefined];
  let rows = [{}];
  for (const [name, { options }] of choices) rows = rows.flatMap((row) => [...options, 'constructor'].map((option) => ({ ...row, [name]: option })));
  return rows.flatMap((row) => counts.map((count, countIndex) => {
    const values = {};
    found.forEach(([name, { type }], index) => {
      // Two counts in one text get different numbers.
      if (type === 'plural') values[name] = COUNTS[(countIndex + index) % COUNTS.length];
      else if (type === 'select') values[name] = row[name];
      else values[name] = WORDS[(countIndex + index) % WORDS.length];
    });
    return values;
  }));
}

const all = [...english].sort(([left], [right]) => (left < right ? -1 : 1));
const ids = all.filter(([id]) => !known.has(id));
// A text that is translated since then has its old id and another answer.
const now = isNewer ? await written(catalogs) : new Map();
const texts = all.filter(([id]) => !known.has(id) || JSON.stringify(known.get(id)) !== JSON.stringify(now.get(id)));
const everyLanguage = (id, values) => APP_LOCALES.map((locale) => translators[locale]._(id, values));
const [folder, source] = isNewer ? ['newer/', 'crates/shared/i18n/locales'] : ['', 'src/locales'];
write(`${folder}ids`, [source], ids.map(([id, { message, context }]) => ({ input: [message, context], output: id })));
write(`${folder}texts`, ['lingui.config.ts', source], texts.flatMap(([id, { message, context }]) => samples(message).map((values) => ({ input: [message, context, values], output: everyLanguage(id, values) }))));
// All below comes from Lingui and Electron, and not from a catalog.
if (isNewer) process.exit(0);

// How a text treats a value that is not a whole number or a short word.
const ODD_VALUES = [-1, -0, 0.1, 1e21, 1e-7, 123456789012, 1234.56789, 1.0004, NaN, Infinity, -Infinity, '5', ' 5 ', 'five', '', undefined,
  1e-6, -1e-7, 1.5e21, 'Infinity', '+Infinity', '-Infinity', 'infinity', 'inf', 'nan', '0x1F', '0X1f', '0b101', '0o17', '0x', '-0x10', '0x+5', '1e3', '1e400', '.5', '5.', '+5', '.', '1_000', '5 5',
  '\ufeff5\u00a0', '\u00855'];
const translator = (locale, message) => setupI18n({ locale, messages: { [locale]: { id: compileMessageOrThrow(message) } } });
const ENGINE_MESSAGES = [
  'plain {value} text',
  '{value, plural, one {# one} few {# few} many {# many} other {# other}}',
  '{value, plural, =0 {none} =1 {exactly one} one {one #} other {# other}}',
  "{value, plural, one {a '#' b} other {'#' '{'#'}' it''s}}",
  "it''s '{quoted}' and 'not' and '{'{value}'}' } # '#'",
  '{value, select, five {is {value}} other {not five: {value} #}}',
  '{value, plural, other {# {value, select, five {# five} other {# other}} #}}',
  '{ value , plural , one {# a} other {{value, plural, one {# b} other {# c}} # d} }',
  'line one\nline {value}\n  {missing}|',
  "{value, plural, one {'#'} other {'#'}}",
  "'{a''b}' {value} '} never closed",
];
write('engine', ['@lingui/core', '@lingui/message-utils'], ENGINE_MESSAGES.flatMap((message) => [0, 1, 2, 1234, ...ODD_VALUES].map((value) => ({
  // As text beside its type, because JSON has no -0 or NaN.
  input: [message, typeof value, Object.is(value, -0) ? '-0' : String(value)],
  output: ['en', 'ru', 'es', 'de'].map((locale) => translator(locale, message)._('id', { value })),
}))));

// ---- <Trans>: the tags a component stands behind ----

const reactChunk = fs.readdirSync(path.join(root, 'node_modules/@lingui/react/dist/shared')).find((file) => file.endsWith('.mjs'));
const { T: Trans } = await fromRoot(`node_modules/@lingui/react/dist/shared/${reactChunk}`);
const { createElement, Fragment } = await import('react');
const elements = Object.fromEntries(Array.from({ length: 10 }, (_, index) => [index, createElement('b', { 'data-index': String(index) })]));
function describe(node) {
  if (node === null || node === undefined) return [];
  if (typeof node === 'string') return node === '' ? [] : [node];
  if (Array.isArray(node)) return node.flatMap(describe);
  if (node.type === Fragment) return describe(node.props.children);
  return [{ element: node.props['data-index'], children: describe(node.props.children) }];
}
const pieces = (message, values, components = elements) => describe(Trans({ id: 'id', message, values, components, lingui: { i18n: { _: (_id, given) => translator('en', message)._('id', given) } } }).props.children);
const TAGGED = [
  '', 'plain', '<0>a</0>', 'x <0>a</0> y <1/> z', '<0>a <1>b</1> c</0>', '<0></0>', '<0>a</0><0>b</0>', '<0>never closed', 'closed</0> only',
  'uses <workflow> and <task>', '<0>a</1>b</0>', '< 0>a</ 0>', 'a < b > c', '<<0>a</0>>', '<0>line\nbreak</0>', '<0/>', '<0>a<0>b</0>c</0>', '<0>{value}</0>', '{value} <0>x</0>', '<0 >a</0>',
  '<>a</>', '<-0>a</-0>', '<0->a</0->', 'é<0>ü🚀</0>é',
  '<a.b>x</a.b>', '<a-b>x</a-b>', '<a_b/>', '<a-b/> <a.>x</a.>',
];
write('rich-text', ['@lingui/react'], [
  ...TAGGED.map((message) => ({ input: [message, { value: 'v' }], output: pieces(message, { value: 'v' }) })),
  // A value can hold a tag of its own. Lingui fills the values in first, so it counts.
  // A closed tag no component was given for, such as `<b>`, goes and leaves what is inside.
  ...['<0>a</0>', '<1/>', '<b>', '<b>x</b>', '<b/>', '<b>x <1>y</1></b>', '<0>a <b>x</b></0>'].map((value) => ({ input: ['{value} <0>x</0>', { value }], output: pieces('{value} <0>x</0>', { value }) })),
  ...ids.filter(([, { message }]) => /<\d/.test(message)).map(([, { message }]) => ({ input: [message, {}], output: pieces(message, {}) })),
]);

// ---- Numbers and lists ----

const NUMBERS = [0, -0, 1, 5, 12, 999, 1000, 1234, 9999, 10000, 12345, 1234567, 1e9, 1.5, 0.1234, 0.0005, 0.00049, 1234.5678, 2.0005, 1000.0005, -1234.5, -0.0001, 1e15, 1e21, 0.005, 1.005, 0.125, 99.995, NaN, Infinity, -Infinity];
const FRACTIONS = [[0, 3], [2, 2], [0, 0], [1, 1], [0, 2]];
write('numbers', ['Intl.NumberFormat'], NUMBERS.flatMap((value) => FRACTIONS.map(([minimumFractionDigits, maximumFractionDigits]) => ({
  input: [Object.is(value, -0) ? '-0' : String(value), minimumFractionDigits, maximumFractionDigits],
  output: APP_LOCALES.map((locale) => new Intl.NumberFormat(locale, { minimumFractionDigits, maximumFractionDigits }).format(value)),
}))));

write('percents', ['Intl.NumberFormat'], [...NUMBERS, 0.05, 0.145, 0.8, 1.255, 0.995, 12.5, 123.456, -0.25].map((value) => ({
  input: [Object.is(value, -0) ? '-0' : String(value)],
  output: APP_LOCALES.map((locale) => new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }).format(value)),
})));

const LISTS = [[], ['A'], ['A', 'B'], ['A', 'B', 'C'], ['A', 'B', 'C', 'D', 'E'], ['A', 'Ivan'], ['A', 'hielo'], ['A', 'historia'], ['A', 'oro'], ['A', 'hotel'], ['A', '8'], ['A', '11'], ['x', '10'], ['가', '나'], ['{0}', '{1}'], ['"a, b"', '', 'c'], ['A', 'B', 'Ivan'], ['A', 'B', 'hielo'], ['A', 'B', 'OpenCode'], ['A', 'B', 'C', '8'], ['Ivan', 'hotel', 'A']];
const LIST_FORMS = { and: { type: 'conjunction', style: 'long' }, or: { type: 'disjunction', style: 'long' }, short: { type: 'unit', style: 'short' } };
write('lists', ['Intl.ListFormat'], Object.entries(LIST_FORMS).flatMap(([form, options]) => LISTS.map((list) => ({
  input: [form, list],
  output: APP_LOCALES.map((locale) => new Intl.ListFormat(locale, options).format(list)),
}))));

const PLURAL_VALUES = [...Array(130).keys(), 200, 201, 1000, 1001, 1e6, 1000001, 2e6, 0.1, 0.5, 1.5, 1.0004, 2.31, -1, -2, -21];
write('plurals', ['Intl.PluralRules'], PLURAL_VALUES.map((value) => ({
  input: [value],
  output: APP_LOCALES.map((locale) => new Intl.PluralRules(locale).select(value)),
})));

// ---- Order and capitals ----

// Every pair of these is compared: single characters, names and paths as the app sorts them, letters
// built two ways, and mixes of all of it. The mixes come from a fixed seed, so a second run is the same.
const range = (from, to) => Array.from({ length: to - from + 1 }, (_, index) => String.fromCodePoint(from + index));
const ORDERED = [
  '', ...range(0x01, 0x7f), 'a b', 'ab', 'a-b', 'a_b', 'a.b', 'aB', 'Ab', 'AB', 'abc', 'src/main/index.ts', 'src/main-index.ts', 'src/Main/index.ts', 'src/main.ts',
  'README.md', 'readme.md', 'Readme.md', 'file2', 'file10', 'file 2', 'claude-opus-4-1', 'claude-opus-4-1-20250805', 'claude-opus-4', 'gpt-5.1', 'gpt-5', 'Bash', 'mcp__server__tool',
  '2026-01-02T03:04:05.000Z', '2026-01-02T03:04:05.001Z', '2026-01-02T03:04:05Z', '2025-12-31T23:59:59.999Z',
  '\u00e9', 'e\u0301', 'e', 'E', '\u00c9', '\u00e8', 'cote', 'cot\u00e9', 'c\u00f4te', 'c\u00f4t\u00e9', 'stra\u00dfe', 'strasse', '\u00e6', 'ae', '\u00f8', 'o', 'z', '\u00e5', '\u0142', 'l', 'i', '\u0131', '\u0130', 'I', '\u00f1', 'n', 'nz',
  '\u0430', '\u0451', '\u0435', '\u0436', '\u042f', '\u03b1', '\u03c9', '\u4e00', '\u4e8c', '\u6587', '\u3042', '\u30a2', '\uac00', '\ub098', '\u05d0', '\u0627', '\ud83d\ude80', '\ud83d\ude00', '\u20ac', '\u00a0', '\u200b', '\u2026', '\uff21', '\u00bd', '\u0e40\u0e01', '\u0e01',
];
let seed = 7;
const next = (count) => { seed = (seed * 48271) % 2147483647; return seed % count; };
const ALPHABET = [...'aAbBeEzZ019 -_./(\'', '\u00e9', '\u0301', '\u00df', '\u0436', '\u4e00', '\ud83d\ude80'];
while (ORDERED.length < 330) ORDERED.push(Array.from({ length: 2 + next(7) }, () => ALPHABET[next(ALPHABET.length)]).join(''));
// The app gives no language, and the packaged app has only en-US.
write('order', ['String.prototype.localeCompare'], ORDERED.map((left) => ({
  input: [left],
  output: ORDERED.map((right) => '<=>'[Math.sign(left.localeCompare(right, 'en-US')) + 1]).join(''),
})));

const CAPITALS = ['', 'i', '\u0131', 'i\u0307', '\u0130', '\u00df', '\ufb01', 'istanbul', 'saved 2 columns', '\ud83d\ude80 i', '\u4fdd\u5b58', range(0x20, 0x24f).join(''), range(0x370, 0x377).join(''), range(0x384, 0x52f).join(''), range(0x1e00, 0x1eff).join('')];
write('capitals', ['String.prototype.toLocaleUpperCase'], CAPITALS.map((text) => ({
  input: [text],
  output: APP_LOCALES.map((locale) => text.toLocaleUpperCase(locale)),
})));

// ---- Dates ----

const month = 'short';
const DATE_FORMS = {
  MediumDateTime: { dateStyle: 'medium', timeStyle: 'medium' },
  ShortDateTime: { dateStyle: 'short', timeStyle: 'short' },
  MediumDate: { dateStyle: 'medium' },
  MediumTime: { timeStyle: 'medium' },
  ShortTime: { timeStyle: 'short' },
  NumericDate: {},
  MonthDay: { month, day: 'numeric' },
  YearMonthDay: { year: 'numeric', month, day: 'numeric' },
  MonthDayTime: { month, day: 'numeric', hour: 'numeric', minute: '2-digit' },
  YearMonthDayTime: { year: 'numeric', month, day: 'numeric', hour: 'numeric', minute: '2-digit' },
  WeekdayMonthDay: { weekday: 'short', month, day: 'numeric' },
  YearMonth: { year: 'numeric', month },
  Month: { month },
  TwoDigitTime: { hour: '2-digit', minute: '2-digit' },
  YearMonthDayTwoDigitTime: { year: 'numeric', month, day: 'numeric', hour: '2-digit', minute: '2-digit' },
};
const dateFormatter = (locale, form) => new Intl.DateTimeFormat(locale, { ...DATE_FORMS[form], timeZone: 'UTC' });
const at = (text) => new Date(`${text}Z`);
const two = (value) => String(value).padStart(2, '0');

const MOMENTS = [
  ...Array.from({ length: 12 }, (_, index) => `2026-${two(index + 1)}-${two(index * 2 + 1)}T09:05:07`),
  ...Array.from({ length: 7 }, (_, index) => `2025-11-${two(index + 3)}T16:40:00`),
  ...Array.from({ length: 24 }, (_, hour) => `2024-02-29T${two(hour)}:00:00`),
  ...Array.from({ length: 24 }, (_, hour) => `2024-12-31T${two(hour)}:30:59`),
  '2026-07-04T00:00:30', '2026-07-04T12:00:30', '1999-12-31T23:59:59', '2000-01-01T00:01:00', '1970-01-01T00:00:00', '2100-10-10T10:10:10',
];
write('dates', ['Intl.DateTimeFormat'], Object.keys(DATE_FORMS).flatMap((form) => MOMENTS.map((moment) => ({
  input: [form, moment],
  output: APP_LOCALES.map((locale) => dateFormatter(locale, form).format(at(moment))),
}))));

const UNITS = ['year', 'month', 'week', 'day', 'hour', 'minute', 'second'];
const RELATIVE_COUNTS = [0, 1, 2, 3, 4, 5, 7, 11, 12, 21, 22, 25, 59, 99, 101, 365, 1000, 1234, 12345, 1000000];
write('relative-times', ['Intl.RelativeTimeFormat'], ['long', 'narrow'].flatMap((style) => UNITS.flatMap((unit) => [...RELATIVE_COUNTS.map((count) => -count - 0), ...RELATIVE_COUNTS.slice(1)].map((count) => ({
  input: [style, unit, count + 0],
  output: APP_LOCALES.map((locale) => new Intl.RelativeTimeFormat(locale, { numeric: 'auto', style }).format(count, unit)),
})))));

// ---- Edges, and samples from a fixed seed ----

const { lexer } = await fromRoot('node_modules/@messageformat/parser/lib/lexer.js');
const { parse } = await import('@messageformat/parser');

/** The same row of numbers for the same seed. Every sample has a row of its own, so one can change alone. */
function generator(start) {
  let state = start;
  const pick = (count) => { state = (state * 48271) % 2147483647; return state % count; };
  const from = (values) => values[pick(values.length)];
  return { pick, from };
}

/**
 * What the head of src/icu_message.rs says it refuses although Lingui reads it: braces with no name, a
 * format, an offset, a case twice, no `other`, and a name with another character.
 */
function isRefusedHere(message) {
  const isName = (name) => /^[\p{Alphabetic}\p{N}_]+$/u.test(name);
  const hasOddCases = (tokens) => tokens.some(({ cases }) => cases && (
    new Set(cases.map(({ key }) => key)).size < cases.length || !cases.some(({ key }) => key === 'other') || cases.some(({ tokens: inside }) => hasOddCases(inside))
  ));
  try {
    if (hasOddCases(parse(message))) return true;
  } catch {
    // Lingui cannot read it either.
    return false;
  }
  return [...lexer.reset(message)].some(({ type, value }) => (
    (type === 'content' && value.startsWith('{')) || type === 'offset' || type.startsWith('func-')
    || (type === 'argument' && !isName(value)) || (type === 'case' && !isName(value.replace(/^=/, '')))
  ));
}

/** Lingui writes a line for each message it cannot read and each tag without a component. */
function silently(call) {
  const { error } = console;
  console.error = () => {};
  try {
    return call();
  } finally {
    console.error = error;
  }
}
/** What Lingui shows, also of a message it cannot read. That one stays as it is. */
const shownText = (message, values, locale) => silently(() => setupI18n({ locale, messages: { [locale]: { id: compileMessage(message) } } })._('id', values));

const asText = (value) => (Object.is(value, -0) ? '-0' : String(value));
/** Values as [type, text], because JSON has no -0 or NaN. */
const typed = (values) => Object.fromEntries(Object.entries(values).map(([name, value]) => [name, [typeof value, asText(value)]]));
const messageCase = (message, values, locales) => ({ input: [message, typed(values), locales], output: locales.map((locale) => shownText(message, values, locale)) });

// The cases marked with a file are those of Lingui's own tests in packages/message-utils and packages/core, in other words.
const EDGE_VALUES = [
  { value: 0, name: 'Zoë', count: 1, few_1: 2, gender: 'male' },
  { value: 1, name: '#', count: 5, few_1: 1, gender: 'female' },
  { value: 22, name: "{value} '' <0>$&</0>", count: 1234567.891, few_1: 0, gender: 'other' },
  {},
];
const EDGE_MESSAGES = [
  // compileMessage.test.ts
  '', 'Nothing to fill in', 'Hello {name}', "Hello '{name}'", "The ''word'' is '{name}'",
  '{value, plural, one {{value} page} other {# pages}}', '{value, plural, one {} other {# pages}}', '{value, plural, =0 {no page} one {# page} other {# pages}}',
  '{gender, select, male {he} female {she} other {they}}',
  '{count, plural, one {{gender, select, male {his} female {her} other {their}} page} other {{gender, select, male {his} female {her} other {their}} # pages}}',
  // i18n.test.ts
  '{value, plural, one {day} other {# days}} {count, plural, one {hour} other {# hours}}', '{name} and {name}', '{missing}', 'Broken {name',
  // A `#` belongs to the plural right around it, and a choice in between hides it.
  '# {value, plural, other {# {count, plural, other {#}} #}} #',
  '{value, plural, other {{gender, select, other {# {count, plural, other {# {name}}} #}} #}}',
  "{value, plural, other {{name}'#'{name}}}", "{value, plural, other {'#'#}}", "{value, plural, other {'#''}'}}", '{value, plural, other {{name} #}}',
  '{gender, select, male {#} other {{value, plural, other {#}} #}}',
  // Quotes.
  "'", "''", "'''", "''''", "'{'", "'}'", "'#'", "'{'''", "'{a''}b'''", "it's {name}'s", "'{'{name}'}'", "{name}'", "'{name} '{name}", "'#{'",
  // A backslash is a letter as any other.
  'C:\\build\\{name}\\', '\\', '\\{name}', '{name}\\n\\u12 \\x4 \\xg1 \\u123g \\',
  // Names, cases and white space.
  '{имя} {値} {_a1} {0}', '{few_1, plural, one {#a} two {#b} few {#c} many {#d} zero {#e} other {#f}}', '{value,plural,=1{a}=22{b}=0{c}other{d}}',
  '{\n\tvalue\r\n,\tplural\n,\n one\n{ a }\n other\n{ b }\n} {\u00a0name\u00a0}', '{name, select, Zoë {a} שלום {b} other {c}}', '{value, plural, =00 {a} =01 {b} other {c}}',
  // Right to left, and letters built of two characters.
  'שלום {name}، # e\u0301 {value, plural, one {קובץ #} two {שני קבצים} other {# קבצים}} \u200f\u202b!', '👩‍💻 {name} 🚀',
  // What nobody can read stays as it stands.
  'a } b', 'a } {name}', '{name,', '{value, plural}', '{value, plural, one {a}', '{value, plural, uno {a} other {b}}', '{value, plural, one a other {b}}', '{name, select, =1 {a} other {b}}', '{name name}', '{value, plural, other {a}', "{value, plural, other {'{a}}",
];
const refusedEdge = EDGE_MESSAGES.find(isRefusedHere);
if (refusedEdge !== undefined) throw new Error(`Rust refuses this one on purpose: ${refusedEdge}`);
const LONG = [
  ['{name} ', { name: 'é🚀' }], ["''", { name: '' }], ["'{'", { name: '' }], ['{value, plural, one {# a} other {# b}}', { value: 1234 }],
].map(([piece, values]) => messageCase(piece.repeat(500), values, ['hu']));
const nested = (depth) => (depth === 0 ? '{name}' : `{value, plural, one {{gender, select, male {#} other {${nested(depth - 1)}}}} other {b #}}`);
write('messages', ['@lingui/core', '@lingui/message-utils'], [
  ...EDGE_MESSAGES.flatMap((message) => EDGE_VALUES.map((values) => messageCase(message, values, APP_LOCALES))),
  ...LONG,
  messageCase(nested(12), { value: 1, name: 'in', gender: 'female' }, ['pl']),
]);

const PIECES = [
  'a ', 'x', ' ', '\n', "it''s ", "it's ", "' ", '#', "'#'", "'{'", "'}'", "'{value}'", "'{a''b}'", 'é', 'e\u0301', 'ж', 'שלום', 'العربية', '保存', '🚀', '|', '<0>', '$&', '\\build', '\\ ', '} ', '\u00a0',
];
const PLURAL_CASES = ['=0', '=1', '=5', 'zero', 'one', 'two', 'few', 'many'];
const CHOICES = ['five', 'one', '_1', 'שלום', '5'];
const NAMES = ['five', "it's {odd} # $&", '', 'שלום', '<0>x</0>', 'one', '_1', '5', 'constructor'];

/** Small counts most of the time, then large ones, then ones with decimals. */
function randomNumber({ pick }) {
  const size = [() => pick(4), () => pick(130), () => pick(1e9) * pick(1e6), () => pick(1e7) / 10 ** (1 + pick(5)), () => Number(`${1 + pick(9)}e${pick(16)}`)][pick(5)]();
  return pick(5) === 0 ? -size : size;
}
function randomMessage(random, depth = 0) {
  const { pick, from } = random;
  const space = () => from(['', ' ', ' ', '\n  ']);
  let message = '';
  for (let left = 1 + pick(depth === 0 ? 5 : 3); left > 0; left -= 1) {
    const kind = pick(10);
    if (kind < 5 || depth === 3) message += from(PIECES);
    else if (kind < 7) message += `{${space()}${from(['value', 'name', '0', 'missing'])}${space()}}`;
    else {
      const isPlural = kind < 9;
      const cases = (isPlural ? PLURAL_CASES : CHOICES).filter(() => pick(3) === 0);
      cases.splice(pick(cases.length + 1), 0, 'other');
      const written = cases.map((key) => `${space()}${key}${space()}{${randomMessage(random, depth + 1)}}`).join('');
      message += `{${space()}${isPlural ? from(['value', 'value', '0', 'missing']) : from(['name', 'name', 'value', 'missing'])}${space()},${space()}${isPlural ? 'plural' : 'select'}${space()},${written}${space()}}`;
    }
  }
  return message;
}
/** One character of the grammar goes, comes or changes. */
function broken(message, { pick, from }) {
  const characters = [...message];
  characters.splice(pick(characters.length + 1), pick(2), ...from([[], ['{'], ['}'], ["'"], [','], ['#'], ['=']]));
  return characters.join('');
}
const forMessages = generator(11);
const randomMessages = [];
while (randomMessages.length < 600) {
  const isBroken = forMessages.pick(4) === 0;
  const whole = randomMessage(forMessages);
  const message = isBroken ? broken(whole, forMessages) : whole;
  const count = randomNumber(forMessages);
  const values = { value: forMessages.pick(6) === 0 ? ` ${count}` : count, name: forMessages.from(NAMES), 0: randomNumber(forMessages) };
  if (message.length > 300 || isRefusedHere(message)) continue;
  randomMessages.push(messageCase(message, values, [APP_LOCALES[randomMessages.length % APP_LOCALES.length]]));
}
write('random-messages', ['@lingui/core', '@lingui/message-utils'], randomMessages);

const TAG_PIECES = ['<0>', '</0>', '<0>', '</0>', '<1>', '</1>', '<0/>', '<1/>', '<b>', '</b>', '<a-b>', '</a-b>', '<', '>', '/', '</', '/>', 'a ', 'é', '🚀', '\n', 'שלום'];
const forTags = generator(13);
write('random-rich-text', ['@lingui/react'], Array.from({ length: 300 }, () => {
  const message = Array.from({ length: 1 + forTags.pick(14) }, () => forTags.from(TAG_PIECES)).join('');
  return { input: [message, {}], output: silently(() => pieces(message, {})) };
}));

// A component can have a word for its name.
const named = Object.fromEntries(['branch', 'Branch', 'a.b', 'a-b', 'a_b', '0', '10'].map((name) => [name, createElement('b', { 'data-index': name })]));
write('named-tags', ['@lingui/react'], ['in <branch/> of <0>it</0>', '<branch>a <0>b</0></branch>', '<Branch>a</Branch><branch>a</Branch></branch>', '<a.b>x</a.b> <a-b/> <a_b/>', '<10>a</10><0>b</0>'].map((message) => ({
  input: [message], output: pieces(message, {}, named),
})));

const forNumbers = generator(17);
const LARGE_AND_SMALL = [5e-324, -5e-324, 1e-10, 1.7976931348623157e308, -1.7976931348623157e308, 9007199254740993, 123456789012345680000, 999999.9995, 0.9995, -0.5, -0.4, 2.5, 4.35];
const randomNumbers = [...LARGE_AND_SMALL, ...Array.from({ length: 120 }, () => randomNumber(forNumbers))];
write('random-numbers', ['Intl.NumberFormat'], randomNumbers.map((value) => {
  // Every other one is an amount of money.
  const minimumFractionDigits = forNumbers.pick(2) === 0 ? 2 : forNumbers.pick(4);
  const maximumFractionDigits = minimumFractionDigits + (minimumFractionDigits === 2 ? 0 : forNumbers.pick(4));
  return {
    input: [asText(value), minimumFractionDigits, maximumFractionDigits],
    output: APP_LOCALES.map((locale) => new Intl.NumberFormat(locale, { minimumFractionDigits, maximumFractionDigits }).format(value)),
  };
}));
write('random-percents', ['Intl.NumberFormat'], randomNumbers.map((value) => ({
  input: [asText(value)],
  output: APP_LOCALES.map((locale) => new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }).format(value)),
})));

// Above these ICU does not read every digit, see `plural_form`.
const forPlurals = generator(19);
const LARGE_COUNTS = [1e15, 1e15 + 1, 1.5e15, 5e15, 6000000000000001, Number.MAX_SAFE_INTEGER];
write('random-plurals', ['Intl.PluralRules'], [...LARGE_COUNTS, ...Array.from({ length: 250 }, () => randomNumber(forPlurals))].map((value) => ({
  input: [asText(value)],
  output: APP_LOCALES.map((locale) => new Intl.PluralRules(locale).select(value)),
})));
write('plural-categories', ['Intl.PluralRules'], APP_LOCALES.map((locale) => ({ input: [locale], output: new Intl.PluralRules(locale).resolvedOptions().pluralCategories.toSorted() })));

const forDates = generator(23);
const randomMoment = () => {
  const year = forDates.pick(3) === 0 ? 1 + forDates.pick(9999) : 1970 + forDates.pick(130);
  return `${String(year).padStart(4, '0')}-${two(1 + forDates.pick(12))}-${two(1 + forDates.pick(28))}T${two(forDates.pick(24))}:${two(forDates.pick(60))}:${two(forDates.pick(60))}`;
};
write('random-dates', ['Intl.DateTimeFormat'], Array.from({ length: 300 }, (_, index) => {
  const form = Object.keys(DATE_FORMS)[index % Object.keys(DATE_FORMS).length];
  const moment = randomMoment();
  return { input: [form, moment], output: APP_LOCALES.map((locale) => dateFormatter(locale, form).format(at(moment))) };
}));

const forRelativeTimes = generator(29);
write('random-relative-times', ['Intl.RelativeTimeFormat'], Array.from({ length: 200 }, () => {
  const style = forRelativeTimes.from(['long', 'narrow']);
  const unit = forRelativeTimes.from(UNITS);
  const count = Math.trunc(randomNumber(forRelativeTimes)) + 0;
  return { input: [style, unit, count], output: APP_LOCALES.map((locale) => new Intl.RelativeTimeFormat(locale, { numeric: 'auto', style }).format(count, unit)) };
}));

// ---- src/browser_data.rs ----

const rust = (text) => `"${text.replaceAll('\\', '\\\\').replaceAll('"', '\\"').replace(/[\u00a0\u2000-\u206f\u3000]/g, (space) => `\\u{${space.codePointAt(0).toString(16)}}`)}"`;
const list = (names) => `&[${names.map(rust).join(', ')}]`;
const partOf = (formatter, date, type) => formatter.formatToParts(date).find((part) => part.type === type)?.value;

/** One date form in one language: its fields and the words around them, and the names it needs. */
function datePattern(locale, form) {
  const formatter = dateFormatter(locale, form);
  const early = at('2026-01-02T03:04:05');
  const lateHour = partOf(formatter, at('2026-01-02T15:04:05'), 'hour');
  let hasDayPeriod = false;
  let monthNames = [];
  let weekdayNames = [];
  let pattern = '';
  for (const { type, value } of formatter.formatToParts(early)) {
    if (type === 'literal') {
      if (/[{}]/.test(value)) throw new Error(`${locale} ${form}: a brace in ${value}`);
      pattern += value;
    } else if (type === 'day') pattern += value === '02' ? '{dd}' : '{d}';
    else if (type === 'year') pattern += value === '26' ? '{yy}' : '{y}';
    else if (type === 'minute') pattern += '{mm}';
    else if (type === 'second') pattern += '{ss}';
    else if (type === 'hour') pattern += lateHour === '15' ? (value === '03' ? '{HH}' : '{H}') : (value === '03' ? '{hh}' : '{h}');
    else if (type === 'dayPeriod') { pattern += '{a}'; hasDayPeriod = true; }
    else if (type === 'weekday') { pattern += '{E}'; weekdayNames = Array.from({ length: 7 }, (_, index) => partOf(formatter, at(`2026-02-0${index + 1}T00:00:00`), 'weekday')); }
    else if (type === 'month' && /^0?1$/.test(value)) pattern += value === '01' ? '{MM}' : '{M}';
    else if (type === 'month') { pattern += '{MMM}'; monthNames = Array.from({ length: 12 }, (_, index) => partOf(formatter, at(`2026-${two(index + 1)}-02T00:00:00`), 'month')); }
    else throw new Error(`${locale} ${form}: unknown part ${type}`);
  }
  const dayPeriods = hasDayPeriod ? Array.from({ length: 24 }, (_, hour) => partOf(formatter, at(`2026-01-02T${two(hour)}:20:10`), 'dayPeriod')) : [];
  return `DatePattern { pattern: ${rust(pattern)}, months: ${list(monthNames)}, weekdays: ${list(weekdayNames)}, day_periods: ${list(dayPeriods)} }`;
}

/** A relative time in one unit: the words that stand alone ("yesterday"), and the rest by plural form. */
function relativePattern(locale, style, unit) {
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: 'auto', style });
  const rules = new Intl.PluralRules(locale);
  const hasNumber = (count) => formatter.formatToParts(count, unit).some((part) => part.type === 'integer');
  const words = [-3, -2, -1, 0, 1, 2, 3].filter((count) => !hasNumber(count)).map((count) => `(${count}, ${rust(formatter.format(count, unit))})`);
  const forms = (sign) => {
    const byForm = new Map();
    for (const count of [...Array(130).keys(), 1000000]) {
      if (!hasNumber(sign * count) || count === 0) continue;
      const parts = formatter.formatToParts(sign * count, unit);
      const text = parts.map((part) => (part.type === 'literal' ? part.value : part.type === 'integer' ? '{0}' : '')).join('').replace(/(\{0\})+/, '{0}');
      const form = rules.select(count);
      if (byForm.has(form) && byForm.get(form) !== text) throw new Error(`${locale} ${unit} ${form}: ${text}`);
      byForm.set(form, text);
    }
    // `one` is missing where only 1 has it and 1 has a word of its own.
    return `&[${[...byForm].map(([form, text]) => `(${rust(form)}, ${rust(text)})`).join(', ')}]`;
  };
  return `RelativePattern { words: &[${words.join(', ')}], past: ${forms(-1)}, future: ${forms(1)} }`;
}

/** Where the sign of a percentage goes, for a value of the given sign. */
const percentPattern = (locale, value) => new Intl.NumberFormat(locale, { style: 'percent' }).formatToParts(value)
  .map((part) => (part.type === 'integer' ? '{0}' : part.value)).join('');

const forms = Object.keys(DATE_FORMS);
const rows = (values) => values.map((value) => `    ${value},\n`).join('');
fs.writeFileSync(path.join(crate, 'src/browser_data.rs'), `//! How Electron ${process.versions.electron} (ICU ${process.versions.icu}) writes dates, relative times and percentages, one row per
//! language.
//!
//! Written by \`node crates/shared/i18n/fixtures/record-electron.mjs\`. Do not edit.

use crate::Locale;
use crate::dates::DatePattern;
use crate::relative::RelativePattern;

/// Not a number, by language.
#[rustfmt::skip]
pub(crate) const NOT_A_NUMBER: [&str; Locale::COUNT] = [${APP_LOCALES.map((locale) => rust(new Intl.NumberFormat(locale).format(NaN))).join(', ')}];

/// A percentage from zero up and one below zero, by language.
#[rustfmt::skip]
pub(crate) const PERCENTS: [(&str, &str); Locale::COUNT] = [
${rows(APP_LOCALES.map((locale) => `(${rust(percentPattern(locale, 0.5))}, ${rust(percentPattern(locale, -0.5))})`))}];

/// By language, then by \`DateForm\` in its order.
#[rustfmt::skip]
pub(crate) const DATES: [[DatePattern; ${forms.length}]; Locale::COUNT] = [
${APP_LOCALES.map((locale) => `    // ${locale}\n    [\n${rows(forms.map((form) => `    ${datePattern(locale, form)}`))}    ],\n`).join('')}];

/// By language, then long before narrow, then by \`RelativeUnit\` in its order.
#[rustfmt::skip]
pub(crate) const RELATIVE_TIMES: [[[RelativePattern; ${UNITS.length}]; 2]; Locale::COUNT] = [
${APP_LOCALES.map((locale) => `    // ${locale}\n    [\n${['long', 'narrow'].map((style) => `        [\n${rows(UNITS.map((unit) => `        ${relativePattern(locale, style, unit)}`))}        ],\n`).join('')}    ],\n`).join('')}];
`);
console.log('src/browser_data.rs written');
