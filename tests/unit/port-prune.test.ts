import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { pruneIncremental } from '../../scripts/port-prune.mjs';

const NOW = Date.UTC(2026, 11, 24, 12);

describe('port-prune', () => {
  let target: string;

  beforeEach(() => {
    target = fs.mkdtempSync(path.join(os.tmpdir(), 'port-prune-'));
  });

  afterEach(() => {
    fs.rmSync(target, { recursive: true, force: true });
  });

  function folder(relative: string, minutesOld: number): string {
    const created = path.join(target, relative);
    fs.mkdirSync(created, { recursive: true });
    fs.writeFileSync(path.join(created, 'dep-graph.bin'), 'x');
    const written = new Date(NOW - minutesOld * 60_000);
    fs.utimesSync(created, written, written);
    return created;
  }

  it('clears what no build wrote to for 40 minutes, with and without a named system', () => {
    const stale = [folder('debug/incremental/one-1a', 41), folder('wasm32-unknown-unknown/debug/incremental/one-2b', 300)];
    const fresh = [folder('debug/incremental/two-3c', 39), folder('x86_64-unknown-linux-gnu/debug/incremental/two-4d', 0)];

    expect(pruneIncremental(target, { now: NOW })).toBe(2);

    expect(stale.filter((cache) => fs.existsSync(cache))).toEqual([]);
    expect(fresh.filter((cache) => fs.existsSync(cache))).toEqual(fresh);
  });

  it('clears a crate the branch does not edit as soon as no build is writing it', () => {
    const settled = [folder('debug/incremental/kangentic_shared_domain-1a', 3), folder('wasm32-unknown-unknown/debug/incremental/kangentic_ui-2b', 3)];
    const kept = [
      folder('debug/incremental/kangentic_ui_kit-3c', 3),
      folder('debug/incremental/kangentic_shared_types-4d', 1),
      folder('debug/incremental/recordings-5e', 3),
    ];

    expect(pruneIncremental(target, { edited: ['kangentic-ui-kit'], now: NOW })).toBe(2);

    expect(settled.filter((cache) => fs.existsSync(cache))).toEqual([]);
    expect(kept.filter((cache) => fs.existsSync(cache))).toEqual(kept);
  });

  it('never touches what a build made', () => {
    const built = [folder('debug/deps', 300), folder('debug/build/one-1a', 300), folder('debug/.fingerprint/one-1a', 300)];

    expect(pruneIncremental(target, { now: NOW })).toBe(0);

    expect(built.filter((made) => fs.existsSync(made))).toEqual(built);
  });

  it('does nothing before the first build', () => {
    expect(pruneIncremental(path.join(target, 'missing'), { now: NOW })).toBe(0);
  });
});
