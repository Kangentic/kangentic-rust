/**
 * What the app takes over from 0.74.0 as it is lies in the crate that uses it, so that the app builds without `src/`. While both
 * are there, a change of one of them alone would make the two apps differ. This file goes with `src/`, and the copies stay.
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const REPO_ROOT = path.resolve(__dirname, '..', '..');
const read = (file: string): string => fs.readFileSync(path.join(REPO_ROOT, file), 'utf8').replaceAll('\r\n', '\n');

/** The original and its copy. */
const COPIES = [
  ['src/main/agent/adapters/opencode/plugin', 'crates/main/agent/adapters/opencode/plugin'],
  ['src/shared/retrieval/embedding-runtime-gaps.json', 'crates/main/program/fixtures/embedding-runtime-gaps.json'],
];

/** The files of a folder, or the file itself. */
function filesAt(place: string): string[] {
  const isFolder = fs.statSync(path.join(REPO_ROOT, place)).isDirectory();
  return isFolder ? fs.readdirSync(path.join(REPO_ROOT, place)).sort().map((name) => `/${name}`) : [''];
}

describe('what the app has from the original', () => {
  it.each(COPIES)('%s is the same in its crate', (original, copy) => {
    const files = filesAt(original);
    expect(files.length).toBeGreaterThan(0);
    expect(filesAt(copy)).toEqual(files);
    for (const file of files) expect(read(`${copy}${file}`)).toBe(read(`${original}${file}`));
  });

  /** A person's macOS updates an app only to one with this ID and this team. */
  it('the names of the released app are those of the Electron app', () => {
    const { released } = JSON.parse(read('crates/main/program/identity.json')) as { released: Record<string, string> };
    const builder = `\n${read('electron-builder.yml')}`;
    const [owner, repo] = released.updates.split('/');
    expect(builder).toContain(`\nappId: ${released.app_id}\n`);
    expect(builder).toContain(`\nproductName: ${released.product}\n`);
    expect(builder).toContain(`\npublish:\n  provider: github\n  owner: ${owner}\n  repo: ${repo}\n`);
    const manifest = JSON.parse(read('package.json')) as { name: string; author: { name: string } };
    expect(released.command).toBe(manifest.name);
    expect(released.publisher).toBe(manifest.author.name);
    const team = JSON.parse(read('src/shared/release/apple-team-id.json')) as { teamId: string };
    expect(released.apple_team).toBe(team.teamId);
  });
});
