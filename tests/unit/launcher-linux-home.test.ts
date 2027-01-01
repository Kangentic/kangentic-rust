/**
 * `npx kangentic` on a Linux computer whose app updates itself in the home folder: it asks for no password for a release
 * that the app installs alone, does not undo those updates from npx's cache, and still goes back to an older version.
 *
 * The app is in Rust. Which version opens is one table of cases that both play:
 * crates/main/updates/src/home/entry/launcher-cases.json.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import cases from '../../crates/main/updates/src/home/entry/launcher-cases.json';

interface PackageIdentity { executable: string; version: string; modifiedMs: number }
interface Case {
  name: string;
  record: { base?: Partial<PackageIdentity>; versions?: Record<string, object>; [member: string]: unknown };
  gone?: string[];
  isDiscarded?: boolean;
  opens: string;
}
interface Launcher {
  MINIMUM_GLIBC: string;
  isUnsupportedGlibc(platform: string, glibcVersion: string | null): boolean;
  readGlibcVersion(): string | null;
  compareVersions(left: string, right: string): number;
  getHomeVersionsRoot(): string;
  leaveDiscardNote(): boolean;
  planLinuxLaunch(versions: { launcherVersion: string; baseVersion: string; newestVersion: string; isStuck: boolean; lastLauncherVersion: string | null }): string;
  readLinuxBase(installPath: string): PackageIdentity | null;
  readLinuxVersions(base: PackageIdentity): { newestVersion: string; isStuck: boolean };
}
const launcherFile = new URL('../../packages/launcher/bin/kangentic.js', import.meta.url);
const launcher = createRequire(import.meta.url)('../../packages/launcher/bin/kangentic.js') as Launcher;

const originalDataHome = process.env.XDG_DATA_HOME;
let sandbox: string;
let root: string;
const note = (): string => path.join(root, 'discard');

beforeEach(() => {
  sandbox = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'kangentic-launcher-home-')));
  process.env.XDG_DATA_HOME = sandbox;
  root = path.join(sandbox, 'kangentic', 'versions');
});

afterEach(() => {
  vi.restoreAllMocks();
  if (originalDataHome === undefined) delete process.env.XDG_DATA_HOME;
  else process.env.XDG_DATA_HOME = originalDataHome;
  fs.rmSync(sandbox, { recursive: true, force: true });
});

/** A package on disk, with or without the file that says it can start versions from the home folder. */
function installPackage(manifest: unknown): string {
  const folder = path.join(sandbox, 'usr', 'lib', 'App');
  fs.mkdirSync(path.join(folder, 'resources'), { recursive: true });
  if (manifest !== null) fs.writeFileSync(path.join(folder, 'resources', 'linux-base.json'), JSON.stringify(manifest));
  fs.writeFileSync(path.join(folder, 'kangentic'), '');
  return path.join(folder, 'kangentic');
}

/** The package, as the record of the app names it. */
function installed(version = '1.0.0'): PackageIdentity {
  const base = launcher.readLinuxBase(installPackage({ version, revision: 2 }));
  if (!base) throw new Error('no package');
  return base;
}

/** What the app keeps of its versions, with their folders. */
function record(base: PackageIdentity, state: Case['record'], gone: string[] = []): void {
  fs.mkdirSync(root, { recursive: true });
  fs.writeFileSync(path.join(root, 'state.json'), JSON.stringify({ ...state, base: { ...base, ...state.base } }));
  for (const version of Object.keys(state.versions ?? {})) {
    if (!gone.includes(version)) fs.mkdirSync(path.join(root, version));
  }
}

describe('planLinuxLaunch', () => {
  it.each([
    ['the version that is there', '1.0.0', '1.0.0', '1.0.0', null, 'open'],
    ['a newer release, which the app installs itself', '1.2.0', '1.0.0', '1.1.0', '1.0.0', 'open'],
    ['an old launcher from npx\'s cache, after the app updated itself', '1.0.0', '1.0.0', '1.2.0', '1.0.0', 'open'],
    ['back to the version of the package', '1.0.0', '1.0.0', '1.2.0', '1.2.0', 'drop-updates'],
    ['back to before the package', '0.9.0', '1.0.0', '1.2.0', '1.2.0', 'install'],
    ['back to a version between the two', '1.1.0', '1.0.0', '1.2.0', '1.2.0', 'install'],
  ])('%s', (_name, launcherVersion, baseVersion, newestVersion, lastLauncherVersion, plan) => {
    expect(launcher.planLinuxLaunch({ launcherVersion, baseVersion, newestVersion, lastLauncherVersion, isStuck: false })).toBe(plan);
  });

  // The way out that the docs give when an update cannot be installed. It has to install, not only open the app.
  it.each([
    ['the release the app gave up on', '1.2.0', null, 'install'],
    ['that release again, after this launcher only opened the app', '1.2.0', '1.2.0', 'install'],
    ['a later release', '1.3.0', '1.2.0', 'install'],
    ['the version that still runs', '1.1.0', '1.1.0', 'open'],
  ])('with an update that cannot run from the home folder: %s', (_name, launcherVersion, lastLauncherVersion, plan) => {
    expect(launcher.planLinuxLaunch({ launcherVersion, baseVersion: '1.0.0', newestVersion: '1.1.0', isStuck: true, lastLauncherVersion })).toBe(plan);
  });
});

