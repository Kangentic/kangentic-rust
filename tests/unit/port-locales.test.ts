/**
 * The app is built from `crates/shared/i18n/locales/`, so that it builds without `src/`. A text of 0.74.0 reads the same
 * in both apps, so nobody changes one or takes it out. A text that came after 0.74.0 is in `crates/` alone.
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

/** What is left of a file without the entries that the original does not have. */
function withoutNewer(taken: string, original: string): string {
  const known = entriesOf(original);
  return `${[...entriesOf(taken)].filter(([name]) => known.has(name)).map(([, entry]) => entry).join('\n\n')}\n`;
}

describe('the catalogs of the app', () => {
  const original = filesOf('src/locales');
  const taken = filesOf('crates/shared/i18n/locales');

  it('have every text of the original, word for word and in its order', () => {
    expect(original.size).toBeGreaterThan(200);
    expect([...taken.keys()].sort()).toEqual([...original.keys()].sort());
    const different = [...original].filter(([file, text]) => withoutNewer(taken.get(file) ?? '', text).trimEnd() !== text.trimEnd());
    expect(different.map(([file]) => file)).toEqual([]);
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
        for (const name of newer(file)) expect(entriesOf(taken.get(translated) ?? '').get(name), translated).not.toMatch(/^msgstr ""$(?!\n")/m);
      }
    }
  });

  it('are compared entry by entry, so a changed, a moved and a missing text are noticed', () => {
    const entry = (name: string, text: string): string => `#: a.ts\nmsgid "${name}"\nmsgstr "${text}"`;
    const file = (...entries: string[]): string => `${entries.join('\n\n')}\n`;
    const before = file(entry('One', 'Eins'), entry('Two', 'Zwei'));
    expect(withoutNewer(file(entry('One', 'Eins'), entry('New', 'Neu'), entry('Two', 'Zwei')), before)).toBe(before);
    expect(withoutNewer(file(entry('One', 'Anders'), entry('Two', 'Zwei')), before)).not.toBe(before);
    expect(withoutNewer(file(entry('Two', 'Zwei'), entry('One', 'Eins')), before)).not.toBe(before);
    expect(withoutNewer(file(entry('One', 'Eins')), before)).not.toBe(before);
  });
});
