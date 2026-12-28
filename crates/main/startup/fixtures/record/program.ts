// Runs the original's whole program, `index.ts`, with a stand-in for each part of the app that it starts. What it asks of
// them is noted in order.
//
// It is loaded with a dynamic import, so its file runs only when the stand-ins are in place.
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import { IPC } from '../../../../../src/shared/ipc-channels';
import { replaceFunctions } from './electron';

type Notes = unknown[];
type Listener = (...values: never[]) => unknown;

/** What the parts of the app answer in this run. */
interface World {
  /** The parts that throw, by the name they are noted with. */
  throws?: string[];
  config?: Record<string, unknown>;
  /** The project that was open last. */
  lastOpened?: { id: string; path: string } | null;
  /** The bounds the main window had. */
  bounds?: object | null;
  packaged?: boolean;
  tools?: 'fails' | 'works';
  database?: 'unreadable';
  gpu?: Record<string, unknown> | null;
  /** What is known of the last run when the app reports its start. */
  uptime?: Record<string, unknown>;
  /** No configuration file was there when the app started. */
  firstRun?: boolean;
  counts?: { active: number; suspended: number; total: number };
  previousRun?: { exit: string; lastAliveAt: string };
  /** The app draws without the graphics card because of the last run. */
  engaged?: boolean;
  refusesSave?: boolean;
  /** How many terminals the clean-up ends. */
  kills?: number;
  /** The app runs in a test. */
  test?: boolean;
  /** The graphics card never tells what it is. */
  gpuInfoHangs?: boolean;
}

/** A page in a window. */
interface GuestSettings {
  kind?: 'window';
  noHost?: boolean;
  /** It shows a saved artifact. */
  viewer?: boolean;
  liveLink?: boolean;
  /** An agent types in it now. */
  driven?: boolean;
  /** An agent has used its cookies. */
  controlled?: boolean;
}
interface PopupPolicy {
  hasPopupBudget: () => boolean;
  onPopupGranted: () => void;
  onPopupOpened: (popup: EventEmitter) => void;
  showSignInRefusalPrompt: (popup: unknown, refusal: unknown) => void;
}
const guests: { settings: GuestSettings; policy?: PopupPolicy; popup?: EventEmitter; agentInput?: (page: unknown, active: boolean) => void; viewport?: (page: unknown, override: unknown) => void } = { settings: {} };

const state = { notes: [] as Notes, world: {} as World };

/** Notes a call, and fails when the world says so. */
function note(name: string, ...values: unknown[]): void {
  state.notes.push(values.length > 0 ? [name, ...values] : name);
  if (state.world.throws?.includes(name)) throw new Error(`${name} failed`);
}
/** A function that is only noted. */
const noted = (name: string, answer?: unknown) => () => { note(name); return answer; };
/** The same with the values it is given. */
const notedWith = (name: string, answer?: unknown) => (...values: unknown[]) => { note(name, ...values); return answer; };

class FakeContents extends EventEmitter {
  destroyed = false;
  session = { jar: 'pane' };
  hostWebContents: unknown = null;
  zoom = 1;
  constructor(readonly id: number, readonly kind = 'window') { super(); }
  getType(): string { return this.kind; }
  isDestroyed(): boolean { return this.destroyed; }
  send(...values: unknown[]): void { note('send', this.id, ...values); }
  setWindowOpenHandler(): void { note('setWindowOpenHandler', this.id); }
  toggleDevTools(): void { note('toggleDevTools'); }
  reload(): void { note('reload', this.id); }
  getZoomFactor(): number { return this.zoom; }
  setZoomFactor(factor: number): void { this.zoom = factor; note('setZoomFactor', factor); }
}

class FakeWindow extends EventEmitter {
  static all: FakeWindow[] = [];
  static getAllWindows(): FakeWindow[] { return FakeWindow.all; }
  static getFocusedWindow(): null { return null; }
  static fromWebContents(contents: unknown): FakeWindow | null { return FakeWindow.all.find((window) => window.webContents === contents) ?? null; }
  webContents = new FakeContents(1);
  destroyed = false; minimized = false; maximized = false; visible = false;
  constructor(readonly options: Record<string, unknown>) {
    super();
    const { icon: _icon, webPreferences, ...shape } = options as { icon: unknown; webPreferences: { additionalArguments: string[] } };
    note('window', shape, webPreferences.additionalArguments);
    FakeWindow.all.push(this);
  }
  isDestroyed(): boolean { return this.destroyed; }
  isMinimized(): boolean { return this.minimized; }
  isMaximized(): boolean { return this.maximized; }
  isVisible(): boolean { return this.visible; }
  getBounds(): object { return { x: 1, y: 2, width: 3, height: 4 }; }
  setIcon(): void { note('setIcon'); }
  setTitle(title: string): void { note('setTitle', title); }
  show(): void { this.visible = true; note('show'); }
  hide(): void { note('hide'); }
  focus(): void { note('focus'); }
  restore(): void { note('restore'); }
  maximize(): void { note('maximize'); }
  loadFile(): void { note('loadPage'); }
  loadURL(): void { note('loadPage'); }
}

