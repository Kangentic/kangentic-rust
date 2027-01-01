// What `registerAllIpc` decides by itself: the order it starts everything in, and what it answers the parts it makes.
// Each case registers from the start. Every part is a stand-in that writes down what it is told, and what
// registering gives a part is called here as that part would.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { enableAgentProbeStore } from '../../../../../../src/main/agent/shared/agent-probe-store';
import { mayReadPlaceUnattended } from '../../../../../../src/main/agent/shared/cli-target';
import { CommandTerminalNamer } from '../../../../../../src/main/agent/shared/command-terminal-namer';
import { resolveHookNode } from '../../../../../../src/main/agent/shared/hook-node';
import { canResumeConversationById } from '../../../../../../src/main/agent/shared/workflow-agent-capability';
import { ActivityIntervalRecorder } from '../../../../../../src/main/activity-engine/activity-interval-recorder';
import { getAnalyticsClientId, trackEvent } from '../../../../../../src/main/analytics/analytics';
import { trackFeatureUsed } from '../../../../../../src/main/analytics/usage';
import { resolveAutomationAgent } from '../../../../../../src/main/automations/automation-agent';
import { registerTurnEndAutomations } from '../../../../../../src/main/automations/turn-end/turn-end-runner';
import { setImportScriptShellLookup } from '../../../../../../src/main/boards';
import { noteAgentStarting, whenBootSettled } from '../../../../../../src/main/boot-settle';
import { setBoardPriorityLevelLookup } from '../../../../../../src/main/config/board-config/priority-levels';
import { BoardConfigManager } from '../../../../../../src/main/config/board-config-manager';
import { ConfigManager } from '../../../../../../src/main/config/config-manager';
import { getOpenProjectDb } from '../../../../../../src/main/db/database';
import { ProjectGroupRepository } from '../../../../../../src/main/db/repositories/project-group-repository';
import { ProjectRepository } from '../../../../../../src/main/db/repositories/project-repository';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { TaskMoveRepository } from '../../../../../../src/main/db/repositories/task-move-repository';
import { DiffWatcher } from '../../../../../../src/main/git/diff-watcher';
import { registerHeldMessageFlush } from '../../../../../../src/main/held-messages/held-messages';
import { registerAccountHandlers } from '../../../../../../src/main/ipc/handlers/accounts';
import { registerBacklogHandlers } from '../../../../../../src/main/ipc/handlers/backlog';
import { registerBoardHandlers } from '../../../../../../src/main/ipc/handlers/board';
import { registerBrowserHandlers } from '../../../../../../src/main/ipc/handlers/browser';
import { claimCommandTerminalRestore, claimLostCommandTerminal, isRestorableAfterHostLoss, registerCommandTerminalRestoreHandlers } from '../../../../../../src/main/ipc/handlers/command-terminal-restore';
import { registerGitActionHandlers } from '../../../../../../src/main/ipc/handlers/git-actions';
import { registerGitDiffHandlers } from '../../../../../../src/main/ipc/handlers/git-diff';
import { registerLeftoverProcessHandlers } from '../../../../../../src/main/ipc/handlers/leftover-processes';
import { registerLocalArtifactHandlers } from '../../../../../../src/main/ipc/handlers/local-artifacts';
import { registerMcpServerHandlers } from '../../../../../../src/main/ipc/handlers/mcp-server';
import { startMetricsSnapshotTimer } from '../../../../../../src/main/ipc/handlers/metrics-snapshot-timer';
import { registerMobileBridgeHandlers } from '../../../../../../src/main/ipc/handlers/mobile-bridge';
import { registerMonitorHandlers } from '../../../../../../src/main/ipc/handlers/monitor';
import { registerPopOutHandlers } from '../../../../../../src/main/ipc/handlers/pop-out';
import { registerProjectPausedTasksHandlers } from '../../../../../../src/main/ipc/handlers/project-paused-tasks';
import { recoverSessionsAfterPtyHostLoss, registerProjectHandlers } from '../../../../../../src/main/ipc/handlers/projects';
import { registerSearchHandlers } from '../../../../../../src/main/ipc/handlers/search';
import { fillEarlierRunResultTokens } from '../../../../../../src/main/ipc/handlers/session-metrics';
import { registerSessionHandlers } from '../../../../../../src/main/ipc/handlers/sessions';
import { registerShellPaneHandlers } from '../../../../../../src/main/ipc/handlers/shell-pane';
import { registerSshHostHandlers } from '../../../../../../src/main/ipc/handlers/ssh-hosts';
import { registerSystemHandlers, showDesktopNotification } from '../../../../../../src/main/ipc/handlers/system';
import { registerTaskArchiveHandlers } from '../../../../../../src/main/ipc/handlers/task-archive';
import { registerTaskBranchHandlers } from '../../../../../../src/main/ipc/handlers/task-branch';
import { registerTaskCrudHandlers } from '../../../../../../src/main/ipc/handlers/task-crud';
import { detailOwnerRegistry, registerTaskDetailOwnershipHandlers } from '../../../../../../src/main/ipc/handlers/task-detail-ownership';
import { registerTaskMoveHandlers } from '../../../../../../src/main/ipc/handlers/task-move';
import { registerTaskRuntimeOverrideHandlers } from '../../../../../../src/main/ipc/handlers/task-runtime-override';
import { registerTranscriptHandlers } from '../../../../../../src/main/ipc/handlers/transcripts';
import { registerTranscriptionHandlers } from '../../../../../../src/main/ipc/handlers/transcription';
import { isCommandTerminalSlotStarting, registerTransientSessionHandlers } from '../../../../../../src/main/ipc/handlers/transient-sessions';
import { registerUsageStatsHandlers } from '../../../../../../src/main/ipc/handlers/usage-stats';
import { registerWorkflowHandlers } from '../../../../../../src/main/ipc/handlers/workflows';
import { getProjectRepos } from '../../../../../../src/main/ipc/helpers';
import { automationAgentDeps } from '../../../../../../src/main/ipc/helpers/automation-agent-deps';
import { CommandTerminalHistory } from '../../../../../../src/main/ipc/helpers/command-terminal-history';
import { CommandTerminalLeftoverReaper } from '../../../../../../src/main/ipc/helpers/command-terminal-leftovers';
import { handlerStepReporter } from '../../../../../../src/main/ipc/helpers/handler-step-report';
import { programUpdateSessionDeps } from '../../../../../../src/main/ipc/helpers/program-update-sessions';
import { endRemoteCommandTerminal, listRemoteCommandTerminals, settleFailedRemoteCommandTerminal, updateRemoteCommandTerminalConversation } from '../../../../../../src/main/ipc/helpers/remote-command-terminals';
import { reapTaskLeftovers } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import * as registering from '../../../../../../src/main/ipc/register-all';
import { BoardEventBus } from '../../../../../../src/main/mobile-bridge/board-event-bus';
import { MobileBridgeService } from '../../../../../../src/main/mobile-bridge/mobile-bridge-service';
import { AppBadge } from '../../../../../../src/main/notifications/app-badge';
import { createAppBadgeDisplay } from '../../../../../../src/main/notifications/app-badge-display';
import { DesignAgentHold } from '../../../../../../src/main/notifications/design-agent-hold';
import { DesktopNotifier } from '../../../../../../src/main/notifications/desktop-notifier';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { startPlanApprovalWriter } from '../../../../../../src/main/plan-approval/plan-approval-writer';
import { UtilityPtyHostTransport } from '../../../../../../src/main/pty/host/utility-pty-host-transport';
import { createPasteEngine } from '../../../../../../src/main/pty/paste-engine';
import { SessionManager } from '../../../../../../src/main/pty/session-manager';
import { TerminalSubmit } from '../../../../../../src/main/pty/terminal-submit';
import { createRemoteHosting } from '../../../../../../src/main/remote/remote-hosting';
import { retrievalService } from '../../../../../../src/main/retrieval/retrieval-service';
import { TerminalSubmitScheduler } from '../../../../../../src/main/transition-engine/terminal-submit-scheduler';
import { TranscriptionService } from '../../../../../../src/main/transcription/transcription-service';
import { startWorkflowHangCheck } from '../../../../../../src/main/workflows/workflow-hang-check';
import { registerWorkflowEngine } from '../../../../../../src/main/workflows/workflow-engine-host';
import { isRunningWorkflowStepTask, workflowOfTask } from '../../../../../../src/main/workflows/workflow-home';
import { IPC } from '../../../../../../src/shared/ipc-channels';
import { DEFAULT_CONFIG } from '../../../../../../src/shared/types';
import { Fake, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { session } from '../../../task-lifecycle/fixtures/record/small';
import { task as card } from '../../../../automations/fixtures/record/values';
import { provideElectron } from './electron';

type Listener = (...values: unknown[]) => unknown;
type Given = Record<string, Listener>;
type Place = { kind: string } | null | undefined;
const placeName = (place: Place) => (place ? [place.kind, 'distro' in place ? place.distro : null] : null);

/** A new registration forgets the last one, as a new start of the app does. */
function forgetRegistration(): void {
  for (let number = 1; number < 100 && registering.getOptionalIpcContext(); number += 1) {
    const name = `context${number === 1 ? '' : number}`;
    (globalThis as Record<string, unknown>).portContext = registering.getOptionalIpcContext();
    eval(`if (typeof ${name} !== 'undefined' && ${name} === globalThis.portContext) ${name} = null`);
  }
  if (registering.getOptionalIpcContext()) throw new ReferenceError('The registration is still there.');
}

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  const listeners: Array<[string, Listener]> = [];
  const messages = new Map<string, Listener>();
  /** What registering gave each part. */
  const given: Record<string, Given> = {};
  let registered = false;
  /** While registering, a step is written down by its name. */
  const step = (name: string, ...values: unknown[]) => { if (!registered) log([name, ...values]); };

  const sessions = {
    on: (event: string, listener: Listener) => {
      listeners.push([event, listener]);
      if (event === 'agent-session-id') step('remote-terminal-rows');
      if (event === 'pty-host-lost') step('host-losses');
    },
    off: (event: string, listener: Listener) => {
      const index = listeners.findIndex(([name, one]) => name === event && one === listener);
      if (index >= 0) listeners.splice(index, 1);
    },
    enableTranscripts: () => {},
    setEarlierRunsSource: (source: Given) => { given.earlier = { totals: source.readToolTotals, fill: async (one: unknown) => { await source.fillMissingResultTokens(one); } }; },
    setQueueGate: (gate: Given) => { given.gate = gate; },
    setTaskWindowLookup: (lookup: Listener) => { step('task-window-lookup'); given.windows = { lookup }; },
    setMaxConcurrent: (cap: number) => { step('session-cap', cap); },
    drainQueue: () => {},
    getSession: (sessionId: string) => sessions.listSessions().find((one) => one.id === sessionId),
    listColumnHolders: () => fake.quiet('holders') ?? [],
    getSessionProjectId: (sessionId: string) => fake.quiet('project-of', sessionId),
    listSessions: (): Array<{ id: string }> => (fake.quiet('sessions') as Array<{ id: string }> | undefined) ?? [],
    hasLiveOrStartingSession: (taskId: string) => fake.quiet('live-or-starting', taskId) ?? false,
  };
  const part = (name: string) => class {
    constructor(options: Given) { given[name] = options; }
    start() { step(name); }
  };
  const database = (projectId: string) => (fake.quiet('open', projectId) ? { projectId } : null);
  const registers = (name: string) => () => { step(name); };

  const stubs = {
    SessionManager: function SessionManager() { return sessions; },
    UtilityPtyHostTransport: class { start() { step('terminal-host'); } notScheduledMark() {} notScheduledSince() {} hostHeldWithin() {} },
    TerminalSubmit: class {}, TerminalSubmitScheduler: class {}, TranscriptionService: class {}, DiffWatcher: class {}, BoardEventBus: class {}, DesignAgentHold: class {},
    BoardConfigManager: class { setOnConfigApplied() {} },
    MobileBridgeService: class {
      constructor(config: unknown) { step('phone-link-made', config); }
      attachContext(context: { currentProjectId: unknown }) { step('phone-link-context', context.currentProjectId); }
      reconcile(config: unknown) { step('phone-link', config); }
    },
    DesktopNotifier: part('desktop-notifier'), AppBadge: part('app-badge'), ActivityIntervalRecorder: part('activity-intervals'),
    CommandTerminalNamer: part('terminal-namer'), CommandTerminalLeftoverReaper: part('terminal-leftovers'), CommandTerminalHistory: part('terminal-history'),
    ProjectRepository: class {
      getById(id: string) {
        if (id === 'broken') throw new Error('The projects cannot be read');
        return world.projects?.find((one) => one.id === id);
      }
    },
    ProjectGroupRepository: class {},
    ConfigManager: class {
      load() { return { ...DEFAULT_CONFIG, ...(fake.quiet('config') as object | undefined) }; }
      getEffectiveConfig(path?: string) { if (registered) log(['effective-config', path ?? null]); return this.load(); }
    },
    SessionRepository: class {
      constructor(readonly db: { projectId: string }) {}
      getEarlierRunToolTotals(taskId: string, swimlaneId: string | null, sessionId: string) { return fake.ask('earlier-totals', this.db.projectId, taskId, swimlaneId, sessionId); }
    },
    TaskMoveRepository: class { constructor(readonly db: { projectId: string }) {} listCappedColumnTasks() { return fake.ask('capped', this.db.projectId); } },
    setImportScriptShellLookup: () => {}, enableAgentProbeStore: () => {}, createPasteEngine: () => ({}),
    resolveHookNode: async () => {},
    noteAgentStarting: () => { log(['agent-starting']); },
    whenBootSettled: () => new Promise<void>((resolve) => { given.boot = { settled: () => { resolve(); } }; }),
    createRemoteHosting: (options: Given) => { given.hosting = options; return { connectAll: () => fake.later('connect-hosts') }; },
    programUpdateSessionDeps: () => ({}),
    getOpenProjectDb: database,
    fillEarlierRunResultTokens: (_: unknown, repository: { db: { projectId: string } }, sessionId: string) => fake.later('fill-tokens', repository.db.projectId, sessionId),
    getProjectRepos: (_: unknown, projectId: string) => ({ tasks: { getById: (taskId: string) => { log(['task-read', projectId, taskId]); return fake.quiet('task', taskId); } } }),
    workflowOfTask: (task: { id: string }, projectId: string) => fake.ask('workflow-of', task.id, projectId),
    isRunningWorkflowStepTask: (projectId: string, taskId: string) => fake.ask('is-step', projectId, taskId),
    showDesktopNotification: (_: unknown, input: unknown) => { log(['show-notice', input]); },
    createAppBadgeDisplay: () => ({ show: () => {} }),
    setBoardPriorityLevelLookup: (lookup: Listener) => { step('priority-levels'); given.priorities = { lookup: (id) => (lookup(id) as Array<{ label?: string }> | null)?.map((level) => level.label ?? '') ?? null }; },
    automationAgentDeps: (_: unknown, projectPath: string | null) => ({ projectPath }),
    resolveAutomationAgent: async (deps: { projectPath: string | null }, purpose: string) => fake.ask('automation-agent', deps.projectPath, purpose),
    reapTaskLeftovers: async (_: unknown, projectPath: string, tasks: unknown, options: { onIncomplete: () => void; reportHold: unknown }) => {
      const { onIncomplete, reportHold: _hold, ...rest } = options;
      if (fake.ask('reap', projectPath, tasks, rest)) onIncomplete();
    },
    isCommandTerminalSlotStarting: (projectId: string, slot: string) => fake.quiet('slot-starting', `${projectId}:${slot}`) ?? false,
    isRestorableAfterHostLoss: (_: unknown, session: { id: string }) => fake.ask('is-restorable', session.id),
    canResumeConversationById: (adapter: { byId: boolean }) => adapter.byId,
    mayReadPlaceUnattended: async (place: Place) => fake.ask('may-read', placeName(place)),
    broadcast: (_: unknown, channel: string, ...values: unknown[]) => { log(['broadcast', channel, ...values]); },
    claimCommandTerminalRestore: (_: unknown, projectId: string) => { log(['claim-restore', projectId]); },
    listRemoteCommandTerminals: (projectId: string) => fake.ask('remote-terminals', projectId),
    updateRemoteCommandTerminalConversation: (...values: unknown[]) => { fake.ask('remote-conversation', ...values); },
    endRemoteCommandTerminal: (...values: unknown[]) => { fake.ask('remote-end', ...values); },
    settleFailedRemoteCommandTerminal: async (_: unknown, project: { id: string }, sessionId: string) => { log(['remote-failed', project.id, sessionId]); },
    claimLostCommandTerminal: (_: unknown, session: { id: string }) => fake.quiet('lost-terminal', session.id) ?? null,
    recoverSessionsAfterPtyHostLoss: async (_: unknown, lost: Map<string, Set<string>>, terminals: Map<string, unknown[]>) => {
      log(['recover', [...lost].map(([project, ids]) => [project, [...ids].sort()]), [...terminals]]);
    },
    trackEvent: (name: string, props: unknown) => { log(['track', name, props]); },
    trackFeatureUsed: (feature: string) => { log(['feature-used', feature]); },
    getAnalyticsClientId: () => fake.quiet('client-id'),
    startPlanApprovalWriter: registers('plan-approvals'),
    registerAccountHandlers: registers('accounts'), registerProjectHandlers: registers('projects'), registerTaskCrudHandlers: registers('task-crud'),
    registerTaskArchiveHandlers: registers('task-archive'), registerTaskMoveHandlers: registers('task-move'), registerTaskBranchHandlers: registers('task-branch'),
    registerTaskRuntimeOverrideHandlers: registers('task-settings'), registerSessionHandlers: registers('sessions'), registerTurnEndAutomations: registers('turn-end-automations'),
    registerHeldMessageFlush: registers('held-messages'), startWorkflowHangCheck: registers('workflow-hang-check'), registerWorkflowEngine: registers('workflow-engine'),
    registerWorkflowHandlers: registers('workflows'), registerLeftoverProcessHandlers: registers('leftover-processes'), registerLocalArtifactHandlers: registers('local-artifacts'),
    registerTransientSessionHandlers: registers('command-terminals'), registerShellPaneHandlers: registers('shell-panes'),
    registerCommandTerminalRestoreHandlers: registers('command-terminal-restores'), registerTranscriptionHandlers: registers('transcription'), registerBoardHandlers: registers('board'),
    registerBacklogHandlers: registers('backlog'), registerGitDiffHandlers: registers('git-diff'), registerGitActionHandlers: registers('git-actions'),
    registerBrowserHandlers: registers('browser'), registerSearchHandlers: registers('search'), registerTranscriptHandlers: registers('transcripts'),
    registerUsageStatsHandlers: registers('usage-stats'), registerSystemHandlers: registers('system'), registerMobileBridgeHandlers: registers('phone-settings'),
    registerSshHostHandlers: registers('ssh-hosts'), registerMonitorHandlers: registers('monitor'), registerProjectPausedTasksHandlers: registers('paused-tasks'),
    registerMcpServerHandlers: registers('mcp-server'), registerTaskDetailOwnershipHandlers: registers('task-details'), registerPopOutHandlers: registers('pop-outs'),
    startMetricsSnapshotTimer: registers('metrics-snapshots'),
  };
  const restore = replace(stubs, () => ({
    SessionManager, UtilityPtyHostTransport, TerminalSubmit, TerminalSubmitScheduler, TranscriptionService, DiffWatcher, BoardEventBus, DesignAgentHold, BoardConfigManager,
    MobileBridgeService, DesktopNotifier, AppBadge, ActivityIntervalRecorder, CommandTerminalNamer, CommandTerminalLeftoverReaper, CommandTerminalHistory, ProjectRepository,
    ProjectGroupRepository, ConfigManager, SessionRepository, TaskMoveRepository, setImportScriptShellLookup, enableAgentProbeStore,
    createPasteEngine, resolveHookNode, noteAgentStarting, whenBootSettled, createRemoteHosting, programUpdateSessionDeps, 
    getOpenProjectDb, fillEarlierRunResultTokens, getProjectRepos, workflowOfTask, isRunningWorkflowStepTask,
    showDesktopNotification, createAppBadgeDisplay, setBoardPriorityLevelLookup, automationAgentDeps, resolveAutomationAgent, reapTaskLeftovers,
    isCommandTerminalSlotStarting, isRestorableAfterHostLoss, canResumeConversationById, mayReadPlaceUnattended, broadcast,
    claimCommandTerminalRestore, listRemoteCommandTerminals, updateRemoteCommandTerminalConversation, endRemoteCommandTerminal, settleFailedRemoteCommandTerminal,
    claimLostCommandTerminal, recoverSessionsAfterPtyHostLoss, trackEvent, trackFeatureUsed, getAnalyticsClientId, startPlanApprovalWriter, registerAccountHandlers,
    registerProjectHandlers, registerTaskCrudHandlers, registerTaskArchiveHandlers, registerTaskMoveHandlers, registerTaskBranchHandlers, registerTaskRuntimeOverrideHandlers,
    registerSessionHandlers, registerTurnEndAutomations, registerHeldMessageFlush, startWorkflowHangCheck, registerWorkflowEngine, registerWorkflowHandlers,
    registerLeftoverProcessHandlers, registerLocalArtifactHandlers, registerTransientSessionHandlers, registerShellPaneHandlers, registerCommandTerminalRestoreHandlers,
    registerTranscriptionHandlers, registerBoardHandlers, registerBacklogHandlers, registerGitDiffHandlers, registerGitActionHandlers, registerBrowserHandlers,
    registerSearchHandlers, registerTranscriptHandlers, registerUsageStatsHandlers, registerSystemHandlers, registerMobileBridgeHandlers, registerSshHostHandlers,
    registerMonitorHandlers, registerProjectPausedTasksHandlers, registerMcpServerHandlers, registerTaskDetailOwnershipHandlers, registerPopOutHandlers, startMetricsSnapshotTimer,
  }));
  const originals = { report: handlerStepReporter.report, get: agentRegistry.get, attach: retrievalService.attach, schedule: retrievalService.scheduleCommandTerminalIndex, search: retrievalService.searchCommandTerminalText, keys: popOutWindowManager.listOpenKeys, owner: detailOwnerRegistry.ownerOf };
  Object.assign(handlerStepReporter, { report: reportsTo(log, 'handler_step') });
  Object.assign(agentRegistry, { get: (name: string) => {
    const adapter = fake.quiet('agents', name) as object | undefined;
    return adapter && { ...adapter, locateSessionHistoryFile: async (conversation: string, cwd: string, place: Place) => fake.ask('locate', conversation, cwd, placeName(place)) };
  } });
  Object.assign(retrievalService, {
    attach: () => { step('search-index'); },
    scheduleCommandTerminalIndex: (_: unknown, projectId: string, conversation: string) => { log(['index-terminal', projectId, conversation]); },
    searchCommandTerminalText: async (_: unknown, projectId: string, query: string) => fake.ask('search-terminals', projectId, query),
  });
  Object.assign(popOutWindowManager, { listOpenKeys: () => fake.quiet('pop-outs') ?? [] });
  Object.assign(detailOwnerRegistry, { ownerOf: (projectId: string, taskId: string) => fake.quiet('owner', `${projectId}:${taskId}`) ?? null });
  provideElectron({
    app: { isPackaged: false, getAppPath: () => '/app', getVersion: () => '1.0.0' },
    ipcMain: { on: (name: string, listener: Listener) => { messages.set(name, listener); }, handle: (name: string, listener: Listener) => { messages.set(name, listener); } },
  });

  const windowOf = (name: string) => ({
    name,
    isDestroyed: () => world.windowGone ?? false,
    isFocused: () => fake.quiet('focused') ?? false,
    flashFrame: (on: boolean) => { log(['flash', name, on]); },
    webContents: { send: (channel: string, ...values: unknown[]) => { log(['send', name, channel, ...values]); } },
  });
  const register = (window: string, server?: string | null) => {
    registering.registerAllIpc(windowOf(window) as never, (server === undefined ? undefined : server && { name: server }) as never);
    registered = true;
  };
  return {
    end: () => {
      forgetRegistration();
      restore();
      Object.assign(handlerStepReporter, { report: originals.report });
      Object.assign(agentRegistry, { get: originals.get });
      Object.assign(retrievalService, { attach: originals.attach, scheduleCommandTerminalIndex: originals.schedule, searchCommandTerminalText: originals.search });
      Object.assign(popOutWindowManager, { listOpenKeys: originals.keys });
      Object.assign(detailOwnerRegistry, { ownerOf: originals.owner });
    },
    register,
    // The same, without what it starts, which the first recording has.
    start: () => { registered = true; register('main'); if (world.open) Object.assign(registering.getOptionalIpcContext()!, { currentProjectId: world.open.id, currentProjectPath: world.open.path }); },
    context: () => {
      const context = registering.getOptionalIpcContext() as unknown as { mainWindow: { name: string }; mcpServerHandle: { name: string } | null } | null;
      return context && { window: context.mainWindow.name, server: context.mcpServerHandle?.name ?? null };
    },
    'open-project': () => registering.getCurrentProjectId(),
    // Every listener of an event, in the order they were added.
    emit: (event: string, ...values: unknown[]) => { for (const [name, listener] of [...listeners]) if (name === event) listener(...values); },
    // What a part of the app asks of what it was given.
    ask: (name: string, method: string, ...values: unknown[]) => given[name][method](...values),
    message: (name: string, ...values: unknown[]) => messages.get(name)!({}, ...values),
  };
}

