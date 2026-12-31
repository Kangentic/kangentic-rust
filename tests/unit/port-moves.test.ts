/**
 * The scripts that let an installed 0.74.0 update to the Rust app: the files and feeds of a release, the old app under the names of
 * the port, and the version that a trial needs. The feeds are read here by the library that 0.74.0 reads them with.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { load } from 'js-yaml';
import { describe, expect, it } from 'vitest';
import { environmentOf, FEED_PORT, namesOfThePort, packagesIn, settingsOf } from '../../scripts/port-old-app.mjs';
import { feedText, makeReleaseFiles, releaseFile } from '../../scripts/port-release-files.mjs';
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

describe('0.74.0 under the names of the port', () => {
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

  it('is refused when it is none', () => {
    expect(() => withVersion(files, 'newest')).toThrow('not a version');
    expect(() => withVersion({ ...files, manifest: '' }, '0.75.0')).toThrow('no version of the workspace');
  });
});
