/**
 * The app is built from `crates/shared/i18n/locales/`, so that it builds without `src/`. A text of 0.74.0 reads the same
 * in both apps, so nobody changes one or takes it out, but for those in `REPLACED`. A text that came after 0.74.0 is in `crates/` alone, and so is the
 * translation of one that 0.74.0 shows in English.
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const REPO_ROOT = path.resolve(__dirname, '..', '..');

function filesOf(folder: string): Map<string, string> {
  const root = path.join(REPO_ROOT, folder);
  const files = fs.readdirSync(root, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name));
  return new Map(files.map((file) => [path.relative(root, file).split(path.sep).join('/'), fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n')]));
}

/** The entries of a PO file by what names each: its context and its English. The head of the file has no English. */
function entriesOf(file: string): Map<string, string> {
  const entries = file.trimEnd().split('\n\n');
  return new Map(entries.map((entry) => [entry.slice(0, entry.indexOf('\nmsgstr ')).split('\n').filter((line) => !line.startsWith('#')).join('\n'), entry]));
}

/** Texts that the desktop app itself took out or says in other words since 0.74.0. `crates/shared/i18n/src/tests.rs` has the same two. */
const REPLACED = ['Install new versions on their own while no agent is working.', 'See update'];

/** The original without those. */
function withoutReplaced(original: string): string {
  const entries = [...entriesOf(original)].filter(([name]) => !REPLACED.some((text) => name === `msgid "${text}"`));
  return `${entries.map(([, entry]) => entry).join('\n\n')}\n`;
}

const isUntranslated = (entry: string): boolean => /^msgstr ""$(?!\n")/m.test(entry);

/** An entry without the lines that say where its text is used. The app reads none of them, and a newer screen can use an old text. */
const withoutPlaces = (entry: string): string => entry.split('\n').filter((line) => !line.startsWith('#: ')).join('\n');

/** The texts of 0.74.0 that the app shows no more, because a newer one took their place. `crates/shared/i18n/src/tests.rs` has them too. */
const REPLACED = [
  "For a failed git step, fixed codes for which git command failed, its exit code, what git refused, the reason the system gave, the kind of git file found and whether a task folder was left (never git's own text or its path)",
].map((english) => `msgid "${english}"`);

/** What is left of a file without what came later: entries that the original does not have, and translations where it has none. */
function withoutNewer(taken: string, original: string): string {
  const known = entriesOf(original);
  const entries = [...entriesOf(taken)].flatMap(([name, entry]) => {
    const before = known.get(name);
    if (before === undefined) return [];
    return [isUntranslated(before) ? before : entry];
  });
  return `${entries.map(withoutPlaces).join('\n\n')}\n`;
}

/** The original in the same form. */
const asItWas = (original: string): string => {
  const stays = [...entriesOf(original)].filter(([name]) => !REPLACED.includes(name)).map(([, entry]) => entry);
  return withoutNewer(stays.join('\n\n'), original);
};

describe('the catalogs of the app', () => {
  const original = filesOf('src/locales');
  const taken = filesOf('crates/shared/i18n/locales');

  it('have every text of the original, word for word and in its order', () => {
    expect(original.size).toBeGreaterThan(200);
    expect([...taken.keys()].sort()).toEqual([...original.keys()].sort());
    const kept = [...original].map(([file, text]) => [file, withoutReplaced(text)] as const);
    const different = kept.filter(([file, text]) => withoutNewer(taken.get(file) ?? '', text) !== asItWas(text));
    expect(different.map(([file]) => file)).toEqual([]);
    const inEnglish = [...taken].filter(([file]) => file.startsWith('en/')).flatMap(([, text]) => [...entriesOf(text).keys()]);
    for (const text of REPLACED) expect(inEnglish).not.toContain(text);
  });

  it('have none of the texts that were replaced', () => {
    const files = (catalogs: Map<string, string>, text: string): number => [...catalogs.values()].filter((file) => entriesOf(file).has(`msgid "${text}"`)).length;
    for (const text of REPLACED) expect([files(original, text), files(taken, text)], text).toEqual([15, 0]);
  });

  it('have each newer text in every language', () => {
    const newer = (file: string): string[] => {
      const known = entriesOf(original.get(file) ?? '');
      return [...entriesOf(taken.get(file) ?? '').keys()].filter((name) => !known.has(name));
    };
    const english = [...taken.keys()].filter((file) => file.startsWith('en/') && newer(file).length > 0);
    expect(english.length).toBeGreaterThan(0);
    const languages = new Set([...taken.keys()].map((file) => file.split('/')[0]));
    for (const file of english) {
      for (const language of languages) {
        const translated = file.replace('en/', `${language}/`);
        expect(newer(translated), translated).toEqual(newer(file));
        for (const name of newer(file)) expect(isUntranslated(entriesOf(taken.get(translated) ?? '').get(name) ?? ''), translated).toBe(false);
      }
    }
  });

  it('are compared entry by entry, so a changed, a moved and a missing text are noticed', () => {
    const entry = (name: string, text: string): string => `#: a.ts\nmsgid "${name}"\nmsgstr "${text}"`;
    const file = (...entries: string[]): string => `${entries.join('\n\n')}\n`;
    const before = file(entry('One', 'Eins'), entry('Two', 'Zwei'), entry('Three', ''));
    const isSame = (...entries: string[]): boolean => withoutNewer(file(...entries), before) === asItWas(before);
    expect(isSame(entry('One', 'Eins'), entry('New', 'Neu'), entry('Two', 'Zwei'), entry('Three', ''))).toBe(true);
    expect(isSame(entry('One', 'Eins'), `#: b.ts\n${entry('Two', 'Zwei')}`, entry('Three', 'Drei'))).toBe(true);
    expect(isSame(entry('One', 'Anders'), entry('Two', 'Zwei'), entry('Three', ''))).toBe(false);
    expect(isSame(entry('One', ''), entry('Two', 'Zwei'), entry('Three', ''))).toBe(false);
    expect(isSame(entry('Two', 'Zwei'), entry('One', 'Eins'), entry('Three', ''))).toBe(false);
    expect(isSame(entry('One', 'Eins'), entry('Three', ''))).toBe(false);
  });
});