const START: Call = ['start'];
const P = { id: 'p', name: 'Shop', path: '/p' };
const FAR = { id: 'far', name: 'Far', path: '/far', remote: { hostId: 'h', path: '/far' } };
const PROJECTS = { projects: [P, FAR] };
const terminal = (id: string, more: object = {}) => session(id, { taskId: 'tag', transient: true, commandTerminalSlot: 'a', ...more });
const task = (id: string, more: object = {}) => session(id, { taskId: 't', ...more });

const REGISTRATIONS: Array<[World, Call[]]> = [
  [{}, [['context'], ['open-project'], ['register', 'one'], ['context'], ['open-project']]],
  [{}, [['register', 'one', 'a'], ['context'], ['register', 'two'], ['context'], ['register', 'three', null], ['context'], ['register', 'four', 'b'], ['context']]],
  [{ answers: { config: { agent: { ...DEFAULT_CONFIG.agent, maxConcurrentSessions: 3 }, mobileBridge: { enabled: true, relayMode: 'custom', relayUrl: 'wss://relay.example' } } } }, [['register', 'one']]],
  [{ answers: { config: { mobileBridge: null } } }, [['register', 'one']]],
  [{ answers: { config: { agent: { ...DEFAULT_CONFIG.agent, maxConcurrentSessions: 0 } } } }, [['register', 'one']]],
  [{ answers: { config: { agent: { ...DEFAULT_CONFIG.agent, maxConcurrentSessionsEnabled: false } } } }, [['register', 'one']]],
];

