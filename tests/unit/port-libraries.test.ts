import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keepLibraries, takeLibraries } from '../../scripts/port-libraries.mjs';

/** A wrong answer here costs each new worktree minutes of compiling, or stops a build that would have worked. */
describe('port-libraries', () => {
  let root: string;
  let asked: string[][];
  const start = (_program: string, words: string[]) => {
    asked.push(words);
    return { status: 1 };
  };
  const build = (kind: string) => fs.mkdirSync(path.join(root, 'target', kind, '.fingerprint'), { recursive: true });

  beforeEach(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'port-libraries-'));
    fs.writeFileSync(path.join(root, 'Cargo.toml'), '');
    asked = [];
    vi.stubEnv('CI', '');
    vi.stubEnv('CARGO_TARGET_DIR', '');
    vi.spyOn(console, 'log').mockImplementation(() => {});
  });

  afterEach(() => {
    vi.unstubAllEnvs();
    vi.restoreAllMocks();
    fs.rmSync(root, { recursive: true, force: true });
  });

  it('takes only what was not built yet, and goes on when that fails', () => {
    takeLibraries(root, undefined, start);
    build('debug');
    takeLibraries(root, ['program'], start);
    takeLibraries(root, undefined, start);
    build('wasm-dev');
    takeLibraries(root, undefined, start);
    expect(asked).toEqual([
      ['tools', 'libraries', 'take', 'program', 'page'],
      ['tools', 'libraries', 'take', 'page'],
    ]);
  });

  it('keeps when one kind was built', () => {
    keepLibraries(root, start);
    build('wasm-dev');
    keepLibraries(root, start);
    expect(asked).toEqual([['tools', 'libraries', 'keep']]);
  });

  it('asks nothing in the container, on GitHub or in a folder without the sources', () => {
    build('debug');
    vi.stubEnv('CI', '1');
    takeLibraries(root, undefined, start);
    keepLibraries(root, start);
    vi.stubEnv('CI', '');
    fs.rmSync(path.join(root, 'Cargo.toml'));
    takeLibraries(root, undefined, start);
    keepLibraries(root, start);
    expect(asked).toEqual([]);
  });
});