const app = Object.assign(new EventEmitter(), {
  dock: { setIcon: noted('dock.setIcon') },
  commandLine: { appendSwitch: notedWith('appendSwitch') },
  disableHardwareAcceleration: noted('disableHardwareAcceleration'),
  getGPUFeatureStatus: () => ({ webgl: 'enabled' }),
  getGPUInfo: async () => { note('getGPUInfo'); return state.world.gpuInfoHangs ? new Promise(() => {}) : { gpuDevice: [] }; },
  getAppMetrics: () => [{ pid: 7 }],
  getPreferredSystemLanguages: () => ['en-US'],
  getVersion: () => '0.74.0',
  getPath: (name: string) => `/${name}`,
  getAppPath: () => '/app',
  setPath: notedWith('setPath'),
  setAppUserModelId: () => {},
  requestSingleInstanceLock: () => { note('requestSingleInstanceLock'); return true; },
  exit: notedWith('exit'),
  quit: noted('quit'),
  relaunch: noted('relaunch'),
  whenReady: () => ({ then: (start: () => Promise<void>) => { handlers.start = start; return { catch: (failed: (error: unknown) => void) => { handlers.startFailed = failed; } }; } }),
});
Object.defineProperty(app, 'isPackaged', { get: () => state.world.packaged === true });
const powerMonitor = new EventEmitter();
const messages = new Map<string, Listener>();
const handlers: { start?: () => Promise<void>; startFailed?: (error: unknown) => void } = {};
const processListeners = new Map<string, Listener>();
const defaultSession = { setPermissionRequestHandler: noted('setPermissionRequestHandler'), setPermissionCheckHandler: noted('setPermissionCheckHandler') };

const viewerSession = { jar: 'viewer' };

const electron = {
  app, powerMonitor, BrowserWindow: FakeWindow,
  ipcMain: { handle: (channel: string, listener: Listener) => { messages.set(channel, listener); } },
  session: { defaultSession, fromPartition: () => viewerSession },
  nativeImage: { createFromPath: () => ({}), createFromDataURL: () => ({}) },
  Menu: { setApplicationMenu: noted('setApplicationMenu'), buildFromTemplate: (template: Array<{ label?: string }>) => template },
  dialog: { showMessageBox: async (...values: unknown[]) => { note('showMessageBox', values.at(-1)); return { response: 0 }; } },
  shell: { openExternal: async (url: string) => { note('openExternal', url); } },
  clipboard: {}, ClipboardItem: class {}, powerSaveBlocker: {},
};

/** The parts of the app that an open window's context has. */
const parts = {
  currentProjectPath: '/p', currentProjectId: 'p',
  sessionManager: { getSessionCounts: () => state.world.counts ?? { active: 1, suspended: 2, total: 4 }, queuedCount: 3 },
  diffWatcher: { releaseUnder: notedWith('diffWatcher.releaseUnder') },
  mobileBridgeService: {
    releaseDiffHandlesUnder: notedWith('mobileBridge.releaseDiffHandlesUnder'), resumeAllSessions: notedWith('mobileBridge.resumeAllSessions'),
    probeAllPresence: notedWith('mobileBridge.probeAllPresence'), dispose: noted('mobileBridge.dispose'),
  },
  transcriptionService: { dispose: noted('transcription.dispose') },
  desktopNotifier: { dispose: noted('desktopNotifier.dispose') },
  appBadge: { dispose: noted('appBadge.dispose') },
  configManager: null as unknown,
};
let hasContext = false;

class FakeConfig {
  load(): Record<string, unknown> { if (state.world.throws?.includes('config')) throw new Error('config failed'); return state.world.config ?? {}; }
  save(change: object): boolean { note('config.save', change); return state.world.refusesSave !== true; }
  flushUnwrittenProjectOverrides(): void { note('config.flush'); }
}
parts.configManager = new FakeConfig();

