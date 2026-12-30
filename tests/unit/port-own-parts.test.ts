import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { markOf } from '../../scripts/port-lines.mjs';
import { ELSEWHERE, ONLY_ON, fromContainer, notCounted, partsOf, resultOf, splitAt } from '../../scripts/port-own-parts.mjs';
import { alone, partsWithPages, readArguments, serve, withoutAnswers } from '../../scripts/port-page-tests.mjs';

const folders: string[] = [];
const newFolder = () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-own-parts-'));
  folders.push(folder);
  return folder;
};
afterEach(() => { for (const folder of folders.splice(0)) fs.rmSync(folder, { recursive: true, force: true }); });

describe('a part is held to its own tests', () => {
  const file = 'crates/libraries/drag/src/lib.rs';
  const text = 'fn one() {\n    a();\n}\nfn two() {\n    b();\n    c();\n}\nfn three() {\n    d();\n}\n';
  const files = [{ file, text }];
  const seen = (run: string, open: string, mark = markOf(text)) => ({ [file]: { mark, run, open } });

  it('joins the native run with the one in the page, and names what neither ran', () => {
    const result = resultOf(files, [seen('1-3', '4-7'), seen('4-5', '1-3,6-7')], []);
    expect(result).toEqual({ run: 5, open: 2, rows: [`${file}: two: 6-7`], notSeen: [`${file}: three: 8-10`] });
  });

  it('takes no run from before a change of the file', () => {
    expect(resultOf(files, [seen('1-7', '', 'of another text')], []).run).toBe(0);
  });

  it('asks an unfinished part for its changed lines alone', () => {
    const runs = [seen('1-3', '4-7')];
    expect(resultOf(files, runs, [], new Map([[file, new Set([1, 6])]])).rows).toEqual([`${file}: two: 6`]);
    expect(resultOf(files, runs, [], new Map([[file, new Set([9])]])).notSeen).toEqual([`${file}: three: 8-10`]);
    const untouched = resultOf(files, runs, [], new Map());
    expect([untouched.rows, untouched.notSeen]).toEqual([[], []]);
    expect(splitAt(['drag', '--changed', 'HEAD~1'], '--changed')).toEqual([['drag'], 'HEAD~1']);
    expect(splitAt(['drag', '--changed'], '--changed')).toEqual([['drag'], 'main']);
    expect(splitAt(['drag'], '--changed')).toEqual([['drag'], undefined]);
  });

  it('finds the part of a changed file, also outside of crates/libraries', () => {
    expect(partsOf(['docs/index.md', 'crates/libraries/drag/src/lib.rs', 'crates/libraries/drag/README.md', 'crates/main/git/core/tests/main.rs'])).toEqual(['drag', 'git-core']);
    expect(partsOf(['crates/main/pty/host/src/system_terminals/posix.rs'])).toEqual(['pty-host']);
    // A test that is gone can leave a line open too.
    expect(partsOf(['crates/main/pty/host/tests/node_pty.rs'])).toEqual(['pty-host']);
    expect(partsOf(['crates/main/pty/host/src/lib.rs', 'crates/main/git/worktrees/src/lib.rs'])).toEqual([]);
    for (const start of Object.values(ELSEWHERE).flat()) expect(fs.existsSync(start) || fs.existsSync(`${start}.rs`), start).toBe(true);
  });

  it('asks for a file of one system on that system alone', () => {
    const windows = 'crates/main/pty/host/src/system_terminals/conpty.rs';
    const notSeen = (system: string) => resultOf([{ file: windows, text }], [], [], undefined, system).notSeen.length;
    expect([notSeen('win32'), notSeen('linux'), notSeen('darwin')]).toEqual([3, 0, 0]);
    // A line that a run compiled and did not run is open wherever it was counted.
    const counted = { [windows]: { mark: markOf(text), run: '1-3', open: '4-7' } };
    expect(resultOf([{ file: windows, text }], [counted], [], undefined, 'linux').rows).toEqual([`${windows}: two: 4-7`]);
    for (const only of Object.keys(ONLY_ON)) expect(fs.existsSync(only), only).toBe(true);
  });

  it('takes from the container only what nothing here compiles, and only with the tests of now', () => {
    const container = { [file]: { ...seen('1-5,8-10', '6-7')[file], tests: 'now' } };
    // Here a test ran one(), and two() was compiled and not run. Only three() is for the container.
    const here = seen('1-3', '4-7');
    expect(fromContainer(container, [here], 'now')).toEqual({ [file]: { ...container[file], run: '8-10', open: '' } });
    expect(resultOf(files, [here, fromContainer(container, [here], 'now')], []).rows).toEqual([`${file}: two: 4-7`]);
    expect(fromContainer(container, [here], 'other tests')).toEqual({});
    // A count here of an older text says nothing about the lines of now.
    expect(fromContainer(container, [seen('1-3', '4-7', 'of another text')], 'now')[file].run).toBe('1-5,8-10');
  });

  it('names a file that waits for the container', () => {
    const linux = { file: 'crates/main/pty/host/src/system_terminals/posix.rs', text };
    const counted = (mark: string) => ({ [linux.file]: { mark, run: '1-3', open: '' } });
    expect(notCounted([linux, ...files], {}, 'win32')).toEqual([linux.file]);
    expect(notCounted([linux], counted('of another text'), 'win32')).toEqual([linux.file]);
    expect(notCounted([linux], counted(markOf(text)), 'win32')).toEqual([]);
    expect(notCounted([linux], {}, 'linux')).toEqual([]);
  });

  it('leaves out what the list names, and no row of another part is a problem', () => {
    const row = { function: 'two', most: 2, kind: 'other-system', reason: 'macOS' };
    const list = [{ file, ...row }, { file: 'crates/libraries/glob/src/lib.rs', ...row }];
    const result = resultOf(files, [seen('1-5', '6-7')], [...list, { file, ...row, function: 'three' }]);
    expect([result.rows, result.notSeen]).toEqual([[], []]);
  });
});

