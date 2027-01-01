// The Agent Monitor, the windows of their own, the settings of the paired phones, and the check of the MCP server.
import { EventEmitter } from 'node:events';
import { checkMcpConnection, wslDistrosOfCliPaths } from '../../../../../../src/main/agent/mcp-connection-check';
import { mcpServerStartFailure } from '../../../../../../src/main/agent/mcp-server-start-failure';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import { registerMcpServerHandlers } from '../../../../../../src/main/ipc/handlers/mcp-server';
import { registerMobileBridgeHandlers } from '../../../../../../src/main/ipc/handlers/mobile-bridge';
import { registerMonitorHandlers } from '../../../../../../src/main/ipc/handlers/monitor';
import { registerPopOutHandlers } from '../../../../../../src/main/ipc/handlers/pop-out';
import { buildMonitorSnapshot } from '../../../../../../src/main/monitor/monitor-aggregator';
import { MonitorPeekTracker } from '../../../../../../src/main/monitor/monitor-peek-tracker';
import { buildTaskDetailBundle } from '../../../../../../src/main/monitor/task-detail-bundle';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { onWorkflowChanged } from '../../../../../../src/main/workflows/workflow-changed';
import type { Session } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { Messages, provideElectron, type Page } from './messages';
import { live } from './sessions';

