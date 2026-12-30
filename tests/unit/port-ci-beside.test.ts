import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { begin, end, PARTS, runPart } from '../../scripts/port-ci/beside.mjs';
import { browserCommand } from '../../scripts/port-ci/browser.mjs';

// What a job fetches while its caches come down. A failure there has to fail the job, and at the step that needs the thing. Tier: Unit.

const ROOT = path.resolve(__dirname, '../..');
const action = fs.readFileSync(path.join(ROOT, '.github/actions/rust-setup/action.yml'), 'utf8').replace(/\r\n/g, '\n');

let folder: string;
beforeEach(() => { folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-beside-')); });
afterEach(() => { fs.rmSync(folder, { recursive: true, force: true }); });

/** Lets the real program run in place of npm: it starts itself again, and only reads its folder from the variable. */
function startReal(program: string, args: string[], options: Parameters<typeof spawn>[2]) {
  return spawn(program, args, { ...options, env: { ...process.env, RUNNER_TEMP: folder, npm_config_offline: 'true' } });
}

describe('what comes beside the caches', () => {
  it('gives back at once, and says at the end what the part said and how it ended', async () => {
    const said: string[] = [];
    const started: string[][] = [];
    begin(['rust'], { folder, start: (program: string, args: string[], options: Parameters<typeof spawn>[2]) => {
      started.push(args);
      // The part itself is a compiler to fetch, so this one only speaks into the same file.
      return startReal(program, ['-e', 'console.log("it speaks")'], options);
    } });
    expect(started).toEqual([[expect.stringContaining('beside.mjs'), 'run', 'rust']]);
    const waiting = end('rust', { folder, say: (text: string) => said.push(text), every: 5 });
    expect(runPart('rust', { folder, runLine: () => 0 })).toBe(0);
    expect(await waiting).toBe(0);
    await expect.poll(() => fs.readFileSync(path.join(folder, 'beside-rust.log'), 'utf8')).toContain('it speaks');
    expect(said.at(-1)).toContain('rust');
  });

  it('tries three times, and then its step fails', async () => {
    const lines: string[] = [];
    fs.writeFileSync(path.join(folder, 'beside-npm.log'), 'no network\n');
    expect(runPart('npm', { folder, runLine: (line: string) => { lines.push(line); return 7; } })).toBe(7);
    expect(lines).toEqual([PARTS.npm, PARTS.npm, PARTS.npm]);
    const said: string[] = [];
    expect(await end('npm', { folder, say: (text: string) => said.push(text) })).toBe(7);
    expect(said.join('')).toContain('no network');
  });

  it('stops at the first try that works', () => {
    const answers = [1, 0, 1];
    expect(runPart('npm', { folder, runLine: () => answers.shift()! })).toBe(0);
    expect(answers).toEqual([1]);
  });

  it('takes a program that could not start for a failure', () => {
    expect(runPart('npm', { folder, runLine: () => null })).not.toBe(0);
  });

  it('fails when the part never ends or never began', async () => {
    await expect(end('npm', { folder })).rejects.toThrow('never began');
    fs.writeFileSync(path.join(folder, 'beside-npm.log'), '');
    const said: string[] = [];
    expect(await end('npm', { folder, longest: 20, every: 5, say: (text: string) => said.push(text) })).toBe(1);
    expect(said.join('')).toContain('did not end');
  });

  it('knows no other part, and starts none when one name is wrong', () => {
    let count = 0;
    expect(() => begin(['npm', 'nothing'], { folder, start: () => { count += 1; return { unref() {} }; } })).toThrow('Nobody knows "nothing"');
    expect(count).toBe(0);
  });

  it('puts what the container needs where the container looks for it', () => {
    const setup = fs.readFileSync(path.join(ROOT, 'scripts/port-box/setup.sh'), 'utf8');
    for (const part of [PARTS.container, PARTS.played]) {
      const folders = [...part.matchAll(/(\w+)=(\S+)/g)];
      expect(folders).toHaveLength(2);
      for (const [whole] of folders) expect(setup).toContain(`export ${whole}\n`);
    }
    // The same Node there and here, or a compiled package would not load.
    const version = /^ {2}node:\n {4}description: .*\n {4}default: (\S+)$/m.exec(action)![1];
    expect(action).toContain('node-version: ${{ inputs.node }}');
    expect(setup).toContain(version);
  });

  it('brings the browser of the very Playwright that the repo has', () => {
    const lockfile = fs.readFileSync(path.join(ROOT, 'package-lock.json'), 'utf8');
    const { packages } = JSON.parse(lockfile) as { packages: Record<string, { version: string }> };
    // The one that plays the tests looks for exactly its own browser.
    expect(browserCommand(lockfile)).toContain(`playwright@${packages['node_modules/@playwright/test'].version}`);
    // Two of apt at once shut each other out, and the Linux packages come at the same time.
    expect(browserCommand(lockfile)).not.toContain('--with-deps');
    expect(browserCommand(lockfile, 'linux')[0]).toBe('timeout');
    expect(browserCommand(lockfile, 'win32')[0]).toBe('npx');
    expect(() => browserCommand('{"packages":{}}')).toThrow('no playwright');
  });

  it('is waited for before the first step that needs it', () => {
    const at = (text: string): number => {
      expect(action.split(text), text).toHaveLength(2);
      return action.indexOf(text);
    };
    const begun = at('beside.mjs begin $PARTS');
    // Their files come out of a cache, and the caches that take long come after them.
    const packages = at('beside.mjs begin packages');
    expect(packages).toBeGreaterThan(at('name: Linux packages of main'));
    expect(packages).toBeLessThan(at('name: Outside libraries of main'));
    expect(at("inputs.browser == 'true' && 'browser'")).toBeGreaterThan(begun);
    expect(at('beside.mjs end browser')).toBeGreaterThan(begun);
    expect(begun).toBeLessThan(at('name: Outside libraries of main'));
    // It compiles what stands before sccache.
    expect(at('beside.mjs end rust')).toBeLessThan(at('port-ci.mjs sccache'));
    expect(begun).toBeLessThan(at('beside.mjs end rust'));
  });
});
