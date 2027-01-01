// The messages of the browser beside a task's terminal, and what its pages ask of the app.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { noteAgentInputArmed } from '../../../../../../src/main/browser/agent-input-signal';
import { discardAnnotationDraft, loadAnnotationDraft, saveAnnotationCapture, saveAnnotationDraft } from '../../../../../../src/main/browser/annotation-drafts';
import { installLaneHandoff } from '../../../../../../src/main/browser/browser-lane-handoff';
import { destroyLane, offscreenSurfaces, setLaneChangeListener, setLaneClosedItselfListener } from '../../../../../../src/main/browser/browser-lane-manager';
import { offscreenSurfaceUrl, setBrowserPaneOpenerHost } from '../../../../../../src/main/browser/browser-pane-opener';
import { clearBrowserPaneReason } from '../../../../../../src/main/browser/browser-pane-reason';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import { enumerateProjectPartitions } from '../../../../../../src/main/browser/browser-partition-cleanup';
import { browserUrlStore } from '../../../../../../src/main/browser/browser-url-store';
import { commandTerminalBrowserStore } from '../../../../../../src/main/browser/command-terminal-browser-store';
import { forgetDesignBrowser } from '../../../../../../src/main/browser/design-browser';
import { guestCrashReason, setGuestCrashChangeListener } from '../../../../../../src/main/browser/guest-crash-state';
import { syncJarFromIdentity } from '../../../../../../src/main/browser/jar-seeder';
import { relayLinkToPopOut } from '../../../../../../src/main/browser/pop-out-link-relay';
import { releaseViewportOverride } from '../../../../../../src/main/browser/viewport-override';
import { getViewportOverride } from '../../../../../../src/main/browser/viewport-override-store';
import { servedBuildFor } from '../../../../../../src/main/design-serve/design-serve';
import { registerBrowserHandlers } from '../../../../../../src/main/ipc/handlers/browser';
import { detailOwnerRegistry } from '../../../../../../src/main/ipc/handlers/task-detail-ownership';
import { installCommandTerminalBrowserCleanup } from '../../../../../../src/main/ipc/helpers/command-terminal-browser';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { PasteSubmitError } from '../../../../../../src/main/pty/terminal-submit';
import { findLiveCommandTerminalSession } from '../../../../../../src/shared/sessions/session-owner';
import type { BrowserAnnotationSendInput, BrowserCaptureInput, Session } from '../../../../../../src/shared/types';
import { session } from '../../../task-lifecycle/fixtures/record/small';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { files, say } from './board';
import { annotation, input, png } from './browser-payload';
import { provideElectron } from './electron';
import { card, PROJECT, running } from './settings';

type Stubs = Record<string, unknown>;
type Host = Record<string, (...values: unknown[]) => unknown> & { currentProjectId: string | null; currentProjectPath: string | null };
type Refused = { refused?: { code: 'aborted' | 'timeout' | 'no-submission-evidence' | 'held'; message: string; heldReason?: string } } | null;

const memory = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer>; folders: Set<string> } }).portRecordFiles;