/** An answer that throws a code is the computer's refusal, and any other is another program's. */
async function withCode(answer: Promise<unknown>): Promise<unknown> {
  try {
    return await answer;
  } catch (error) {
    if (error instanceof Error && /^E[A-Z]+$/.test(error.message)) throw Object.assign(error, { code: error.message });
    throw error;
  }
}

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const events = new EventEmitter();
  const find = (id: string) => ((fake.quiet('sessions') ?? []) as Session[]).find((session) => session.id === id);
  const sessionManager = Object.assign(events, {
    listSessions: () => (fake.quiet('sessions') ?? []) as Session[],
    getSession: find,
    getSessionAgentName: (id: string) => fake.quiet('agent-name', id),
    getSessionCliTarget: (id: string) => fake.quiet('cli-target', id) ?? null,
  });
  const settings = () => ({ agent: { cliPaths: fake.quiet('cli-paths') ?? {} }, mcpServer: { enabled: fake.quiet('mcp-enabled') ?? true } });
  const service = Object.assign(new EventEmitter(), {
    whenStorageReady: () => fake.later('storage-ready'),
    getStatus: () => fake.ask('mobile-status'),
    startPairing: () => fake.later('start-pairing'),
    cancelPairing: () => { fake.ask('cancel-pairing'); },
    listDevices: () => fake.ask('mobile-devices'),
    terminalStreamedSessionIds: () => fake.ask('streamed-terminals'),
    revokeDevice: (id: string) => { fake.ask('revoke-device', id); },
    renameDevice: (id: string, name: string) => { fake.ask('rename-device', id, name); },
    setDeviceCapabilities: (id: string, capabilities: string[]) => { fake.ask('set-capabilities', id, capabilities); },
  });
  let changed = () => {};
  const context = contextOf(fake, {}, {
    sessionManager,
    mobileBridgeService: service,
    mcpServerHandle: { token: 'token' },
    configManager: {
      load: () => { fake.ask('global-config'); return settings(); },
      getEffectiveConfig: (path?: string) => { fake.ask(...(path ? ['effective-config', path] : ['global-config']) as [string]); return settings(); },
    },
    boardEvents: { onBoardChanged: (listener: () => void) => { changed = listener; } },
  });
  let workflowChanged = () => {};
  let browsersChanged = () => {};
  let showPeeks = (_peeks: Record<string, string[]>) => {};
  // The pages that asked for something, because a page that did not has nothing to take back.
  const peeking = new Set<number>();
  const warming = new Set<number>();
  class Tracker {
    constructor({ emit }: { emit: (peeks: Record<string, string[]>) => void }) { showPeeks = emit; }

    subscribe(id: number, sessions: Set<string> | null) {
      peeking.add(id);
      log(['peek', id, sessions && [...sessions].sort()]);
    }

    unsubscribe(id: number) { if (peeking.delete(id)) log(['stop-peeking', id]); }
  }
  Object.assign(browserPaneRegistry, {
    taskIds: () => new Set(fake.quiet('browser-tasks') as string[] ?? []),
    onMembershipChange: (listener: () => void) => { browsersChanged = listener; },
  });
  const restore = replace({
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
    buildMonitorSnapshot: () => fake.later('snapshot'),
    buildTaskDetailBundle: (_context: unknown, projectId: string, taskId: string) => fake.ask('task-detail', projectId, taskId),
    MonitorPeekTracker: Tracker,
    onWorkflowChanged: (listener: () => void) => { workflowChanged = listener; },
    wslDistrosOfCliPaths: (paths: object) => fake.ask('distros', paths),
    mcpServerStartFailure: () => null,
    checkMcpConnection: ({ projectId, distros, startStoppedDistros }: Record<string, unknown>) => withCode(fake.later('check-connection', projectId, distros, startStoppedDistros)),
  }, () => ({
    broadcast, buildMonitorSnapshot, buildTaskDetailBundle, MonitorPeekTracker, onWorkflowChanged, wslDistrosOfCliPaths, mcpServerStartFailure, checkMcpConnection,
  }));
  Object.assign(popOutWindowManager, {
    open: (kind: string, params: object, { seed, opener }: { seed?: unknown; opener: object }) => (fake.ask('open', kind, params, seed ?? null, opener) ? {} : null),
    close: (kind: string, params: object) => { fake.ask('close', kind, params); },
    focus: (kind: string, params: object, session?: Session) => fake.ask('focus', kind, params, session?.id ?? null) ?? false,
    has: (kind: string, params: object) => fake.ask('has', kind, params) ?? false,
    listOpenKeys: () => fake.ask('open-keys'),
    awaitAdoption: (id: number) => fake.later('adopt', String(id)),
    setPrewarmDemand: (id: number, kind: string, wanted: boolean) => {
      warming.add(id);
      fake.ask('prewarm', id, kind, wanted);
    },
    clearPrewarmDemand: (id: number) => { if (warming.delete(id)) log(['stop-prewarm', id]); },
  });
  const messages = new Messages(() => {});
  const mainWindow = Object.assign(context.mainWindow as object, {
    isMinimized: () => fake.quiet('minimized') ?? false,
    restore: () => { fake.ask('restore'); },
    focus: () => { fake.ask('focus-window'); },
    getBounds: () => fake.quiet('window-of', 1),
    webContents: Object.assign(messages.page(1), { send: (channel: string, ...values: unknown[]) => { fake.ask('send', channel, ...values); } }),
  });
  provideElectron({
    BrowserWindow: {
      fromWebContents: ({ id }: { id: number }) => {
        if (id === 1) return mainWindow;
        const bounds = fake.quiet('window-of', id);
        return bounds ? { isDestroyed: () => bounds === 'gone', getBounds: () => bounds } : null;
      },
    },
    screen: { getPrimaryDisplay: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 } }) },
  });
  registerMonitorHandlers(context);
  registerPopOutHandlers(context);
  registerMobileBridgeHandlers(context);
  registerMcpServerHandlers(context);
  const { fetch: realFetch } = globalThis;
  const realNow = performance.now;
  const realTimeout = AbortSignal.timeout;
  Object.assign(performance, { now: () => Date.now() });
  Object.assign(AbortSignal, { timeout: (milliseconds: number) => ({ milliseconds }) });
  Object.assign(globalThis, {
    fetch: async (url: string, { method, signal }: { method: string; signal: { milliseconds: number } }) => {
      const status = Number(await fake.later('fetch', url, method, signal.milliseconds));
      return { ok: status >= 200 && status <= 299, status, json: async () => (await new Response(String(await fake.later('body'))).json()) as unknown };
    },
  });
  return {
    end: () => {
      restore();
      Object.assign(performance, { now: realNow });
      Object.assign(AbortSignal, { timeout: realTimeout });
      Object.assign(globalThis, { fetch: realFetch });
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    'window-goes': () => { world.windowGone = true; },
    send: (page: Page, channel: string, ...values: unknown[]) => messages.send(page, channel, ...values),
    leave: (pageId: number, event: string, details?: object) => messages.leave(pageId, event, details),
    session: (event: string, ...values: unknown[]) => { events.emit(event, ...values); },
    'board-changed': () => changed(),
    'workflow-changed': () => workflowChanged(),
    'browsers-changed': () => browsersChanged(),
    peeks: (peeks: Record<string, string[]>) => showPeeks(peeks),
    mobile: (event: string, ...values: unknown[]) => { service.emit(event, ...values); },
  };
}

