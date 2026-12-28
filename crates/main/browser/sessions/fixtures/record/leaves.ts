// The small files that answer from their arguments, or from one value they keep.
import { readBrowserAutomationConfig, resolveBrowserAutomationConfig } from '../../../../../../src/main/browser/browser-automation-config';
import { stripElectronToken } from '../../../../../../src/main/browser/browser-user-agent';
import { cpuSpeedLimitBucket, noteCpuSpeedLimit, resetCpuSpeedLimitForTests } from '../../../../../../src/main/browser/cpu-speed-limit';
import * as devServerError from '../../../../../../src/main/browser/dev-server-error';
import { logDrive, type DriveTelemetryRecord } from '../../../../../../src/main/browser/drive-telemetry';
import { detectEmbeddedSignInRefusal } from '../../../../../../src/main/browser/embedded-signin-refusal';
import { isLoopbackHost } from '../../../../../../src/main/browser/loopback-host';
import { NO_CALLER_BROWSER_DETAIL } from '../../../../../../src/main/browser/no-caller-refusal';
import { callerMayReachSurface, foreignSurfaceDetail, surfaceIsListedFor } from '../../../../../../src/main/browser/surface-reach';
import { encodeTerminalKey } from '../../../../../../src/main/browser/terminal-key-encoding';
import { noteWake, resetWakeClockForTests, sinceWakeBucket } from '../../../../../../src/main/browser/wake-clock';
import { browserEngine } from '../../../../../../src/main/browser/browser-engine';

const { describeDevServerError, OVERLAY_PROBE } = devServerError as typeof devServerError & { OVERLAY_PROBE: string };

const SIGN_IN_URL = 'https://accounts.google.com/o/oauth2/v2/auth?client_id=abc&redirect_uri=https%3A%2F%2Fapp.example.com';
const PANE_USER_AGENT = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Kangentic/0.43.0 Chrome/146.0.7680.216 Electron/41.10.7 Safari/537.36';

const drive = (changes: Partial<DriveTelemetryRecord> = {}): [DriveTelemetryRecord] => [{
  capability: 'observe', callerSessionId: 'caller-session-id', callerTaskId: 'caller-task-id', resolvedHandle: 'pane_resolved',
  resolvedTaskId: 'resolved-task-id', projectId: 'project-id', webContentsId: 7, queueDepthAtEntry: 1, waitedMs: 0, durationMs: 12, outcome: 'ok', ...changes,
}];

/** What it logs, and as what. */
function driveLine(record: DriveTelemetryRecord): object {
  const real = { log: console.log, warn: console.warn };
  const lines: { warning: boolean; line: string }[] = [];
  console.log = (line: string) => { lines.push({ warning: false, line }); };
  console.warn = (line: string) => { lines.push({ warning: true, line }); };
  try {
    logDrive(record);
  } finally {
    Object.assign(console, real);
  }
  return lines;
}

function engineOf(chrome: string | null, electron: string | null): object {
  const real = Object.getOwnPropertyDescriptor(process, 'versions') as PropertyDescriptor;
  Object.defineProperty(process, 'versions', { configurable: true, value: { chrome: chrome ?? undefined, electron: electron ?? undefined } });
  try {
    return browserEngine();
  } finally {
    Object.defineProperty(process, 'versions', real);
  }
}

const key = (name: string, held: { control?: boolean; alt?: boolean; meta?: boolean; shift?: boolean } = {}) =>
  [{ key: name, control: false, alt: false, meta: false, shift: false, ...held }] as const;
const NAMED_KEYS = ['Enter', 'Tab', 'Backspace', 'Escape', 'ArrowUp', 'ArrowDown', 'ArrowRight', 'ArrowLeft', 'Home', 'End', 'Delete', 'PageUp', 'PageDown'];
const DESIGNER = 'design-agent::task-1';

