// What the updater does over a run of the app, since it installs only while the app is closed, while it opens, or at a click.
import fs from 'fs';
import { mock } from 'node:test';
import { quitByNoted, resetQuitBy } from '../../../../../src/main/quit-cause';
import {
  getUpdateStatus, homeUnpackReporter, initUpdater, quitAndInstallIfUpdatePending, releaseHistoryReporter, requestUpdateCheck, resetUpdaterStateForTests, stopUpdaterTimers,
  updateUpdaterWindow,
} from '../../../../../src/main/updater';
import { applyAutoUpdateSetting, setAutoUpdateSettingListener } from '../../../../../src/main/updater-setting';
import { readUpdateInstallRecord, patchUpdateInstallRecord, updateTriggerFor } from '../../../../../src/main/update-install-record';
import { holdImmediates, provideElectron, provideElectronUpdater, replaceFunctions } from '../record/electron';

interface Failure { name: string; message: string; code?: string | number; stack: string }

const failure = (message: string, code?: string | number, name = 'Error'): Failure => (
  { name, message, ...(code === undefined ? {} : { code }), stack: `${name}: ${message}\n    at recorded (app.js:1:1)` }
);
const thrown = ({ name, message, code, stack }: Failure): Error => {
  const error = Object.assign(new Error(message), code === undefined ? {} : { code });
  error.name = name;
  error.stack = stack;
  return error;
};
const described = (error: Error & { code?: unknown }): unknown[] => [error.name, error.message, error.code ?? null, error.stack?.includes('at recorded') ? error.stack : null];
// With the names in order, because the original's order is the one in which each was set last.
const sorted = (_name: string, value: unknown): unknown => (value && typeof value === 'object' && !Array.isArray(value) ? Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1))) : value);
const plain = (value: unknown): unknown => (value === undefined ? null : JSON.parse(JSON.stringify(value, sorted)));

/** The versions in the home folder: `left` are those for the package manager, and `isCopy` says that the app is one of the others. */
interface Home { isRpm?: boolean; isCopy?: boolean; unpacked?: string[]; left?: string[] }
interface Settings { version?: string; unpackaged?: boolean; noDeps?: boolean; autoUpdate?: boolean; files?: Record<string, string>; /** The user may not write the folder the app is in. */ locked?: boolean; home?: Home }
type Step = [action: string, value?: unknown];
type Settling = { resolve: (value?: unknown) => void; reject: (error: Error) => void };

const NOW = '2026-08-01T10:00:00.000Z';