const project = { id: 'p', path: '/p' };
/** Each function of the app that `index.ts` calls, and where a test needs it, what it answers. */
const functions: Record<string, unknown> = {
  initStartupTimer: () => {}, mark: () => {}, phase: () => {}, endPhase: () => {},
  finishStartupTimer: noted('finishStartupTimer'),
  dropInheritedAccountHomes: noted('dropInheritedAccountHomes'),
  installIpcHandlerReporting: noted('installIpcHandlerReporting'),
  installDiagnostics: noted('installDiagnostics'),
  initAnalytics: noted('initAnalytics'),
  peekPreviousRun: () => { note('peekPreviousRun'); return null; },
  initErrorReporting: noted('initErrorReporting'),
  isErrorReportingActive: () => false,
  createWebglAvailabilityGate: () => ({}),
  createAppNapActivity: () => ({ state: () => 'none' }),
  setAppNapActivitySource: () => {}, registerThermalStateSource: () => {}, setRunStateSource: () => {},
  skipConsoleListHelper: noted('skipConsoleListHelper'),
  setAgentInputSender: (send: never) => { guests.agentInput = send; }, setViewportOverrideSender: (send: never) => { guests.viewport = send; },
  markBrowserGuestWebContents: notedWith('markBrowserGuest'), markArtifactViewerWebContents: notedWith('markArtifactViewer'),
  trackGuestCrash: noted('trackGuestCrash'), applyBrowserUserAgent: noted('applyBrowserUserAgent'), installEmbeddedBrowserSessionPolicy: noted('installEmbeddedBrowserSessionPolicy'),
  isUnderAgentControl: () => guests.settings.controlled === true, armGuest: async (_page: unknown, when: string) => { note('armGuest', when); }, releaseAgentControl: noted('releaseAgentControl'),
  isAgentDriving: () => guests.settings.driven === true, isLiveLinkGuest: () => guests.settings.liveLink === true, forgetLiveLinkGuest: notedWith('forgetLiveLinkGuest'),
  retirePageThatClosedItself: notedWith('retirePageThatClosedItself'), announceLaneDrive: notedWith('announceLaneDrive'),
  agentInputReason: (_id: number, active: boolean) => (active ? 'why' : null),
  createExternalWindowOpenHandler: () => () => {}, createWebviewWindowOpenHandler: (policy: PopupPolicy) => { guests.policy = policy; return () => {}; },
  readGpuGraphicsStatus: async ({ softwareRendering, takeNotice }: { softwareRendering: boolean; takeNotice: () => boolean }) => ({ softwareRendering, notice: takeNotice() }),
  relaunchApp: ({ devRestartFile, devRestartInBackground, isTest }: Record<string, unknown>) => { note('relaunchApp', { devRestartFile, devRestartInBackground, isTest }); },
  noteAppBlur: noted('noteAppBlur'), noteAppFocus: noted('noteAppFocus'),
  trackEvent: notedWith('trackEvent'),
  isStartupComplete: () => started.complete,
  markStartupComplete: () => { started.complete = true; },
  isShuttingDown: () => started.shuttingDown,
  setShuttingDown: () => { started.shuttingDown = true; },

  initMainI18n: ({ displayLanguage }: { displayLanguage?: string }) => { note('initMainI18n', displayLanguage ?? null); },
  localeArgument: () => '--locale',
  attachCheckpointDriver: noted('attachCheckpointDriver'),
  setWorktreeRemovedListener: noted('setWorktreeRemovedListener'),
  setWorktreeRemovingListener: (listener: (path: string) => Promise<void>) => { note('setWorktreeRemovingListener'); started.removing = listener; },
  sweepAdaptersRemovedFolderTrust: async () => { note('sweepAdaptersRemovedFolderTrust'); },
  restoreShellEnv: async () => { note('restoreShellEnv'); return {}; },
  folderHomeVariableNames: () => [],
  adoptShellHomeVariables: noted('adoptShellHomeVariables'),
  setDbOpenFailureNotifier: noted('setDbOpenFailureNotifier'),
  setGlobalDbFailureNotifier: noted('setGlobalDbFailureNotifier'),
  setSyncWriteFailureNotifier: noted('setSyncWriteFailureNotifier'),
  createWindowNotifier: () => () => {},
  ensureGlobalDbReadable: async () => { note('ensureGlobalDbReadable'); return state.world.database ? { ok: false, error: new Error('file is not a database') } : { ok: true }; },
  ensureSpawnHelperPermissions: noted('ensureSpawnHelperPermissions'),
  configureArtifactServer: noted('configureArtifactServer'),
  startMcpHttpServer: async (_resolver: unknown, _browser: unknown, address: object) => {
    note('startMcpHttpServer', address);
    if (state.world.tools === 'fails') throw new Error('listen EADDRINUSE');
    return { baseUrl: 'http://127.0.0.1:1', token: 'token', close: noted('mcpServer.close') };
  },
  recordMcpServerStartFailure: (error: Error) => { note('recordMcpServerStartFailure', error.message); },
  createChokepointReporter: (source: string) => ({ report: (error: Error) => { note('report', source, error.message); } }),
  setMcpRelayServer: (server: () => unknown) => { note('setMcpRelayServer', server()); },
  initUsageAnalytics: noted('initUsageAnalytics'),
  trackUpdateOutcome: notedWith('trackUpdateOutcome'),
  initRunUptimeTracking: noted('initRunUptimeTracking'),
  checkpointRunUptime: noted('checkpointRunUptime'),
  createHostMemoryCensus: () => ({ onSpellStart: async () => { note('census.onSpellStart'); } }),
  createHostMemoryCensusSendRecord: () => ({}),
  startHostMemorySampler: (options: Record<string, (value?: unknown) => void>) => { note('startHostMemorySampler'); started.memory = options; return noted('stopHostMemorySampler'); },
  startDescriptorTableProbe: () => { note('startDescriptorTableProbe'); return noted('stopDescriptorTableProbe'); },
  setHostMemoryContext: noted('setHostMemoryContext'),
  tickHeldOffStops: noted('tickHeldOffStops'),
  sampleAsRead: (sample: unknown) => sample,

  resolveIconPath: () => '/icon', resolveBackgroundColor: () => '#123456', resolveRendererIndexPath: () => '/page',
  resolveWindowBounds: () => state.world.bounds ?? null,
  applyDevTaskbarIdentity: () => {},
  computeWindowTitle: (label: string) => label,
  findTaskByWorktreePath: () => null,
  mirrorRendererConsole: () => {},
  destroyAllLanes: noted('destroyAllLanes'),
  beginBoot: noted('beginBoot'),
  registerAllIpc: () => { note('registerAllIpc'); hasContext = true; },
  getOptionalIpcContext: () => (hasContext ? parts : null),
  getSessionManager: () => parts.sessionManager,
  mirrorAppNapHold: () => ({}),
  attachToSessionManager: noted('appNap.attach'),
  whenBootSettled: () => new Promise(() => {}),
  startStayAwakeOnce: noted('startStayAwakeOnce'),
  startIdleBrowserSweepOnce: noted('startIdleBrowserSweepOnce'),
  isRecoverableRendererDeath: (reason: string) => reason === 'crashed' || reason === 'oom',
  getLastHostMemorySample: () => null,
  formatHostMemoryDetailLine: () => null,
  getLastOpenedProject: () => { note('getLastOpenedProject'); return state.world.lastOpened ?? null; },
  openProjectByPath: async (path: string) => { note('openProjectByPath', path); if (state.world.throws?.includes('missing')) throw new Error(`PROJECT_PATH_MISSING:${path}`); return project; },
  activateAllProjects: async () => { note('activateAllProjects'); },
  trackBootWork: noted('trackBootWork'),
  noteWindowLoaded: noted('noteWindowLoaded'),
  showTextContextMenu: noted('showTextContextMenu'),
  showNativeContextMenu: (_menu: unknown, kind: string) => { note('showNativeContextMenu', kind); },
  initUpdater: noted('initUpdater'), updateUpdaterWindow: noted('updateUpdaterWindow'), requestUpdateCheck: async (reason: string) => { note('requestUpdateCheck', reason); },
  initAnnouncements: noted('initAnnouncements'), updateAnnouncementsWindow: noted('updateAnnouncementsWindow'),
  noteWake: noted('noteWake'), noteCpuSpeedLimit: notedWith('noteCpuSpeedLimit'), noteQuitBy: notedWith('noteQuitBy'),
  resolveClientId: async () => { note('resolveClientId'); return 'client'; },
  setAnalyticsClientId: notedWith('setAnalyticsClientId'), setErrorReportingUser: notedWith('setErrorReportingUser'),
  previousRunLaunchProps: () => state.world.uptime ?? {},
  previousRunLastAliveAt: () => state.world.previousRun?.lastAliveAt ?? null,
  reportAbandonedLaunches: noted('reportAbandonedLaunches'),
  reportPtyHostStallFromLastRun: noted('reportPtyHostStallFromLastRun'),
  readPendingGpuEscalation: () => { note('readPendingGpuEscalation'); return state.world.gpu ?? null; },
  clearGpuEscalation: (_file: string, options: object) => { note('clearGpuEscalation', options); },
  reportHandledError: (error: Error, tags: object, contexts: unknown, fingerprint: string[]) => { note('reportHandledError', error.message, tags, contexts ?? null, fingerprint); },
  readOperatingSystemProps: async () => ({ os: 'test' }),
  trackSettingsSnapshot: noted('trackSettingsSnapshot'),
  warmGitLabCredentialCache: async () => { note('warmGitLabCredentialCache'); },
  warmBitbucketCredentialCache: async () => { note('warmBitbucketCredentialCache'); },
  loadReactDevTools: noted('loadReactDevTools'),
  pruneStaleWorktreeProjects: async () => { note('pruneStaleWorktreeProjects'); },
  sweepOrphanedBrowserPartitions: async () => { note('sweepOrphanedBrowserPartitions'); return { removed: [] }; },

  startHardShutdownFailsafe: (fired: () => void) => { note('startHardShutdownFailsafe'); started.failsafe = fired; },
  recordRunExit: notedWith('recordRunExit'),
  syncShutdownCleanup: (given: Record<string, unknown>) => {
    note('syncShutdownCleanup', { allowGrace: given.allowGrace, isEphemeral: given.isEphemeral });
    (given.flushProjectSettings as () => void)();
    (given.clearPendingTimers as () => void)();
    return { pids: [], killedCount: state.world.kills ?? 0, deferredCount: 0 };
  },
  disposeBootSettle: noted('disposeBootSettle'),
  closeArtifactServer: noted('closeArtifactServer'),
  drainPtyExitCallbacks: async () => { note('drainPtyExitCallbacks'); return { drained: true }; },
};

