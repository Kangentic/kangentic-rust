import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { checkBuilder, checkRelease, neededFor, newestFolder, upload, uploadSettings } from '../../scripts/port-symbols.mjs';

const ALLOWED = {
  KANGENTIC_SENTRY_UPLOAD: '1',
  KANGENTIC_SENTRY_TOKEN: 'a-token',
  KANGENTIC_SENTRY_ORG: 'an-org',
  KANGENTIC_SENTRY_PROJECT: 'a-project',
};
const NUMBERS = ['7c6cacb2-3794-4b0a-b433-6ded5adfa7dd-1', '97fc4a09-146d-afeb-b877-5741db7e17e1'];
const LIST = {
  system: 'windows',
  files: [{ name: 'kangentic-app', number: NUMBERS[0] }, { name: 'page', number: NUMBERS[1] }],
};

function attempt(answer: unknown, env: Record<string, string> = ALLOWED, check = vi.fn()) {
  const run = vi.fn(async () => answer);
  return { run, check, done: upload({ folder: 'kept', list: LIST, env, check, run }) };
}

const files = (state = 'ok') => NUMBERS.map((number) => ({ name: number, debugId: number.toUpperCase(), state }));

describe('port-symbols upload', () => {
  it('names each number, and passes when all of them were taken', async () => {
    const { run, check, done } = attempt({ uploaded: true, files: files() });
    await expect(done).resolves.toEqual(['kangentic-app', 'page']);
    expect(check).toHaveBeenCalledWith('kept', LIST);
    expect(run).toHaveBeenCalledWith(
      { token: 'a-token', org: 'an-org', project: 'a-project' },
      ['kept', '--id', NUMBERS[0], '--id', NUMBERS[1], '--require-all', '--wait'],
    );
  });

  it.each([
    ['nothing was found', { uploaded: false, files: [] }, 'took no file'],
    ['there is no answer', undefined, 'took no file'],
    ['one file is left out', { uploaded: true, files: files().slice(0, 1) }, 'page: not taken'],
    ['the server refused one', { uploaded: true, files: files('error') }, 'error'],
  ])('fails when %s', async (_name, answer, why) => {
    await expect(attempt(answer).done).rejects.toThrow(why);
  });

  it('uploads nothing when a file with names is missing', async () => {
    const check = vi.fn(() => {
      throw new Error('page has no file with names');
    });
    const { run, done } = attempt({ uploaded: true, files: files() }, ALLOWED, check);
    await expect(done).rejects.toThrow('page has no file with names');
    expect(run).not.toHaveBeenCalled();
  });

  it.each(Object.keys(ALLOWED))('fails without %s, and with an empty one', (name) => {
    for (const value of [undefined, '', '  ']) {
      expect(() => uploadSettings({ ...ALLOWED, [name]: value })).toThrow(name);
    }
  });

  it('fails for a system that nobody listed', () => {
    expect(() => neededFor({ system: 'plan9' })).toThrow('plan9');
  });
});

describe('port-symbols builder', () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-symbols-'));
  afterEach(() => fs.rmSync(folder, { recursive: true, force: true }));

  it('fails when a program names the home folder of its builder, in each way a compiler writes it', () => {
    const home = 'C:\\Users\\dev';
    const list = { files: [{ name: 'kangentic-app', program: 'app.exe' }, { name: 'agent-hook', program: 'hook.exe' }] };
    const write = (name: string, text: string, encoding: BufferEncoding = 'utf8') => fs.writeFileSync(path.join(folder, name), text, encoding);
    fs.mkdirSync(folder, { recursive: true });
    write('hook.exe', 'cargo\\registry\\a.c');
    for (const [text, encoding] of [[`\0${home}\\a.c`, 'utf8'], ['C:/Users/dev/a.c', 'utf8'], [`${home}\\a.c`, 'utf16le'], ['c:\\users\\Dev\\a.c', 'utf8'],
      ['C:\\\\Users\\\\dev\\\\a.c', 'utf8']] as const) {
      write('app.exe', text, encoding);
      expect(() => checkBuilder(folder, list, home)).toThrow(/written into kangentic-app$/);
    }
    // Nothing is uploaded that would not have passed `check` either.
    const withTool = vi.fn();
    expect(() => checkRelease(folder, { system: 'linux', ...list }, withTool, home)).toThrow('written into');
    expect(withTool).toHaveBeenCalledWith(folder, neededFor({ system: 'linux' }));
    write('app.exe', 'C:\\Users\\Public\\a.c');
    expect(() => checkBuilder(folder, list, home)).not.toThrow();
    // Elsewhere two names that differ in case are two folders.
    write('app.exe', '/home/Dev/a.c');
    expect(() => checkBuilder(folder, list, '/home/dev')).not.toThrow();
    // A longer name is another folder, and the right one can come after it.
    write('app.exe', 'src/root_wrapper.rs /root.rs /root-2/a.c');
    expect(() => checkBuilder(folder, list, '/root')).not.toThrow();
    for (const text of ['src/root_wrapper.rs /root/a.c', 'the home is /root', '/root\0']) {
      write('app.exe', text);
      expect(() => checkBuilder(folder, list, '/root'), text).toThrow('written into');
    }
    write('app.exe', `${home}eloper\\a.c`, 'utf16le');
    expect(() => checkBuilder(folder, list, home)).not.toThrow();
  });
});

describe('port-symbols newest build', () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-symbols-'));
  afterEach(() => fs.rmSync(folder, { recursive: true, force: true }));

  it('takes the newest one that has a list, and fails when there is none', () => {
    expect(() => newestFolder(path.join(folder, 'none'))).toThrow('no build');
    for (const [name, seconds] of [['old', 1_000], ['new', 2_000]] as const) {
      const list = path.join(folder, name, 'symbols.json');
      fs.mkdirSync(path.dirname(list), { recursive: true });
      fs.writeFileSync(list, '{}');
      fs.utimesSync(list, seconds, seconds);
    }
    fs.mkdirSync(path.join(folder, 'unfinished'));
    expect(newestFolder(folder)).toBe(path.join(folder, 'new'));
  });
});
