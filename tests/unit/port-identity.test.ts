/**
 * An installer with the identity of the released app takes the place of the app that people have. So one workflow may name the
 * switch for it, and `crates/main/program/build.rs` refuses it everywhere else.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { RELEASE_WORKFLOW_PATH } from './helpers/release-workflow';

const ROOT = path.resolve(__dirname, '..', '..');
/** What reads the switch, what tells of it, and this file. */
const MAY_NAME_IT = [
  RELEASE_WORKFLOW_PATH,
  'crates/main/crash-reports/src/release.rs',
  'crates/main/program/build.rs',
  'crates/main/program/src/identity/choice.rs',
  'docs/releases/releasing.md',
  'tests/unit/port-identity.test.ts',
];

/** The files of the commit and the new ones, so that a file fails here before it is committed. */
function filesNaming(text: string): string[] {
  const words = ['grep', '--untracked', '--files-with-matches', '--fixed-strings', '-e', text, '--', '.', ':!src'];
  return execFileSync('git', words, { cwd: ROOT, encoding: 'utf8' }).trim().split('\n');
}

describe('the identity of the released app', () => {
  it('can be asked for by the workflow of a release alone', () => {
    const found = filesNaming('KANGENTIC_IDENTITY');
    expect(found).toContain('crates/main/program/src/identity/choice.rs');
    expect(found.filter((file) => !MAY_NAME_IT.includes(file))).toEqual([]);
  });

  it('is what the workflow of a release builds, in each of its jobs', () => {
    const workflow = fs.readFileSync(path.join(ROOT, RELEASE_WORKFLOW_PATH), 'utf8');
    const given = workflow.match(/^ *KANGENTIC_IDENTITY:.*$/gm);
    expect(given).toEqual(['  KANGENTIC_IDENTITY: released']);
  });

  it('is in no settings of the bundler, which a build outside of a package reads', () => {
    const app = path.join(ROOT, 'crates', 'app');
    const settings = fs.readdirSync(app).filter((name) => /^tauri.*\.json$/.test(name));
    expect(settings.length).toBeGreaterThan(2);
    for (const name of settings) {
      expect(fs.readFileSync(path.join(app, name), 'utf8'), name).not.toMatch(/com\.kangentic\.app|"Kangentic"/);
    }
  });
});