/** The app's objects that `index.ts` calls. */
const objects: Record<string, unknown> = {
  PATHS: { configDir: '/data', configFile: '/data/config.json', globalDb: '/data/index.db' },
  ConfigManager: FakeConfig,
  ProjectRepository: class { rememberRegisteredRoots(): void { note('rememberRegisteredRoots'); } },
  AppNapHolder: class {},
  agentRegistry: { list: () => [], get: () => null, agentProcessNames: () => [] },
  popOutWindowManager: { configure: noted('popOut.configure'), destroyAll: noted('popOut.destroyAll') },
  retrievalService: { startForProject: noted('retrieval.startForProject'), dispose: noted('retrievalService.dispose') },
  retrievalClient: { setAppNapHeld: () => {}, setWriteLockProbe: noted('retrievalClient.setWriteLockProbe'), dispose: noted('retrievalClient.dispose') },
  lineCountClient: { dispose: noted('lineCountClient.dispose') },
  worktreeCopyClient: { dispose: noted('worktreeCopyClient.dispose') },
  prRefreshScheduler: { stop: noted('prRefreshScheduler.stop') },
  gitFetchScheduler: { stop: noted('gitFetchScheduler.stop') },
  signInKeepAlive: { start: noted('signInKeepAlive.start'), stop: noted('signInKeepAlive.stop') },
  workflowMemoryGate: { onSample: noted('workflowMemoryGate.onSample') },
  browserPaneRegistry: { unregisterByWebContentsId: notedWith('registry.unregister'), updateUrlByWebContentsId: notedWith('registry.updateUrl') },
  crashNoticeHolder: { take: () => 'notice', setOnWaiting: () => {}, armWindowReload: noted('crashNotice.armWindowReload') },
};

const started = {
  complete: false, shuttingDown: false,
  removing: undefined as undefined | ((path: string) => Promise<void>),
  memory: undefined as undefined | Record<string, (value?: unknown) => void>,
  failsafe: undefined as undefined | (() => void),
};

/** What the module keeps between two runs, and what it has when the app starts. */
const KEPT: Record<string, unknown> = {
  mainWindow: null, appNapHolder: null, activateAllProjectsTimer: null, mcpServerHandle: null, mcpServerSettled: false, heartbeatInterval: null,
  runUptimeCheckpointInterval: null, backgroundActivationScheduled: false, stopHostMemorySampler: null, stopDescriptorTableProbe: null,
  osShutdownCannotBeDelayed: false, pendingGpuNotice: false,
};

interface Program {
  resolveGraphicsMode: () => unknown;
}
let program: Program | null = null;
let topLevel: Notes = [];