describe('what the launcher shares with the app', () => {
  it.each(cases as Case[])('opens the version the package opens: $name', ({ record: state, gone, isDiscarded, opens }) => {
    const base = installed();
    record(base, state, gone);
    if (isDiscarded) fs.writeFileSync(note(), '');
    expect(launcher.readLinuxVersions(base).newestVersion).toBe(opens);
  });

  it('knows when only the package manager gets this computer further', () => {
    const base = installed();
    expect(launcher.readLinuxVersions(base)).toEqual({ newestVersion: '1.0.0', isStuck: false });
    record(base, { versions: { '1.1.0': {}, '1.2.0': { needsPackage: true } } });
    expect(launcher.readLinuxVersions(base)).toEqual({ newestVersion: '1.1.0', isStuck: true });
  });

  it('leaves the note the app looks for, and nothing where there are no versions', () => {
    expect(launcher.getHomeVersionsRoot()).toBe(root);
    expect(launcher.leaveDiscardNote()).toBe(true);
    expect(fs.existsSync(root)).toBe(false);
    fs.mkdirSync(root, { recursive: true });
    launcher.leaveDiscardNote();
    expect(fs.existsSync(note())).toBe(true);
  });

  it('says so, and does not throw, where the note cannot be written', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    fs.mkdirSync(note(), { recursive: true });
    expect(launcher.leaveDiscardNote()).toBe(false);
  });

  it.each([
    ['is from before updates in the home folder', null],
    ['has no version in its file', { revision: 2 }],
  ])('takes a package that %s as one without them', (_name, manifest) => {
    expect(launcher.readLinuxBase(installPackage(manifest))).toBeNull();
  });
});

describe('the oldest Linux', () => {
  it('is told apart by number, and nothing that cannot be read is refused', () => {
    for (const tooOld of ['2.31', '2.9', '1.99']) expect(launcher.isUnsupportedGlibc('linux', tooOld)).toBe(true);
    for (const known of [launcher.MINIMUM_GLIBC, '2.100', '3.0', null, '', 'unknown']) expect(launcher.isUnsupportedGlibc('linux', known)).toBe(false);
    for (const platform of ['darwin', 'win32']) expect(launcher.isUnsupportedGlibc(platform, '2.31')).toBe(false);
  });

  it('is read without a look at the network, which can block', () => {
    const report = process.report as NodeJS.ProcessReport & { excludeNetwork: boolean };
    const before = report.excludeNetwork;
    const answers = [(): object => ({ header: { glibcVersionRuntime: '2.31' } }), (): object => ({ header: {} }), (): object => { throw new Error('no report'); }];
    const seen: boolean[] = [];
    const read = answers.map((answer) => {
      report.excludeNetwork = false;
      vi.spyOn(report, 'getReport').mockImplementation(() => {
        seen.push(report.excludeNetwork);
        return answer() as ReturnType<typeof report.getReport>;
      });
      return launcher.readGlibcVersion();
    });
    report.excludeNetwork = before;
    expect(read).toEqual(['2.31', null, null]);
    expect(seen).toEqual([true, true, true]);
  });

  // `node scripts/port-box.mjs refuse` compares the launcher with what the built packages ask for.
  it.each(['packages/launcher/README.md', 'docs/user-guide/installation.md'])('is the one that %s names', (file) => {
    const text = fs.readFileSync(new URL(`../../${file}`, import.meta.url), 'utf-8');
    expect([...text.matchAll(/glibc (\d+\.\d+) or later/g)].map((match) => match[1])).toEqual([launcher.MINIMUM_GLIBC]);
  });
});