async function updater(settings: Settings, steps: Step[]): Promise<unknown[]> {
  const isWindows = process.platform === 'win32';
  const handlers = new Map<string, (event: unknown, ...values: unknown[]) => unknown>();
  const listeners = new Map<string, (value?: unknown) => void>();
  const pending: Record<string, Settling[]> = { check: [], download: [], program: [], unpack: [] };
  let calls: unknown[] = [];
  let sent: unknown[] = [];
  let tracked: unknown[] = [];
  let reports: unknown[] = [];
  let answers: unknown[] = [];
  let web: unknown = { status: 500 };
  let isEnding = false;
  let onQuit: ((event: unknown, exitCode: number) => void) | null = null;
  let working = 0;
  let isEnabled = settings.autoUpdate !== false;
  let onChange: (() => void) | null = null;
  const waits = (kind: string, call: unknown): Promise<unknown> => {
    calls.push(call);
    return new Promise((resolve, reject) => { pending[kind].push({ resolve, reject }); });
  };
  const engine = {
    autoInstallOnAppQuit: true, autoDownload: true, disableDifferentialDownload: false, logger: null,
    on: (name: string, listener: (value?: unknown) => void) => { listeners.set(name, listener); },
    checkForUpdates: () => waits('check', 'check'),
    downloadUpdate: () => waits('download', 'download'),
    // From a version in the home folder the app asks by itself to be opened again, and there is one such request below.
    quitAndInstall: (...values: unknown[]) => { calls.push(['install', home?.isCopy && onInstallQuit ? [true, true] : values]); },
  };
  const { home } = settings;
  const unpacked = new Set(home?.unpacked);
  const left = new Set(home?.left);
  const isInstalled = (version: string): boolean => unpacked.has(version) && !left.has(version);
  let unpacking = '';
  let onInstallQuit: (() => void) | null = null;
  // `new` gives back the object that a constructor returns.
  const picked = (kind: string) => function () { calls.push(['package', kind]); return engine; };
  provideElectronUpdater({ autoUpdater: engine, DebUpdater: picked('deb'), RpmUpdater: picked('rpm') });
  provideElectron({
    app: { isPackaged: !settings.unpackaged, getVersion: () => settings.version ?? '0.74.0', getPath: () => process.execPath, on: (_name: string, listener: typeof onQuit) => { onQuit = listener; }, relaunch: () => { calls.push('start-again'); }, quit: () => {} },
    ipcMain: { handle: (channel: string, handler: (event: unknown, ...values: unknown[]) => unknown) => { handlers.set(channel, handler); } },
    autoUpdater: { on: (_name: string, listener: () => void) => { listeners.set('unpacked', listener); }, once: (_name: string, listener: () => void) => { onInstallQuit = listener; } },
    net: {
      fetch: async (url: string, options: { headers: Record<string, string> }) => {
        calls.push(['fetch', url, Object.entries(options.headers)]);
        const { status, json, fails } = web as { status?: number; json?: unknown; fails?: Failure };
        if (fails) throw thrown(fails);
        return { ok: status === undefined, status, json: async () => json };
      },
    },
  });
  const restore = replaceFunctions({
    trackEvent: (name: string, props: unknown) => { tracked.push([name, props]); },
    reportHandledError: (error: Error, tags: unknown, _contexts: unknown, fingerprint?: string[], level?: string) => { reports.push([described(error), plain(tags), fingerprint ?? null, level === 'warning' ? level : null]); return true; },
    patchUpdateInstallRecord: (change: unknown) => { calls.push(['record', plain(change)]); return true; },
    isShuttingDown: () => isEnding,
    ...(home && {
      getHomeInstall: () => ({ base: { packageType: home.isRpm ? 'rpm' : 'deb', executable: '/usr/lib/App/app' } }),
      canInstallAtHome: (version: string) => !left.has(version),
      hasVersionForPackageManager: () => left.size > 0,
      isInstalledAtHome: isInstalled,
      installAtHome: (version: string, deb: string) => { unpacking = version; return waits('unpack', ['unpack', version, deb]); },
      leaveToPackageManager: (version: string) => { calls.push(['leave', version]); left.add(version); },
      noteAutoUpdateChoice: (enabled: boolean) => { calls.push(['auto-update', enabled]); },
      relaunchOptions: () => (home.isCopy ? { execPath: '/usr/lib/App/app' } : undefined),
      selectVersion: (version: string) => { calls.push(['select', version]); },
    }),
    execFileAsync: (file: string, args: string[], options: { timeout: number }) => waits('program', ['run', file, args, options.timeout]),
  });
  const window = (name: string): { destroyed: boolean } => {
    const made = { destroyed: false, isDestroyed: () => made.destroyed, webContents: { send: (channel: string, value: unknown) => { sent.push([name, channel, plain(value)]); } } };
    return made;
  };
  const first = window('first');
  const real = { resources: process.resourcesPath, executable: process.execPath };
  Object.defineProperty(process, 'resourcesPath', { value: isWindows ? 'C:\\App\\resources' : process.platform === 'darwin' ? '/Applications/App.app/Contents/Resources' : '/opt/App/resources', configurable: true });
  process.execPath = isWindows ? 'C:\\App\\App.exe' : process.platform === 'darwin' ? '/Applications/App.app/Contents/MacOS/App' : '/opt/App/app';
  const immediates = holdImmediates();
  const { access } = fs.promises;
  if (settings.locked) fs.promises.access = async () => { throw new Error('EACCES'); };
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: Date.parse(NOW) });
  const settle = async (): Promise<void> => { for (let turn = 0; turn < 40; turn += 1) await Promise.resolve(); };
  resetUpdaterStateForTests();
  setAutoUpdateSettingListener(null);
  releaseHistoryReporter.reset();
  homeUnpackReporter.reset();
  resetQuitBy();
  const answer = (value: unknown): void => { void Promise.resolve(value).then((ended) => { answers.push(plain(ended)); }); };
  const seen: unknown[] = [];
  try {
    for (const [action, value] of steps) {
      const ends = (kind: string): void => {
        const { resolve, reject } = pending[kind].shift() as Settling;
        if (value && (value as { fails?: unknown }).fails) {
          const { fails, ...more } = value as { fails: Failure };
          reject(Object.assign(thrown(fails), more));
        } else {
          if (kind === 'unpack' && value === 'ready') unpacked.add(unpacking);
          resolve(value);
        }
      };
      if (action === 'init') {
        initUpdater(first as never, settings.noDeps ? undefined : {
          isAutoUpdateEnabled: () => isEnabled,
          agents: { countWorking: () => working, subscribe: (listener) => { onChange = listener; return () => { onChange = null; }; } },
        });
      } else if (action === 'rebuild') updateUpdaterWindow(window('second') as never);
      else if (action === 'destroy') first.destroyed = true;
      else if (action === 'stop') stopUpdaterTimers();
      else if (action === 'ask') answer(handlers.get('updater:check')?.({}, value));
      else if (action === 'wake') answer(requestUpdateCheck('wake'));
      else if (action === 'install') answer(handlers.get('updater:install')?.({}));
      else if (action === 'cancel') answer(handlers.get('updater:cancelInstall')?.({}));
      else if (action === 'history') answer(handlers.get('updater:releaseHistory')?.({}));
      else if (action === 'pending') answer(quitAndInstallIfUpdatePending());
      else if (action === 'setting') { isEnabled = value as boolean; applyAutoUpdateSetting(isEnabled); }
      else if (action === 'web') web = value;
      else if (action === 'ending') isEnding = value as boolean;
      else if (action === 'quit') (onQuit as ((event: unknown, exitCode: number) => void) | null)?.({}, value as number);
      else if (action === 'working') { working = value as number; (onChange as (() => void) | null)?.(); }
      else if (action.endsWith('-ends')) ends(action.slice(0, -5));
      else if (action === 'error') listeners.get('error')?.(thrown(value as Failure));
      else if (action === 'pass') {
        let left = value as number;
        do {
          const part = Math.min(left, 5000);
          immediates.run();
          mock.timers.tick(part);
          immediates.run();
          left -= part;
          await settle();
        } while (left > 0);
      } else {
        const listener = listeners.get(action);
        if (!listener) throw new Error(`nothing listens to ${action}`);
        listener(value);
      }
      await settle();
      immediates.run();
      await settle();
      seen.push({
        calls, sent, tracked, reports, answers, status: plain(getUpdateStatus()), installsOnQuit: engine.autoInstallOnAppQuit, quitBy: quitByNoted(),
      });
      calls = [];
      sent = [];
      tracked = [];
      reports = [];
      answers = [];
    }
    return seen;
  } finally {
    resetUpdaterStateForTests();
    setAutoUpdateSettingListener(null);
    resetQuitBy();
    fs.promises.access = access;
    immediates.restore();
    mock.timers.reset();
    restore();
    Object.defineProperty(process, 'resourcesPath', { value: real.resources, configurable: true });
    process.execPath = real.executable;
  }
}

