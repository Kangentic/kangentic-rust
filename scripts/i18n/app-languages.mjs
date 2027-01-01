/**
 * The languages the app offers, read from its own code, so that a README is translated into exactly those.
 * `locale.rs` has them in their order with their codes, and `i18n.rs` has what each language calls itself.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/** The language the README is written in. */
export const SOURCE_LOCALE = 'en';

/** Each `Name => "text"` of the function with this name, up to the brace that stands below its first letter. */
function namesIn(code, functionName) {
  const [, indent, rest] = new RegExp(`^( *)[^\\n/]*\\bfn ${functionName}\\(([^]*)`, 'm').exec(code) ?? ['', '', ''];
  const body = rest.split(`\n${indent}}`)[0];
  return new Map([...body.matchAll(/(?:Self|Locale)::(\w+) => "([^"]+)"/g)].map((match) => [match[1], match[2]]));
}

/** The codes in the app's order, and each language's own name by its code. */
export function languagesOf(localeCode, namesCode) {
  const list = /const ALL: [^=]*= \[([^\]]*)\]/.exec(localeCode)?.[1] ?? '';
  const order = [...list.matchAll(/Self::(\w+)/g)].map((match) => match[1]);
  const codes = namesIn(localeCode, 'code');
  const names = namesIn(namesCode, 'locale_native_name');
  const incomplete = order.filter((name) => !codes.has(name) || !names.has(name));
  if (order.length < 2 || incomplete.length > 0) {
    throw new Error(`The languages of the app cannot be read (${incomplete.join(', ') || 'no list'}). Its code has another form now: mend scripts/i18n/app-languages.mjs`);
  }
  return { locales: order.map((name) => codes.get(name)), nativeNames: Object.fromEntries(order.map((name) => [codes.get(name), names.get(name)])) };
}

export function readLanguages(root = REPO_ROOT) {
  const read = (...parts) => fs.readFileSync(path.join(root, 'crates', 'shared', ...parts), 'utf8').replaceAll('\r\n', '\n');
  return languagesOf(read('i18n', 'src', 'locale.rs'), read('domain', 'src', 'i18n.rs'));
}
