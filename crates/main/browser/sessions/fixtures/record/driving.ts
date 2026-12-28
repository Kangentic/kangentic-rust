// What a call on a page answers, what the drive log says of it, and what a failed one reports. The real
// withGuest runs on a page made of a script.
import './without-builtins';
import { mock } from 'node:test';
import type { WebContents } from 'electron';
import * as cdp from '../../../../../../src/main/browser/cdp/cdp';
import { AmbiguousSelectorError } from '../../../../../../src/main/browser/cdp/ambiguous-selector';
import { ObserveTierInputError } from '../../../../../../src/main/browser/cdp/drive-tier-context';
import { KeyboardFocusNotInGuestError } from '../../../../../../src/main/browser/cdp/keyboard-focus';
import { PageNotAnsweringError } from '../../../../../../src/main/browser/cdp/page-read';
import { CaptureExceedsSurface } from '../../../../../../src/main/browser/cdp/screenshot';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import {
  browserDriverReporter, capabilityGate, navigateGuest, NavigationRefusedByPageError, REPORTED_DRIVER_ERROR_NAMES, validateNavigationUrl, withGuest, type BrowserCapability,
} from '../../../../../../src/main/browser/browser-pane-driver';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';

const CAPABILITIES: BrowserCapability[] = ['observe', 'interact', 'navigate', 'eval'];
const ALL = { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false };
const NONE = { enabled: true, allowInteraction: false, allowNavigation: false, allowEval: false, restrictNavigationToLocalhost: true };

type Fields = Record<string, unknown>;
export interface Outcome {
  error?: string;
  fields?: Fields;
  capability?: BrowserCapability;
  entry?: Fields;
  poppedOut?: boolean;
  crashed?: boolean;
  refusesAttach?: boolean;
}

const candidate = { index: 0, tag: 'button', text: 'Save', id: null, role: null, ariaLabel: null, name: null, inDialog: false, topmost: true, box: { x: 1, y: 2, width: 3, height: 4 }, selector: 'button' };

const errors: Record<string, (fields: Fields) => Error> = {
  plain: () => new Error('No element matches #gone'),
  focus: () => new KeyboardFocusNotInGuestError(),
  silent: () => new PageNotAnsweringError(),
  observe: () => new ObserveTierInputError('dispatchClick'),
  refused: () => new NavigationRefusedByPageError('http://localhost:3000/next'),
  ambiguous: () => new AmbiguousSelectorError('button', 2, [candidate as never]),
  timeout: (fields) => new cdp.ScreenshotNotComposited(fields as never, { tail: null, seen: 0 }),
  exceeds: (fields) => new CaptureExceedsSurface({ width: 200, height: 100 }, { width: 100, height: 100 }, fields as never),
};

function fakeGuest(outcome: Outcome): WebContents {
  return {
    id: 1,
    isDestroyed: () => false,
    isCrashed: () => outcome.crashed === true,
    reload: () => { throw new Error('gone'); },
    once: () => undefined,
    removeListener: () => undefined,
    debugger: {
      attach: () => { if (outcome.refusesAttach) throw new Error('Another debugger is already attached'); },
      detach: () => undefined,
      on: () => undefined,
      removeListener: () => undefined,
      sendCommand: async () => ({}),
    },
  } as unknown as WebContents;
}

async function drive(outcome: Outcome): Promise<object> {
  const reports: object[] = [];
  const log: string[] = [];
  const guest = fakeGuest(outcome);
  mock.method(browserDriverReporter, 'report', (error: Error, options: Fields) => { if (REPORTED_DRIVER_ERROR_NAMES.has(error.name)) reports.push({ name: error.name, tags: options.tags, detailTags: options.detailTags ?? {}, level: options.level ?? 'error' }); });
  mock.method(browserPaneRegistry, 'resolveLiveGuest', () => ({ ok: true, webContents: guest }));
  mock.method(popOutWindowManager, 'has', () => outcome.poppedOut === true);
  mock.method(console, 'log', (line: string) => { if (line.includes('[browser-drive]')) log.push(line.replace(/(waited|dur)=\d+ms/g, '$1=0ms')); });
  try {
    browserPaneRegistry.register({ handle: 'pane_a', ownerSessionId: null, taskId: 'task-a', projectId: 'p1', webContentsId: 1, url: null, ...outcome.entry });
    const result = await withGuest(
      { selector: { projectId: 'p1', callerSessionId: '12345678-90ab' }, capability: outcome.capability ?? 'observe', config: ALL },
      async (_guest, entry) => {
        if (outcome.error) throw errors[outcome.error](outcome.fields ?? {});
        return entry.sessionId;
      },
    );
    return { result, reports, log };
  } finally {
    browserPaneRegistry.unregister('pane_a');
    cdp.detachDebugger(guest);
    mock.restoreAll();
  }
}