const URL_WITH_QUERY = 'https://assets.example.test/1/app.zip?sp=r&sig=fake%2Bvalue&jwt=a.b.c';
const FEED = 'Cannot parse releases feed: Error: Unable to find latest version on GitHub (https://example.com/releases/latest), please ensure a production release exists: HttpError: 504 \n"method: GET';
const SIGNATURE = 'Code signature at URL file:///Users/dev/Library/Caches/app.ShipIt/update.1VC5jWG/App.app/ did not pass validation: code failed to satisfy specified code requirement(s)';
const READ_ONLY = 'Cannot update while running on a read-only volume. The application is on a read-only volume.';
const NO_SPACE = 'ditto: /Users/dev/Library/Caches/app.ShipIt/update.4kPqZ2/App.app/Info.plist: No space left on device\nditto: Couldn\u2019t read pkzip signature.';
const NO_PACKAGE_MANAGER = 'Neither dpkg nor apt command found. Cannot install .deb package.';
const SUDO = 'Command sudo exited with code 1';
const EAGAIN = 'The operation couldn\u2019t be completed. Resource temporarily unavailable';
const authorization = (status: number | string): string => `The operation couldn\u2019t be completed. (OSStatus error ${status}.)`;
const download = (status: number, url = URL_WITH_QUERY): string => `Cannot download "${url}", status ${status}: Status text`;

const APP = { win32: 'C:/App/resources', darwin: '/Applications/App.app/Contents/Resources', linux: '/opt/App/resources' };
type System = keyof typeof APP;
const manifest = (system: System): Record<string, string> => ({ [`${APP[system]}/app-update.yml`]: 'provider: github' });

const HOUR = 60 * 60 * 1000;
const found = (version: string): Step => ['update-available', { version, releaseDate: '2026-07-30T00:00:00.000Z' }];
const landed = (version: string, file = '/cache/app.deb'): Step => ['update-downloaded', { version, releaseNotes: [{ version, note: `Notes of ${version}` }], releaseDate: '2026-07-30T00:00:00.000Z', downloadedFile: file }];
const error = (message: string, code?: string | number): Step => ['error', failure(message, code)];
const fails = (message = 'it failed', more: Record<string, unknown> = {}): unknown => ({ fails: failure(message), ...more });
/** From the start to an update that is there. */
const READY: Step[] = [['init'], ['pass', 5000], ['checking-for-update'], found('0.75.0'), ['check-ends'], landed('0.75.0'), ['download-ends']];
const releases = [{ tag_name: 'v0.74.0', published_at: '2026-07-01T00:00:00Z', body: 'Notes' }];

