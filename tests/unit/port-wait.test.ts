import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const script = path.resolve(__dirname, '../../scripts/port-wait.mjs');

function wait(...args: string[]): Promise<{ code: number | null; said: string }> {
  const child = spawn(process.execPath, [script, ...args]);
  let said = '';
  child.stdout.on('data', (bytes: Buffer) => { said += bytes.toString(); });
  child.stderr.on('data', (bytes: Buffer) => { said += bytes.toString(); });
  return new Promise((resolve) => { child.on('close', (code) => resolve({ code, said })); });
}

describe('port-wait', () => {
  let folder: string;
  let log: string;
  beforeEach(() => {
    folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-wait-'));
    log = path.join(folder, 'server.log');
  });
  afterEach(() => { fs.rmSync(folder, { recursive: true, force: true }); });

  it('ends with the line when a log that is not there yet gets it', async () => {
    const waiting = wait(log, 'build completed|failed');
    fs.writeFileSync(log, 'starting\n');
    fs.appendFileSync(log, '  Build completed in 3 s\nmore\n');
    expect(await waiting).toEqual({ code: 0, said: 'Build completed in 3 s\n' });
  });

  it('looks only at what is written after it began with --new, also when the next run empties the log', async () => {
    fs.writeFileSync(log, `test of_the_run_before ... FAILED\n${'compiling\n'.repeat(50)}`);
    const waiting = wait(log, 'FAILED$', '0.5', '--new');
    // The wait has to see the old log first. It says nothing until it ends, so there is nothing to poll.
    await new Promise((resolve) => { setTimeout(resolve, 2_000); });
    fs.writeFileSync(log, 'compiling\n');
    await new Promise((resolve) => { setTimeout(resolve, 1_500); });
    fs.appendFileSync(log, 'test of_this_run ... FAILED\n');
    expect(await waiting).toEqual({ code: 0, said: 'test of_this_run ... FAILED\n' });
  });

  it('says so when the line may be of an earlier run', async () => {
    fs.writeFileSync(log, 'Rust checks: passed\n');
    const earlier = new Date(Date.now() - 900_000);
    fs.utimesSync(log, earlier, earlier);
    const { code, said } = await wait(log, 'Rust checks');
    expect(code).toBe(0);
    expect(said).toContain('may be of an earlier run');
  });

  it('fails with the end of the log when the time is up', async () => {
    fs.writeFileSync(log, 'starting\nstill compiling\n');
    const { code, said } = await wait(log, 'ready', '0.01');
    expect(code).toBe(1);
    expect(said).toContain('still compiling');
  });
});
