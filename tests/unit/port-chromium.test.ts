import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { SYSTEMS, archiveIn, crateVersion, fitsCrate, newestOf, pinOf, readArguments, readPin, unpack } from '../../scripts/port-chromium.mjs';
import { FILES, mediaArguments } from '../../scripts/port-chromium/media.mjs';
import { outputsOf, readChecks } from '../../scripts/port-box/chromium.mjs';

const lock = fs.readFileSync(path.join(__dirname, '..', '..', 'Cargo.lock'), 'utf8');

describe('the version we use', () => {
  it('fits the crate that Cargo.lock names, with a checksum for each system of a package', () => {
    const { version, archives } = readPin();
    expect(fitsCrate(version, crateVersion(lock))).toBe(true);
    expect(Object.keys(archives)).toEqual(Object.keys(SYSTEMS));
    for (const [system, { name, sha1 }] of Object.entries(archives) as [keyof typeof SYSTEMS, { name: string; sha1: string }][]) {
      expect(name).toContain(`cef_binary_${version}_${SYSTEMS[system]}_minimal.tar.`);
      expect(sha1).toMatch(/^[0-9a-f]{40}$/);
    }
  });
});

describe('another version', () => {
  const entry = (version: string, channel = 'stable') => ({
    cef_version: version, channel, files: [{ type: 'standard', name: 'other', sha1: 'no' }, { type: 'minimal', name: `cef_binary_${version}`, sha1: 'yes' }],
  });
  const index = (versions: object[], last = versions) => Object.fromEntries(Object.values(SYSTEMS).map((system, at) => [system, { versions: at === 3 ? last : versions }]));
  const all = [entry('156.0.9+a'), entry('160.1.0+b', 'beta'), entry('156.0.36+c'), entry('158.0.7+d')];

  it('is taken from the index with the smallest archive of each system', () => {
    const { version, archives } = pinOf(index(all), '156.0.36', '156.0.31');
    expect(version).toBe('156.0.36+c');
    expect(archives.macos_x86_64).toEqual({ name: 'cef_binary_156.0.36+c', sha1: 'yes' });
  });

  it('is refused when it is a beta, is missing for a system, or is of another line or older than the crate', () => {
    expect(() => pinOf(index(all), '160.1.0', '160.0.1')).toThrow('no stable 160.1.0');
    expect(() => pinOf(index(all, [entry('156.0.9+a')]), '156.0.36', '156.0.31')).toThrow('macosx64');
    for (const wanted of ['158.0.7', '156.0.9']) expect(() => pinOf(index(all), wanted, '156.0.31')).toThrow('does not fit the crate');
  });

  it('is offered once for each line, by its number and not by its letters', () => {
    expect(newestOf(index(all))).toEqual(['158.0.7+d', '156.0.36+c']);
    expect(newestOf(index(all, [entry('156.0.9+a')]))).toEqual(['156.0.9+a']);
  });
});

