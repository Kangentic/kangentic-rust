import type { ErrorEvent } from '@sentry/electron/main';
import {
  ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX,
  ARTIFACT_VIEWER_CRASH_MESSAGE,
  BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX,
  BROWSER_GUEST_CRASH_MESSAGE,
  FOREIGN_CRASH_FINGERPRINT,
  FOREIGN_CRASH_MESSAGE,
  QUIT_BEGUN_CRASH_FINGERPRINT,
  correctNativeCrashEvent,
  isGuestPageCrashEvent,
  readMinidumpIdentity,
  restoreOwnRendererProcessTag,
  toGuestPageCrashWarning,
  type NativeCrashContext,
} from '../../../../src/main/analytics/native-crash-event';
import { HARD_SHUTDOWN_DEADLINE_MS } from '../../../../src/main/shutdown-deadline';
import {
  FFPROBE_MODULES,
  FOREIGN_ELECTRON_HELPER_MODULES,
  HEADLESS_SHELL_MODULES,
  LINUX_APP_MODULES,
  MACOS_APP_MODULES,
  WINDOWS_APP_MODULES,
  buildMinidump,
  type MinidumpFixtureOptions,
} from '../../../../tests/fixtures/minidump-fixture';

/** A dump without the zeros it ends on, which are most of it. */
interface PackedDump { start: string; length: number }

function pack(dump: Buffer): PackedDump {
  let end = dump.length;
  while (end > 0 && dump[end - 1] === 0) end -= 1;
  return { start: dump.subarray(0, end).toString('base64'), length: dump.length };
}

function unpack({ start, length }: PackedDump): Buffer {
  const dump = Buffer.alloc(length);
  Buffer.from(start, 'base64').copy(dump);
  return dump;
}

function dump(options: MinidumpFixtureOptions): PackedDump {
  return pack(buildMinidump(options));
}

function patched(options: MinidumpFixtureOptions, patch: (dump: Buffer) => void): PackedDump {
  const built = Buffer.from(buildMinidump(options));
  patch(built);
  return pack(built);
}

// The directory starts at 32. Its first entry is the module list, its second the Crashpad block.
const MODULES_SIZE = 36;
const MODULES_START = 40;
const CRASHPAD_SIZE = 48;
const CRASHPAD_START = 52;
const DICTIONARY_SIZE = 36;
const DICTIONARY_START = 40;

const WITH_ANNOTATIONS = { modules: ['/a/b', '/c'], simpleAnnotations: { _version: '0.38.0', prod: 'Electron' } };
const at = (built: Buffer, field: number): number => built.readUInt32LE(field);
const dictionaryAt = (built: Buffer): number => at(built, at(built, CRASHPAD_START) + DICTIONARY_START);

const CRASH_TIME = '2026-09-08T14:46:43.000Z';
const CRASH_TIME_STAMP = Math.floor(Date.parse(CRASH_TIME) / 1000);