/** What each system does alike, told apart by a few answers. */
const STORIES: Array<[Settings, Step[]]> = [
  [{}, [['init'], ['pass', 4999], ['pass', 1], ['checking-for-update'], ['update-not-available'], ['check-ends'], ['pass', 15 * 60_000 - 1], ['pass', 1], ['checking-for-update'], ['update-not-available'], ['check-ends'], ['stop'], ['pass', HOUR]]],
  // Who asks, and how soon after another check.
  [{}, [['init'], ['ask'], ['ask', 'network'], ['wake'], ['checking-for-update'], ['check-ends'], ['wake'], ['ask', 'network'], ['ask', 'other'], ['check-ends'], ['pass', 59_999], ['ask', 'network'], ['check-ends'], ['pass', 60_000], ['wake'], ['check-ends']]],
  // Both tries fail. The error of the second is not counted.
  [{}, [['init'], ['ask'], ['checking-for-update'], error('boom'), ['check-ends', fails()], ['ask'], ['pass', 29_999], ['pass', 1], ['checking-for-update'], error('boom two'), ['check-ends', fails()], error('boom two')]],
  [{}, [['init'], ['ask'], ['check-ends', fails()], ['pass', 30_000], ['checking-for-update'], ['update-not-available'], ['check-ends'], ['ask'], ['checking-for-update'], ['check-ends', fails()], ['pass', 30_000], ['check-ends', fails()]]],
  // A download.
  [{}, [...READY, ['install'], ['pending']]],
  [{}, [['init'], ['ask'], ['checking-for-update'], found('0.75.0'), ['check-ends'], error('no', 'ECONNRESET'), ['download-ends', fails()], ['pass', 30_000], error('no two'), ['download-ends', fails()], ['install'], ['pending']]],
  [{}, [['init'], ['ask'], ['checking-for-update'], ['update-not-available'], ['check-ends'], found('0.75.0'), ['download-ends', fails()], ['pass', 30_000], ['download-ends', fails()]]],
  [{}, [...READY, ['ask'], ['checking-for-update'], found('0.75.0'), ['check-ends'], ['ask'], found('0.76.0'), ['check-ends'], ['download-ends', fails()], ['pass', 30_000], landed('0.76.0'), ['download-ends']]],
  // Waiting for the agents.
  [{}, [['init'], ['working', 2], ...READY.slice(1), ['install'], ['install'], ['working', 1], ['pass', 0], ['cancel'], ['cancel'], ['install'], ['ask'], found('0.76.0'), landed('0.76.0'), ['working', 0], ['pass', 0], ['pass', 3000], ['cancel']]],
  [{}, [['init'], ['working', 2], ...READY.slice(1), ['install'], error(READ_ONLY), ['working', 0], ['pass', 9000], ['install'], ['cancel'], landed('0.75.0'), found('0.75.0'), landed('0.76.0'), ['install']]],
  [{}, [['init'], ['working', 1], ...READY.slice(1), ['install'], ['stop'], ['working', 0], ['pass', 9000]]],
  // Nothing begins by itself. Turned off and on again, an update that came while it was on is still installed at the end.
  [{}, [...READY, ['pass', HOUR], ['setting', false], ['pending'], ['quit', 0], ['setting', true], ['quit', 1], ['quit', 0], ['pending']]],
  [{ noDeps: true }, [...READY, ['pass', 60_000], ['install'], ['pending']]],
  // Turned on while the update is on its way.
  [{ autoUpdate: false }, [['init'], ['pass', 5000], ['checking-for-update'], found('0.75.0'), ['setting', true], landed('0.75.0'), ['download-ends'], ['check-ends'], ['quit', 0]]],
  // An install that failed leaves the app open, and a quit later is the user's. A check that fails during the restart changes nothing.
  [{}, [...READY, ['install'], ['quit', 0], error('Command failed'), ['quit', 0]]],
  [{}, [...READY, ['install'], ['ending', true], error('Command failed'), ['quit', 0]]],
  // A disk with no room.
  [{}, [...READY, error(NO_SPACE), error(NO_SPACE), error('write failed', 'ENOSPC'), ['install'], ['ask'], found('0.75.0'), ['download-ends', fails()], ['check-ends'], ['ask'], found('0.75.0'), landed('0.75.0'), ['download-ends'], ['check-ends'], error(NO_SPACE), found('0.76.0'), landed('0.76.0')]],
  [{ autoUpdate: false }, [...READY, error(NO_SPACE), found('0.75.0'), landed('0.75.0'), error(NO_SPACE), error(READ_ONLY), found('0.75.0'), error(NO_SPACE)]],
  // Each kind of error.
  [{}, [['init'], error('one', 'ERR_ONE'), error('one', 'ERR_ONE'), error('two', 'ERR_ONE'), error('plain'), error('plain'), ['error', { ...failure('other place'), stack: 'Error: other place\n    at recorded (b.js:2:2)' }],
    error(download(403)), error(download(503)), error('Is it?', 'lower'), ['error', failure('typed', 'ERR_ONE', 'TypeError')], error('/home/dev/secret'), error(`${'long '.repeat(60)}`)]],
  [{}, [['init'], error(FEED), error('Command pkexec exited with code 126'), error(authorization(-60006), -60006), error(EAGAIN), error('No published versions on GitHub'), error(authorization(-60005), -60005), error(READ_ONLY), error(NO_PACKAGE_MANAGER)]],
  [{ version: '0.75.0-beta.1' }, [['init'], error('No published versions on GitHub')]],
  [{}, [['init'], error(SIGNATURE), error(SIGNATURE)]],
  // The versions.
  [{}, [['init'], ['history'], ['history'], ['web', { status: 403 }], ['history'], ['web', { status: 429 }], ['history'], ['web', { fails: failure('net::ERR_INTERNET_DISCONNECTED') }], ['history'], ['web', { fails: failure('odd', 'ERR_ODD') }], ['history'], ['web', { json: releases }], ['history'], ['history'], ...READY.slice(1), ['history'], ['history']]],
  // The window.
  [{}, [['init'], ['destroy'], ['ask'], ['checking-for-update'], ['rebuild'], ['update-not-available'], ['check-ends']]],
  // Nothing to update.
  [{ unpackaged: true }, [['init'], ['ask'], ['install'], ['cancel'], ['pending'], ['wake'], ['web', { json: releases }], ['history'], ['pass', HOUR]]],
  [{ files: {} }, [['init'], ['ask'], ['install'], ['cancel'], ['setting', false], ['setting', true], ['pass', HOUR]]],
  // The app quits before the second try of a check.
  [{}, [['init'], ['ask'], ['check-ends', fails()], ['stop'], ['pass', 60_000], ['check-ends']]],
  // The versions were known, and the next look for a newer one fails.
  [{}, [['init'], ['web', { json: releases }], ['history'], ...READY.slice(1), ['web', { status: 403 }], ['history'], ['history']]],
  // A later check does not take the reason off the page, and offers no restart.
  [{}, [...READY, error(READ_ONLY), ['ask'], ['checking-for-update'], ['update-not-available'], ['check-ends'], ['install']]],
  // Both downloads fail, and the check 15 minutes later downloads again.
  [{}, [...READY.slice(0, 5), ['download-ends', fails()], ['pass', 30_000], ['download-ends', fails()], ['pass', 15 * 60_000 - 30_000], ...READY.slice(2)]],
  // The setting is turned off while the download runs.
  [{}, [...READY.slice(0, 5), ['setting', false], ...READY.slice(5), ['pass', 60_000], ['pending'], ['quit', 0]]],
];