const changed = (one: { id: string }): Call => ['emit', 'session-changed', one.id, one];
const STARTING: Array<[World, Call[]]> = [
  [{}, [START,
    changed(task('s', { status: 'queued' })), changed(task('s')), changed(task('s')), changed(task('s2')), changed(task('s', { status: 'exited' })), changed(task('s')),
    ['emit', 'first-output', 's'], ['emit', 'first-output', 's'], ['ask', 'boot', 'settled'], changed(task('s3')), ['emit', 'first-output', 's3']]],
];

const HOSTS: Array<[World, Call[]]> = [
  [{}, [START, ['ask', 'hosting', 'onHostsChanged'], ['register', 'two'], ['ask', 'hosting', 'onHostsChanged']]],
  [{ windowGone: true, answers: { 'connect-hosts': { $throws: 'It broke' } } }, [START, ['ask', 'hosting', 'onHostsChanged']]],
];

const capped = (taskId: string, position: number, maxAgents = 1) => ({ taskId, swimlaneId: 'lane', swimlaneName: 'Lane', maxAgents, position });
const waiting = (taskId: string, more: object = {}) => ({ taskId, projectId: 'p', ...more });
const CLOSED: Array<[World, Call[]]> = [
  [{ answers: { open: { $by: { p: true } }, 'earlier-totals': { toolCallCount: 2, toolBreakdown: [] }, 'fill-tokens': true } }, [START,
    ['ask', 'earlier', 'totals', task('s')], ['ask', 'earlier', 'totals', task('s', { isolatedSwimlaneId: 'lane' })], ['ask', 'earlier', 'totals', task('s', { projectId: 'gone' })],
    ['ask', 'earlier', 'fill', task('s')], ['ask', 'earlier', 'fill', task('s', { projectId: 'gone' })]]],
  [{ answers: { 'earlier-totals': { $throws: 'It is locked' }, capped: { $throws: 'It is locked' }, open: true } }, [START,
    ['ask', 'earlier', 'totals', task('s')], ['ask', 'gate', 'mustWait', waiting('a'), []], ['ask', 'gate', 'pick', [waiting('a')]], ['ask', 'gate', 'countBlocked', [waiting('a')]]]],
  [{ answers: { open: { $by: { p: true } }, capped: [capped('a', 0), capped('b', 1), capped('c', 2)], holders: [{ projectId: 'p', taskId: 'a', sessionId: 's' }, { projectId: 'p', taskId: 'c', sessionId: null }] } }, [START,
    ['ask', 'gate', 'mustWait', waiting('b'), []], ['ask', 'gate', 'mustWait', waiting('c'), [waiting('b')]], ['ask', 'gate', 'mustWait', waiting('other'), []],
    ['ask', 'gate', 'mustWait', waiting('b', { transient: true }), []], ['ask', 'gate', 'mustWait', waiting('b', { workflowId: 'w' }), []], ['ask', 'gate', 'mustWait', waiting('b', { projectId: 'gone' }), []],
    ['ask', 'gate', 'pick', [waiting('b'), waiting('c')]], ['ask', 'gate', 'pick', [waiting('b'), waiting('other')]], ['ask', 'gate', 'pick', []],
    ['ask', 'gate', 'countBlocked', [waiting('b'), waiting('c'), waiting('other')]]]],
];

