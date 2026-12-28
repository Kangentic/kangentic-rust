// The tools that drive a Browser pane, on pages made of a script. `tests/recordings/browser.rs` plays the same.
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import type { WebContents } from 'electron';
import {
  browserCaptureDirectory, captureCopiesFolder, copiesInlineCaptures, copyScreenshotForCaller, deliverCapture, droppedFileName, evaluatedValueText, fetchFilesFromHost,
  type BrowserCaptureCaller,
} from '../../../../../../src/main/agent/mcp-http/browser-capture-file';
import { invalidThrottleInput, registerBrowserTools } from '../../../../../../src/main/agent/mcp-http/browser-tools';
import * as toolResult from '../../../../../../src/main/agent/mcp-http/tool-result';
import { setBrowserPaneOpenerHost, type BrowserPaneOpenerHost } from '../../../../../../src/main/browser/browser-pane-opener';
import { clearBrowserPaneReason } from '../../../../../../src/main/browser/browser-pane-reason';
import { browserPaneRegistry, type BrowserPaneEntry, type BrowserPaneStatus } from '../../../../../../src/main/browser/browser-pane-registry';
import * as cdp from '../../../../../../src/main/browser/cdp/cdp';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { setRemoteProjectLookup } from '../../../../../../src/main/remote/host-paths';
import { setHostAccessLookup, type HostAccess } from '../../../../../../src/main/remote/host-transfer';
import type { HostCommandRequest } from '../../../../../../src/main/remote/protocol/messages';
import { browserOwnerKind, commandTerminalBrowserOwner, designAgentBrowserOwner, parseCommandTerminalBrowserOwner } from '../../../../../../src/shared/browser/browser-owner';
import { IPC } from '../../../../../../src/shared/ipc-channels';
import { callTool, collect, listTools } from './world';

/** The recorder exports what a module keeps to itself, too. */
const { formatBytes } = toolResult as unknown as { formatBytes: (bytes: number) => string };

type Json = null | boolean | number | string | Json[] | { [key: string]: Json | undefined };
type Args = Record<string, Json>;

/** How a page answers a command. The first rule that matches and has turns left wins, and `{}` without one. */
interface Rule {
  on: string;
  /** Only a command whose parameters have this text in them. */
  having?: string;
  value?: Json;
  /** Every command of the method fails. */
  refuse?: string;
  /** Every command of the method takes this long. */
  afterMs?: number;
  times?: number;
}

interface Pane {
  handle: string;
  owner?: string;
  project?: string | null;
  kind?: 'pane' | 'lane';
  url?: string;
  visibility?: 'showing' | 'hidden' | 'parked';
}

interface Scene {
  panes?: Pane[];
  replies?: Rule[];
  /** What happens on every page before the call: after how many minutes, and the event. */
  events?: [number, string, Json][];
  /** The computer's clock is this far past the first moment of 2026, which is when every file was written. */
  days?: number;
  config?: Record<string, boolean>;
  /** Without it: the agent of `task-1`. */
  caller?: 'nobody' | 'terminal' | 'designer' | 'unnamed';
  /** Which ways the pane can go, and whether a page comes of it. */
  history?: { back?: boolean; forward?: boolean; arrives?: boolean };
  /** How a load ends. */
  load?: string;
  /** Whether the clock runs. Then only whether something was sent is kept. */
  runs?: boolean;
  /** No project folder is known. */
  homeless?: boolean;
  /** The project is on a host with these files. */
  host?: { folder?: string; files?: Record<string, string>; sizes?: Record<string, number>; down?: boolean; gone?: boolean };
  files?: Record<string, string>;
  /** Calls made first. What they sent is kept too. */
  before?: [string, Args][];
}

/** The folder for temporary files, on every computer. */
const TEMPORARY = '/tmp';
process.env.TMPDIR = process.env.TEMP = process.env.TMP = TEMPORARY;

const START = Date.parse('2026-01-01T00:00:00.000Z');
const PROJECT = 'proj-1';
const FOLDER = '/projects/proj-1';
const HOST_FOLDER = '/home/dev/proj';
const APP = 'http://localhost:5173/';
const CONFIG = { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false };
const OWNERS = { task: 'task-1', nobody: undefined, terminal: commandTerminalBrowserOwner(PROJECT, 'slot-2'), designer: designAgentBrowserOwner('task-1'), unnamed: 'task-1' };

/** What the driver sends to get ready, whichever tool is called. `crates/main/browser/cdp` has its own recordings of it. */
const SETUP = /^(\w+\.(enable|disable)|Emulation\.setFocusEmulationEnabled|(WebAuthn|Target)\..*|Runtime\.runIfWaitingForDebugger)$/;
/** Times to the minute, because the port's clock runs. Addresses of files without the drive of the computer that records. */
const cutText = (text: string): string => text.replace(/file:\/\/\/[A-Z]:\//g, 'file:///').replace(/(\d{4}-\d\d-\d\dT\d\d:\d\d):\d\d\.\d{3}Z/g, '$1').replace(/\b1767\d{9}\b/g, (time) => String(Math.floor(Number(time) / 60_000)));
const cut = (value: unknown): unknown => {
  if (typeof value === 'string') return cutText(value);
  if (typeof value === 'number') return Number.isInteger(value) && /^1767\d{9}$/.test(String(value)) ? Math.floor(value / 60_000) : value;
  if (Array.isArray(value)) return value.map(cut);
  return value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([key, member]) => [key, cut(member)])) : value;
};
/** The page's own programs are long, and the driver has recordings of them. */
const short = (params: Json | undefined): Json => {
  if (!params || typeof params !== 'object' || Array.isArray(params)) return params ?? null;
  const kept = JSON.parse(JSON.stringify(params)) as Record<string, Json>;
  for (const [key, value] of Object.entries(kept)) if (typeof value === 'string' && value.length > 200) kept[key] = `${value.length} characters`;
  return kept;
};