const MAC_ONLY: Array<[Settings, Step[]]> = [
  [{}, [...READY, error(NO_SPACE), ['unpacked'], ['install']]],
  [{}, [...READY, ['unpacked'], error(READ_ONLY), ['unpacked']]],
  [{}, [['init'], error(SIGNATURE), error(SIGNATURE), ['program-ends', { stdout: '', stderr: 'Signature=adhoc\n' }], error(SIGNATURE)]],
  [{}, [['init'], error(SIGNATURE), ['program-ends', { stdout: '', stderr: 'TeamIdentifier=AF8KY83RAF\n' }]]],
  [{}, [['init'], error(SIGNATURE), ['program-ends', fails('Command failed', { stderr: 'code object is not signed at all', code: 1 })]]],
  [{ files: { ...manifest('darwin'), '/elsewhere': '' } }, [['init']]],
  [{ locked: true }, [...READY, ['unpacked'], ['pass', 60_000], ['install']]],
  // The signature is refused while a restart is on offer, and a later check finds the same update.
  [{}, [...READY, error(SIGNATURE), ['program-ends', { stdout: '', stderr: 'Signature=adhoc\n' }], ['install'], ['ask'], ['checking-for-update'], found('0.75.0'), ['check-ends'], landed('0.75.0'), ['install']]],
];

