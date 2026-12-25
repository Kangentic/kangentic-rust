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

  it('fails with the end of the log when the time is up', async () => {
    fs.writeFileSync(log, 'starting\nstill compiling\n');
    const { code, said } = await wait(log, 'ready', '0.01');
    expect(code).toBe(1);
    expect(said).toContain('still compiling');
  });
});
