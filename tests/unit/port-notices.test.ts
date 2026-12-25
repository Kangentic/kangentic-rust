import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { document, IN_SOURCE, linked, PORTED, PORTED_WITHOUT_PACKAGE, REPO_ONLY, repoNotices, textsOf } from '../../scripts/port-notices.mjs';

describe('port-notices', () => {
  let folder = '';

  beforeEach(() => {
    folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-notices-'));
  });

  afterEach(() => {
    fs.rmSync(folder, { recursive: true, force: true });
  });

  const write = (place: string) => {
    const file = path.join(folder, place);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, place);
  };

  it('finds the texts of a crate and of the C code inside it, and no source file', () => {
    ['LICENSE-MIT', 'vendor/zlib/COPYING', 'LICENSES/BSD-3-Clause.txt', 'src/tables/LICENSE-UNICODE', 'license.rs', 'src/license/parse.rs', 'tests/LICENSE', 'README.md'].forEach(write);
    const found = textsOf(folder).map((file) => path.relative(folder, file).replaceAll(path.sep, '/'));
    expect(found.sort()).toEqual(['LICENSE-MIT', 'LICENSES/BSD-3-Clause.txt', 'src/tables/LICENSE-UNICODE', 'vendor/zlib/COPYING']);
  });

  it('takes what a program links, and leaves out what only builds or tests it', () => {
    const dependency = (pkg: string, kind: string | null) => ({ pkg, dep_kinds: [{ kind }] });
    const about = {
      packages: ['app', 'direct', 'below', 'builds', 'tests'].map((name) => ({ id: name, name, source: name === 'app' ? null : 'registry' })),
      resolve: {
        nodes: [
          { id: 'app', deps: [dependency('direct', null), dependency('builds', 'build'), dependency('tests', 'dev')] },
          { id: 'direct', deps: [dependency('below', null), dependency('app', 'dev')] },
          ...['below', 'builds', 'tests'].map((id) => ({ id, deps: [] })),
        ],
      },
    };
    expect(linked(about, 'app').map((entry: { name: string }) => entry.name)).toEqual(['app', 'direct', 'below']);
  });

  it('writes a text once, under every name that has it', () => {
    const text = document([{ name: 'one 1.0.0', text: 'MIT' }, { name: 'two 2.0.0', text: 'ISC' }, { name: 'three 3.0.0', text: 'MIT' }]);
    expect(text.match(/^MIT$/gm)).toHaveLength(1);
    expect(text).toContain('one 1.0.0\nthree 3.0.0\n');
  });
});

describe('THIRD_PARTY_NOTICES', () => {
  const root = path.resolve(__dirname, '../..');
  const read = (file: string) => fs.readFileSync(path.join(root, file), 'utf8').replaceAll('\r\n', '\n');
  const written = [...PORTED_WITHOUT_PACKAGE, ...IN_SOURCE, ...REPO_ONLY] as { name: string; at: string[] }[];

  it('names every ported part, and where it is', () => {
    const lines = read('THIRD_PARTY_NOTICES').split('\n');
    const missing = [
      ...Object.entries(PORTED as Record<string, string[]>).filter(([name, at]) => {
        const line = lines.findIndex((one) => one.startsWith(`${name} `) && /^\d/.test(one.slice(name.length + 1)));
        return line < 0 || at.some((place, index) => lines[line + 1 + index] !== `    ${place}`);
      }).map(([name]) => name),
      ...written.filter(({ name }) => !lines.includes(name)).map(({ name }) => name),
    ];
    expect(missing, 'run: node scripts/port-notices.mjs --repo').toEqual([]);
  });

  it('is what the script writes today', () => {
    expect(read('THIRD_PARTY_NOTICES') === repoNotices(root), 'run: node scripts/port-notices.mjs --repo').toBe(true);
  });

  it('points at files that are there', () => {
    const places = [...Object.values(PORTED as Record<string, string[]>), ...written.map(({ at }) => at)].flat();
    expect(places.filter((place) => !fs.existsSync(path.join(root, place)))).toEqual([]);
  });

  it('keeps the copyright line of every font of the demo, which a new cut can lose', () => {
    const licenses = fs.readdirSync(path.join(root, 'demo/fonts')).filter((name) => name.startsWith('LICENSE-'));
    expect(licenses.length).toBeGreaterThan(0);
    expect(licenses.filter((name) => !read(`demo/fonts/${name}`).startsWith('Copyright '))).toEqual([]);
  });
});