/** Runs `index.ts`. Its top level runs once in a process, and what that did is kept. */
async function load(): Promise<Program> {
  if (program) return program;
  Object.assign(globalThis, { portElectron: electron, MAIN_WINDOW_VITE_DEV_SERVER_URL: '', MAIN_WINDOW_VITE_NAME: 'main_window' });
  eval('require_electron = () => globalThis.portElectron');
  const files = (globalThis as Record<string, unknown>).portRecordFiles;
  Object.assign(globalThis, { portRecordFiles: { files: new Map(), folders: new Set() } });
  // The files of `objects` run now. Later they would put the real ones back.
  await import('../../../../../src/main/config/paths');
  await import('../../../../../src/main/config/config-manager');
  await import('../../../../../src/main/db/repositories/project-repository');
  await import('../../../../../src/main/platform/app-nap-holder');
  await import('../../../../../src/main/agent/agent-registry');
  await import('../../../../../src/main/pop-out/pop-out-window-manager');
  await import('../../../../../src/main/retrieval/retrieval-service');
  await import('../../../../../src/main/retrieval/retrieval-client');
  await import('../../../../../src/main/git/line-count/line-count-client');
  await import('../../../../../src/main/git/worktree-copy/worktree-copy-client');
  await import('../../../../../src/main/pr/pr-refresh-scheduler');
  await import('../../../../../src/main/git/git-fetch-scheduler');
  await import('../../../../../src/main/boards/sign-in-keep-alive');
  await import('../../../../../src/main/workflows/workflow-memory-gate');
  await import('../../../../../src/main/analytics/crash-notice');
  await import('../../../../../src/main/browser/browser-pane-registry');
  const { on } = process;
  process.on = ((name: string, listener: Listener) => { processListeners.set(name, listener); return process; }) as never;
  const restore = replaceFunctions({ ...functions, ...objects });
  try {
    program = await import('../../../../../src/main/index') as unknown as Program;
  } finally {
    process.on = on;
    restore();
    Object.assign(globalThis, { portRecordFiles: files });
  }
  topLevel = state.notes;
  return program;
}

/** One thing that happens to the running app: `start`, a time that passes, or an event of one of its objects. */
type Action = [on: string, ...values: unknown[]];

const settle = async (): Promise<void> => { for (let turn = 0; turn < 40; turn += 1) await Promise.resolve(); };

/** Runs `work` with the stand-ins in place. */
async function inWorld<T>(world: World, work: () => Promise<T>): Promise<T> {
  await load();
  state.world = world;
  state.notes = [];
  Object.assign(started, { complete: false, shuttingDown: false });
  hasContext = false;
  FakeWindow.all = [];
  powerMonitor.removeAllListeners();
  let reloads = 1;
  const { log, warn, error, info } = console;
  const { exit } = process;
  const mode = process.env.NODE_ENV;
  const restore = replaceFunctions({
    ...functions, ...objects, ...KEPT, rendererReloadGate: { tryReload: () => (reloads -= 1) >= 0 },
    graphicsMode: { software: world.engaged === true, engagedNow: world.engaged === true }, PREVIOUS_RUN: world.previousRun ?? null,
    configFileExistedAtLaunch: world.firstRun !== true, isE2ETest: world.test === true,
  });
  Object.assign(console, { log: () => {}, warn: () => {}, error: () => {}, info: () => {} });
  process.exit = ((code: number) => { note('process.exit', code); }) as never;
  if (world.test) process.env.NODE_ENV = 'test';
  mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  try {
    return await work();
  } finally {
    mock.timers.reset();
    Object.assign(console, { log, warn, error, info });
    process.exit = exit;
    if (mode === undefined) delete process.env.NODE_ENV;
    else process.env.NODE_ENV = mode;
    restore();
  }
}

const event = { preventDefault: () => { note('preventDefault'); } };

/** Starts the app in this world, and lets the actions happen to it. Answers after each what it did, whether its start is
 *  complete and whether it quits. */
const run = (world: World, actions: Action[]): Promise<unknown> => inWorld(world, async () => {
  const done: unknown[] = [];
  let window: FakeWindow | undefined;
  for (const [on, ...values] of actions) {
    const [name, ...rest] = values as [string, ...unknown[]];
    window = FakeWindow.all.at(-1) ?? window;
    if (on === 'start') {
      const start = handlers.start!().catch((failure) => { handlers.startFailed!(failure); });
      if (world.gpuInfoHangs) await settle();
      else await start;
    }
    if (on === 'pass') mock.timers.tick(values[0] as number);
    if (on === 'app') { try { app.emit(name, event, ...rest); } catch (error) { note('threw', (error as Error).message); } }
    if (on === 'power') powerMonitor.emit(name, ...(name === 'shutdown' ? [event] : rest));
    if (on === 'window') window!.emit(name, event, ...rest);
    if (on === 'page') window?.webContents.emit(name, event, ...rest);
    if (on === 'process') processListeners.get(name)!(...(rest.map((message) => Object.assign(new Error(String(message)), message === 'EPIPE' ? { code: 'EPIPE' } : {})) as never[]));
    if (on === 'set') Object.assign(window!, values[0]);
    if (on === 'end') { window!.destroyed = true; FakeWindow.all.pop(); window!.emit('closed'); }
    if (on === 'sample') started.memory!.onSample({ at: 1 });
    if (on === 'low') started.memory!.onSpellStart();
    if (on === 'removing') await started.removing!('/w');
    if (on === 'failsafe') started.failsafe!();
    if (on === 'ask') {
      const [from, ...given] = rest;
      try {
        note('answer', await messages.get(name)!({ sender: (from === 'window' ? window?.webContents : undefined) ?? {} } as never, ...given as never[]) ?? null);
      } catch (error) {
        note('refused', (error as Error).message);
      }
    }
    await settle();
    done.push([state.notes, started.complete, started.shuttingDown]);
    state.notes = [];
  }
  return done;
});