const main: Page = { id: 1 };
const other: Page = { id: 2 };
const snapshot = (generatedAt: string) => ({ rows: [], generatedAt });
const SUBSCRIBE: Call = ['send', main, 'monitor:subscribe'];
const CHANGED: Call = ['session', 'session-changed'];
const RELOAD = { isMainFrame: true, isSameDocument: false };

const MONITOR: Array<[World, Call[]]> = [
  // Pushes only while a page shows it, one for many changes.
  [{ answers: { snapshot: { $each: [snapshot('1'), snapshot('2'), snapshot('3'), snapshot('4'), snapshot('5'), snapshot('6'), snapshot('7')] } } }, [
    ['send', main, 'monitor:getSnapshot'], CHANGED, ['tick', 250], SUBSCRIBE, CHANGED, ['tick', 249], ['board-changed'], ['tick', 1], ['tick', 500], ['board-changed'], ['tick', 250], ['workflow-changed'], ['tick', 250],
    ['session', 'exit', 'a', 0], ['tick', 250], ['session', 'session-removed'], ['send', main, 'monitor:unsubscribe'], ['tick', 250], CHANGED, ['tick', 250],
  ]],
  // A slow answer does not take the place of a newer one.
  [{ answers: { snapshot: { $each: [snapshot('1'), { $after: 1000, $value: snapshot('slow') }, snapshot('new')] } } }, [SUBSCRIBE, CHANGED, ['tick', 250], CHANGED, ['tick', 250], ['tick', 1000]]],
  // Reads and pushes that fail.
  [{ answers: { snapshot: { $throws: 'The host is gone' } } }, [['send', main, 'monitor:getSnapshot'], SUBSCRIBE, CHANGED, ['tick', 250]]],
  [{ answers: { snapshot: snapshot('1'), broadcast: { $throws: 'A window is gone' } } }, [SUBSCRIBE, CHANGED, ['tick', 250]]],
  // The main window closes, before a push and during one.
  [{ answers: { snapshot: { $each: [snapshot('1'), { $after: 100, $value: snapshot('2') }] } } }, [SUBSCRIBE, CHANGED, ['tick', 250], ['window-goes'], ['tick', 100], CHANGED, ['tick', 250], ['peeks', { a: ['one'] }], ['send', main, 'monitor:revealTask', 'p', 't']]],
  // Which tasks have a browser.
  [{ answers: { snapshot: snapshot('1'), 'browser-tasks': ['t'] } }, [
    SUBSCRIBE, ['browsers-changed'], ['tick', 250], ['now', 'browser-tasks', ['u', 't']], ['browsers-changed'], ['tick', 250], ['now', 'browser-tasks', ['t', 'u']], ['browsers-changed'], ['tick', 250], ['now', 'browser-tasks', []],
    ['browsers-changed'], ['tick', 250],
  ]],
  // Pages that go without a word.
  [{ answers: { snapshot: snapshot('1') } }, [
    SUBSCRIBE, ['send', other, 'monitor:subscribe'], ['leave', 1, 'did-start-navigation', { isMainFrame: false, isSameDocument: false }], ['leave', 1, 'did-start-navigation', { isMainFrame: true, isSameDocument: true }],
    ['leave', 2, 'destroyed'], CHANGED, ['tick', 250], ['leave', 1, 'did-start-navigation', RELOAD], CHANGED, ['tick', 250], SUBSCRIBE, CHANGED, ['tick', 250], ['leave', 1, 'did-start-navigation', RELOAD], CHANGED, ['tick', 250],
    SUBSCRIBE, ['leave', 1, 'render-process-gone'], CHANGED, ['tick', 250], SUBSCRIBE, ['leave', 1, 'destroyed'], CHANGED, ['tick', 250],
  ]],
  // Peeks.
  [{}, [
    ['send', main, 'monitor:setPeekSubscribed', true], ['send', other, 'monitor:setPeekSubscribed', true, ['a', 'b']], ['send', main, 'monitor:setPeekSubscribed', true, []], ['peeks', { a: ['one', 'two'] }],
    ['send', main, 'monitor:setPeekSubscribed', false], ['leave', 2, 'did-start-navigation', { isMainFrame: true, isSameDocument: true }], ['leave', 2, 'did-start-navigation', RELOAD],
    ['send', other, 'monitor:setPeekSubscribed', true], ['leave', 2, 'render-process-gone'], ['send', other, 'monitor:setPeekSubscribed', true], ['leave', 2, 'destroyed'],
  ]],
  // The details of a task, and the way to it.
  [{ answers: { 'task-detail': { $each: [null, { $throws: 'The database is locked' }] }, minimized: { $each: [false, true] } } }, [
    ['send', other, 'monitor:getTaskDetail', 'p', 't'], ['send', other, 'monitor:getTaskDetail', 'p', 't'], ['send', other, 'monitor:revealTask', 'p', 't'], ['send', other, 'monitor:revealTask', 'p', 't'],
  ]],
];

