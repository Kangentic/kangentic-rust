/**
 * `scripts/port-run-copy.mjs`: a program that builds the page runs from a copy, so that a check beside it can replace the
 * program. What it makes beside itself has to end beside the real one, and no copy may stay.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { FROM_A_COPY, runFromACopy } from '../../scripts/port-run-copy.mjs';

/** Node stands for the program: it says where it runs, makes a page beside itself, and ends as it is told. */
const PROGRAM = `
const fs = require('node:fs');
const path = require('node:path');
const beside = path.dirname(process.execPath);
fs.writeFileSync(process.argv[1], process.execPath);
fs.mkdirSync(path.join(beside, 'artifact-viewer'));
fs.writeFileSync(path.join(beside, 'artifact-viewer', 'page.html'), 'new');
process.exit(Number(process.argv[2]));
`;

describe('a program that runs from a copy', () => {
  let folder: string;
  let program: string;

  beforeEach(() => {
    folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-run-copy-'));
    program = path.join(folder, path.basename(process.execPath));
    fs.copyFileSync(process.execPath, program);
  });

  afterEach(() => {
    fs.rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });

  it('is not the program itself, hands over what it made, and leaves nothing', () => {
    fs.mkdirSync(path.join(folder, 'artifact-viewer'));
    fs.writeFileSync(path.join(folder, 'artifact-viewer', 'left-from-before.html'), 'old');
    const said = path.join(folder, 'said.txt');

    expect(runFromACopy(program, ['-e', PROGRAM, said, '0'])).toBe(0);

    const ranFrom = fs.readFileSync(said, 'utf8');
    expect(path.basename(path.dirname(ranFrom))).toBe(`run-copy-${process.pid}`);
    expect(fs.readdirSync(path.join(folder, 'artifact-viewer'))).toEqual(['page.html']);
    expect(fs.readdirSync(folder).sort()).toEqual(['artifact-viewer', path.basename(program), 'said.txt'].sort());
  });

  it('gives the exit code of a program that failed', () => {
    expect(runFromACopy(program, ['-e', PROGRAM, path.join(folder, 'said.txt'), '3'])).toBe(3);
    expect(fs.existsSync(path.join(folder, `run-copy-${process.pid}`))).toBe(false);
  });

  it('is named to Cargo with a path it can read on every system', () => {
    const [flag, setting] = FROM_A_COPY;
    expect(flag).toBe('--config');
    expect(setting).toMatch(/^target\.'cfg\(all\(\)\)'\.runner=\['node', '[^'\\]+\/scripts\/port-run-copy\.mjs'\]$/);
  });
});
