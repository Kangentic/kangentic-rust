/**
 * The app is built from `crates/shared/i18n/locales/`, so that it builds without `src/`. While both are there, a text
 * that somebody changes in one of them only would show in one of the two apps only.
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

describe('the catalogs of the app', () => {
  it('are those of the original', () => {
    const original = filesOf('src/locales');
    const taken = filesOf('crates/shared/i18n/locales');
    expect(original.size).toBeGreaterThan(200);
    expect([...taken.keys()].sort()).toEqual([...original.keys()].sort());
    expect([...original.keys()].filter((file) => taken.get(file) !== original.get(file))).toEqual([]);
  });
});