const DUMPS: PackedDump[] = [
  dump({ modules: MACOS_APP_MODULES, simpleAnnotations: { _productName: 'Kangentic', _version: '0.38.0', prod: 'Electron' }, timeDateStamp: CRASH_TIME_STAMP }),
  dump({ modules: FFPROBE_MODULES, moduleListSlack: 4, annotationDictionarySlack: 4, simpleAnnotations: { _version: '0.38.0' } }),
  dump({ modules: MACOS_APP_MODULES, simpleAnnotations: { _version: '0.38.0' }, crashpadInfoSize: 52 }),
  dump({ modules: MACOS_APP_MODULES, simpleAnnotations: { _version: '0.38.0' }, crashpadInfoSize: 44 }),
  dump({ modules: MACOS_APP_MODULES, simpleAnnotations: {} }),
  dump({ modules: [] }),
  dump({ modules: LINUX_APP_MODULES, omitCrashpadInfo: true, timeDateStamp: 0xffffffff }),
  dump({ modules: ['C:\\Users\\dev\\\u00dcbung\\app \u{1f600}.exe', '', '\ufeff/marked'], simpleAnnotations: { 'k\u00e9y': 'v \u{1f600}', '\ufeffmarked': '\ufeffvalue', '': '' } }),
  dump({ modules: ['/half \ud83d here'] }),
  dump({ modules: FFPROBE_MODULES, minSize: 0 }),
  dump({ modules: FFPROBE_MODULES, signature: 'PMDM' }),
  dump({ omitModuleList: true, simpleAnnotations: { _version: '0.38.0' } }),
  dump({ omitModuleList: true, omitCrashpadInfo: true }),
  dump({ modules: FFPROBE_MODULES, oddLengthModuleName: true }),
  dump({ modules: FFPROBE_MODULES, moduleListSlack: 2 }),
  pack(Buffer.alloc(20000, 0x5a)),
  pack(Buffer.alloc(0)),
  pack(Buffer.from('MDMP')),
  pack(Buffer.alloc(10000, 0xff)),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(512, 8); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(513, 8); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(built.length - 23, 12); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(0xffffffff, 12); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(built.length, MODULES_START); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(3, MODULES_SIZE); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(4, MODULES_SIZE); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(4096, at(built, MODULES_START)); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(4097, at(built, MODULES_START)); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1024 * 100 + 1, 56); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1024 * 100, 56); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(built.length - 3, at(built, MODULES_START) + 4 + 20); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(built.length, CRASHPAD_START); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(43, CRASHPAD_SIZE); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(0, at(built, CRASHPAD_START) + DICTIONARY_SIZE); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(0, at(built, CRASHPAD_START) + DICTIONARY_START); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(3, at(built, CRASHPAD_START) + DICTIONARY_SIZE); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(built.length, at(built, CRASHPAD_START) + DICTIONARY_START); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1001, dictionaryAt(built)); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1000, dictionaryAt(built)); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1, dictionaryAt(built)); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(built.length - 2, dictionaryAt(built) + 4); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1024 * 100 + 1, at(built, dictionaryAt(built) + 8)); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(1024 * 100, at(built, dictionaryAt(built) + 8)); }),
  // Bytes that are no UTF-8, and one key twice.
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt8(0xff, at(built, dictionaryAt(built) + 8) + 5); }),
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(at(built, dictionaryAt(built) + 4), dictionaryAt(built) + 12); }),
  // A second module list replaces the first.
  patched(WITH_ANNOTATIONS, (built) => {
    built.writeUInt32LE(4, 44);
    built.writeUInt32LE(4, CRASHPAD_SIZE);
    built.writeUInt32LE(built.length - 4, CRASHPAD_START);
  }),
  // A stream of a kind the reader skips.
  patched(WITH_ANNOTATIONS, (built) => { built.writeUInt32LE(7, 44); built.writeUInt32LE(0xffffffff, CRASHPAD_START); }),
];

const MACOS_CONTEXT: NativeCrashContext = {
  installRoot: '/Applications/Kangentic.app/Contents',
  appExecutableName: 'Kangentic',
  appVersion: '0.39.0',
  caseInsensitivePaths: false,
  previousRun: null,
  shuttingDown: false,
};
const WINDOWS_CONTEXT: NativeCrashContext = {
  ...MACOS_CONTEXT,
  installRoot: 'C:\\Users\\dev\\AppData\\Local\\Programs\\Kangentic',
  appExecutableName: 'Kangentic.exe',
  caseInsensitivePaths: true,
};
const LINUX_CONTEXT: NativeCrashContext = { ...MACOS_CONTEXT, installRoot: '/opt/Kangentic', appExecutableName: 'kangentic' };
const DEV_CONTEXT: NativeCrashContext = {
  ...MACOS_CONTEXT,
  installRoot: '/Users/dev/code/kangentic/node_modules/electron/dist/Electron.app/Contents',
  appExecutableName: '',
};

type Event = Record<string, unknown>;

function nativeEvent(overrides: Event = {}): Event {
  return {
    level: 'fatal',
    platform: 'native',
    release: 'Kangentic@0.39.0',
    tags: { 'event.environment': 'native', 'event.process': 'unknown' },
    breadcrumbs: [{ category: 'electron', message: 'browser-window-focus', timestamp: 2 }],
    contexts: {
      app: {
        app_name: 'Kangentic',
        app_version: '0.39.0',
        app_start_time: '2026-09-08T15:07:52.573Z',
        app_memory: 343990272,
        free_memory: 13662547968,
        app_arch: 'x64',
      },
    },
    ...overrides,
  };
}

const LIVE_TAGS = { 'event.environment': 'native', 'event.process': 'GPU', 'exit.reason': 'crashed' };
const APP_STARTED_BEFORE = { app: { app_version: '0.39.0', app_start_time: '2026-09-08T08:12:26.709Z' } };
const HOST_MEMORY = { host_memory: { platform: 'win32', physicalAvailableBytes: null }, host_memory_census: { census: 'ok' } };

