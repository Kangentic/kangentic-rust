/**
 * The scripts that let an installed app of Electron update to the Rust app: the files and feeds of a release, the old app under the names of
 * the port, and the version that a trial needs. The feeds are read here by the library that 0.74.0 reads them with.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { inflateSync } from 'node:zlib';
import { load } from 'js-yaml';
import { describe, expect, it } from 'vitest';
import { environmentOf, FEED_PORT, FIXED_NAMES, namesOfThePort, OLD_VERSION, packagesIn, settingsOf, withNames } from '../../scripts/port-old-app.mjs';
import { feedText, makeReleaseFiles, releaseFile } from '../../scripts/port-release-files.mjs';
import { areaOf, KINDS, pngOf, readStart, shareOfChange, startTables } from '../../scripts/port-moves/start-pictures.mjs';
import { versionAfter, withVersion } from '../../scripts/port-version.mjs';

const ROOT = path.resolve(__dirname, '..', '..');
const { parseUpdateInfo, resolveFiles } = createRequire(__filename)('electron-updater/out/providers/Provider') as {
  parseUpdateInfo: (text: string, name: string, address: URL) => Record<string, unknown>;
  resolveFiles: (info: unknown, base: URL) => { url: URL; info: { sha512: string; size: number } }[];
};
const RELEASED = { product: 'Kangentic', command: 'kangentic' };
const ADDRESS = new URL('https://example.invalid/download/');
const read = (text: string) => parseUpdateInfo(text, 'latest.yml', ADDRESS);

function withPackages<T>(names: string[], check: (from: string, to: string) => T): T {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-moves-'));
  try {
    const from = path.join(folder, 'from');
    fs.mkdirSync(from);
    for (const name of names) fs.writeFileSync(path.join(from, name), `the bytes of ${name}`);
    return check(from, path.join(folder, 'to'));
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

describe('the files of a release', () => {
  it.each([
    ['Kangentic_0.75.0_x64-setup.exe', 'Kangentic-Setup-0.75.0.exe', 'latest.yml'],
    ['Kangentic_0.75.0_amd64.deb', 'kangentic_0.75.0_amd64.deb', 'latest-linux.yml'],
    ['Kangentic_0.75.0_arm64.deb', 'kangentic_0.75.0_arm64.deb', 'latest-linux-arm64.yml'],
    ['Kangentic-0.75.0-1.x86_64.rpm', 'kangentic-0.75.0-1.x86_64.rpm', 'latest-linux.yml'],
    ['Kangentic-0.75.0-1.aarch64.rpm', 'kangentic-0.75.0-1.aarch64.rpm', 'latest-linux-arm64.yml'],
    ['Kangentic_0.75.0_aarch64.zip', 'Kangentic-0.75.0-arm64-mac.zip', 'latest-mac.yml'],
    ['Kangentic_0.75.0_x64.zip', 'Kangentic-0.75.0-x64-mac.zip', 'latest-mac.yml'],
    ['Kangentic_0.75.0_aarch64.dmg', 'Kangentic-0.75.0-arm64.dmg', undefined],
    ['Kangentic_0.75.0_x64.dmg', 'Kangentic-0.75.0-x64.dmg', undefined],
    ['kangentic-host-0.75.0-linux-x64.tar.gz', 'kangentic-host-0.75.0-linux-x64.tar.gz', undefined],
  ])('%s is given out as %s', (built, name, feed) => {
    expect(releaseFile(built, RELEASED)).toEqual({ version: '0.75.0', name, feed });
  });

  it('are none of another app, and none that nobody installs', () => {
    for (const name of ['KangenticPort_0.75.0_amd64.deb', 'latest.yml', 'commit.txt', 'Kangentic_0.75.0_amd64.deb.txt']) expect(releaseFile(name, RELEASED), name).toBeUndefined();
  });

  it('have feeds that 0.74.0 reads, with the sum of each file', () => {
    withPackages(['Kangentic_0.75.0_amd64.deb', 'Kangentic-0.75.0-1.x86_64.rpm', 'Kangentic_0.75.0_aarch64.zip', 'Kangentic_0.75.0_x64.zip', 'commit.txt'], (from, to) => {
      const { version, files } = makeReleaseFiles({ from, to, notes: 'A "new" app:\n- fast', date: '2026-12-30T00:00:00.000Z' });
      expect(version).toBe('0.75.0');
      expect(files).toEqual(['Kangentic-0.75.0-arm64-mac.zip', 'Kangentic-0.75.0-x64-mac.zip', 'kangentic-0.75.0-1.x86_64.rpm', 'kangentic_0.75.0_amd64.deb', 'latest-linux.yml', 'latest-mac.yml']);
      const linux = read(fs.readFileSync(path.join(to, 'latest-linux.yml'), 'utf8'));
      expect(linux).toMatchObject({ version: '0.75.0', releaseNotes: 'A "new" app:\n- fast', releaseDate: '2026-12-30T00:00:00.000Z' });
      expect(linux).not.toHaveProperty('minimumSystemVersion');
      const listed = resolveFiles(linux, ADDRESS);
      expect(listed.map(({ url }) => path.posix.basename(url.pathname)).sort()).toEqual(['kangentic-0.75.0-1.x86_64.rpm', 'kangentic_0.75.0_amd64.deb']);
      for (const { url, info } of listed) {
        const bytes = fs.readFileSync(path.join(to, path.posix.basename(url.pathname)));
        expect(info).toMatchObject({ size: bytes.length, sha512: createHash('sha512').update(bytes).digest('base64') });
      }
      // One feed has both processors, and the system's own number for macOS 13.
      const mac = read(fs.readFileSync(path.join(to, 'latest-mac.yml'), 'utf8'));
      expect(mac.minimumSystemVersion).toBe('22.0.0');
      expect(resolveFiles(mac, ADDRESS)).toHaveLength(2);
    });
  });

  it('are not made of two versions, of two apps or of nothing', () => {
    const making = (names: string[]) => () => withPackages(names, (from, to) => makeReleaseFiles({ from, to }));
    expect(making(['Kangentic_0.75.0_amd64.deb', 'Kangentic-0.75.1-1.x86_64.rpm'])).toThrow('2 versions');
    expect(making(['Kangentic_0.75.0_amd64.deb', 'KangenticPort-0.75.0-1.x86_64.rpm'])).toThrow('names of 2 apps');
    expect(making(['commit.txt'])).toThrow('names of 0 apps');
  });

  it('keep a version that looks like a number as it is written', () => {
    const feed = feedText({ version: '1.10.0', files: [{ name: 'a', sha512: 'b', size: 1 }], date: '2026-12-30T00:00:00.000Z' });
    expect(read(feed).version).toBe('1.10.0');
  });
});

describe('the old app under the names of the port', () => {
  const released = load(fs.readFileSync(path.join(ROOT, 'electron-builder.yml'), 'utf8')) as Record<string, unknown>;

  it('has no name of the released app, and asks this computer alone for updates', () => {
    const settings = settingsOf(released, namesOfThePort());
    expect(settings).toMatchObject({
      appId: 'com.kangentic.port', productName: 'KangenticPort',
      extraMetadata: { name: 'kangentic-port', productName: 'KangenticPort' },
      publish: { provider: 'generic', url: `http://127.0.0.1:${FEED_PORT}/` },
    });
    // All else is the released app's, or the trial would show another one.
    const { appId: _id, productName: _name, extraMetadata: _more, directories: _folders, publish: _publish, ...rest } = released;
    expect(settings).toMatchObject(rest);
  });

  it('is not built with the names of the released app', () => {
    expect(() => settingsOf(released, { product: 'Kangentic', app_id: 'com.kangentic.app', command: 'kangentic' })).toThrow('appId and productName');
  });

  it('looks for the folders of the port, and is not built when its code has another name or has one twice', () => {
    const names = namesOfThePort();
    for (const fixed of FIXED_NAMES) {
      const code = `const place = ${fixed.pattern};\n`;
      const named = withNames(code, fixed, names);
      expect(named).toBe(`const place = ${fixed.named(names)};\n`);
      expect(named).not.toMatch(/Kangentic\b|'kangentic'/);
      // The released app's names give back what was there.
      expect(withNames(code, fixed, { product: 'Kangentic', command: 'kangentic' })).toBe(code);
      for (const [other, count] of [['const place = elsewhere;', 0], [code + code, 2]] as const) expect(() => withNames(other, fixed, names)).toThrow(`${count} times`);
    }
    expect(new Set(FIXED_NAMES.map(({ file }) => file)).size).toBe(3);
  });

  it('comes from the source of the version that the scripts name', () => {
    const workflow = fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'rust-installers.yml'), 'utf8');
    const [, version] = /repository: Kangentic\/kangentic\n\s+ref: [0-9a-f]{40} # v(\S+)$/m.exec(workflow.replaceAll('\r\n', '\n')) ?? [];
    expect(version).toBe(OLD_VERSION);
    expect(workflow).toContain(`App ${OLD_VERSION} under our names`);
  });

  it('is there only when an installer is, and not when a feed is alone', () => {
    expect(packagesIn(['builder-debug.yml', 'latest.yml', 'Setup.exe', 'win-unpacked'])).toEqual(['latest.yml', 'Setup.exe']);
    for (const names of [[], ['latest.yml', 'builder-debug.yml']]) expect(() => packagesIn(names)).toThrow('no installer');
  });

  it('is built without anything that signs, uploads or reports', () => {
    const given = { PATH: '/bin', CSC_LINK: 'a', APPLE_ID: 'a', AZURE_SIGNING_ENDPOINT: 'a', GH_TOKEN: 'a', KANGENTIC_SENTRY_TOKEN: 'a' };
    expect(environmentOf(given)).toEqual({ PATH: '/bin', CSC_IDENTITY_AUTO_DISCOVERY: 'false' });
  });
});

describe('the version of a trial', () => {
  const files = { manifest: fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8'), lock: fs.readFileSync(path.join(ROOT, 'Cargo.lock'), 'utf8') };

  it('is the next one, and is in both files', () => {
    const next = versionAfter(files.manifest);
    const { before, count, manifest, lock } = withVersion(files, next);
    expect(next).not.toBe(before);
    expect(versionAfter(manifest)).not.toBe(next);
    // Each crate of ours, and no package from outside.
    const sources = (text: string) => text.match(/^source = /gm)?.length;
    expect(sources(lock)).toBe(sources(files.lock));
    const lines = files.lock.split('\n');
    const changed = lock.split('\n').filter((line, at) => line !== lines[at]);
    expect(changed).toHaveLength(count);
    expect(new Set(changed.map((line) => line.trim()))).toEqual(new Set([`version = "${next}"`]));
    expect(count).toBeGreaterThan(100);
  });

  it('is newer than the app of Electron too, by each part of the number', () => {
    const of = (version: string) => `[workspace.package]\nversion = "${version}"\n`;
    expect(versionAfter(of('0.74.0'), '0.77.0')).toBe('0.77.1');
    expect(versionAfter(of('0.77.3'), '0.77.0')).toBe('0.77.4');
    expect(versionAfter(of('0.80.0'), '0.77.9')).toBe('0.80.1');
    expect(versionAfter(of('1.0.0'), '0.77.0')).toBe('1.0.1');
  });

  it('is refused when it is none', () => {
    expect(() => withVersion(files, 'newest')).toThrow('not a version');
    expect(() => withVersion({ ...files, manifest: '' }, '0.75.0')).toThrow('no version of the workspace');
  });
});

describe('the clock of a start', () => {
  const [WIDTH, HEIGHT] = [40, 30];
  const all = { left: 0, top: 0, right: WIDTH, bottom: HEIGHT };
  /** A picture of one shade, with some of its first pixels in another. */
  const picture = (shade: number, others = 0, other = 255) => {
    const pixels = Buffer.alloc(WIDTH * HEIGHT * 4, shade);
    pixels.fill(other, 0, others * 4);
    return pixels;
  };
  const DESK = picture(120);
  const EMPTY_WINDOW = picture(20);
  const BOARD = picture(20, 400);

  it('takes the first picture that is nearly the last one, and the window before it', () => {
    // The last one has a number more than the board had, 5 pixels of 1200.
    const frames = [[0, DESK], [200, picture(120, 100)], [300, EMPTY_WINDOW], [900, picture(20, 380)], [950, BOARD], [4000, picture(20, 405)]]
      .map(([at, pixels]) => ({ at: at as number, pixels: pixels as Buffer }));
    const { window, board, course } = readStart(frames, WIDTH, all);
    expect([frames[window].at, frames[board].at]).toEqual([300, 950]);
    expect(course.map(({ at }) => at)).toEqual([0, 200, 300, 900, 950]);
  });

  it('names the picture in which the screen went back, and none when it did not', () => {
    const start = (...pictures: Buffer[]) => pictures.map((pixels, index) => ({ at: index * 50, pixels }));
    const nearer = picture(20, 200);
    expect(readStart(start(DESK, EMPTY_WINDOW, picture(255), EMPTY_WINDOW, BOARD), WIDTH, all).back).toBe(2);
    expect(readStart(start(DESK, EMPTY_WINDOW, nearer, BOARD), WIDTH, all).back).toBe(-1);
    // Before the window is there, it is the desk that changes.
    expect(readStart(start(DESK, picture(120, 400), DESK, EMPTY_WINDOW, BOARD), WIDTH, all).back).toBe(-1);
  });

  it('has no time for a start that changed nothing on the screen', () => {
    expect(() => readStart([{ at: 0, pixels: BOARD }, { at: 90, pixels: BOARD }], WIDTH, all)).toThrow('looked the same');
  });

  it('looks only at the place of the window, and takes nearly the same color for the same', () => {
    const area = areaOf({ x: 32, y: 8, width: 96, height: 96 }, { width: WIDTH, height: HEIGHT, step: 4 });
    expect(area).toEqual({ left: 10, top: 4, right: 30, bottom: 24 });
    // The first ten rows of the picture are 400 pixels, and six of them lie in the window.
    expect(shareOfChange(EMPTY_WINDOW, BOARD, WIDTH, area)).toBeCloseTo((6 * 20) / (20 * 20));
    expect(shareOfChange(EMPTY_WINDOW, picture(25), WIDTH, area)).toBe(0);
    expect(shareOfChange(EMPTY_WINDOW, picture(27), WIDTH, area)).toBe(1);
    // A window can be larger than the screen.
    expect(areaOf({ x: -40, y: -40, width: 900, height: 900 }, { width: WIDTH, height: HEIGHT, step: 4 })).toEqual(all);
  });

  it('keeps a picture as a PNG with its colors in their order', () => {
    const bytes = pngOf({ width: 1, height: 1, pixels: Buffer.from([1, 2, 3, 0]) });
    expect(bytes.subarray(1, 4).toString('latin1')).toBe('PNG');
    const size = bytes.readUInt32BE(33);
    expect([...inflateSync(bytes.subarray(41, 41 + size))]).toEqual([0, 3, 2, 1]);
  });

  it('gives each computer one voice, and shows them all', () => {
    const computer = (program: string, ...boards: number[]) => ({ program, starts: boards.map((board) => ({ kind: 'cold', board, window: 100, megabytes: 1 })) });
    const rows = startTables([computer('port', 900, 1000, 5000), computer('port', 800), computer('old', 3000)]);
    const cold = KINDS.find(({ id }) => id === 'cold')!.name;
    expect(rows.find((row) => row.startsWith(`| ${cold}`))).toBe(`| ${cold} | **900** (800, 1000) | **3000** (3000) |`);
  });

  it('counts no start that failed or ended on another screen, and mixes no computer without the scanner with one that has it', () => {
    const start = (board: number, more = {}) => ({ kind: 'cold', board, window: 100, megabytes: 1, fromFirst: 0, ...more });
    const computers = [
      { program: 'port', scannerIs: 'on', starts: [start(900), start(5000, { fromFirst: 0.4 }), { kind: 'cold', failed: 'no window' }] },
      { program: 'port', scannerIs: 'off', starts: [start(700)] },
    ];
    const cold = KINDS.find(({ id }) => id === 'cold')!.name;
    const rows = startTables(computers);
    const boardOf = (scanner: string) => rows[rows.findIndex((row) => row.startsWith(`| The board shows, ms, scanner ${scanner} |`)) + 2 + KINDS.findIndex(({ id }) => id === 'cold')];
    expect(boardOf('on')).toBe(`| ${cold} | **900** (900) |  |`);
    expect(boardOf('off')).toBe(`| ${cold} | **700** (700) |  |`);
  });
});