const sudo = (code: number | string | null, more: Record<string, unknown> = {}): Step => ['program-ends', fails('Command failed: sudo -n true', { code, killed: false, ...more })];
const unpackFails = (message: string, more: Record<string, unknown> = {}, code?: string): Step => ['unpack-ends', { fails: failure(message, code), ...more }];
/** From the start to a deb that is being unpacked. */
const UNPACKING: Step[] = [['init'], ['ask'], ['checking-for-update'], found('0.75.0'), ['check-ends'], landed('0.75.0'), ['download-ends']];
const checkAgain = (version = '0.75.0'): Step[] => [['ask'], ['checking-for-update'], found(version), ['check-ends'], landed(version), ['download-ends']];
/** The same check, which downloads nothing. */
const checkInVain = (version = '0.75.0'): Step[] => [['ask'], ['checking-for-update'], found(version), ['check-ends']];
const TAR_FULL = 'Command failed: tar\ntar: write error: No space left on device';

const HOME: Array<[Settings, Step[]]> = [
  // Ready only once it is unpacked. Nothing else is downloaded meanwhile.
  [{ home: {} }, [...UNPACKING, ...checkInVain(), ...checkInVain('0.76.0'), landed('0.75.0'), ['unpack-ends', 'ready'], ['ask'], found('0.76.0'), ['check-ends'], landed('0.76.0'), ['download-ends'], ['unpack-ends', 'ready'], ['pending'], ['quit', 0], ['install']]],
  // The download ends before the unpack does, and after it.
  [{ home: {} }, [...UNPACKING.slice(0, 6), ['unpack-ends', 'ready'], ['download-ends'], ['install']]],
  // An earlier run unpacked it.
  [{ home: { unpacked: ['0.75.0'] } }, [['init'], ['pass', 5000], ['checking-for-update'], ['update-available', { version: '0.75.0', releaseNotes: 'Notes', releaseDate: '2026-07-30T00:00:00.000Z' }], ['check-ends'], ['install']]],
  // The setting reaches the package, also in a build that does not update itself.
  [{ home: {}, autoUpdate: false }, [...UNPACKING, ['unpack-ends', 'ready'], ['setting', true], ['setting', false], ['pending'], ['quit', 0]]],
  [{ home: {}, files: {} }, [['init'], ['setting', false]]],
  // Agents work.
  [{ home: {} }, [['init'], ['working', 1], ...UNPACKING.slice(1), ['unpack-ends', 'ready'], ['install'], ['working', 0], ['pass', 0], ['pass', 3000]]],
  // A full disk is one count. The next check tries again.
  [{ home: {} }, [...UNPACKING, unpackFails(TAR_FULL), ['install'], ...checkAgain(), unpackFails('full', {}, 'ENOSPC'), ...checkAgain(), ['unpack-ends', 'ready'], ['install']]],
  // Cut off three times, in each way.
  ...([['timed out', { killed: true, signal: 'SIGTERM' }], ['killed', { signal: 'SIGKILL' }], ['open', {}, 'EMFILE'], ['memory', {}, 'ENOMEM'], ['again', {}, 'EAGAIN'], ['files', {}, 'ENFILE']] as Array<[string, Record<string, unknown>, string?]>)
    .map(([message, more, code]): [Settings, Step[]] => [{ home: {} }, [...UNPACKING, unpackFails(message, more, code), ...checkAgain(), unpackFails(message, more, code), ...checkAgain(), unpackFails(message, more, code), ['install']]]),
  // Each version has its own three.
  [{ home: {} }, [...UNPACKING, unpackFails('timed out', { killed: true, signal: 'SIGTERM' }), ...checkAgain(), unpackFails('timed out', { killed: true, signal: 'SIGTERM' }), ...checkAgain('0.76.0'), unpackFails('timed out', { killed: true, signal: 'SIGTERM' }), ...checkAgain('0.76.0'), ['unpack-ends', 'ready'], ['install']]],
  // The app ends while it unpacks.
  [{ home: {} }, [...UNPACKING, ['ending', true], unpackFails('stopped'), ['pass', HOUR]]],
  // Only the package manager can install it.
  [{ home: {} }, [...UNPACKING, ['unpack-ends', 'needs_base'], landed('0.75.0'), ['install'], error('Command pkexec exited with code 126'), ['install']]],
  [{ home: {} }, [...UNPACKING, unpackFails('spawn EACCES', {}, 'EACCES'), ...checkInVain(), ['install']]],
  [{ home: { left: ['0.75.0'] } }, [...UNPACKING, ['install']]],
  [{ home: { isCopy: true, left: ['0.75.0'] } }, [...UNPACKING, ['install'], error('Command pkexec exited with code 126'), ['install']]],
  [{ home: { isCopy: true } }, [...UNPACKING, ['unpack-ends', 'ready'], ['install']]],
  // A later one takes the place of one that is offered.
  [{ home: {} }, [...UNPACKING, ['unpack-ends', 'needs_base'], ...checkAgain('0.76.0'), ['unpack-ends', 'ready'], ['install']]],
  // A later one finds the disk full, and the offer of the one before it goes with its package.
  [{ home: {} }, [...UNPACKING, ['unpack-ends', 'needs_base'], ...checkAgain('0.76.0'), unpackFails('full', {}, 'ENOSPC'), ['install']]],
  // An rpm system has no use for the deb then, and takes the rpm at the next start.
  ...[['unpack-ends', 'needs_base'] as Step, unpackFails('spawn EPERM', {}, 'EPERM')]
    .map((ends): [Settings, Step[]] => [{ home: { isRpm: true } }, [...UNPACKING, ends, ...checkInVain(), landed('0.75.0'), ['install']]]),
  [{ home: { isRpm: true } }, [...UNPACKING, ['unpack-ends', 'ready'], ['install']]],
  [{ home: { isRpm: true, left: ['0.75.0'] } }, [...READY.slice(0, 5), landed('0.75.0', '/cache/app.rpm'), ['download-ends'], ['install']]],
  // This Linux is too old for it. A later one it can run is offered.
  [{ home: {} }, [...UNPACKING, ['unpack-ends', 'unsupported_system'], ...checkInVain(), landed('0.75.0'), ['install'], ...checkAgain('0.76.0'), ['unpack-ends', 'ready']]],
  [{ home: { isRpm: true } }, [...UNPACKING, ['unpack-ends', 'unsupported_system'], ...checkInVain()]],
  // Its download took the place of the package that was offered, with and without a restart that waits for agents.
  [{ home: {} }, [...UNPACKING, ['unpack-ends', 'needs_base'], ...checkAgain('0.76.0'), ['unpack-ends', 'unsupported_system'], ['install']]],
  [{ home: {} }, [['init'], ['working', 1], ...UNPACKING.slice(1), ['unpack-ends', 'needs_base'], ['install'], ...checkAgain('0.76.0'), ['unpack-ends', 'unsupported_system'], ['working', 0], ['pass', 9000]]],
  [{ home: {} }, [...UNPACKING, ['unpack-ends', 'ready'], ...checkAgain('0.76.0'), ['unpack-ends', 'unsupported_system'], ['install']]],
  // The list of pacman names the package, and no version in the home folder.
  [{ home: {}, files: { ...manifest('linux'), '/var/lib/pacman/local/kangentic-0-1/files': 'usr/lib/App/resources/\n' } }, [['init'], ['ask']]],
  [{ home: {}, files: { ...manifest('linux'), '/var/lib/pacman/local/kangentic-0-1/files': 'opt/App/resources/\n' } }, [['init'], ['ask']]],
];