class Page {
  readonly events = new EventEmitter();
  readonly debuggerEvents = new EventEmitter();
  readonly did: string[] = [];
  readonly sent: [string, Json][] = [];
  readonly webContents: WebContents;

  constructor(id: number, public url: string, scene: Scene) {
    const rules = (scene.replies ?? []).map((rule) => ({ ...rule, left: rule.times ?? Number.POSITIVE_INFINITY }));
    const { back = false, forward = false, arrives = true } = scene.history ?? {};
    const go = (direction: string): void => {
      this.did.push(direction);
      setImmediate(() => {
        this.url = `${APP}${direction}`;
        if (arrives) this.events.emit('did-navigate');
      });
    };
    this.webContents = {
      id,
      isDestroyed: () => false,
      isCrashed: () => false,
      isLoadingMainFrame: () => false,
      getURL: () => this.url,
      getZoomFactor: () => 1,
      loadURL: async (url: string) => {
        this.did.push(`load ${url}`);
        if (scene.load) throw new Error(scene.load);
      },
      on: this.events.on.bind(this.events), once: this.events.once.bind(this.events), off: this.events.off.bind(this.events), removeListener: this.events.off.bind(this.events),
      navigationHistory: { canGoBack: () => back, canGoForward: () => forward, goBack: () => go('back'), goForward: () => go('forward') },
      capturePage: async () => ({}),
      debugger: {
        attach: () => undefined,
        detach: () => undefined,
        on: this.debuggerEvents.on.bind(this.debuggerEvents), removeListener: this.debuggerEvents.off.bind(this.debuggerEvents),
        sendCommand: async (method: string, params?: Json) => {
          if (!SETUP.test(method)) this.sent.push([method, short(params)]);
          const text = JSON.stringify(params ?? null);
          const rule = rules.find((candidate) => candidate.left > 0 && candidate.on === method && text.includes(candidate.having ?? ''));
          if (!rule) return {};
          rule.left -= 1;
          if (rule.afterMs !== undefined) await new Promise((resolve) => setTimeout(resolve, rule.afterMs));
          if (rule.refuse !== undefined) throw new Error(rule.refuse);
          return rule.value ?? {};
        },
      },
    } as unknown as WebContents;
  }
}

function fakeHost(host: NonNullable<Scene['host']>): { access: HostAccess; files: Map<string, Buffer>; removed: string[] } {
  const files = new Map(Object.entries(host.files ?? {}).map(([file, text]) => [file, Buffer.from(text)]));
  const removed: string[] = [];
  const answer = (stdout: string): object => ({ code: 0, stdout, stderr: '', timedOut: false });
  const runCommand = async (request: HostCommandRequest): Promise<object> => {
    if (host.down) throw new Error('the link is down');
    const [hostPath, offset, length] = request.args.slice(3);
    if (request.stdin !== undefined || length === 'finish' || length === 'abort') {
      const bytes = Buffer.from(request.stdin ?? '', 'base64');
      if (length === 'first') files.set(hostPath, bytes);
      if (length === 'more') files.set(hostPath, Buffer.concat([files.get(hostPath) ?? Buffer.alloc(0), bytes]));
      return answer('KG:ok\n');
    }
    const file = files.get(hostPath);
    if (!file) return answer('KG:missing\n');
    const size = host.sizes?.[hostPath];
    if (size !== undefined) return answer(`KG:size:${size}\nKG:toobig\n`);
    return answer(`KG:size:${file.length}\nKG:out:${file.subarray(Number(offset), Number(offset) + Number(length)).toString('base64')}\n`);
  };
  const access = { hostId: 'host-1', runCommand, removeFiles: async (paths: string[]) => { removed.push(...paths); return { removed: paths.length }; } } as unknown as HostAccess;
  return { access, files, removed };
}

/** The app window: it closes panes it is told to close, and mounts none. */
function appWindow(heard: string[]): BrowserPaneOpenerHost {
  return {
    currentProjectId: PROJECT, currentProjectPath: FOLDER,
    taskExists: () => true, commandTerminalLive: () => false, hasUnregisteredGuest: () => false,
    designServedUrl: () => null, designServeIsStarting: () => false, browserOverrides: () => null,
    send: (channel, project, about, purpose) => {
      if (channel === IPC.BROWSER_PANE_OPEN_REQUEST) heard.push(`open ${about as string} ${purpose as string}`);
      if (channel === IPC.BROWSER_PANE_CLOSE_REQUEST) {
        heard.push(`close ${project as string} ${(about as string[]).join(',')}`);
        for (const pane of (about as string[]).flatMap((owner) => browserPaneRegistry.getByTaskId(owner))) browserPaneRegistry.unregister(pane.sessionId);
      }
      return true;
    },
    detailIsOpen: () => false, hasDetachedWindow: () => false, closeDetachedWindow: () => false,
    forgetSavedUrl: () => undefined, savedUrl: () => null, saveUrl: () => undefined,
  };
}

const captureCaller = (scene: Scene): BrowserCaptureCaller => ({
  projectId: PROJECT,
  projectPath: scene.homeless ? null : FOLDER,
  callerSessionId: scene.caller === 'nobody' ? undefined : 'sess-a',
  sessionCwd: scene.caller === 'nobody' || scene.homeless ? null : `${FOLDER}/.kangentic/worktrees/7`,
});