const NOTICE = 'desktop-notifier';
const NOTICES: Array<[World, Call[]]> = [
  [{ ...PROJECTS, open: { id: 'p', path: '/p' }, answers: { focused: true, task: { $by: { t: card('t', { title: 'Fix it' }), w: card('w', { title: 'Step' }) } }, 'workflow-of': { $by: { w: { title: 'Port' } } } } }, [START,
    ['ask', NOTICE, 'getActiveProjectId'], ['ask', NOTICE, 'isWindowFocused'], ['ask', NOTICE, 'flashFrame'],
    ['ask', NOTICE, 'resolveTaskTitle', 'p', 't'], ['ask', NOTICE, 'resolveTaskTitle', 'p', 'none'],
    ['ask', NOTICE, 'resolveProjectName', 'p'], ['ask', NOTICE, 'resolveProjectName', 'none'],
    ['ask', NOTICE, 'resolveWorkflowTitle', 'p', 'w'], ['ask', NOTICE, 'resolveWorkflowTitle', 'p', 't'], ['ask', NOTICE, 'resolveWorkflowTitle', 'p', 'none'],
    ['ask', NOTICE, 'showNotification', { title: 'Shop', body: 'Fix it', projectId: 'p', taskId: 't' }],
    ['register', 'two'], ['ask', NOTICE, 'flashFrame']]],
  [{ windowGone: true, answers: { focused: true, task: { $throws: 'It is locked' } } }, [START,
    ['ask', NOTICE, 'getActiveProjectId'], ['ask', NOTICE, 'isWindowFocused'], ['ask', NOTICE, 'flashFrame'], ['ask', NOTICE, 'resolveTaskTitle', 'p', 't'],
    ['ask', NOTICE, 'resolveWorkflowTitle', 'p', 't'], ['ask', NOTICE, 'resolveProjectName', 'broken']]],
  [{ answers: { task: card('t'), 'workflow-of': { $throws: 'It is gone' } } }, [START, ['ask', NOTICE, 'resolveWorkflowTitle', 'p', 't']]],
  // The settings a notice is decided by, muted and not.
  [{ answers: { config: { notifications: { ...DEFAULT_CONFIG.notifications, muted: true } } } }, [START, ['ask', NOTICE, 'getNotificationConfig']]],
  [{}, [START, ['ask', NOTICE, 'getNotificationConfig']]],
];

