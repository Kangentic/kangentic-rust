/**
 * What the build of the web demo does with the disk (`demo/build-files.mts`), and the slow line it is measured over. A wrong folder that is emptied is somebody's
 * work, and a wrong place for the optimizer ends the build on another system.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { slowLine } from '../../demo/static-server.mjs';
import { dxToolsFolder, findOptimizer, optimizedName, refuseOtherFolder, writeBuild } from '../../demo/build-files.mts';

const PROGRAM = process.platform === 'win32' ? 'wasm-opt.exe' : 'wasm-opt';

let folder: string;
beforeEach(() => { folder = fs.mkdtempSync(path.join(os.tmpdir(), 'demo-build-')); });
afterEach(() => { fs.rmSync(folder, { recursive: true, force: true }); });

const put = (name: string, text = ''): void => {
  const file = path.join(folder, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};

describe('the optimizer that dx fetched', () => {
  it('is looked for where dx keeps it on each system', () => {
    const home = path.join('home', 'dev');
    expect(dxToolsFolder({}, 'win32', home)).toBe(path.join(home, '.dx', 'tools'));
    expect(dxToolsFolder({ XDG_DATA_HOME: 'data' }, 'darwin', home)).toBe(path.join(home, '.dx', 'tools'));
    expect(dxToolsFolder({}, 'linux', home)).toBe(path.join(home, '.local', 'share', '.dx', 'tools'));
    expect(dxToolsFolder({ XDG_DATA_HOME: 'data' }, 'linux', home)).toBe(path.join('data', '.dx', 'tools'));
    expect(dxToolsFolder({ DX_HOME: 'own', XDG_DATA_HOME: 'data' }, 'linux', home)).toBe(path.join('own', 'tools'));
  });

  it('is the newest one that is whole, and a missing one says how to get it', () => {
    expect(() => findOptimizer(path.join(folder, 'nothing'))).toThrow('screens --small');
    put(`binaryen-version_99/bin/${PROGRAM}`);
    put(`binaryen-version_123/bin/${PROGRAM}`);
    put('binaryen-version_124/README.md');
    expect(findOptimizer(folder)).toBe(path.join(folder, 'binaryen-version_123', 'bin', PROGRAM));
  });

  it('gives a program that is kept for the same optimizer with the same options alone', () => {
    const program = Buffer.from('program');
    const name = optimizedName(program, 'wasm-opt', ['-Oz']);
    expect(optimizedName(program, 'wasm-opt', ['-Oz'])).toBe(name);
    const others = [optimizedName(Buffer.from('other'), 'wasm-opt', ['-Oz']), optimizedName(program, 'newer', ['-Oz']), optimizedName(program, 'wasm-opt', ['-O4'])];
    expect(new Set([name, ...others]).size).toBe(4);
  });
});

describe('the folder of the build', () => {
  const files = [{ fileName: 'assets/app.js', source: 'new' }, { fileName: 'scenes.json', source: '{}' }];

  it('is left alone when it holds something else', () => {
    put('notes.txt', 'mine');
    expect(() => refuseOtherFolder(folder)).toThrow('left alone');
    expect(() => writeBuild(folder, files)).toThrow('left alone');
    expect(fs.readdirSync(folder)).toEqual(['notes.txt']);
  });

  it('takes the place of an earlier build, of an empty folder and of none', () => {
    put('scenes.json');
    put('assets/old.js');
    writeBuild(folder, files);
    expect(fs.readdirSync(path.join(folder, 'assets'))).toEqual(['app.js']);
    const fresh = path.join(folder, 'assets', 'fresh');
    writeBuild(fresh, files);
    expect(fs.readFileSync(path.join(fresh, 'assets', 'app.js'), 'utf8')).toBe('new');
    fs.mkdirSync(path.join(folder, 'empty'));
    expect(() => refuseOtherFolder(path.join(folder, 'empty'))).not.toThrow();
  });

  it('can be written again after a build that was cut off', () => {
    // A file in the place of a folder ends the writing in the middle.
    const broken = [{ fileName: 'assets', source: '' }, ...files];
    expect(() => writeBuild(path.join(folder, 'demo'), broken)).toThrow();
    writeBuild(path.join(folder, 'demo'), files);
    expect(fs.readdirSync(path.join(folder, 'demo')).sort()).toEqual(['assets', 'scenes.json']);
  });
});

describe('the slow line', () => {
  it('is as fast as it says, also for answers that share it', async () => {
    const send = slowLine({ megabitsPerSecond: 20, latencyMs: 0 });
    const answer = () => ({ destroyed: false, sent: 0, write(piece: Uint8Array) { this.sent += piece.length; }, end: () => undefined });
    const answers = [answer(), answer()];
    const start = performance.now();
    // 500 ms of the line for each of them.
    await Promise.all(answers.map((response) => send(response, Buffer.alloc(1_250_000))));
    const took = performance.now() - start;
    expect(answers.map(({ sent }) => sent)).toEqual([1_250_000, 1_250_000]);
    expect(took).toBeGreaterThan(980);
    // Each of its 50 pieces lost up to 16 ms before. What a busy computer adds is far less than that.
    expect(took).toBeLessThan(1_250);
  });
});
