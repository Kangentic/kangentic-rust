import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { recordingsToPlay } from '../../scripts/port-check-recordings.mjs';
import { crateFolders } from '../../scripts/port-safety.mjs';

const TEXTS: Record<string, string> = {
  board: "import { rows } from '../../../src/main/db/rows';",
  automations: "import { world } from '../../board/fixtures/world';",
  hooks: "import { run } from '../../../automations/fixtures/run';",
  agents: "import { mock } from '../../../../tests/fixtures/mock-claude';",
  round: "import { other } from '../../trip/fixtures/other';",
  trip: "import { round } from '../../round/fixtures/round';",
};
const play = (...changed: string[]) => recordingsToPlay({
  recorders: Object.keys(TEXTS), changed, textOf: (name: string) => TEXTS[name] ?? '',
});

describe('port-check: which recordings are played again', () => {
  it('none for a change of the Rust code, of a test in Rust, or of a page about it', () => {
    expect(play('crates/board/src/lib.rs', 'crates/board/tests/rows.rs', 'crates/board/Cargo.toml', 'docs/board.md')).toEqual([]);
  });

  it('the crate whose recorder or recording changed, and each that borrows from it, over another one too', () => {
    expect(play('crates/hooks/fixtures/run.json')).toEqual(['hooks']);
    expect(play('crates/board/fixtures/world.ts')).toEqual(['board', 'automations', 'hooks']);
    expect(play('crates/board/examples/original/walk.ts')).toEqual(['board', 'automations', 'hooks']);
  });

  it('the ones that read a file of tests/ when one changed, and all when the script that plays them did', () => {
    expect(play('tests/fixtures/mock-claude.js')).toEqual(['agents']);
    expect(play('tests/unit/port-spec.test.ts', 'tests/ui/board.spec.ts')).toEqual([]);
    expect(play('scripts/port-record-standins.mjs')).toEqual(Object.keys(TEXTS));
    expect(play('scripts/port-originals.mjs')).toEqual(Object.keys(TEXTS));
  });

  it('the ones of the protocol when the package of the phone app changed', () => {
    const played = recordingsToPlay({ recorders: ['protocol', 'board'], changed: ['packages/protocol/src/wire/payloads.ts'], textOf: () => '' });
    expect(played).toEqual(['protocol']);
  });

  it('ends when two recorders borrow from each other', () => {
    expect(play('crates/trip/fixtures/other.ts')).toEqual(['round', 'trip']);
    expect(play('crates/board/fixtures/world.ts')).not.toContain('round');
  });

  it('a crate deeper in the folders, by the end of its folder', () => {
    const texts: Record<string, string> = { 'main/pty/host': "import { run } from '../../lifecycle/fixtures/run';", 'main/pty/lifecycle': '', 'main/git': '' };
    const played = (file: string) => recordingsToPlay({ recorders: Object.keys(texts), changed: [file], textOf: (name: string) => texts[name] ?? '' });
    expect(played('crates/main/pty/lifecycle/fixtures/run.ts')).toEqual(['main/pty/host', 'main/pty/lifecycle']);
    expect(played('crates/main/pty/host/fixtures/run.ts')).toEqual(['main/pty/host']);
  });

  it('knows every way in which a recorder of today reads another crate', () => {
    const root = path.resolve(__dirname, '..', '..', 'crates');
    const outside: string[] = [];
    const crates = crateFolders(path.dirname(root));
    expect(crates.length).toBeGreaterThan(90);
    for (const crate of crates) {
      const fixtures = path.join(root, crate, 'fixtures');
      if (!fs.existsSync(fixtures)) continue;
      for (const entry of fs.readdirSync(fixtures, { withFileTypes: true, recursive: true })) {
        if (!entry.isFile() || !/\.(ts|tsx|js|mjs)$/.test(entry.name)) continue;
        const file = path.join(entry.parentPath, entry.name);
        for (const [, name] of fs.readFileSync(file, 'utf8').matchAll(/(?:from|import\(|require\()\s*['"](\.[^'"]*)['"]/g)) {
          const target = path.relative(root, path.resolve(path.dirname(file), name)).replaceAll('\\', '/');
          const other = crates.find((folder) => target.startsWith(`${folder}/`));
          // A stand-in lies where the original does below src/, so what it names by that path is no crate.
          if (other === undefined) continue;
          const folder = target.slice(other.length + 1).split('/')[0];
          if (other === crate && ['fixtures', 'examples'].includes(folder)) continue;
          if (!['fixtures', 'examples'].includes(folder)) outside.push(`${path.relative(root, file)}: ${name}`);
        }
      }
    }
    expect(outside).toEqual([]);
  });
});