function toolsOf(scene: Scene): Map<string, never> {
  const caller = captureCaller(scene);
  const captureDirectory = (): string => browserCaptureDirectory(caller);
  const owner = OWNERS[scene.caller ?? 'task'];
  return collect((server) => registerBrowserTools(server, () => ({ ...CONFIG, ...scene.config }), {
    projectId: PROJECT,
    callerSessionId: caller.callerSessionId,
    sessions: { getSessionTaskId: () => undefined, ...(scene.caller === 'unnamed' ? {} : { getCommandTerminalName: (project, slot) => `Shell ${slot} of ${project}` }) },
    captureDirectory,
    captureCopyDirectory: () => (copiesInlineCaptures(caller.projectPath) ? captureCopiesFolder(captureDirectory()) : null),
    deliverCapture: (saved) => deliverCapture(saved, caller.projectPath),
    fetchDroppedFiles: (paths, directory) => fetchFilesFromHost(paths, directory, caller.projectPath),
  }, owner)) as unknown as Map<string, never>;
}

const drain = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

async function call(scene: Scene, tool: string, args: Args): Promise<object> {
  const later = (scene.days ?? 0) * 86_400_000;
  if (scene.runs) {
    mock.timers.reset();
    mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START });
  } else mock.timers.tick(later);
  const pages = new Map<number, Page>();
  const heard: string[] = [];
  const host = scene.host && fakeHost(scene.host);
  const entries = (browserPaneRegistry as unknown as { panes: Map<string, BrowserPaneEntry> }).panes;
  const pageOf = (entry: BrowserPaneEntry): Page => pages.get(entry.webContentsId)!;
  mock.method(browserPaneRegistry, 'resolveLiveGuest', (entry: BrowserPaneEntry) => ({ ok: true, webContents: pageOf(entry).webContents }));
  mock.method(browserPaneRegistry, 'list', (): BrowserPaneStatus[] => [...entries.values()].map((entry) => ({
    ...entry, url: pageOf(entry).url, alive: true, debuggerAttached: cdp.isDebuggerAttached(pageOf(entry).webContents),
    owner: browserOwnerKind(entry.taskId), commandTerminalSlot: parseCommandTerminalBrowserOwner(entry.taskId)?.slot ?? null,
  })));
  mock.method(popOutWindowManager, 'has', () => false);
  setBrowserPaneOpenerHost(() => appWindow(heard));
  setRemoteProjectLookup((path) => (host && path === FOLDER ? { hostId: 'host-1', path: scene.host?.folder ?? HOST_FOLDER } : null));
  setHostAccessLookup(() => (host && !scene.host?.gone ? host.access : null));
  try {
    for (const pane of scene.panes ?? [{ handle: 'pane_a' }]) {
      const page = new Page(pages.size + 1, pane.url ?? APP, scene);
      pages.set(page.webContents.id, page);
      browserPaneRegistry.register({
        handle: pane.handle, ownerSessionId: 'sess-a', taskId: pane.owner ?? 'task-1', projectId: pane.project === undefined ? PROJECT : pane.project,
        webContentsId: page.webContents.id, url: page.url, kind: pane.kind ?? 'pane', visibility: pane.visibility ?? (pane.kind === 'lane' ? 'offscreen' : 'showing'),
      });
      if (scene.events) cdp.attachDebugger(page.webContents);
    }
    for (const [minutes, method, params] of scene.events ?? []) {
      mock.timers.tick(minutes * 60_000);
      for (const page of pages.values()) page.debuggerEvents.emit('message', {}, method, params, '');
    }
    const tools = toolsOf(scene) as never;
    for (const [earlier, given] of scene.before ?? []) await callTool(tools, `kangentic_browser_${earlier}`, given);
    const answering = callTool(tools, tool, args);
    if (scene.runs) {
      let isDone = false;
      void answering.finally(() => { isDone = true; });
      for (let left = 60_000; !isDone && left > 0; left -= 1) {
        await drain();
        mock.timers.tick(1);
      }
    }
    const answer = await answering;
    await drain();
    return {
      answer: cut(answer),
      sent: Object.fromEntries([...pages.values()].map((page, index) => [index, scene.runs ? page.sent.length > 0 : page.sent])),
      did: [...pages.values()].map((page) => page.did),
      heard,
      ...(host ? { host: { files: Object.fromEntries([...host.files].map(([file, bytes]) => [file, bytes.toString('utf8')])), removed: host.removed } } : {}),
    };
  } finally {
    for (const handle of [...entries.keys()]) browserPaneRegistry.unregister(handle);
    for (const page of pages.values()) cdp.detachDebugger(page.webContents);
    for (const owner of Object.values(OWNERS)) if (owner) clearBrowserPaneReason(owner);
    setBrowserPaneOpenerHost(null as never);
    setRemoteProjectLookup(null);
    setHostAccessLookup(null);
    mock.restoreAll();
  }
}