const NAMER = 'terminal-namer';
const NAMES: Array<[World, Call[]]> = [
  [{ ...PROJECTS, answers: { 'automation-agent': 'claude' } }, [START,
    ['ask', NAMER, 'resolveNamingAgent', 'p'], ['ask', NAMER, 'resolveNamingAgent', 'none'], ['ask', NAMER, 'resolveNamingAgent', null], ['ask', NAMER, 'resolveNamingAgent', ''],
    ['ask', NAMER, 'resolveNamingAgent', 'broken'], ['ask', NAMER, 'readRateLimit']]],
  [{ answers: { config: { autoNameRateLimitPerHour: 0 } } }, [START, ['ask', NAMER, 'readRateLimit']]],
  [{ answers: { config: { autoNameRateLimitPerHour: null } } }, [START, ['ask', NAMER, 'readRateLimit']]],
  [{ ...PROJECTS, answers: { config: { backlog: { priorities: [{ label: 'Low', color: '#111' }, { color: '#333' }, { label: 'High', color: '#222' }] } } } }, [START,
    ['ask', 'priorities', 'lookup', 'p'], ['ask', 'priorities', 'lookup', 'none']]],
  [{ ...PROJECTS, answers: { config: { backlog: null } } }, [START, ['ask', 'priorities', 'lookup', 'p']]],
  [{ ...PROJECTS, answers: { config: { backlog: {} } } }, [START, ['ask', 'priorities', 'lookup', 'p']]],
];