const TERMINAL = { projectId: 'p', projectName: 'Project' };
const terminal = (id: string, changes: Partial<Session> = {}) => live(id, { taskId: '', transient: true, commandTerminalSlot: 'slot', ...changes });
const at = (x: number) => ({ x, y: 10, width: 800, height: 600 });
const focus = (page: Page, focusSessionId?: string, projectId = 'p'): Call => ['send', page, 'popOut:focus', 'command-terminal', { ...TERMINAL, projectId, focusSessionId }];
const POP_OUTS: Array<[World, Call[]]> = [
  [{ answers: { open: { $each: [true, true, true, false] }, 'window-of': { $by: { 1: at(1), 2: at(2), 3: 'gone' } } } }, [
    ['send', main, 'popOut:open', 'stats', {}], ['send', other, 'popOut:open', 'changes', { taskId: 't', projectId: 'p' }, { files: 3 }], ['send', { id: 3 }, 'popOut:open', 'monitor', {}], ['send', { id: 4 }, 'popOut:open', 'monitor', {}],
    ['window-goes'], ['send', { id: 4 }, 'popOut:open', 'monitor', {}], ['now', 'open', { $throws: 'No window can be made' }], ['send', main, 'popOut:open', 'stats', {}],
  ]],
  [{ open: { id: 'p', path: '/p' }, answers: {
    focus: true, has: { $by: { stats: true } }, 'open-keys': ['stats'], adopt: { $by: { 2: { $after: 100, $value: { descriptor: { kind: 'stats', params: {} }, seed: 1 } } } },
    sessions: [terminal('a'), terminal('slotless', { commandTerminalSlot: undefined }), terminal('unnamed', { commandTerminalSlot: '' }), terminal('ended', { status: 'exited' }), terminal('queued', { status: 'queued' }), terminal('elsewhere', { projectId: 'q' }), live('agent', { commandTerminalSlot: 'slot' })],
  } }, [
    ['send', other, 'popOut:focus', 'stats', {}], focus(other), focus(other, ''), focus(main, 'a'), focus(other, 'a'), focus(main, 'a', 'q'), focus(main, 'elsewhere', 'q'), focus(main, 'slotless'), focus(main, 'unnamed'), focus(main, 'ended'), focus(main, 'queued'),
    focus(main, 'elsewhere'), focus(main, 'agent'), focus(main, 'gone'), ['send', main, 'popOut:isOpen', 'stats', {}], ['send', main, 'popOut:isOpen', 'monitor', {}], ['send', main, 'popOut:listOpen'],
    ['send', main, 'popOut:close', 'stats', {}], ['send', other, 'popOut:adopt'], ['send', main, 'popOut:adopt'], ['tick', 100],
  ]],
  [{}, [
    ['send', main, 'popOut:prewarm', 'changes-file', true], ['send', main, 'popOut:prewarm', 'changes-file', false], ['leave', 1, 'did-start-navigation', RELOAD], ['leave', 1, 'did-navigate'],
    ['send', main, 'popOut:prewarm', 'stats', true], ['leave', 1, 'did-navigate'], ['send', main, 'popOut:prewarm', 'stats', true], ['leave', 1, 'render-process-gone'], ['send', other, 'popOut:prewarm', 'stats', true], ['leave', 2, 'destroyed'],
  ]],
];