const slow = { hold: 'armed', hostState: 'visible', hostHold: 'settled', guestHold: 'settled', cpuSpeedLimit: '100', documentCommits: 'none', pageLoading: 'no', pageAnswered: 'yes' };
const large = { target: 'viewport', clipped: false, emulation: 'off', widgetSource: 'reported', replan: 'none' };

const outcomes: Outcome[] = [
  {}, { capability: 'interact' }, { refusesAttach: true, capability: 'eval' },
  { crashed: true }, { crashed: true, capability: 'navigate' },
  ...['plain', 'focus', 'silent', 'observe', 'refused', 'ambiguous'].map((error) => ({ error })),
  ...[
    {}, { hold: 'no_host', hostState: 'none', hostHold: 'none', guestHold: 'none', cpuSpeedLimit: 'unknown' },
    { hold: 'armed', hostState: 'minimized', hostHold: 'none', cpuSpeedLimit: '<50', documentCommits: 'over_cap', pageLoading: 'unknown', pageAnswered: 'unknown' },
    { cpuSpeedLimit: '75-99', documentCommits: 'restarted', pageLoading: 'yes', pageAnswered: 'no' }, { hostState: 'hidden', cpuSpeedLimit: '50-74' },
  ].map((fields) => ({ error: 'timeout', fields: { ...slow, ...fields } })),
  ...[{ visibility: 'hidden' }, { visibility: 'parked' }, { kind: 'lane' }].map((entry) => ({ error: 'timeout', fields: slow, entry })),
  { error: 'timeout', fields: slow, poppedOut: true }, { error: 'timeout', fields: slow, poppedOut: true, entry: { visibility: 'parked' } },
  ...[
    {}, { target: 'full_page', clipped: true, emulation: 'on', replan: 'same' }, { target: 'element', emulation: 'unknown', widgetSource: 'fallback', replan: 'changed' },
  ].map((fields) => ({ error: 'exceeds', fields: { ...large, ...fields }, capability: 'interact' as const })),
];

/** One navigation, whose load ends the given way. */
async function navigate(url: string, ends: string): Promise<string> {
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const load = (): Promise<void> => {
      if (ends === 'never') return new Promise(() => undefined);
      return ends === 'loaded' ? Promise.resolve() : Promise.reject(new Error(ends));
    };
    const page = { id: 2, isDestroyed: () => false, loadURL: load, once: () => undefined, removeListener: () => undefined } as unknown as WebContents;
    const going = navigateGuest(page, url);
    mock.timers.tick(20_000);
    await going;
    return 'loaded';
  } finally {
    mock.timers.reset();
  }
}

const URLS = [
  'http://localhost:3000', 'https://example.com/a?b#c', 'HTTP://Example.COM', 'ftp://example.com', 'file:///etc/hosts', 'javascript:alert(1)', 'not a url', '', 'about:blank',
  'http://app.localhost', 'http://printer.local/', 'http://devbox:8080', 'http://0.0.0.0', 'http://127.0.0.1', 'http://127.9.9.9', 'http://10.1.2.3', 'http://192.168.1.4', 'http://192.169.1.4',
  'http://172.15.0.1', 'http://172.16.0.1', 'http://172.31.0.1', 'http://172.32.0.1', 'http://169.254.1.1', 'http://169.253.1.1', 'http://8.8.8.8',
  'http://[::1]/', 'http://[fc00::1]/', 'http://[fd12::1]/', 'http://[2001:db8::1]/', 'http://[::ffff:10.0.0.1]/', 'http://[::ffff:127.0.0.1]/', 'http://user:pass@8.8.8.8/x y',
  // Public names that only look local, and short ways to write this computer.
  'http://localhost.example.com', 'http://127.0.0.1.example.com', 'http://printer.local.example.com', 'http://127.1/', 'http://0x7f.1/', 'http://2130706433/',
];

export default {
  'capability-gate': {
    call: capabilityGate,
    inputs: [ALL, NONE, { ...ALL, enabled: false }].flatMap((config) => CAPABILITIES.map((capability) => [capability, config] as [BrowserCapability, typeof ALL])),
  },
  'validate-navigation-url': {
    call: validateNavigationUrl,
    inputs: [ALL, NONE].flatMap((config) => URLS.map((url) => [url, config] as [string, typeof ALL])),
  },
  'with-guest': { call: drive, inputs: outcomes.map((outcome) => [outcome] as [Outcome]) },
  'navigate-guest': {
    call: navigate,
    inputs: [['http://localhost:3000/', 'loaded'], ['http://localhost:3000/', 'never'], ['http://localhost:1/', "ERR_CONNECTION_REFUSED (-102) loading 'http://localhost:1/'"]] as [string, string][],
  },
};