const REAPER = 'terminal-leftovers';
const LEFTOVERS: Array<[World, Call[]]> = [
  [{ answers: { reap: { $each: [false, true] }, 'live-or-starting': { $by: { live: true } }, 'slot-starting': { $by: { 'p:a': true } }, 'is-restorable': true,
    sessions: [terminal('other', { taskId: 'back' }), terminal('s', { taskId: 'ended', status: 'exited' }), task('s', { taskId: 'tasks' }), terminal('s', { taskId: 'far', projectId: 'far' })] } }, [START,
    ['ask', REAPER, 'reap', '/p', { id: 'tag', title: 'Terminal' }, ['Ubuntu'], {}], ['ask', REAPER, 'reap', '/p', { id: 'tag', title: 'Terminal' }, [], {}],
    ...[{ taskId: 'live', commandTerminalSlot: 'b' }, {}, { commandTerminalSlot: 'b' }, { projectId: 'far' }, { commandTerminalSlot: null }, { commandTerminalSlot: '' }].map((more): Call => ['ask', REAPER, 'tagIsLive', terminal('s', more)]),
    ['ask', REAPER, 'willRestore', terminal('s')],
    ...[{}, { commandTerminalSlot: 'b', taskId: 'back' }, { commandTerminalSlot: null, taskId: 'back' }, { commandTerminalSlot: 'b', taskId: 'ended' }, { commandTerminalSlot: 'b', taskId: 'tasks' }, { commandTerminalSlot: 'b', taskId: 'far' }]
      .map((more): Call => ['ask', REAPER, 'respawnOutcome', terminal('s', more)])]],
];