type CorrectInput = [Event, PackedDump, NativeCrashContext];

function correctInputs(): CorrectInput[] {
  const inputs: CorrectInput[] = [];
  const windows = (version: string | undefined, event: Event): void => {
    inputs.push([event, dump({ modules: WINDOWS_APP_MODULES, simpleAnnotations: version === undefined ? {} : { _version: version }, timeDateStamp: CRASH_TIME_STAMP }), WINDOWS_CONTEXT]);
  };
  const owner = (modules: string[], context: NativeCrashContext, event = nativeEvent()): void => {
    inputs.push([event, dump({ modules, simpleAnnotations: { _productName: 'SomeoneElse', _version: '9.9.9' }, timeDateStamp: CRASH_TIME_STAMP }), context]);
  };

  // Whose crash it is.
  for (const context of [MACOS_CONTEXT, WINDOWS_CONTEXT, LINUX_CONTEXT, DEV_CONTEXT]) {
    for (const modules of [FFPROBE_MODULES, HEADLESS_SHELL_MODULES, FOREIGN_ELECTRON_HELPER_MODULES, MACOS_APP_MODULES, LINUX_APP_MODULES, WINDOWS_APP_MODULES, []]) {
      owner(modules, context);
    }
  }
  const programs = 'C:\\Users\\dev\\AppData\\Local\\Programs';
  const framework = 'Contents/Frameworks/Electron Framework.framework/Versions/A/Electron Framework';
  owner([`${programs}\\KangenticBeta\\KangenticBeta.exe`], WINDOWS_CONTEXT);
  owner([`${programs}\\Kangentic\\resources\\conpty.node`], WINDOWS_CONTEXT);
  owner([`${programs}\\Kangentic`], WINDOWS_CONTEXT);
  owner([`${programs}\\Kangentic\\x`], { ...WINDOWS_CONTEXT, installRoot: `${programs}\\Kangentic\\` });
  owner([`${programs}\\Kangentic/x`], { ...WINDOWS_CONTEXT, caseInsensitivePaths: false });
  owner([`${programs.toLowerCase()}\\kangentic\\kangentic.exe`], WINDOWS_CONTEXT);
  owner([`${programs.toLowerCase()}\\kangentic\\kangentic.exe`], { ...WINDOWS_CONTEXT, caseInsensitivePaths: false });
  owner([`\\\\?\\${programs}\\Kangentic\\resources\\node_modules\\conpty.node`], WINDOWS_CONTEXT);
  owner(['/Users/dev/Applications/Kangentic.app/Contents/MacOS/Kangentic'], MACOS_CONTEXT);
  owner(['/Users/dev/Downloads/Kangentic.app/Contents/MacOS/Helper', `/Users/dev/Downloads/Kangentic.app/${framework}`], MACOS_CONTEXT);
  owner([`/Users/dev/Downloads/kangentic.app/${framework}`], { ...MACOS_CONTEXT, caseInsensitivePaths: true });
  owner([`/Users/dev/Downloads/NotKangentic.app/${framework}`], MACOS_CONTEXT);
  owner([`/Users/dev/other-project/.app/${framework}`], { ...DEV_CONTEXT, installRoot: MACOS_CONTEXT.installRoot });
  owner(['/usr/lib/dyld'], { ...DEV_CONTEXT, installRoot: '' });
  owner(['/Users/dev/code/kangentic/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron'], DEV_CONTEXT);
  owner(['', '/usr/lib/dyld'], LINUX_CONTEXT);

  // The warning a foreign crash becomes.
  const secret = '/Users/dev/work/secret-project/target/debug/deps/secret_project-0123456789abcdef';
  owner(FFPROBE_MODULES, MACOS_CONTEXT, nativeEvent({
    tags: { module: 'old', 'event.process': 'utility', 'exit.reason': 'crashed', 'event.environment': 'native' },
    message: 'old',
    exception: { values: [{ type: 'OutOfMemoryError' }] },
    contexts: { native_crash: { old: true }, electron: { details: { type: 'Utility' }, 'crashpad.prod': 'x', 'crashpad.ver': '9' }, other: {} },
  }));
  owner([secret, '/usr/lib/dyld'], MACOS_CONTEXT, nativeEvent({ tags: LIVE_TAGS }));
  owner(FFPROBE_MODULES, MACOS_CONTEXT, { level: 'fatal' });
  owner(FFPROBE_MODULES, MACOS_CONTEXT, { contexts: {}, tags: {} });
  inputs.push([nativeEvent(), dump({ modules: FFPROBE_MODULES }), MACOS_CONTEXT]);
  inputs.push([nativeEvent({ tags: LIVE_TAGS }), dump({ modules: FFPROBE_MODULES }), { ...LINUX_CONTEXT, shuttingDown: true }]);

  // A dump that cannot be read changes nothing.
  inputs.push([nativeEvent(), pack(Buffer.alloc(20000, 0x5a)), MACOS_CONTEXT]);

  // The run that uploads is not the run that crashed.
  windows('0.38.0', nativeEvent());
  windows('0.38.0', nativeEvent({ contexts: { ...APP_STARTED_BEFORE, ...HOST_MEMORY } }));
  windows('0.39.0', nativeEvent({ contexts: { ...APP_STARTED_BEFORE, ...HOST_MEMORY } }));
  windows('0.39.0', nativeEvent({ contexts: { app: { app_version: '0.39.0', app_start_time: '2026-09-08T14:46:44.000Z' }, ...HOST_MEMORY } }));
  windows('0.39.0', nativeEvent({ contexts: { app: { app_version: '0.39.0', app_start_time: '2026-09-08T14:46:44.001Z' }, ...HOST_MEMORY } }));
  windows('0.38.0', nativeEvent({ contexts: { app: { app_version: '0.38.0', app_start_time: '2026-09-08T14:46:43.400Z' } } }));
  windows('0.38.0', nativeEvent({ contexts: { app: { app_version: 39, app_start_time: 5 } } }));
  windows('0.38.0', nativeEvent({ contexts: { app: { app_start_time: 'not-a-date' } } }));
  windows('0.38.0', nativeEvent({ contexts: { ...HOST_MEMORY } }));
  windows('0.38.0', { level: 'fatal' });
  windows('0.38.0', nativeEvent({ release: 'kangentic-desktop@0.39.0' }));
  windows('0.38.0', nativeEvent({ release: 'a@b@0.39.0' }));
  windows('0.38.0', nativeEvent({ release: '9f3a1c2' }));
  windows('0.38.0', nativeEvent({ release: '' }));
  windows('', nativeEvent());
  windows(undefined, nativeEvent());
  windows(undefined, nativeEvent({ contexts: APP_STARTED_BEFORE }));
  windows('0.38.0', nativeEvent({ tags: LIVE_TAGS }));
  inputs.push([nativeEvent(), dump({ modules: WINDOWS_APP_MODULES, simpleAnnotations: { _version: '0.39.0' } }), WINDOWS_CONTEXT]);

  // Whether the run that crashed had begun to quit.
  const linux = dump({ modules: LINUX_APP_MODULES, simpleAnnotations: { _version: '0.57.0' }, timeDateStamp: CRASH_TIME_STAMP });
  const short = (previousRun: NativeCrashContext['previousRun'], shuttingDown = false, event: Event = { level: 'fatal' }): void => {
    inputs.push([event, linux, { ...LINUX_CONTEXT, previousRun, shuttingDown }]);
  };
  const aliveAt = [
    '14:46:00.000', '14:46:40.000', '14:46:41.000', '14:46:41.999', '14:46:42.700', '14:46:43.000', '14:46:43.600', '14:46:43.999',
    '14:46:44.000', '14:46:45.000', '14:46:49.000', '14:46:49.600', '14:46:49.999', '14:46:50.000', '14:50:00.000',
    '14:56:44.500', '14:56:45.000', '14:56:45.001', '14:56:45.500',
  ];
  for (const exit of ['clean', 'failsafe', 'abrupt'] as const) {
    for (const time of aliveAt) {
      const lastAliveAt = `2026-09-08T${time}Z`;
      short({ exit, uptimeSeconds: 600, lastAliveAt, ...(exit === 'abrupt' ? {} : { quitBy: 'os' }) });
    }
  }
  for (const quitBy of ['update', 'user', undefined] as const) {
    short({ exit: 'clean', uptimeSeconds: 0.5, lastAliveAt: '2026-09-08T14:46:43.000Z', quitBy });
  }
  short({ exit: 'clean', uptimeSeconds: 3600, lastAliveAt: '2026-09-08T14:50:00.000Z', quitBy: 'os' });
  short({ exit: 'clean', uptimeSeconds: 600, lastAliveAt: null });
  short({ exit: 'clean', uptimeSeconds: 600, lastAliveAt: '' });
  short({ exit: 'clean', uptimeSeconds: 600, lastAliveAt: 'not-a-date' });
  short(null);
  short(null, true);
  const abrupt = { exit: 'abrupt' as const, uptimeSeconds: 1200, lastAliveAt: '2026-09-08T14:46:00.000Z' };
  short(abrupt, true, nativeEvent({ tags: LIVE_TAGS }));
  short(abrupt, false, nativeEvent({ tags: LIVE_TAGS, fingerprint: ['old'] }));
  inputs.push([nativeEvent(), dump({ modules: LINUX_APP_MODULES }), { ...LINUX_CONTEXT, previousRun: abrupt }]);
  return inputs;
}