describe('the page tests of the parts', () => {
  it('reads what to play', () => {
    expect(readArguments(['--record', 'crates/libraries/drag/', 'charts', '--only', 'a wheel'])).toEqual({ parts: ['drag', 'charts'], records: true, only: 'a wheel' });
    expect(() => readArguments(['--recrod'])).toThrow('--recrod');
  });

  it('finds the parts that have some', () => {
    const libraries = newFolder();
    for (const [part, file] of [['drag', 'area.spec.ts'], ['glob', 'notes.md']]) {
      const folder = path.join(libraries, part, 'tests', 'page');
      fs.mkdirSync(folder, { recursive: true });
      fs.writeFileSync(path.join(folder, file), '');
    }
    fs.mkdirSync(path.join(libraries, 'charts'));
    expect(partsWithPages(libraries)).toEqual(['drag']);
  });

  it('forget the answers of a test that is gone, and keep them all when a test fails', () => {
    const libraries = newFolder();
    const file = path.join(libraries, 'drag', 'tests', 'page', 'recorded', 'area.json');
    const write = (answers: object) => fs.writeFileSync(file, JSON.stringify(answers));
    fs.mkdirSync(path.dirname(file), { recursive: true });
    write({ 'a test that is gone': 1, 'one that stays': 1 });
    const putBack = withoutAnswers(['drag', 'charts'], libraries);
    expect(fs.existsSync(file)).toBe(false);
    write({ 'one that stays': 2 });
    putBack();
    expect(fs.readFileSync(file, 'utf8')).toBe('{\n "a test that is gone": 1,\n "one that stays": 2\n}\n');
  });

  it('serves a page and nothing outside its folder, and keeps the counters of each test', async () => {
    const [pages, profiles] = [path.join(newFolder(), 'pages'), newFolder()];
    fs.mkdirSync(path.join(pages, 'drag'), { recursive: true });
    fs.writeFileSync(path.join(pages, 'drag', 'part.js'), 'export {}');
    fs.writeFileSync(path.join(pages, '..', 'secret.txt'), 'no');
    const { address, end } = await serve(pages, profiles);
    try {
      expect(await (await fetch(`${address}/drag/`)).text()).toContain('./part.js');
      expect((await fetch(`${address}/drag/part.js`)).headers.get('content-type')).toBe('text/javascript');
      expect((await fetch(`${address}/..%2fsecret.txt`)).status).toBe(404);
      for (const body of ['one', 'two']) await fetch(`${address}/counters/drag`, { method: 'POST', body });
      expect(fs.readdirSync(profiles).sort().map((name) => [name, fs.readFileSync(path.join(profiles, name), 'utf8')])).toEqual([['drag-1.profraw', 'one'], ['drag-2.profraw', 'two']]);
    } finally {
      end();
    }
  });

  it('builds one part at a time, and does not wait for a process that is gone', async () => {
    const folder = newFolder();
    // No system gives a process this number.
    fs.writeFileSync(path.join(folder, 'build.lock'), '4194999');
    const order: string[] = [];
    const work = (name: string) => alone('build', async () => {
      order.push(`${name} begins`);
      await new Promise((done) => { setTimeout(done, 20); });
      order.push(`${name} ends`);
    }, { folder, pause: 5 });
    await Promise.all([work('one'), work('two')]);
    expect(order[1]).toBe(order[0].replace('begins', 'ends'));
    expect(order[3]).toBe(order[2].replace('begins', 'ends'));
    expect(fs.readdirSync(folder)).toEqual([]);
  });
});