const css = (nodeId: number, times?: number): Rule[] => [
  { on: 'DOM.getDocument', value: { root: { nodeId: 1, backendNodeId: 1 } } }, { on: 'DOM.querySelector', value: { nodeId }, times },
];
/** The page finds exactly one element a user could act on. */
const ONE: Rule[] = [
  { on: 'DOM.getDocument', value: { root: { nodeId: 1, backendNodeId: 1 } } },
  { on: 'Runtime.evaluate', having: '"returnByValue":false', value: { result: { type: 'object', subtype: 'node', objectId: 'o1' } } },
  { on: 'DOM.requestNode', value: { nodeId: 7 } },
];
const box = (left: number, top: number, width = 20, height = 10): Rule => {
  const corners = [left, top, left + width, top, left + width, top + height, left, top + height];
  return { on: 'DOM.getBoxModel', value: { model: { content: corners, padding: corners, border: corners, margin: corners, width, height } } };
};
const FOUND = [...ONE, box(10, 20)];
const FIRST = [...css(5), box(10, 20)];
const NONE: Rule[] = [...css(0), { on: 'Runtime.evaluate', having: '"returnByValue":false', value: { result: { type: 'object', subtype: 'null', value: null } } }];
const SEVERAL: Rule[] = [
  { on: 'Runtime.evaluate', having: '"returnByValue":false', value: { result: { type: 'object', objectId: 'o1' } } },
  { on: 'Runtime.callFunctionOn', value: { result: { value: { total: 2, candidates: [
    { index: 0, tag: 'button', text: 'Save', id: null, inDialog: false, topmost: true, box: { x: 1, y: 2, width: 3, height: 4 }, selector: '#one' },
    { index: 1, tag: 'button', text: 'Save', id: 'two', inDialog: true, topmost: false, box: { x: 1, y: 2, width: 3, height: 4 }, selector: '#two' },
  ] } } } },
];
const html = (text: string, times?: number): Rule => ({ on: 'DOM.getOuterHTML', value: { outerHTML: text }, times });
const evaluated = (value: Json | undefined, having = ''): Rule => ({ on: 'Runtime.evaluate', having, value: { result: { value } } });

/** The start of a picture, which says how large it is. */
const png = (width: number, height: number): string => {
  const bytes = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(bytes);
  bytes.writeUInt32BE(width, 16);
  bytes.writeUInt32BE(height, 20);
  return bytes.toString('base64');
};
const state = (ratio = 1): Rule => evaluated({ width: 740, height: 749, devicePixelRatio: ratio, scrollX: 0, scrollY: 0, contentWidth: 740, contentHeight: 3000 }, 'contentHeight');
const LAYOUT: Rule[] = [
  { on: 'Page.getLayoutMetrics', value: { cssLayoutViewport: { clientWidth: 740, clientHeight: 749 }, cssContentSize: { width: 740, height: 3000 } } },
  evaluated(1, '"window.devicePixelRatio"'),
];
const picture = (width: number, height: number): Rule => ({ on: 'Page.captureScreenshot', value: { data: png(width, height) } });
/** A hidden page, whose pictures no pane limits. */
const LANE: Pane[] = [{ handle: 'lane_a', kind: 'lane' }];
const shot = (more: Rule[] = [], over: Scene = {}): Scene => ({ panes: LANE, replies: [...more, state(), ...LAYOUT, picture(740, 749)], ...over });

const TERMINAL = commandTerminalBrowserOwner(PROJECT, 'slot-2');
const DESIGNER = designAgentBrowserOwner('task-1');
const CROWD: Pane[] = [
  { handle: 'pane_a' }, { handle: 'pane_b', owner: 'task-2', visibility: 'hidden' }, { handle: 'pane_c', owner: TERMINAL },
  { handle: 'pane_d', owner: 'task-9', project: 'proj-2' }, { handle: 'pane_e', owner: 'task-8', project: null }, { handle: 'lane_d', owner: DESIGNER, kind: 'lane' },
];

type Case = [Scene, string, Args];
const on = (tool: string, scene: Scene, args: Args = {}): Case => [scene, `kangentic_browser_${tool}`, args];
/** The page has the element, has it not, or has several. */
const element = (tool: string, args: Args, more: Rule[] = []): Case[] => [
  on(tool, { replies: [...FOUND, ...more] }, args),
  on(tool, { replies: [...FIRST, ...more] }, { ...args, strict: false }),
  on(tool, { replies: NONE }, args),
  on(tool, { replies: SEVERAL }, args),
];

const LINES: Scene['events'] = [['log', 'first'], ['error', 'second'], ['log', 'third']].map(([level, text]) => [1, 'Console.messageAdded', { message: { source: 'console-api', level, text } }]);
const request = (id: string, url: string): [number, string, Json] => [0, 'Network.requestWillBeSent', { requestId: id, request: { url, method: 'GET' }, type: 'Fetch', timestamp: 10 }];
const REQUESTS: Scene['events'] = [
  request('1', `${APP}api/ok`), [0, 'Network.responseReceived', { requestId: '1', timestamp: 10.25, response: { status: 200 } }],
  request('2', `${APP}api/broken`), [0, 'Network.responseReceived', { requestId: '2', timestamp: 11, response: { status: 404 } }],
  request('3', `${APP}gone`), [0, 'Network.loadingFailed', { requestId: '3', errorText: 'net::ERR_FAILED', timestamp: 10.5 }],
  request('4', `${APP}api/waiting`),
];
const CAPTURES = `${FOLDER}/.kangentic/worktrees/7/.kangentic/captures/sess-a`;
const OFF = { enabled: false };