const STATUS = { enabled: true, secureStorageAvailable: true, identityFingerprint: null, relayUrl: 'wss://relay.example.com', pairedDeviceCount: 0, pairingInProgress: false, relayState: 'idle' };
const PHONE = { deviceId: 'd', displayName: 'Phone', capabilities: ['read-board'], accessLevel: 'custom', addedByDevRig: false, pairedAt: 't', connectionState: 'idle', connectionStateSince: null };
const test = (url: string): Call => ['send', main, 'mobile:testRelay', url];
const RELAY = 'wss://relay.example.com';
const NEWS: Call[] = [
  ['mobile', 'pairingSas', { sas: { digits: '123456' }, phoneStaticPublicKeyHex: 'ab' }], ['mobile', 'pairingConfirmed', { deviceId: 'd', displayName: 'Phone' }], ['mobile', 'pairingEnded', { reason: 'Too late', kind: 'failed' }], ['mobile', 'stateChanged'], ['mobile', 'terminalStreamsChanged', ['a']],
];
const PHONES: Array<[World, Call[]]> = [
  [{ answers: { 'storage-ready': { $after: 50 }, 'mobile-status': STATUS, 'mobile-devices': { $each: [[PHONE], { $throws: 'The roster cannot be read' }] } } }, [
    ['send', main, 'mobile:getStatus'], ['send', main, 'mobile:listDevices'], ['tick', 50], ['send', main, 'mobile:listDevices'], ['tick', 50],
  ]],
  [{ answers: { 'mobile-status': { $throws: 'The storage cannot be read' } } }, [['send', main, 'mobile:getStatus']]],
  [{}, NEWS],
  [{ windowGone: true }, NEWS],
  // A relay that is not saved yet.
  [{ answers: { fetch: { $after: 120, $value: 200 }, body: { $after: 500, $value: '{"version":"1.2.3"}' } } }, [test(`${RELAY}/slot?x=1`), ['tick', 120], ['tick', 500]]],
  [{ answers: { fetch: 200, body: '\uFEFF{"version":"1.2.3"}' } }, [test(RELAY)]],
  [{ answers: { fetch: 204, body: { $each: ['', 'null', '7', '{}', '{"version":null}', '{"version":""}', { $throws: 'The connection broke' }] } } }, [test(RELAY), test(RELAY), test(RELAY), test(RELAY), test(RELAY), test(RELAY), test(RELAY)]],
  [{ answers: { fetch: { $each: [404, 503, 301, { $throws: 'fetch failed' }] } } }, [test('ws://127.0.0.1:8080'), test(RELAY), test(RELAY), test(RELAY), test('relay'), test('ws://relay.example.com'), test('')]],
];

const PATHS = { claude: '//wsl.localhost/Ubuntu/usr/bin/claude', codex: null };
const wsl = (distro: string) => ({ kind: 'wsl', distro, wslExe: 'wsl.exe', cliPath: '/usr/bin/claude' });
const CHECK: Call = ['send', main, 'mcpServer:checkConnection'];
const OUTPUT = (id: string): Call => ['session', 'first-output', id];
const CONNECTIONS: Array<[World, Call[]]> = [
  [{ open: { id: 'p', path: '/p' }, answers: { 'cli-paths': PATHS, distros: ['Ubuntu'], 'check-connection': { $each: [{ connected: true }, { connected: false, error: 'HTTP 500' }, { $throws: 'wsl.exe is not there' }, { $throws: 'EPERM' }] } } }, [
    ['send', main, 'mcpServer:checkConnection', { explicit: true }], ['send', main, 'mcpServer:checkConnection', {}], CHECK, CHECK,
  ]],
  [{ answers: { distros: [], 'check-connection': { connected: true } } }, [CHECK]],
  [{ open: { id: 'p', path: '' }, answers: { distros: [], 'check-connection': { connected: true } } }, [CHECK]],
  [{ answers: {
    sessions: [live('a'), live('b'), live('w'), live('shell')], 'agent-name': { $by: { a: 'claude', b: 'claude', w: 'claude' } }, 'cli-target': { $by: { w: wsl('Ubuntu') } },
    'check-connection': { $each: [{ $throws: 'EPERM' }, { connected: true }, { connected: false, error: 'From Ubuntu: no answer' }] },
  } }, [OUTPUT('shell'), OUTPUT('a'), OUTPUT('b'), OUTPUT('a'), OUTPUT('w'), OUTPUT('w')]],
  [{ answers: { sessions: [live('a')], 'agent-name': 'claude', 'mcp-enabled': false } }, [OUTPUT('a')]],
];

export default {
  'monitor': scenarios(app, MONITOR),
  'pop-outs': scenarios(app, POP_OUTS),
  'mobile-bridge': scenarios(app, PHONES),
  'mcp-connections': scenarios(app, CONNECTIONS),
};