/** Runs what happens to one page inside a window, which is a Browser pane when its kind is `webview`. */
const guest = (settings: GuestSettings, actions: Action[]): Promise<unknown> => inWorld({}, async () => {
  const host = new FakeWindow({ webPreferences: { additionalArguments: [] } });
  state.notes = [];
  const contents = new FakeContents(9, settings.kind ?? 'webview');
  contents.hostWebContents = settings.noHost ? null : host.webContents;
  if (settings.viewer) contents.session = viewerSession;
  guests.settings = settings;
  app.emit('web-contents-created', {}, contents);
  const done: unknown[] = [state.notes];
  for (const [on, ...values] of actions) {
    state.notes = [];
    const [name, ...rest] = values as [string, ...unknown[]];
    if (on === 'page') contents.emit(name, event, ...rest);
    if (on === 'navigate') contents.emit('will-navigate', { ...event, url: name });
    if (on === 'attach') {
      const [preferences, parameters] = values as [object, object];
      contents.emit('will-attach-webview', {}, preferences, parameters);
      note('attached', { ...preferences }, { ...parameters });
    }
    if (on === 'set') Object.assign(settings, values[0]);
    if (on === 'host gone') { host.destroyed = true; host.webContents.destroyed = true; }
    if (on === 'gone') contents.destroyed = true;
    if (on === 'agent input') guests.agentInput!(contents, values[0] as boolean);
    if (on === 'viewport') guests.viewport!(contents, values[0] ?? null);
    if (on === 'budget') note('budget', guests.policy!.hasPopupBudget());
    if (on === 'grant') guests.policy!.onPopupGranted();
    if (on === 'opened') { guests.popup = new EventEmitter(); guests.policy!.onPopupOpened(guests.popup); }
    if (on === 'popup closed') guests.popup!.emit('closed');
    if (on === 'refused') guests.policy!.showSignInRefusalPrompt(guests.popup, values[0]);
    await settle();
    done.push(state.notes.map((entry) => (Array.isArray(entry) && entry[2] === IPC.BROWSER_GUEST_MOUSE_BUTTON ? [...entry.slice(0, 3), { ...entry[3], at: 0 }] : entry)));
  }
  return done;
});

const START: Action = ['start'];
const LOADED: Action = ['page', 'did-finish-load'];
const DAY = 86_400_000;
const death = (values: object = {}) => ({ reason: 'crashed', exitCode: 5, at: '2026-12-01T00:00:00.000Z', compositing: 'enabled', webgl: 'enabled', quitBegun: false, ...values });
const escalation = (values: object = {}) => ({
  reason: 'crashed', exitCode: 5, count: 3, firstAt: '2026-12-01T00:00:00.000Z', lastAt: '2026-12-01T00:00:09.000Z', appVersion: '0.74.0', featureStatus: {},
  deaths: [death(), death(), death({ at: '2026-12-01T00:00:09.000Z', exitCode: null })], modeChanges: [], ...values,
});
const key = (values: object): Action => ['page', 'before-input-event', { type: 'keyDown', key: 'a', code: 'KeyA', control: false, meta: false, shift: false, alt: false, isComposing: false, ...values }];
const gone = (reason: string): Action => ['page', 'render-process-gone', { reason, exitCode: 9 }];