const PAST = 'terminal-history';
const SSH = JSON.stringify({ kind: 'ssh', hostId: 'h', home: '/home/dev', shellName: 'bash', localHome: '/mirror', roots: [] });
const WSL = JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' });
const available = (agent: string, place: string | null = null): Call => ['ask', PAST, 'conversationAvailable', agent, 'c', '/p', place];
const HISTORY: Array<[World, Call[]]> = [
  [{ answers: { agents: { $by: { able: { byId: true }, unable: { byId: false } } }, 'may-read': { $each: [true, true, false, true] }, locate: { $each: ['/file', null, { $throws: 'The disk is gone' }] } } }, [START,
    available('none'), available('unable'), available('able', SSH), available('able'), available('able'), available('able', WSL), available('able', WSL)]],
  [{ ...PROJECTS, answers: { 'remote-terminals': [{ agentSessionId: 'c1' }, { agentSessionId: null }, { agentSessionId: '' }, { agentSessionId: 'c2' }], 'search-terminals': { indexingOff: true, hits: [] } } }, [START,
    ['ask', PAST, 'notifyChanged', 'p'], ['ask', PAST, 'conversationEnded', 'p', 'c'], ['ask', PAST, 'searchText', 'p', 'why'], ['ask', PAST, 'claimRestore', 'p'],
    ['ask', PAST, 'remoteConversationIds', 'far'], ['ask', PAST, 'remoteConversationIds', 'p'], ['ask', PAST, 'remoteConversationIds', 'none']]],
];