describe('an archive', () => {
  let folder: string;
  const name = 'cef_binary_156.0.35+gabc+chromium-156.0.1.2_linux64_minimal.tar.gz';
  beforeEach(() => { folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-chromium-')); });
  afterEach(() => { fs.rmSync(folder, { recursive: true, force: true }); });

  const sha1 = (text: string) => createHash('sha1').update(text).digest('hex');
  const gives = (text: string) => async (_name: string, file: string) => { fs.writeFileSync(file, text); };

  it('is fetched once, and one with another checksum stops and leaves nothing to take later', async () => {
    const pinned = { name, sha1: sha1('right') };
    await expect(archiveIn(folder, pinned, gives('wrong'))).rejects.toThrow('chromium.json says');
    expect(fs.readdirSync(folder)).toEqual([]);
    const file = await archiveIn(folder, pinned, gives('right'));
    expect(await archiveIn(folder, pinned, gives('never asked'))).toBe(file);
    fs.writeFileSync(file, 'changed later');
    await expect(archiveIn(folder, pinned, gives('right'))).rejects.toThrow('another checksum');
  });

  it('leaves no half when the download breaks off', async () => {
    const breaksOff = async (_name: string, file: string) => { fs.writeFileSync(file, 'ri'); throw new Error('the line is gone'); };
    await expect(archiveIn(folder, { name, sha1: sha1('right') }, breaksOff)).rejects.toThrow('the line is gone');
    expect(fs.readdirSync(folder)).toEqual([]);
  });

  it.each([['Linux', true], ['macOS, which has no Resources', false]])('is unpacked as the crate wants it for %s', (_system, hasResources) => {
    const whole = path.join(folder, 'whole');
    fs.mkdirSync(path.join(whole, 'Release', 'inner'), { recursive: true });
    fs.writeFileSync(path.join(whole, 'Release', 'inner', 'library'), 'new');
    fs.writeFileSync(path.join(whole, 'CREDITS.html'), 'thanks');
    if (hasResources) {
      fs.mkdirSync(path.join(whole, 'Resources'));
      fs.writeFileSync(path.join(whole, 'Resources', 'icudtl.dat'), 'data');
    }
    expect(spawnSync('tar', ['-czf', name, 'whole'], { cwd: folder }).status).toBe(0);
    const target = path.join(folder, 'cef', '156.0.31', 'cef_linux_x86_64');
    fs.mkdirSync(target, { recursive: true });
    fs.writeFileSync(path.join(target, 'of-the-last-version'), '');
    unpack(path.join(folder, name), { sha1: 'abc' }, target, '156.0.31');
    expect(fs.readdirSync(target).sort()).toEqual(['CREDITS.html', 'archive.json', ...(hasResources ? ['icudtl.dat'] : []), 'inner']);
    expect(fs.readFileSync(path.join(target, 'inner', 'library'), 'utf8')).toBe('new');
    // The crate refuses files newer than itself, so its own version stands first.
    expect(JSON.parse(fs.readFileSync(path.join(target, 'archive.json'), 'utf8'))).toEqual({
      type: 'minimal', name: 'cef_binary_156.0.31+files-of-156.0.35+chromium-156.0.1.2_linux64_minimal.tar.gz', sha1: 'abc',
    });
  });
});

describe('the command line', () => {
  it('takes systems and folders', () => {
    expect(readArguments(['get', 'macos_aarch64', '--to', 'here'])).toMatchObject({ systems: ['macos_aarch64'], to: 'here', from: undefined });
    expect(readArguments(['pin', '156.0.36'])).toEqual({ command: 'pin', version: '156.0.36' });
  });

  it.each([[[]], [['build']], [['pin']], [['pin', '156']], [['get', 'windows_x86_64']], [['get', 'constructor']], [['get', '--to']], [['get', '--to', '--from']]])('refuses %j', (words: string[]) => {
    expect(() => readArguments(words)).toThrow('port-chromium: use');
  });

  it('plays only checks it knows', () => {
    expect(readChecks([])).toContain('soak');
    expect(readChecks(['media'])).toEqual(['media']);
    for (const words of [['media; true'], ['electron', 'media']]) expect(() => readChecks(words)).toThrow('no check');
  });

  it('keeps the answers of the pane when Electron plays the same files', () => {
    expect(outputsOf(['electron'])).toEqual(['results.txt', 'electron.txt', 'seen-electron']);
    expect(outputsOf(['lint', 'media'])).toEqual(['results.txt', 'lint.txt', 'media.txt', 'seen']);
  });
});

describe('the files that are played', () => {
  it('have a sound each, and a picture where the ending says so', () => {
    for (const name of Object.keys(FILES)) {
      const words = mediaArguments(name, 'there');
      expect(words).toContain('[a]');
      expect(words.includes('[v]')).toBe(/\.(mp4|mov|webm|ogv)$/.test(name));
      expect(words.at(-1)).toBe('there');
    }
  });
});