const runs: Array<[World, Action[]]> = [
  // The system ends the app and its terminals, and the quit that follows waits only where it may. This is the first run,
  // because the original's handler of a quit remembers for as long as the process runs that one is over.
  [{ kills: 1 }, [START, ['window', 'session-end'], ['app', 'before-quit'], ['app', 'before-quit']]],
  [{}, [START, ['window', 'ready-to-show'], LOADED, ['pass', 4999], ['pass', 1], LOADED, ['pass', 60_000]]],
  // A project was open, and opens again. Its page can load after the window is gone.
  [{ lastOpened: project, config: { displayLanguage: 'de', mcpServer: { bindAddress: '0.0.0.0', callbackHost: 'host' } }, uptime: { lastRunExit: 'clean' }, firstRun: true }, [START, LOADED]],
  [{ lastOpened: project }, [START, ['set', { destroyed: true }], LOADED]],
  [{ lastOpened: project, throws: ['missing'] }, [START, LOADED]],
  [{ lastOpened: project, throws: ['openProjectByPath'] }, [START, LOADED]],
  [{ lastOpened: { id: 'p', path: '' } }, [START]],
  [{ throws: ['getLastOpenedProject'] }, [START]],
  // Where the window opens, and where it is saved.
  [{ bounds: { x: 5, y: 6, width: 700, height: 500, maximized: false } }, [
    START, ['window', 'ready-to-show'], ['window', 'move'], ['pass', 499], ['window', 'resize'], ['pass', 499], ['pass', 1], ['set', { maximized: true }], ['window', 'resize'], ['pass', 500],
    ['set', { minimized: true }], ['window', 'move'], ['pass', 500], ['window', 'move'], ['end'], ['pass', 500],
  ]],
  [{ bounds: { x: 5, y: 6, width: 700, height: 500, maximized: true } }, [START, ['window', 'ready-to-show']]],
  // A start that fails at a point.
  ...['config', 'setWorktreeRemovedListener', 'restoreShellEnv', 'adoptShellHomeVariables', 'rememberRegisteredRoots', 'ensureSpawnHelperPermissions', 'config.save', 'configureArtifactServer', 'initUsageAnalytics', 'startHostMemorySampler',
    'startDescriptorTableProbe', 'window', 'popOut.configure', 'registerAllIpc', 'startStayAwakeOnce', 'loadPage', 'initUpdater', 'initAnnouncements', 'resolveClientId', 'reportAbandonedLaunches', 'reportPtyHostStallFromLastRun',
    'readPendingGpuEscalation', 'trackSettingsSnapshot', 'warmGitLabCredentialCache', 'warmBitbucketCredentialCache', 'pruneStaleWorktreeProjects', 'sweepOrphanedBrowserPartitions', 'activateAllProjects',
  ].map((name): [World, Action[]] => [{ throws: [name], firstRun: name === 'config.save', lastOpened: project }, [START, LOADED, ['pass', 5000]]]),
  [{ tools: 'fails' }, [START, ['app', 'before-quit']]],
  [{ database: 'unreadable' }, [START]],
  [{ packaged: true }, [START, key({ key: 'F12' })]],
  // The graphics card ended the last run.
  [{ gpu: escalation() }, [START, ['ask', 'gpuHealth:status', 'window'], ['ask', 'gpuHealth:status', 'window']]],
  [{ gpu: escalation(), uptime: { lastRunExit: 'abrupt' }, previousRun: { exit: 'abrupt', lastAliveAt: '2026-12-01T00:00:05.000Z' }, engaged: true }, [START, ['ask', 'gpuHealth:status', 'other'], ['ask', 'gpuHealth:status', 'window'], ['ask', 'gpuHealth:status', 'window']]],
  [{ gpu: escalation({ count: 0, deaths: [], modeChanges: [], reason: 'fallback', exitCode: null }), uptime: { lastRunExit: 'abrupt' } }, [START]],
  [{ gpu: escalation({ lastAt: '2999-01-01T00:00:00.000Z' }) }, [START]],
  [{ gpu: escalation(), throws: ['getGPUInfo'] }, [START]],
  [{ gpu: escalation(), uptime: { lastRunExit: 'abrupt' }, throws: ['clearGpuEscalation'] }, [START]],
  // The window closes, and the app with it, but not on macOS.
  [{}, [START, ['window', 'close'], ['end'], ['app', 'window-all-closed'], ['app', 'before-quit'], ['app', 'before-quit'], ['app', 'activate'], ['app', 'second-instance']]],
  [{}, [['app', 'activate'], ['app', 'second-instance'], START, ['app', 'activate'], ['end'], ['app', 'activate'], ['app', 'activate'], LOADED, ['pass', 5000]]],
  [{ throws: ['registerAllIpc'] }, [START, ['end'], ['app', 'activate']]],
  [{}, [START, ['app', 'second-instance'], ['set', { minimized: true, visible: true }], ['app', 'second-instance'], ['end'], ['app', 'second-instance']]],
  // What the system tells.
  [{}, [START, ['power', 'suspend'], ['power', 'resume'], ['power', 'unlock-screen'], ['power', 'speed-limit-change', { limit: 60 }], ['power', 'shutdown'], ['power', 'shutdown'], ['app', 'before-quit'], ['failsafe']]],
  [{ counts: { active: 0, suspended: 2, total: 4 } }, [START, ['power', 'suspend'], ['pass', DAY]]],
  [{ counts: { active: 2, suspended: 0, total: 2 } }, [START, ['pass', DAY]]],
  [{}, [START, ['app', 'browser-window-blur'], ['app', 'browser-window-focus'], ['window', 'blur'], ['sample'], ['low'], ['removing']]],
  [{ throws: ['tickHeldOffStops', 'workflowMemoryGate.onSample'] }, [START, ['sample']]],
  [{}, [START, ['window', 'session-end'], ['window', 'session-end'], ['app', 'before-quit']]],
  // Ways to quit.
  [{}, [START, LOADED, ['app', 'before-quit'], ['pass', 90_000]]],
  [{}, [START, ['pass', 1_800_000], ['app', 'before-quit']]],
  [{}, [['app', 'before-quit']]],
  ...['SIGINT', 'SIGTERM', 'SIGHUP'].map((signal): [World, Action[]] => [{}, [START, ['process', signal], ['process', signal], ['app', 'before-quit']]]),
  [{}, [['process', 'uncaughtException', 'broken at C:\\Users\\dev\\file.ts'], ['process', 'uncaughtException', 'EPIPE'], ['process', 'unhandledRejection', 'refused'], ['process', 'SIGTERM'], ['process', 'uncaughtException', 'EPIPE'], ['process', 'uncaughtException', 'late'], ['process', 'unhandledRejection', 'late']]],
  // The page of the window dies.
  [{}, [START, gone('crashed'), gone('oom'), gone('killed'), ['set', { destroyed: true }], gone('crashed')]],
  // Keys and menus of the window.
  [{}, [START, key({ key: 'F12' }), key({ key: 'I', control: true, shift: true }), key({ key: 'i', control: true }), key({ key: 'F12', type: 'keyUp' }), ['page', 'context-menu', { mediaType: 'none' }], ['page', 'context-menu', { mediaType: 'image', hasImageContents: true, editFlags: {} }], ['page', 'context-menu', { mediaType: 'image', hasImageContents: false }]]],
  // What a page asks before the app's own messages are there, and after.
  [{}, [
    ['ask', 'gpuHealth:setAccelerationAndRestart', 'window', 'no'], ['ask', 'gpuHealth:setAccelerationAndRestart', 'window', false], START, ['ask', 'gpuHealth:setAccelerationAndRestart', 'window', true], ['ask', 'crashNotice:take', 'window'], ['ask', 'crashNotice:take', 'other'],
  ]],
  [{ refusesSave: true }, [START, ['ask', 'gpuHealth:setAccelerationAndRestart', 'window', true]]],
  [{ throws: ['initMainI18n'] }, [START]],
  [{ test: true }, [START, ['window', 'ready-to-show'], gone('crashed'), gone('crashed'), ['ask', 'gpuHealth:setAccelerationAndRestart', 'window', true]]],
  // The graphics card does not say what it is, and the start goes on after two seconds.
  [{ gpu: escalation(), uptime: { lastRunExit: 'abrupt' }, gpuInfoHangs: true }, [START, ['pass', 1999], ['pass', 1]]],
];