const removed = (one: { id: string }): Call => ['emit', 'session-removed', one.id, one];
const named = (id: string, projectId: string): Call => ['emit', 'agent-session-id', id, 'tag', projectId, 'c'];
const REMOTE: Array<[World, Call[]]> = [
  [{ ...PROJECTS, answers: { sessions: [terminal('t1', { projectId: 'far' }), terminal('t2'), task('t3', { projectId: 'far' }), terminal('t4', { projectId: 'far', workflowId: 'w' })] } }, [START,
    named('t1', 'far'), named('t2', 'p'), named('t3', 'far'), named('none', 'far'), named('t4', 'far'), named('t1', 'gone'),
    ...[{ projectId: 'far', exitCode: 0 }, { projectId: 'far', exitCode: -1 }, { projectId: 'far', exitCode: -1, commandTerminalRespawn: true }, { projectId: 'far' }, { exitCode: 0 }, { projectId: 'gone', exitCode: 0 }]
      .map((more) => removed(terminal('s', more))),
    removed(task('s', { projectId: 'far', exitCode: 0 }))]],
  [{ ...PROJECTS, answers: { sessions: [terminal('t1', { projectId: 'far' })], 'remote-conversation': { $throws: 'It is full' }, 'remote-end': { $throws: 'It is full' } } }, [START,
    named('t1', 'far'), removed(terminal('s', { projectId: 'far', exitCode: 0 })), named('t1', 'broken'), removed(terminal('s', { projectId: 'broken', exitCode: 0 }))]],
];

const LOSSES: Array<[World, Call[]]> = [
  [{ answers: { 'project-of': { $by: { a: 'p', b: 'q', c: 'p' } }, 'lost-terminal': { $by: { x: { slot: 'a' }, y: { slot: 'b' } } } } }, [START,
    ['emit', 'pty-host-restarted'], ['emit', 'pty-host-lost', ['a', 'b', 'none', 'c']], ['emit', 'pty-host-lost', ['a']], ['emit', 'pty-host-restarted'], ['emit', 'pty-host-restarted'],
    removed(terminal('x')), removed(terminal('n')), removed(terminal('y')),
    ['emit', 'pty-host-restarted'], ['emit', 'pty-host-lost', ['b']], removed(terminal('x', { projectId: 'r' })), ['emit', 'pty-host-restarted']]],
];

const workspaceOf = (taskId: string) => ({ config: { workspaceByProject: { p: { version: 1, windows: [{ taskId }] } } } });
const shown = (projectId: string, taskId: string): Call => ['ask', 'windows', 'lookup', projectId, taskId];
const WINDOWS: Array<[World, Call[]]> = [
  [{ answers: { owner: { $by: { 'p:owned': { kind: 'main' } } }, 'pop-outs': ['task-detail:p:out', 'monitor'] } }, [START, shown('p', 'owned'), shown('q', 'owned'), shown('p', 'out'), shown('q', 'out'), shown('p', 'none')]],
  [{ open: { id: 'p', path: '/p' }, answers: workspaceOf('left') }, [START, shown('p', 'left')]],
  [{ open: { id: 'q', path: '/q' }, answers: workspaceOf('left') }, [START, shown('p', 'left'), shown('p', 'other')]],
];

const FAILED = IPC.TRACK_RENDERER_ERROR;
const RENDERER: Array<[World, Call[]]> = [
  [{}, [START,
    ['message', FAILED, 'It broke', { boundary: 'panel', panel: 'board' }], ['message', FAILED, 'It broke'], ['message', FAILED, 'It broke', null], ['message', FAILED, 'It broke', { boundary: 7, panel: null }],
    ['message', FAILED, 'It broke', 'panel'], ['message', FAILED], ['message', FAILED, null], ['message', FAILED, 7], ['message', FAILED, true], ['message', FAILED, { a: 1 }], ['message', FAILED, [1, 'b', null]], ['message', FAILED, ''],
    ['message', FAILED, `Cannot read C:\\Users\\dev\\x.ts of ${'y'.repeat(400)}`, { panel: 'p'.repeat(400), boundary: 'b'.repeat(400) }], ['message', FAILED, 'é', { panel: `${'p'.repeat(255)}😀` }]]],
  [{}, [START, ...['browser_pane', 'command_terminal', 'pull_request', 'workflows', 'nothing', '', null, 7, { a: 1 }, 'toString'].map((feature): Call => ['message', IPC.TRACK_FEATURE_USED, feature])]],
  [{ answers: { 'client-id': '11111111-1111-4111-8111-111111111111' } }, [START, ['message', IPC.ANALYTICS_GET_CLIENT_ID]]],
  [{}, [START, ['message', IPC.ANALYTICS_GET_CLIENT_ID]]],
];

export default {
  'registrations': scenarios(app, REGISTRATIONS),
  'agents-starting': scenarios(app, STARTING),
  'host-connections': scenarios(app, HOSTS),
  'closed-projects': scenarios(app, CLOSED),
  'notice-answers': scenarios(app, NOTICES),
  'terminal-name-answers': scenarios(app, NAMES),
  'terminal-leftover-answers': scenarios(app, LEFTOVERS),
  'terminal-history-answers': scenarios(app, HISTORY),
  'remote-terminal-rows': scenarios(app, REMOTE),
  'terminal-host-losses': scenarios(app, LOSSES),
  'task-window-lookups': scenarios(app, WINDOWS),
  'renderer-reports': scenarios(app, RENDERER),
};