const electron = (members: Event): Event => ({ level: 'fatal', tags: { 'event.environment': 'native', 'event.process': 'unknown' }, contexts: { electron: members } });

export const nativeCrashRecordings = {
  'native-crash-constants': {
    call: () => ({
      deadline: HARD_SHUTDOWN_DEADLINE_MS,
      foreign: [FOREIGN_CRASH_MESSAGE, ...FOREIGN_CRASH_FINGERPRINT],
      quit: QUIT_BEGUN_CRASH_FINGERPRINT,
      guest: [BROWSER_GUEST_CRASH_MESSAGE, BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX],
      viewer: [ARTIFACT_VIEWER_CRASH_MESSAGE, ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX],
    }),
    inputs: [[]],
  },
  'read-minidump-identity': {
    call: (packed: PackedDump) => readMinidumpIdentity(unpack(packed)),
    inputs: DUMPS.map((packed) => [packed]),
  },
  'correct-native-crash-event': {
    call: (event: Event, packed: PackedDump, context: NativeCrashContext) =>
      correctNativeCrashEvent(structuredClone(event) as unknown as ErrorEvent, readMinidumpIdentity(unpack(packed)), context),
    inputs: correctInputs(),
  },
  'is-guest-page-crash-event': {
    call: (event: Event) => isGuestPageCrashEvent(event as unknown as ErrorEvent),
    inputs: [
      [{ tags: { 'event.process': 'browser-guest' } }],
      [{ tags: { 'event.process': 'artifact-viewer' } }],
      [{ tags: { 'event.process': 'renderer' } }],
      [{ tags: {} }],
      [{}],
    ],
  },
  'restore-own-renderer-process-tag': {
    call: (event: Event) => {
      const restored = structuredClone(event) as unknown as ErrorEvent;
      restoreOwnRendererProcessTag(restored);
      return restored;
    },
    inputs: [
      [electron({ 'crashpad.process_type': 'renderer' })],
      [electron({ 'crashpad.process_type': 'renderer-process' })],
      [electron({ 'crashpad.process_type': '-processrenderer' })],
      [electron({ 'crashpad.process_type': 'renderer-process-process' })],
      [electron({ 'crashpad.process_type': 'gpu-process' })],
      [electron({ 'crashpad.process_type': { renderer: true } })],
      [electron({})],
      [{ ...electron({ 'crashpad.process_type': 'renderer' }), tags: { 'event.environment': 'javascript', 'event.process': 'unknown' } }],
      [{ ...electron({ 'crashpad.process_type': 'renderer' }), tags: { 'event.environment': 'native', 'event.process': 'browser-guest' } }],
      [{ ...electron({ 'crashpad.process_type': 'renderer' }), tags: undefined }],
      [{ ...electron({}), contexts: undefined }],
      [{ ...electron({}), contexts: { app: {} } }],
    ],
  },
  'guest-page-crash-warning': {
    call: (event: Event) => toGuestPageCrashWarning(structuredClone(event) as unknown as ErrorEvent),
    inputs: [
      [nativeEvent({ tags: { 'event.process': 'browser-guest', 'exit.reason': 'oom' }, exception: { values: [] } })],
      [nativeEvent({ tags: { 'event.process': 'artifact-viewer', 'exit.reason': 5 } })],
      [nativeEvent({ tags: { 'event.process': 'browser-guest', 'exit.reason': '' }, message: 'old', fingerprint: ['old'] })],
      [{ ...electron({ crashed_url: 'https://example.com', 'crashpad.ver': '1', details: { reason: 'crashed' } }) }],
      [{}],
    ],
  },
};