const CALLS: Case[] = [
  on('list_panes', { panes: [] }), on('list_panes', { panes: CROWD }), on('list_panes', { panes: CROWD, config: OFF }, { includeOtherProjects: true }),
  on('list_panes', { panes: CROWD, caller: 'nobody' }), on('list_panes', { panes: CROWD, caller: 'terminal' }), on('list_panes', { panes: CROWD, caller: 'designer' }, { includeOtherProjects: true }),
  on('list_panes', { panes: CROWD, caller: 'unnamed' }),

  on('open_pane', {}, { purpose: 'for-user', reason: 'showing you the board' }), on('open_pane', {}, { purpose: 'own-work', reason: 'measuring' }),
  on('open_pane', {}, { purpose: 'for-user', reason: 'showing you the board', url: 'http://localhost:4000' }), on('open_pane', {}, { purpose: 'own-work', reason: 'x', url: 'ftp://localhost' }),
  on('open_pane', { caller: 'nobody' }, { purpose: 'own-work', reason: 'x' }), on('open_pane', { config: { allowNavigation: false } }, { purpose: 'own-work', reason: 'x' }),
  on('open_pane', { load: 'ERR_CONNECTION_REFUSED (-102)' }, { purpose: 'own-work', reason: 'x', url: 'http://localhost:4000' }),
  on('pop_out', { caller: 'nobody' }), on('pop_out', { panes: [] }), on('pop_out', { caller: 'designer' }), on('pop_out', { config: OFF }),
  on('dock', { caller: 'nobody' }), on('dock', {}), on('dock', { caller: 'designer' }),

  on('close_pane', { panes: CROWD }), on('close_pane', { panes: CROWD }, { all: true }), on('close_pane', { panes: CROWD }, { taskId: 'task-2' }),
  on('close_pane', { panes: CROWD }, { sessionId: 'pane_d' }), on('close_pane', { panes: CROWD }, { sessionId: 'pane_d', includeOtherProjects: true }),
  on('close_pane', { panes: CROWD, caller: 'terminal' }), on('close_pane', { panes: [] }), on('close_pane', { config: OFF }),

  on('navigate', {}, { url: 'http://localhost:4000/a?b' }), on('navigate', {}, { url: 'file:///etc/hosts' }), on('navigate', { config: { restrictNavigationToLocalhost: true } }, { url: 'https://example.com' }),
  on('navigate', { config: { allowNavigation: false } }, { url: APP }), on('navigate', { panes: CROWD }, { url: APP, sessionId: 'pane_d' }), on('navigate', { panes: CROWD }, { url: APP, taskId: 'task-2' }),
  on('navigate', { panes: CROWD }, { url: APP, sessionId: 'lane_d' }), on('navigate', { panes: [] }, { url: APP }), on('navigate', { load: 'ERR_FAILED (-2)' }, { url: APP }),
  on('navigate', { panes: CROWD, caller: 'nobody' }, { url: APP }), on('navigate', { panes: CROWD, caller: 'terminal' }, { url: APP }),

  on('screenshot', shot()), on('screenshot', shot([], { homeless: true })), on('screenshot', shot([], { host: {} })), on('screenshot', shot([], { caller: 'nobody' }), { sessionId: 'lane_a' }),
  on('screenshot', shot(), { format: 'png' }), on('screenshot', shot(), { format: 'png', quality: 40, fullPage: true }), on('screenshot', shot(), { quality: 40, maxBytes: 100 }),
  on('screenshot', shot(), { saveToFile: true }), on('screenshot', shot([], { host: {} }), { saveToFile: true, format: 'png', maxBytes: 5 }), on('screenshot', shot([], { homeless: true }), { saveToFile: true }),
  on('screenshot', shot([], { host: { down: true } }), { saveToFile: true }), on('screenshot', shot([], { host: { gone: true } }), { saveToFile: true }),
  on('screenshot', shot([], { days: 2, host: {}, files: { [`${CAPTURES}/screenshot-old.png`]: 'old', [`${CAPTURES}/dom-old.html`]: 'old', [`${CAPTURES}/notes.txt`]: 'mine' } }), { saveToFile: true }),
  on('screenshot', shot([], { days: 2, files: { [`${CAPTURES}/copies/screenshot-old.png`]: 'old', [`${CAPTURES}/screenshot-old.png`]: 'old' } })),
  on('screenshot', shot([], { files: { [CAPTURES]: 'a file is in the way' } }), { saveToFile: true }), on('screenshot', shot([], { files: { [`${CAPTURES}/copies`]: 'a file is in the way' } })),
  on('screenshot', shot([evaluated({ kind: 'vite', message: 'Unexpected token', file: 'src/App.tsx' }, 'vite-error-overlay')])),
  on('screenshot', shot([evaluated({ kind: 'next', message: 'The overlay is showing', file: null }, 'vite-error-overlay')])),
  on('screenshot', shot([{ on: 'Page.captureScreenshot', value: {} }])), on('screenshot', shot([{ on: 'Page.captureScreenshot', refuse: 'Unable to capture screenshot' }])), on('screenshot', shot([], { config: OFF })),
  on('screenshot_element', shot(FIRST), { selector: '.save' }), on('screenshot_element', shot(FIRST), { selector: '.save', format: 'jpeg', quality: 30, saveToFile: true }),
  on('screenshot_element', shot(NONE), { selector: '.save' }), on('screenshot_element', shot([...FIRST, { on: 'Page.captureScreenshot', value: {} }]), { selector: '.save' }),

  on('screenshot', shot(), { maxBytes: 5 }), on('screenshot', shot([], { host: { folder: '/home/dev/my proj#1' } }), { saveToFile: true }),
  on('screenshot', shot([evaluated({ kind: 'vite', message: 'Unexpected token', file: 'src/App.tsx' }, 'vite-error-overlay')]), { saveToFile: true }),

  on('query_dom', { replies: [...css(5), html('<b>é</b>')] }, { selector: 'b' }), on('query_dom', { replies: [...css(5), html('<b>é</b>'), box(1.5, 2, 30.25, 4)] }, { selector: 'b', includeBox: true }),
  on('query_dom', { replies: [...css(5), html('<b>é</b>'), { on: 'DOM.getBoxModel', refuse: 'no box' }] }, { selector: 'b', includeBox: true }), on('query_dom', { replies: css(0) }, { selector: 'b' }),
  on('query_dom', { replies: [...css(5), html('<b>é</b>'), box(1.5, 2)] }, { selector: 'b', includeBox: true, saveToFile: true }), on('query_dom', { replies: [...css(5), html('<b>é</b>')], host: {} }, { selector: 'b', saveToFile: true }),
  on('query_dom', { replies: [...css(5), html('<b>é</b>')], host: { gone: true } }, { selector: 'b', saveToFile: true }), on('query_dom', { replies: [...css(5), html('x')], caller: 'nobody' }, { selector: 'b', saveToFile: true }),
  on('query_all', { replies: [evaluated({ selector: 'li', kind: 'css', total: 3, returned: 0, truncated: true, elements: [] })] }, { selector: 'li' }),
  on('query_all', { replies: [evaluated({ selector: 'li', kind: 'css', total: 0, returned: 0, truncated: false, elements: [] })] }, { selector: 'li', includeHtml: true, limit: 7 }),
  on('query_all', { replies: [evaluated(null)] }, { selector: 'li' }), on('query_all', { replies: [{ on: 'Runtime.evaluate', value: { result: {}, exceptionDetails: { text: 'Uncaught', exception: { description: 'SyntaxError: bad selector' } } } }] }, { selector: '..' }),
  on('bounding_box', { replies: FIRST }, { selector: 'b' }), on('bounding_box', { replies: css(0) }, { selector: 'b' }),

  on('console', { events: LINES }), on('console', { events: LINES }, { level: 'all', limit: 2 }), on('console', { events: LINES }, { level: 'error' }), on('console', { events: LINES }, { since: '2026-01-01T00:01:30.000Z' }),
  on('console', { events: LINES }, { since: '2026-01-01T00:01:30.000Z', level: 'log' }), on('console', { events: LINES }, { since: 'yesterday' }), on('console', { events: LINES }, { since: '' }), on('console', {}),
  on('console', { events: Array.from({ length: 101 }, (_, index) => [0, 'Console.messageAdded', { message: { source: 'console-api', level: 'log', text: `${index}` } }]) }), on('network', { events: Array.from({ length: 51 }, (_, index) => request(`${index}`, `${APP}${index}`)) }),
  on('network', { events: REQUESTS }), on('network', { events: REQUESTS }, { urlContains: '/api/', limit: 2 }), on('network', { events: REQUESTS }, { failedOnly: true }), on('network', { events: REQUESTS }, { urlContains: '' }), on('network', {}),
  on('handle_dialog', { events: [[0, 'Page.javascriptDialogOpening', { type: 'confirm', message: 'Leave?', url: APP }]] }, { accept: true }), on('handle_dialog', {}, { accept: false, promptText: 'x', persist: true }), on('handle_dialog', {}, { accept: true, persist: false }),

  on('wait', {}), on('wait', {}, { selector: '', domText: '' }), on('wait', { replies: [...css(5), html('<p>Signed in</p>')] }, { domText: 'Signed in' }), on('wait', { replies: [...css(5), html('<p/>')] }, { selector: 'p', domText: '' }), on('wait', { replies: [...css(5), html('<p>x</p>')] }, { selector: '', domText: 'x' }),
  on('wait', { panes: [] }, { selector: 'p' }), on('wait', { config: OFF }, { selector: 'p' }),

  ...element('click', { selector: '.save' }), on('click', { replies: FOUND }, { selector: '.save', button: 'right' }), on('click', {}, { x: 10.5, y: 20 }), on('click', {}, { x: 10.5, y: 20, coordSpace: 'viewport', button: 'middle' }),
  on('click', {}, {}), on('click', {}, { x: 4 }), on('click', shot([state(2)]), { x: 100, y: 51, coordSpace: 'image' }), on('click', { panes: LANE, replies: LAYOUT }, { x: 100, y: 50, coordSpace: 'image' }), on('click', { panes: LANE }, { x: 1, y: 1, coordSpace: 'image' }),
  on('click', { config: { allowInteraction: false } }, { x: 1, y: 1 }), on('click', { replies: NONE }, { selector: '', x: 1, y: 1 }),
  ...element('type', { selector: 'input', text: 'aé' }), on('type', { replies: FOUND }, { selector: 'input', text: 'b', clearFirst: true }), on('type', {}, { text: 'c', clearFirst: true }),
  ...element('keypress', { selector: 'input', keys: 'Enter' }), on('keypress', {}, { keys: 'Ctrl+Shift+p' }), on('keypress', {}, { keys: 'ArrowDown ArrowDown' }),
  ...element('hover', { selector: '.menu' }),
  on('drag', { replies: FOUND }, { fromSelector: '.a', toSelector: '.b', steps: 3 }), on('drag', { replies: [...css(5), box(0, 0)] }, { fromSelector: '.a', toSelector: '.b', strict: false }), on('drag', { replies: NONE }, { fromSelector: '.a', toSelector: '.b' }),
  on('scroll', { replies: LAYOUT }, { deltaY: 600 }), on('scroll', {}, { deltaX: -5 }), on('scroll', {}), on('scroll', {}, { deltaX: 0, deltaY: 0 }), on('scroll', { replies: [...FOUND, ...LAYOUT] }, { selector: '.list', deltaY: 10 }),
  on('scroll', { replies: NONE }, { selector: '.list', deltaY: 10 }),
  ...[{ ok: true, value: 'nl' }, { ok: false, reason: 'not-a-select' }, { ok: false, reason: 'no-match' }].map((value) => on('select_option', {
    replies: [...ONE, { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, { on: 'Runtime.callFunctionOn', value: { result: { value } } }],
  }, { selector: 'select', value: 'nl', label: 'Dutch', index: 2 })),
  on('select_option', { replies: NONE }, { selector: 'select', index: 0 }), on('select_option', {}, { selector: 'select' }),
  on('drop_files', { replies: FOUND }, { selector: '.drop', paths: ['/a file.png', '/b.txt'] }), on('drop_files', { replies: NONE }, { selector: '.drop', paths: ['/a'] }),
  on('drop_files', { replies: FOUND, host: { files: { '/home/dev/a.png': 'A', '/home/dev/x/a.png': 'B', '/home/dev/a\\..\\..\\evil:.png': 'C' } } }, { selector: '.drop', paths: ['/home/dev/a.png', '/home/dev/x/a.png', '/home/dev/a\\..\\..\\evil:.png'] }),
  on('drop_files', { replies: FOUND, days: 2, host: { files: { '/home/dev/a.png': 'A', '/home/dev/huge': 'H' }, sizes: { '/home/dev/huge': 62_500_000 } }, files: { [`${CAPTURES}/drop-aaaaaa/0/kept.png`]: 'old', [`${CAPTURES}/other/0/kept.png`]: 'mine' } }, { selector: '.drop', paths: ['/home/dev/a.png', '/home/dev/gone', '/home/dev/huge'] }),
  on('drop_files', { replies: FOUND, host: { files: { '/home/dev/a.png': 'A' } }, files: { [`${CAPTURES}/drop-aaaaaa/0/kept.png`]: 'new' } }, { selector: '.drop', paths: ['/home/dev/a.png'] }),
  on('drop_files', { replies: FOUND, host: { gone: true } }, { selector: '.drop', paths: ['/a', '/b'] }), on('drop_files', { replies: FOUND, host: { down: true } }, { selector: '.drop', paths: ['/a'] }),
  // Each tool that acts on the page or takes it elsewhere, with its switch off.
  ...([
    ['click', { selector: '.save' }], ['type', { selector: 'input', text: 'a' }], ['keypress', { keys: 'Enter' }], ['hover', { selector: '.menu' }], ['drag', { fromSelector: '.a', toSelector: '.b' }],
    ['scroll', { deltaY: 600 }], ['select_option', { selector: 'select', value: 'nl' }], ['drop_files', { selector: '.drop', paths: ['/a file.png'] }], ['handle_dialog', { accept: true }],
  ] as [string, Record<string, Json>][]).map(([tool, input]) => on(tool, { replies: FOUND, config: { allowInteraction: false } }, input)),
  on('history', { history: { back: true }, config: { allowNavigation: false } }, { direction: 'back' }),
  on('history', { history: { back: true } }, { direction: 'back' }), on('history', { history: { forward: true, arrives: false } }, { direction: 'forward' }), on('history', { history: { back: true } }, { direction: 'forward' }), on('history', {}, { direction: 'back' }),

  on('throttle', {}, {}), on('throttle', {}, { network: 'slow-4g', cpuSlowdown: 4 }), on('throttle', {}, { latencyMs: 40, downloadKbps: 512, uploadKbps: 33.3 }),
  on('throttle', {}, { delays: [{ urlContains: '/api/', delayMs: 500 }] }), on('throttle', { before: [['throttle', { cpuSlowdown: 2, delays: [{ urlContains: 'a', delayMs: 5 }] }]] }, { network: 'offline', delays: [] }),
  on('throttle', { before: [['throttle', { network: '3g', cpuSlowdown: 2 }]] }, { reset: true, cpuSlowdown: 6 }), on('throttle', { before: [['throttle', { network: '3g' }]] }, { reset: false }),
  on('network', { events: REQUESTS, before: [['throttle', { network: 'fast-4g', cpuSlowdown: 6 }]] }, { limit: 1 }),
  on('set_viewport', { config: { allowInteraction: false } }, { width: 800 }), on('throttle', { config: { allowInteraction: false } }, { cpuSlowdown: 2 }),
  ...([1.5, 'text', '', null, [1, { a: 'é' }], { a: { b: [] } }, true] as Json[]).flatMap((value) => [on('eval', { replies: [evaluated(value)] }, { expression: 'read()' }), on('eval', { replies: [evaluated(value)] }, { expression: 'read()', saveToFile: true })]),
  on('eval', { replies: [{ on: 'Runtime.evaluate', value: { result: {}, exceptionDetails: { text: 'Uncaught', exception: { description: 'Error: no' } } } }] }, { expression: 'throw' }), on('eval', { config: { allowEval: false } }, { expression: '1' }),
  on('eval', { replies: [evaluated(undefined)] }, { expression: 'void 0' }), on('eval', { replies: [evaluated(undefined)] }, { expression: 'void 0', saveToFile: true }),
  on('eval', { replies: [evaluated('v')], host: { down: true } }, { expression: '1', saveToFile: true }),
];

const WAITS: Case[] = [
  on('wait', { runs: true, replies: [...css(0, 2), ...css(5), html('<p>x</p>')] }, { selector: 'p', intervalMs: 50 }),
  on('wait', { runs: true, replies: [...css(5), html('<p>x</p>', 1), html('<p>done</p>')] }, { selector: 'p', domText: 'done', intervalMs: 20, timeoutMs: 2000 }),
  on('wait', { runs: true, replies: css(0) }, { selector: 'p', timeoutMs: 120, intervalMs: 5000 }),
  on('wait', { runs: true, replies: [{ on: 'DOM.getDocument', afterMs: 3000 }] }, { selector: 'p', timeoutMs: 200 }),
  on('wait', { runs: true, replies: [{ on: 'DOM.getDocument', refuse: 'gone' }] }, { selector: 'p', timeoutMs: 200 }),
  on('screenshot', shot([{ on: 'Runtime.evaluate', having: 'vite-error-overlay', afterMs: 8000, value: { result: { value: { kind: 'vite', message: 'Late', file: null } } } }], { runs: true })),
];

/** A picture in the driver's own folder, or elsewhere. */
async function copyOf(filePath: string, files: Record<string, string>): Promise<unknown> {
  void files;
  return cut(await copyScreenshotForCaller(captureCopiesFolder(browserCaptureDirectory(captureCaller({}))), 'artifact', { mode: 'file', format: 'jpeg', filePath }));
}

const DIRECTORIES: BrowserCaptureCaller[] = [
  ['/p', 'sess-1', '/p'], ['/p', 'sess-1', '/p/.kangentic/worktrees/7'], ['/p', 'sess-1', '/p/.kangentic/sessions/sess-1/captures'], ['/p', 'sess-1', '/p/.kangentic/sessions/sess-1'], ['/p', '../up', '/p'],
  ['/p', 'sess-1', null], ['/p', undefined, '/p'], [null, 'sess-1', '/elsewhere'], [null, 'sess-1', null], [null, undefined, null], ['', '', ''], ['/p', 'sess-1', '/p/..kangentic'],
].map(([projectPath, callerSessionId, sessionCwd]) => ({ projectPath, callerSessionId, sessionCwd, projectId: 'proj-1' }) as BrowserCaptureCaller).concat({ projectPath: null, callerSessionId: undefined, sessionCwd: null, projectId: 'a/b' });
const windows = (path: string | null): string | null => path && `C:${path.replaceAll('/', '\\')}`;

const now = '2026-01-01T00:00:00.000Z';
const files = (scene: Scene): Record<string, string> => scene.files ?? {};
export default {
  'browser-list': { call: () => listTools((server) => registerBrowserTools(server, () => CONFIG, { projectId: PROJECT }, 'task-1')), inputs: [[]] as [][] },
  'browser-calls': { call, now, files, platform: 'linux', inputs: CALLS },
  'browser-calls-mac': { call, now, files, platform: 'darwin', inputs: [on('type', { replies: FOUND }, { selector: 'input', text: 'b', clearFirst: true })] },
  'browser-waits': { call, now, files, platform: 'linux', inputs: WAITS },
  'capture-copies': {
    call: copyOf, now, files: (_: string, given: Record<string, string>) => given, platform: 'linux',
    inputs: ([['/tmp/devtools-shots/a.jpg', { '/tmp/devtools-shots/a.jpg': 'picture' }], ['/tmp/devtools-shots/a.jpg', { '/tmp/devtools-shots/a.jpg': '' }], ['/tmp/devtools-shots/a.jpg', {}], ['/tmp/shots/a.jpg', { '/tmp/shots/a.jpg': 'picture' }]]) as [string, Record<string, string>][],
  },
  'capture-directories': { call: browserCaptureDirectory, platform: 'linux', inputs: DIRECTORIES.map((caller) => [caller]) as [BrowserCaptureCaller][] },
  'capture-directories-windows': {
    call: browserCaptureDirectory, platform: 'win32',
    inputs: DIRECTORIES.map((caller) => [{ ...caller, projectPath: windows(caller.projectPath), sessionCwd: windows(caller.sessionCwd) }]).concat([[{ projectPath: 'C:\\P', callerSessionId: 's', sessionCwd: 'c:\\p', projectId: 'p' }], [{ projectPath: 'C:\\p', callerSessionId: 's', sessionCwd: 'D:\\p', projectId: 'p' }]]),
  },
  'file-sizes': { call: formatBytes, inputs: [[0], [1023], [1024], [1536], [1_048_575], [1_048_576], [5_500_000]] as [number][] },
  'dropped-file-names': {
    call: droppedFileName,
    inputs: ['/h/a\\..\\..\\evil.bat', '/h/a:b.png', '/h/..', '/h/', '', '/h/name. ', '/h/CON', '/h/nul.txt', '/h/com1', '/h/com\u0661', '/h/console', '/h/a\u0001b\u007f\u0085.txt', '/h/My file (1).png', '/h/é😀?.png'].map((name) => [name]) as [string][],
  },
  'evaluated-texts': { call: evaluatedValueText, inputs: ['text', '', 1.5, null, [], {}, [1, { a: 'é', b: [] }], false].map((value) => [value]) as [unknown][] },
  'invalid-throttles': {
    call: invalidThrottleInput,
    inputs: [
      {}, { latencyMs: 0 }, { latencyMs: -1 }, { latencyMs: 1e9 }, { downloadKbps: 0 }, { downloadKbps: 0.5 }, { uploadKbps: 1e12 }, { downloadKbps: -1, uploadKbps: -1 }, { cpuSlowdown: 0.5 }, { cpuSlowdown: 1 }, { cpuSlowdown: 1000 },
      { delays: [] }, { delays: Array.from({ length: 200 }, () => ({ urlContains: 'a', delayMs: 1 })) }, { delays: [{ urlContains: '', delayMs: 1 }] }, { delays: [{ urlContains: 'a', delayMs: 1.5 }] }, { delays: [{ urlContains: 'a', delayMs: 5 }, { urlContains: 'b', delayMs: 0 }] },
      { delays: [{ urlContains: 'a', delayMs: 1e9 }] }, { latencyMs: 5, cpuSlowdown: 2, delays: [{ urlContains: 'a', delayMs: 5 }] },
    ].map((input) => [input]) as [Parameters<typeof invalidThrottleInput>[0]][],
  },
};