/** Linux installs nothing at an end, so it never has an update announced again. */
const LATE_SWITCH: Array<[Settings, Step[]]> = [
  // It arrived while the setting was off. Turned on, the engine announces it again, and only then an end installs it.
  [{ autoUpdate: false }, [...READY, ['pass', 60_000], ['pending'], ['quit', 0], ['setting', true], ['pending'], ['quit', 0], landed('0.75.0'), ['download-ends'], ['quit', 0], ['pending']]],
  // The first answer comes from the download that was just ending, and announces nothing.
  [{ autoUpdate: false }, [...READY, ['setting', true], ['download-ends'], landed('0.75.0'), ['download-ends'], ['pending']]],
  [{ autoUpdate: false }, [...READY, ['setting', true], ['download-ends'], ['download-ends'], ['pending'], ['setting', true], ['download-ends', fails()], ['pending']]],
  [{ autoUpdate: false }, [...READY, ['setting', true], ['setting', false], ['download-ends'], ['pending']]],
  [{ autoUpdate: false }, [...READY, ['setting', true], error(READ_ONLY), ['download-ends'], ['setting', false], ['setting', true], ['pending']]],
  // A click while it is announced again.
  [{ autoUpdate: false }, [...READY, ['setting', true], ['install'], landed('0.75.0'), ['download-ends'], ['quit', 0]]],
];