const press = (name: string, type: string, button?: string): Action => ['page', 'input-event', { type: name || type, ...(button ? { button } : {}) }];
const guestStories: Array<[GuestSettings, Action[]]> = [
  [{ kind: 'window' }, [
    ['attach', { preload: '/evil', nodeIntegration: true, webSecurity: false, partition: 'x' }, { src: 'https://a.example/' }], ['attach', {}, { src: 'http://a.example/' }], ['attach', {}, { src: 'file:///etc/passwd' }], ['attach', {}, { src: 'nonsense' }], ['attach', {}, { src: '' }],
  ]],
  [{}, [press('mouseDown', '', 'left'), press('mouseDown', '', 'back'), press('mouseUp', '', 'back'), press('mouseUp', '', 'forward'), press('mouseDown', '', 'back'), press('mouseDown', '', 'forward'), press('mouseLeave', ''), press('mouseLeave', ''), press('mouseMove', '', 'back')]],
  [{}, [press('mouseDown', '', 'forward'), ['page', 'destroyed']]],
  [{}, [press('mouseDown', '', 'forward'), ['host gone'], ['page', 'destroyed']]],
  [{}, [['host gone'], press('mouseDown', '', 'back'), key({ key: 'Escape' }), ['page', 'zoom-changed', 'in']]],
  [{ noHost: true }, [press('mouseDown', '', 'back'), ['page', 'destroyed'], ['page', 'zoom-changed', 'in']]],
  [{ controlled: true }, []],
  [{}, ['https://a.example/', 'http://a.example/', 'file:///a', 'about:blank', 'mailto:a@b.example', 'nonsense', ''].map((url): Action => ['navigate', url])],
  [{}, [key({}), key({ type: 'keyUp', key: 'F5' }), key({ key: 'F5' }), key({ key: 'r', control: true }), key({ key: 'R', meta: true }), key({ key: 'r' }), key({ key: 'Escape' }), key({ key: 'C', code: 'KeyC', control: true, shift: true }), key({ key: 'C', code: 'KeyC', meta: true, shift: true })]],
  [{ viewer: true }, [key({ key: 'C', code: 'KeyC', control: true, shift: true }), key({ key: 'F5' }), ['page', 'zoom-changed', 'in']]],
  [{ liveLink: true }, [key({ key: 'Escape' }), key({ key: 'Escape', isComposing: true }), key({ key: 'C', code: 'KeyC', control: true, shift: true }), ['host gone'], key({ key: 'Escape' })]],
  [{ driven: true }, [key({}), key({ isComposing: true }), key({ key: 'c', control: true }), key({ key: 'F5' }), key({ key: 'Shift', shift: true }), ['host gone'], key({})]],
  [{}, [['page', 'zoom-changed', 'in'], ['page', 'zoom-changed', 'out'], ['page', 'zoom-changed', 'out'], ['page', 'did-navigate', 'https://a.example/x'], ['page', 'close'], ['page', 'destroyed']]],
  [{}, [['budget'], ...Array.from({ length: 4 }, (): Action => ['grant']), ['budget'], ['opened'], ['popup closed'], ['popup closed'], ['budget']]],
  [{}, [['opened'], ['refused', { provider: 'Google', signInUrl: 'https://accounts.google.com/' }], ['refused', { provider: 'Google', signInUrl: 'javascript:alert(1)' }]]],
  [{}, [['agent input', true], ['agent input', false], ['viewport', { mechanism: 'device-emulation', requested: { width: 1, height: 2 }, measured: { width: 3, height: 4 }, deviceScaleFactor: 2, zoomBefore: 1, sessionId: 's', appliedAt: 't' }], ['viewport', null], ['host gone'], ['agent input', true], ['viewport', null], ['gone'], ['agent input', true]]],
];

const graphics: World[] = [
  {}, { config: { graphicsAccelerationEnabled: false } }, { config: { graphicsAccelerationEnabled: true } }, { throws: ['config'] }, { gpu: escalation() }, { config: { graphicsAccelerationEnabled: false }, gpu: escalation() },
  { gpu: escalation(), previousRun: { exit: 'abrupt', lastAliveAt: '2026-12-01T00:00:05.000Z' } }, { gpu: escalation(), previousRun: { exit: 'clean', lastAliveAt: '2026-12-01T00:00:05.000Z' } },
  { gpu: escalation(), previousRun: { exit: 'abrupt', lastAliveAt: '2026-12-02T00:00:05.000Z' } }, { throws: ['readPendingGpuEscalation'] },
];

export default {
  'program-loads': { call: async () => { await load(); return topLevel; }, inputs: [[]] },
  'graphics-mode': { call: (world: World) => inWorld(world, async () => program!.resolveGraphicsMode()), inputs: graphics.map((world): [World] => [world]) },
  ...Object.fromEntries(['win32', 'darwin', 'linux'].map((platform) => [`program-runs-${platform}`, { platform, call: run, inputs: runs }])),
  ...Object.fromEntries(['darwin', 'linux'].map((platform) => [`pane-page-${platform}`, { platform, call: guest, inputs: guestStories }])),
};