export default {
  'automation-config': {
    call: resolveBrowserAutomationConfig,
    inputs: [
      [undefined],
      [{}],
      [{ allowEval: true }],
      [{ enabled: false, allowInteraction: false, allowNavigation: false, allowEval: true, restrictNavigationToLocalhost: true }],
      [{ enabled: true, allowInteraction: true, allowNavigation: true, allowEval: false, restrictNavigationToLocalhost: false }],
    ],
  },
  'automation-config-unreadable': {
    call: () => readBrowserAutomationConfig({ load: () => { throw new Error('config unavailable'); } } as never),
    inputs: [[]],
  },
  'browser-engine': {
    call: engineOf,
    inputs: [['146.0.7680.216', '41.10.7'], ['159.0.4402.78', null], [null, null], ['dev', null], ['', null]],
  },
  'strip-electron-token': {
    call: stripElectronToken,
    inputs: [
      [PANE_USER_AGENT], ['Mozilla/5.0 Chrome/146.0.0.0 Safari/537.36'], [''], ['Electron/41'], ['a Electron/41'],
      ['a Electron/ b'], ['a Electron/ Electron/2 b'], ['a Electron/1 Electron/2 b'], ['a Electron/1\u{FEFF}b'],
    ],
  },
  'cpu-speed-limit': {
    call: (...limits: unknown[]) => {
      resetCpuSpeedLimitForTests();
      const buckets = [cpuSpeedLimitBucket()];
      for (const limit of limits) { noteCpuSpeedLimit(limit); buckets.push(cpuSpeedLimitBucket()); }
      return buckets;
    },
    inputs: [[140, 100, 99.5, 99, 75, 74, 50, 49, 0, -1], [62, null, 30, 100]],
  },
  'since-wake': {
    call: (wakes: number[], now: number) => {
      resetWakeClockForTests();
      for (const wake of wakes) noteWake(wake);
      return sinceWakeBucket(now);
    },
    inputs: [
      [[], 1_000_000],
      ...[-5, 0, 29_999, 30_000, 119_999, 120_000, 599_999, 600_000].map((later) => [[1_000_000], 1_000_000 + later]),
      [[0, 1_000_000], 1_018_000],
    ] as [number[], number][],
  },
  'dev-server-probe': { call: () => OVERLAY_PROBE, inputs: [[]] },
  'describe-dev-server-error': {
    call: describeDevServerError,
    inputs: [
      [{ kind: 'vite', message: 'Unexpected token }', file: 'src/App.tsx:12:3' }],
      [{ kind: 'next', message: 'Build failed.', file: null }],
      [{ kind: 'vite', message: '', file: '' }],
    ] as Parameters<typeof describeDevServerError>[],
  },
  'drive-line': {
    call: driveLine,
    inputs: [
      drive(), drive({ callerSessionId: undefined }), drive({ callerSessionId: '' }), drive({ callerSessionId: 'abc' }),
      drive({ queueDepthAtEntry: 2, capability: 'interact' }), drive({ queueDepthAtEntry: 3, capability: 'navigate' }),
      drive({ queueDepthAtEntry: 2, waitedMs: 1500 }), drive({ waitedMs: 999 }), drive({ waitedMs: 1000 }),
      drive({ outcome: 'pane-busy', queueDepthAtEntry: 4, waitedMs: 30_000, capability: 'eval' }),
    ],
  },
  'embedded-sign-in-refusal': {
    call: detectEmbeddedSignInRefusal,
    inputs: [
      'https://accounts.google.com/signin/oauth/error/v2?authError=xyz', SIGN_IN_URL, 'https://app.example.com/auth/callback?code=abc',
      'https://accounts.google.com.evil.test/signin/oauth/error/v2', 'https://Accounts.Google.COM/Signin/OAuth/Error/v2',
      'https://accounts.google.com:8443/signin/oauth/error', 'https://accounts.google.com:443/signin/oauth/error', '', 'not a url', 'about:blank',
      'https://accounts.google.com/?next=/signin/oauth/error',
    ].map((url) => [url, SIGN_IN_URL] as [string, string]),
  },
  'is-loopback-host': {
    call: isLoopbackHost,
    inputs: [
      'localhost', 'LOCALHOST', 'app.localhost', 'localhost.', 'notlocalhost', '.localhost', '127.0.0.1', '127.999.0.1', '127.0.0.1000', '127.0.0',
      '127.0.0.1.1', '128.0.0.1', '::1', '[::1]', '[::1', '::1]', '[[::1]]', '::2', '', '10.0.0.1', '127.0.0.x', '127..0.1', '127.0.0.١',
    ].map((host) => [host] as [string]),
  },
  'no-caller-detail': { call: () => NO_CALLER_BROWSER_DETAIL, inputs: [[]] },
  'surface-reach': {
    call: (caller: string | null, owner: string) => ({
      mayReach: callerMayReachSurface(caller ?? undefined, owner),
      isListed: surfaceIsListedFor(caller ?? undefined, owner),
      detail: foreignSurfaceDetail(caller ?? undefined),
    }),
    inputs: [[null, 'task-1'], [null, DESIGNER], ['task-1', 'task-2'], ['task-1', DESIGNER], [DESIGNER, DESIGNER], [DESIGNER, 'task-1'], [DESIGNER, 'design-agent::task-2']] as [string | null, string][],
  },
  'encode-terminal-key': {
    call: encodeTerminalKey,
    inputs: [
      ...['a', 'Z', '1', ' ', '!', '/', '@', 'é', '你', '😀', '', 'ab', ...NAMED_KEYS, 'F1', 'F5', 'Insert', 'CapsLock', 'Shift', 'Control', 'Alt', 'Meta', 'Dead'].map((name) => key(name)),
      key('A', { shift: true }), key('c', { control: true }), key('ArrowLeft', { control: true }), key('C', { control: true, shift: true }),
      key('c', { meta: true }), key('Tab', { meta: true }), key('b', { alt: true }), key('ArrowLeft', { alt: true }), key('å', { alt: true }), key('', { alt: true }),
      key('a', { alt: true, control: true }),
    ],
  },
};