describe('a run of the launcher', () => {
  /**
   * The launcher's own main(), as node runs it on Linux. It is not exported, so the file is evaluated with its modules
   * stood in for: nothing is downloaded, installed or started, and every file it writes is in the sandbox.
   */
  async function run(argumentList: string[], packageVersion = '1.0.0', arrange: (base: PackageIdentity) => void = () => {}, glibc?: string): Promise<{ commands: string[]; downloads: number; launched: number; errors?: string[] }> {
    const base = installed(packageVersion);
    arrange(base);
    const inSandbox = (target: string): string => (target === '/usr/bin/kangentic' ? base.executable : target);
    const commands: string[] = [];
    let downloads = 0;
    const launch = vi.fn(() => ({ unref: vi.fn() }));
    const get = (_url: string, respond: (response: PassThrough) => void): { on: () => void } => {
      downloads += 1;
      const response = Object.assign(new PassThrough(), { statusCode: 200, headers: {} });
      response.end('the package');
      setImmediate(() => respond(response));
      return { on: () => {} };
    };
    const modules: Record<string, unknown> = {
      https: { get },
      http: { get },
      path,
      fs: {
        ...fs,
        existsSync: (target: string) => fs.existsSync(inSandbox(target)),
        realpathSync: (target: string) => fs.realpathSync(inSandbox(target)),
      },
      os: { ...os, homedir: () => sandbox },
      child_process: {
        spawn: launch,
        execFileSync: (command: string, commandArguments: string[]) => {
          if (command === 'sudo') commands.push(commandArguments.slice(0, 2).join(' '));
          // apt is there, rpm is not, and the app is not running.
          if (command === 'pgrep' || commandArguments[0] === 'rpm') throw new Error('not found');
        },
      },
      '../package.json': { version: '1.2.0' },
    };
    const launcherModule = { exports: {} };
    const load = Object.assign((name: string) => modules[name], { main: launcherModule });
    const errors: string[] = [];
    let hasExited = false;
    const fakeProcess = {
      platform: 'linux',
      arch: 'x64',
      argv: ['node', 'kangentic.js', ...argumentList],
      env: { XDG_DATA_HOME: sandbox, XDG_CONFIG_HOME: path.join(sandbox, 'config') },
      stdout: { write: () => true },
      report: glibc === undefined ? undefined : { getReport: () => ({ header: { glibcVersionRuntime: glibc } }) },
      // The first one throws, to stop main(). Its catch exits once more, and that one must not throw.
      exit: (code: number) => {
        if (glibc !== undefined && hasExited) return;
        hasExited = true;
        throw new Error(`the launcher exited with ${code}`);
      },
    };
    const source = fs.readFileSync(launcherFile, 'utf-8');
    new Function('require', 'module', 'process', 'console', source.replace(/^#!.*/, ''))(
      load, launcherModule, fakeProcess, { log: () => {}, warn: () => {}, error: (message: string) => { errors.push(message); } });
    // A launch ends the wait too, so a launcher that refuses nothing fails on what it did.
    await vi.waitFor(() => expect(launch.mock.calls.length > 0 || (glibc !== undefined && hasExited)).toBe(true));
    return { commands, downloads, launched: launch.mock.calls.length, ...(glibc === undefined ? {} : { errors }) };
  }

  it('opens the app, and installs nothing, for a release the app installs itself', async () => {
    expect(await run([])).toEqual({ commands: [], downloads: 0, launched: 1 });
  });

  it('leaves the note after an install', async () => {
    fs.mkdirSync(root, { recursive: true });
    expect(await run(['--force'])).toEqual({ commands: ['apt install'], downloads: 1, launched: 1 });
    expect(fs.existsSync(note())).toBe(true);
  });

  it('goes back to the version of the package with the note alone', async () => {
    const outcome = await run([], '1.2.0', (base) => record(base, { versions: { '1.3.0': { confirmed: true } } }));
    expect(outcome).toEqual({ commands: [], downloads: 0, launched: 1 });
    expect(fs.existsSync(note())).toBe(true);
  });

  it('installs the release the app gave up on, though this launcher ran before', async () => {
    const outcome = await run([], '1.0.0', (base) => {
      record(base, { versions: { '1.2.0': { failed: true } } });
      const marker = path.join(sandbox, 'config', 'kangentic', 'launcher', 'installed-version');
      fs.mkdirSync(path.dirname(marker), { recursive: true });
      fs.writeFileSync(marker, '1.2.0\n');
    });
    expect(outcome).toEqual({ commands: ['apt install'], downloads: 1, launched: 1 });
  });

  it.each([
    ['a plain run', []],
    ['--force', ['--force']],
  ])('refuses a system that is too old before it downloads, installs or opens anything: %s', async (_name, argumentList) => {
    const outcome = await run(argumentList, '1.0.0', () => {}, '2.31');
    expect(outcome).toMatchObject({ commands: [], downloads: 0, launched: 0 });
    expect(outcome.errors).toContain(`Kangentic requires Linux with glibc ${launcher.MINIMUM_GLIBC} or later. This system has 2.31.`);
  });

  it('opens on the oldest system it takes', async () => {
    expect(await run([], '1.0.0', () => {}, launcher.MINIMUM_GLIBC)).toMatchObject({ launched: 1, errors: [] });
  });

  it('orders versions as releases do', () => {
    const versions = ['0.9.9', '1.0.0-beta.2', '1.0.0-beta.10', '1.0.0', '1.2.0', '1.10.0'];
    versions.forEach((left, leftIndex) => versions.forEach((right, rightIndex) => {
      expect(Math.sign(launcher.compareVersions(left, right)), `${left} against ${right}`).toBe(Math.sign(leftIndex - rightIndex));
    }));
  });
});