const LINUX_ONLY: Array<[Settings, Step[]]> = [
  [{ autoUpdate: false }, [...READY, ['setting', true], ['pending'], ['quit', 0], ['setting', false]]],
  [{ files: { ...manifest('linux'), '/usr/bin/apt': '' } }, [...READY, error(SUDO), error(SUDO), sudo(1), ['install'], landed('0.76.0', '/cache/app.rpm'), error(SUDO), sudo(2)]],
  [{}, [['init'], error(SUDO), sudo(1), error(SUDO), ['program-ends', { stdout: '', stderr: '' }], error(SUDO), sudo('ENOENT')]],
  ...([['ENOENT', {}], [null, { killed: true, signal: 'SIGTERM' }], [null, { signal: 'SIGKILL' }], [0, {}], [null, {}]] as Array<[string | number | null, Record<string, unknown>]>)
    .map(([code, more]): [Settings, Step[]] => [{}, [['init'], error(SUDO), sudo(code, more), error(SUDO), sudo(code, more)]]),
  ...([
    { 'kangentic-0.74.0-1': 'x/\nopt/App/resources/\nopt/App/resources/app.asar\n' }, { 'kangentic-0.74.0-1': 'opt/Other/resources/\nopt/App/resources/more/\n' }, { 'other-1': 'opt/App/resources/\n' },
    { 'kangentic-0-1': 'nothing', 'kangentic-bin-1': '  opt/App/resources/\r\n' },
  ] as Array<Record<string, string>>).map((packages): [Settings, Step[]] => [
    { files: { ...manifest('linux'), ...Object.fromEntries(Object.entries(packages).map(([name, list]) => [`/var/lib/pacman/local/${name}/files`, list])) } }, [['init'], ['ask'], ['pass', 5000]],
  ]),
];
const EXTRA: Partial<Record<System, Array<[Settings, Step[]]>>> = {
  win32: LATE_SWITCH, darwin: [...MAC_ONLY, ...LATE_SWITCH], linux: LINUX_ONLY,
};

const RECORD_FILE = '/data/update-install.json';

/** Before a change of the record, whether it was written, and after it. */
function installRecord(_content: string | null, change: Parameters<typeof patchUpdateInstallRecord>[0], running: string): unknown {
  const restore = replaceFunctions({ recordFile: () => RECORD_FILE });
  try {
    const now = (): unknown[] => [readUpdateInstallRecord(), updateTriggerFor(running)];
    return [now(), patchUpdateInstallRecord(change), now()];
  } finally {
    restore();
  }
}

const TRIGGER = { word: 'restart', version: '0.78.0', startedAt: 1785578400000 } as const;
const RECORDS: Array<[string | null, Parameters<typeof patchUpdateInstallRecord>[0], string]> = [
  [null, { downloadedVersion: '0.78.0' }, '0.77.0'],
  ['{"downloadedVersion":"0.78.0"}', { trigger: { ...TRIGGER } }, '0.78.0'],
  [JSON.stringify({ downloadedVersion: '0.78.0', triedAtLaunch: '0.77.1', trigger: TRIGGER }), { trigger: { ...TRIGGER, word: 'launch', version: '0.79.0', installerPid: 42 } }, '0.78.0'],
  [JSON.stringify({ trigger: { ...TRIGGER, word: 'launch', installerPid: 7 } }), { triedAtLaunch: '0.78.0' }, '0.78.0'],
  [JSON.stringify({ trigger: { ...TRIGGER, word: 'launch', installerPid: 'x' } }), { triedAtLaunch: '0.78.0' }, '0.78.0'],
  // What cannot be read counts as not there.
  ...['{"downloadedVersion":', '', 'null', '[1]', '"text"', '{"downloadedVersion":5,"triedAtLaunch":"0.1.0","trigger":"quit"}', JSON.stringify({ trigger: { ...TRIGGER, word: 'other' } }),
    JSON.stringify({ trigger: { word: 'quit', version: '0.78.0' } })]
    .map((content): [string, { downloadedVersion: string }, string] => [content, { downloadedVersion: '0.78.0' }, '0.78.0']),
];

export default {
  'update-install-record': { call: installRecord, files: (content: string | null) => (content === null ? {} : { [RECORD_FILE]: content }), inputs: RECORDS },
  ...Object.fromEntries((['win32', 'darwin', 'linux'] as const).map((system) => [`updater-${system}`, {
    platform: system,
    call: updater,
    files: (settings: Settings) => settings.files ?? manifest(system),
    inputs: [...STORIES, ...(EXTRA[system] ?? [])],
  }])),
  'updater-linux-home': { platform: 'linux', call: updater, files: (settings: Settings) => settings.files ?? manifest('linux'), inputs: HOME },
};