function app(world: World, log: Log) {
  memory().files.clear();
  memory().folders.clear();
  const fake = new Fake(world, log);
  openDatabases(world);
  const live = () => ((fake.quiet('sessions') ?? []) as Session[]);
  const context = contextOf(fake, {
    getSessionAgentName: (id: string) => fake.quiet('agent-name', id) ?? undefined,
    getSessionCommandCwd: (id: string) => fake.quiet('command-folder', id) ?? undefined,
    getSessionProjectId: (id: string) => fake.quiet('project-of', id) ?? undefined,
    agentStartPending: (id: string) => fake.quiet('agent-starting', id) ?? false,
    hasLiveSessionForTask: (id: string) => fake.ask('live-for-task', id) ?? false,
    findLiveCommandTerminalSession: (projectId: string, slot: string) => findLiveCommandTerminalSession(live(), projectId, slot),
  }, {
    configManager: { loadProjectOverrides: (path: string) => fake.quiet('overrides', path) ?? null },
    terminalSubmit: {
      submitContent: async (id: string, text: string, { verifier, ...options }: { verifier?: unknown }) => {
        const answer = await fake.later('paste', id, text, options, verifier !== undefined) as Refused;
        if (answer?.refused) throw new PasteSubmitError(answer.refused.code, answer.refused.message, { heldReason: answer.refused.heldReason });
      },
    },
  });

  let host: (() => Host) | undefined;
  let handoff: { hasLiveSession: (owner: string) => boolean } | undefined;
  const heard: Record<string, (owner?: string) => void> = {};
  const stubs = () => ({
    broadcast, clearBrowserPaneReason, destroyLane, discardAnnotationDraft, enumerateProjectPartitions, forgetDesignBrowser, getViewportOverride, guestCrashReason, installCommandTerminalBrowserCleanup, installLaneHandoff, loadAnnotationDraft, noteAgentInputArmed, offscreenSurfaces,
    offscreenSurfaceUrl, relayLinkToPopOut, releaseViewportOverride, saveAnnotationCapture, saveAnnotationDraft, servedBuildFor, setBrowserPaneOpenerHost, setGuestCrashChangeListener, setLaneChangeListener, setLaneClosedItselfListener, syncJarFromIdentity,
  });
  const restore = replace({
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
    clearBrowserPaneReason: (owner: string) => { fake.ask('clear-reason', owner); },
    destroyLane: (handle: string) => fake.ask('destroy-lane', handle) ?? false,
    discardAnnotationDraft: async (...of: unknown[]) => { await fake.later('discard-draft', ...of); },
    enumerateProjectPartitions: (projectId: string | null) => fake.ask('partitions', projectId) ?? [],
    forgetDesignBrowser: (taskId: string) => { fake.ask('forget-design', taskId); },
    getViewportOverride: (guest: number) => fake.quiet('override', guest) ?? null,
    guestCrashReason: (guest: number) => fake.quiet('crash', guest) ?? null,
    installCommandTerminalBrowserCleanup: () => {},
    installLaneHandoff: (given: typeof handoff) => { handoff = given; },
    loadAnnotationDraft: async (...of: unknown[]) => (await fake.later('load-draft', ...of)) ?? null,
    noteAgentInputArmed: (guest: number) => { fake.ask('armed', guest); },
    offscreenSurfaces: () => fake.quiet('offscreen') ?? [],
    offscreenSurfaceUrl: (owner: string, projectId: string) => fake.ask('offscreen-url', owner, projectId) ?? null,
    relayLinkToPopOut: (_windows: unknown, ...of: unknown[]) => fake.ask('relay', ...of) ?? false,
    releaseViewportOverride: async (guest: { id: number }) => { await fake.later('release-viewport', guest.id); },
    saveAnnotationCapture: (...of: unknown[]) => fake.later('save-capture', ...of),
    saveAnnotationDraft: async (...of: unknown[]) => { await fake.later('save-draft', ...of); },
    servedBuildFor: (taskId: string) => fake.quiet('served', taskId) ?? undefined,
    setBrowserPaneOpenerHost: (given: typeof host) => { host = given; },
    setGuestCrashChangeListener: (listener: () => void) => { heard.crash = listener; },
    setLaneChangeListener: (listener: () => void) => { heard.lanes = listener; },
    setLaneClosedItselfListener: (listener: (owner?: string) => void) => { heard.closed = listener; },
    syncJarFromIdentity: async (...of: unknown[]) => { await fake.later('sync-jar', ...of); },
  }, stubs);
  const replaced: Array<[object, Stubs]> = [
    [agentRegistry, {
      get: (name: string) => {
        const verifies = fake.ask('verifier', name);
        return verifies === null || verifies === undefined ? undefined : { getSubmissionVerifier: (mode: string) => { if (mode !== 'paste') throw new TypeError(mode); return verifies ? () => true : null; } };
      },
    }],
    [browserPaneRegistry, {
      register: (surface: { visibility?: string }) => { fake.ask('register', surface); return { sessionId: 'pane_00000001' }; },
      unregisterByWebContentsId: (guest: number, reason: string) => { fake.ask('unregister', guest, reason); },
      ownerKeyForWebContents: (guest: number) => fake.quiet('owner', guest) ?? null,
      setVisibility: (guest: number, visibility: string) => { fake.ask('visibility', guest, visibility); },
      setWidgetSize: (guest: number, width: number, height: number) => { fake.ask('widget-size', guest, width, height); },
      getByTaskId: (owner: string, projectId: string) => fake.ask('pages-of', owner, projectId) ?? [],
      list: () => fake.quiet('pages') ?? [],
      onMembershipChange: (listener: () => void) => { heard.pages = listener; },
    }],
    [browserUrlStore, {
      get: (path: string, owner: string) => fake.ask('url', path, owner) ?? null,
      set: (...of: string[]) => { fake.ask('set-url', ...of); },
      clear: (...of: string[]) => { fake.ask('clear-url', ...of); },
    }],
    [commandTerminalBrowserStore, {
      get: (path: string, slot: string) => fake.ask('terminal-state', path, slot) ?? null,
      set: (...of: unknown[]) => { fake.ask('set-terminal-state', ...of); },
    }],
  ];
  for (const [of, members] of replaced) Object.assign(of, members);

  const handlers: Record<string, (...values: unknown[]) => unknown> = {};
  const register = (channel: string, handler: (...values: unknown[]) => unknown) => { handlers[channel] = handler; };
  provideElectron({
    ipcMain: { handle: register, on: register },
    app: { getPath: () => '/data' },
    webContents: { fromId: (id: number) => (fake.quiet('guest', id) === 'gone' ? undefined : { id, isDestroyed: () => fake.quiet('guest', id) === 'destroyed' }) },
    session: { fromPartition: (partition: string) => ({ clearStorageData: () => fake.later('empty', partition), clearCache: async () => {}, clearAuthCache: async () => {} }) },
  });
  registerBrowserHandlers(context);
  const asked = () => host!();
  return {
    end: () => {
      restore();
      for (const [of, members] of replaced) for (const name of Object.keys(members)) Reflect.deleteProperty(of, name);
      detailOwnerRegistry.releaseAllFor(1);
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    file: (path: string, text: string) => { memory().files.set(path, Buffer.from(text)); },
    files,
    read: (path: string) => memory().files.get(path)?.toString() ?? null,
    // Drafts are waited for, though the original has some answers at once.
    do: (channel: string, _page: null, ...values: unknown[]) => (channel.startsWith('browser:annotations') ? (async () => handlers[channel]({}, ...values))() : handlers[channel]({}, ...values)),
    hears: (what: string, owner?: string) => { heard[what](owner); },
    // The questions of the pages, by the names the port has for them.
    project: () => [asked().currentProjectId, asked().currentProjectPath],
    'task-exists': (projectId: string, taskId: string) => asked().taskExists(projectId, taskId),
    'terminal-live': (projectId: string, slot: string) => asked().commandTerminalLive(projectId, slot),
    served: (taskId: string) => [asked().designServedUrl(taskId), asked().designServeIsStarting(taskId)],
    overrides: (path: string) => {
      const of = asked().browserOverrides(path) as { enabled?: boolean; defaultUrl?: string } | null;
      return of && [of.enabled ?? null, of.defaultUrl ?? null];
    },
    open: (projectId: string, owner: string, purpose: string) => asked().send('browser:paneOpenRequest', projectId, owner, purpose),
    close: (projectId: string, owners: string[]) => asked().send('browser:paneCloseRequest', projectId, owners),
    shows: (projectId: string, taskId: string) => { detailOwnerRegistry.syncOwned(1, 'board', [{ projectId, taskId }]); },
    'detail-open': (projectId: string, taskId: string) => asked().detailIsOpen(projectId, taskId),
    'live-session': (owner: string) => handoff!.hasLiveSession(owner),
  };
}

const OTHER = { ...PROJECT, id: 'q', name: 'Other', path: '/q' };
const given = (answers: object = {}, more: Partial<World> = {}): World => ({ open: { id: 'p', path: '/p' }, projects: [PROJECT, OTHER], answers, ...more });
const CLOSED: Partial<World> = { open: { id: null, path: null } };
const now = (name: string, answer: unknown): Call => ['now', name, answer];
const S = 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee';
const HERE = '/p/.kangentic/worktrees/w';
const CAPTURES = `/p/.kangentic/sessions/${S}/captures`;
const STAMP = Date.parse('2026-12-23T09:08:07.654Z');
const send = (more: Partial<BrowserCaptureInput> = {}): Call => say('browser:captureSend', input({ pngBase64: png(1280), ...more }));
const A = 'aaaaaaaaaaaaaaaa';
const B = 'bbbbbbbbbbbbbbbb';
const away = (number: number, captureId: string | null, more: Partial<BrowserAnnotationSendInput> = {}) => annotation({ number, inViewport: false, captureId, ...more });
const draft = (id: string, path = '/p'): Call => ['file', `${path}/.kangentic/browser-annotations/t/capture-${id}.png`, `picture ${id}`];
const markup = `<div>${'<span>x</span>'.repeat(200)}</div>`;
const large = Array.from({ length: 6 }, (_, index) => annotation({ number: index + 1, items: [{ id: 'e', kind: 'element', element: { ...(annotation().items[0] as { element: object }).element, outerHTML: markup } as never }] }));

const SENDS: Array<[World, Call[]]> = [
  // What the page leaves out.
  [given(), [send({ sessionId: '' }), send({ pngBase64: '' }), send({ cwd: '' }), send({ sessionId: '', pngBase64: '' }), send({ sessionId: '../../x' }), ['files']]],
  [given({ 'agent-starting': true }), [send(), ['files']]],
  // Where the picture goes, and how the agent finds it.
  [given({ 'command-folder': HERE }), [send({ note: 'Look', selectedText: 'Some' }), ['files'], ['tick', 5], send({ projectId: 'q' }), send({ projectId: null, cwd: '/x' }), ['files']]],
  [given({}, CLOSED), [send({ cwd: '/x/y' }), send({ cwd: '/x/y', projectId: 'q' }), send({ cwd: '/x/y', projectId: 'gone' }), send({ projectId: 'broken' }), ['files']]],
  // What was annotated out of sight goes along.
  [given({ 'command-folder': HERE }), [
    draft(A), draft(B), send({ annotations: [annotation({ captureId: A }), away(2, A), away(3, A), away(4, B), away(5, null), away(6, 'cccccccccccccccc')] }), ['files'], ['read', `${CAPTURES}/annotation-2-${STAMP}.png`],
  ]],
  [given(), [draft(A), send({ taskId: '../t', annotations: [away(1, A)] }), send({ annotations: ['nope', { ...away(1, A), captureId: '../x' }] as never }), send({ annotations: null as never }), send({ annotations: large }), ['read', `${CAPTURES}/annotations-${STAMP}.xml`], ['files']]],
  // The agent's own way to see that it got it.
  ...[null, false, true].map((verifier): [World, Call[]] => [given({ 'agent-name': 'claude', verifier }), [send()]]),
  [given({ 'agent-name': '' }), [send()]],
  // It did not take the message.
  ...[
    { code: 'timeout', message: 'x' }, { code: 'no-submission-evidence', message: 'It left bracketed-paste mode' }, { code: 'no-submission-evidence', message: 'x' }, { code: 'held', message: 'x', heldReason: 'the session exited' }, { code: 'held', message: 'x', heldReason: 'why' }, { code: 'aborted', message: 'x' },
  ].map((refused): [World, Call[]] => [given({ paste: { refused } }), [send()]]),
  [given({ paste: { $throws: 'The pty host is gone' } }), [send(), ['files']]],
];

const W = 'C:\\p';
const WINDOWS_SENDS: Array<[World, Call[]]> = [
  [given({ 'command-folder': `${W}\\.kangentic\\worktrees\\w` }, { open: { id: 'p', path: W }, projects: [{ ...PROJECT, path: W }] }), [draft(A, 'C:/p'), send({ annotations: [away(2, A), ...large] }), send(), ['files']]],
  [given({ 'command-folder': 'D:\\w' }, { open: { id: 'p', path: W }, projects: [{ ...PROJECT, path: W }] }), [draft(A, 'C:/p'), send({ annotations: [away(2, A)] }), send()]],
];

const DRAFTS: Array<[World, Call[]]> = [
  [given({ 'load-draft': { $by: { '/p': { notes: 1 }, '/q': null } }, 'save-capture': A }), [
    say('browser:annotationsLoad', 't'), say('browser:annotationsLoad', 't', 'q'), say('browser:annotationsLoad', 't', 'gone'), say('browser:annotationsSave', 't', { notes: [] }, 'q'), say('browser:annotationsSave', 't', null, null),
    say('browser:annotationsSaveCapture', 't', 'aGk=', 'q'), say('browser:annotationsDiscard', 't', 'q'), say('browser:annotationsDiscard', 't'),
  ]],
  [given({}, CLOSED), [say('browser:annotationsLoad', 't'), say('browser:annotationsSave', 't', {}), say('browser:annotationsSaveCapture', 't', 'aGk='), say('browser:annotationsDiscard', 't'), say('browser:annotationsSave', 't', {}, 'q'), say('browser:annotationsLoad', 't', 'broken')]],
  [given(Object.fromEntries(['load-draft', 'save-draft', 'save-capture', 'discard-draft'].map((name) => [name, { $throws: `The disk is full: ${name}` }]))), [say('browser:annotationsLoad', 't'), say('browser:annotationsSave', 't', {}), say('browser:annotationsSaveCapture', 't', 'x'), say('browser:annotationsDiscard', 't')]],
];

const SITE = 'https://example.com/';
const URLS: Array<[World, Call[]]> = [
  [given({ overrides: { $by: { '/p': { browser: { defaultUrl: 'http://localhost:3000' } }, '/q': {} } }, url: SITE }), [
    say('browser:urlGet', 't'), say('browser:urlGet', 't', 'q'), say('browser:urlGet', 't', 'gone'), now('offscreen-url', 'https://example.com/left'), say('browser:urlGet', 't'), now('overrides', { browser: { enabled: false } }), say('browser:urlGet', 't'), now('overrides', null), now('offscreen-url', null), now('url', null), say('browser:urlGet', 't'),
    say('browser:urlSetTask', 't', SITE), say('browser:urlSetTask', 't', SITE, 'q'), say('browser:urlSetTask', 't', ''), say('browser:urlSetTask', 't', '', 'gone'), say('browser:urlClearTask', 't'), say('browser:urlClearTask', 't', 'q'), say('browser:urlClearTask', 't', 'gone'),
  ]],
  [given({}, CLOSED), [say('browser:urlGet', 't'), say('browser:urlSetTask', 't', ''), say('browser:urlClearTask', 't'), say('browser:urlGet', 't', 'q'), say('browser:urlGet', 't', 'broken')]],
  [given({}, { open: { id: null, path: '/p' } }), [say('browser:urlGet', 't')]],
];

const JARS: Array<[World, Call[]]> = [
  [given({ partitions: ['persist:kangentic-browser', 'persist:kng-p-identity', 'persist:kng-p-t'] }), [say('browser:clearStorage'), now('empty', { $by: { 'persist:kng-p-identity': { $throws: 'The jar is in use' } } }), say('browser:clearStorage'), now('empty', { $after: 10 }), say('browser:clearStorage'), ['tick', 10]]],
  [given({}, CLOSED), [say('browser:clearStorage')]],
  [given({ 'sync-jar': { $after: 10 } }), [say('browser:jarEnsure', 't', 'q'), ['tick', 10], say('browser:jarEnsure', 't'), say('browser:jarEnsure', 't', null), say('browser:jarEnsure', '', 'p'), say('browser:jarEnsure', 'command-terminal::p::slot-1', 'p'), ['tick', 10], say('browser:jarEnsure', 'design-agent::t', 'p'), ['tick', 10]]],
];

const pane = (more: object = {}): Call => say('browser:paneRegister', { sessionId: S, taskId: 'task-0001-long', projectId: 'p', webContentsId: 5, url: SITE, ...more });
const override = { sessionId: S, mechanism: 'device-emulation', requested: { width: 390, height: 844 }, measured: { width: 390, height: 843.5 }, deviceScaleFactor: 1.5, zoomBefore: 1, appliedAt: 't' };
const PANES: Array<[World, Call[]]> = [
  [given({ 'project-of': 'q' }), [pane(), pane({ url: null, projectId: null, visibility: 'parked' }), now('project-of', null), pane({ visibility: 'showing' }), pane({ projectId: null }), pane({ projectId: '' }), pane({ sessionId: 'x' }), ...[0, -1, 1.5].map((webContentsId) => pane({ webContentsId })), now('guest', 'gone'), pane(), now('guest', 'destroyed'), pane()]],
  [given(), [...[5, 0, -1, 1.5].flatMap((guest): Call[] => [
    say('browser:paneUnregister', guest), say('browser:paneUserClose', guest), say('browser:paneVisibility', guest, 'hidden'), say('browser:paneWidgetSize', guest, 800.5, 600), say('browser:viewportGet', guest), say('browser:viewportClear', guest), say('browser:agentInputArmed', guest),
  ])]],
  // The pane of a Command Terminal can show in two windows.
  ...['t', '', 'command-terminal::q::slot-2', 'design-agent::t'].map((owner): [World, Call[]] => [given({ owner }), [say('browser:paneUserClose', 5)]]),
  [given({ override }), [say('browser:viewportGet', 5), now('override', { ...override, mechanism: 'window-resize' }), say('browser:viewportGet', 5), now('override', { ...override, mechanism: 'lane-resize' }), say('browser:viewportGet', 5), now('release-viewport', { $after: 10 }), say('browser:viewportClear', 5), ['tick', 10], now('guest', 'gone'), say('browser:viewportClear', 5)]],
];

const page = (taskId: string, webContentsId: number) => ({ taskId, webContentsId });
const crashes = { $by: { 1: 'oom', 2: 'crashed', 3: 'launch-failed', 4: 'killed' } };
const SURFACES: Array<[World, Call[]]> = [
  [given({ offscreen: [{ taskId: 't', driving: true }] }), [say('browser:offscreenSurfacesGet'), ['hears', 'lanes'], now('offscreen', []), ['hears', 'lanes'], ['hears', 'closed', 'design-agent::t'], ['hears', 'closed', 't'], ['hears', 'closed', 'command-terminal::p::slot-1']]],
  // Told only when it changed.
  [given({ pages: [page('t', 9)], crash: crashes }), [
    say('browser:crashedSurfacesGet'), ['hears', 'pages'], now('pages', [page('t', 1), page('u', 9), page('v', 2), page('design-agent::t', 1)]), ['hears', 'crash'], ['hears', 'pages'], now('pages', [page('v', 2), page('t', 1)]), ['hears', 'pages'], say('browser:crashedSurfacesGet'), now('pages', [page('v', 1), page('t', 1)]), ['hears', 'pages'],
    now('pages', [page('t', 1), page('t', 2), page('w', 3), page('x', 4)]), ['hears', 'pages'], now('pages', []), ['hears', 'crash'], ['hears', 'crash'],
  ]],
  // The user closes what no window shows.
  [given({ 'pages-of': [{ sessionId: 'pane_1', kind: 'pane' }, { sessionId: 'lane_1', kind: 'lane' }, { sessionId: 'lane_2', kind: 'lane' }], 'destroy-lane': { $by: { lane_1: true } } }), [
    say('browser:offscreenClose', 't'), say('browser:offscreenClose', 't', 'q'), now('destroy-lane', false), say('browser:offscreenClose', 't'), now('pages-of', []), say('browser:offscreenClose', 't'),
  ]],
  [given({}, CLOSED), [say('browser:offscreenClose', 't')]],
  [given({ relay: { $by: { p: true } } }), [say('browser:popOutNavigate', 'p', 't', SITE), say('browser:popOutNavigate', 'q', 't', SITE)]],
];

const terminal = (changes: Partial<Session> = {}) => session('c', { taskId: 'c', projectId: 'p', transient: true, commandTerminalSlot: 'slot-1', ...changes } as Partial<Session>);
const keep = (projectId: unknown, slot: unknown, state: unknown): Call => say('browser:commandTerminalStateSet', projectId, slot, state);
const open = { open: true, ratio: 0.4 };
const LAYOUTS: Array<[World, Call[]]> = [
  [given({ sessions: [terminal(), terminal({ id: 'd', projectId: 'gone' })], 'terminal-state': open }), [
    ...[['p', 'slot-1'], ['q', 'slot-4'], ['', 'slot-1'], ['p', 'slot-5'], ['p', 'x'], ['gone', 'slot-1'], ['broken', 'slot-1']].map((of) => say('browser:commandTerminalStateGet', ...of)),
    keep('p', 'slot-1', open), keep('p', 'slot-1', { open: false, ratio: 1 }), keep('p', 'slot-1', { ratio: 0.5 }), keep('p', 'slot-1', null), keep('p', 'slot-2', open), keep('', 'slot-1', open), keep('p', 'x', open), keep('gone', 'slot-1', open),
    now('sessions', [terminal({ status: 'exited' })]), keep('p', 'slot-1', open),
  ]],
];

const QUESTIONS: Array<[World, Call[]]> = [
  [given({ served: { $by: { ready: { state: 'ready', url: SITE }, starting: { state: 'starting', url: SITE }, failed: { state: 'failed', url: SITE } } }, overrides: { $by: { '/p': { browser: { enabled: true, defaultUrl: SITE } }, '/q': { browser: {} }, '/r': { theme: 'dark' } } }, sessions: [terminal(), running()], 'live-for-task': { $by: { t: true } } }, { sql: { p: [card()] } }), [
    ['project'], ['task-exists', 'p', 't'], ['task-exists', 'p', 'gone'], ['task-exists', 'nowhere', 't'], ['terminal-live', 'p', 'slot-1'], ['terminal-live', 'p', 'slot-2'], ['terminal-live', 'q', 'slot-1'],
    ...['ready', 'starting', 'failed', 'none'].map((of): Call => ['served', of]), ...['/p', '/q', '/r', '/x'].map((of): Call => ['overrides', of]),
    ['open', 'p', 't', 'own-work'], ['open', 'p', 't', 'for-user'], ['close', 'p', ['t', 'u']], ['detail-open', 'p', 't'], ['shows', 'p', 't'], ['detail-open', 'p', 't'], ['detail-open', 'q', 't'],
    ...['t', 'u', 'command-terminal::p::slot-1', 'command-terminal::p::slot-2', 'design-agent::t'].map((of): Call => ['live-session', of]),
  ]],
  [given({}, { ...CLOSED, windowGone: true }), [['project'], ['open', 'p', 't', 'for-user'], ['close', 'p', ['t']]]],
];

const on = (platform: string, lists: Array<[World, Call[]]>) => ({ ...scenarios(app, lists), platform });

export default {
  'browser-sends': on('linux', SENDS),
  'browser-sends-windows': on('win32', WINDOWS_SENDS),
  'browser-drafts': on('linux', DRAFTS),
  'browser-urls': on('linux', URLS),
  'browser-jars': on('linux', JARS),
  'browser-panes': on('linux', PANES),
  'browser-surfaces': on('linux', SURFACES),
  'browser-layouts': on('linux', LAYOUTS),
  'browser-questions': on('linux', QUESTIONS),
};
