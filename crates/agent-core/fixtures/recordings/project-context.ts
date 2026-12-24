/**
 * What a tool can do in one project, over an app made of answers. Each scene is a world and a list of calls on the
 * context of project `p1`. A call is recorded as what it asked of the app, in order, and then what it answered.
 *
 * Every function the original imports is replaced for the scene and put back after it.
 */
import type { CommandContext } from '../../../../src/main/agent/commands';
import { buildCommandContextForProject, createRequestResolver } from '../../../../src/main/agent/mcp-project-context';
import { RequestResolver } from '../../../../src/main/agent/mcp-http/project-resolver';
import { reportUnrecognisedArtifactDomains } from '../../../../src/main/artifacts/artifact-domain-report';
import { endDesignAgentFor } from '../../../../src/main/artifacts/design-agent';
import { designGuideSourceOf } from '../../../../src/main/artifacts/design-guide-source';
import { saveAgentGuideChange, storedDesignGuideChanges } from '../../../../src/main/artifacts/design-guide-store';
import { relayArtifactNotes } from '../../../../src/main/artifacts/local/artifact-notes-relay';
import { deliverMessageAfterMove } from '../../../../src/main/automations/turn-end/deliver-message';
import { isOwnersCall } from '../../../../src/main/automations/turn-end/owners-call';
import { applyProjectBoardPromptChange, readProjectPromptFiles } from '../../../../src/main/board-prompts/prompt-store';
import { prepareWorktreeForRemoval, WorktreeManager } from '../../../../src/main/git/worktree-manager';
import { deliverTaskEditNote, taskAgentState } from '../../../../src/main/held-messages/task-edit-note-delivery';
import { readTaskChanges } from '../../../../src/main/ipc/handlers/git-diff';
import { waitForChurnRead } from '../../../../src/main/ipc/handlers/git-stats-capture';
import { buildColumnStrategyChanges, propagateBoardProfileChange, propagateStrategyToLiveSessions } from '../../../../src/main/ipc/handlers/strategy-propagation';
import { handleTaskMove } from '../../../../src/main/ipc/handlers/task-move';
import { applyTaskSettingsToLiveSession } from '../../../../src/main/ipc/handlers/task-runtime-override';
import { autoSpawnForTask, reapTaskLeftovers } from '../../../../src/main/ipc/helpers';
import { runAutomationAgain } from '../../../../src/main/ipc/helpers/automation-run-again';
import { readRunGroups } from '../../../../src/main/ipc/helpers/column-run-groups';
import { getProjectRepos } from '../../../../src/main/ipc/helpers/project-repos';
import { removeSessionFolders } from '../../../../src/main/ipc/helpers/session-folders';
import { resolveEffectiveBaseBranch } from '../../../../src/main/ipc/helpers/task-git';
import { readTaskReport } from '../../../../src/main/ipc/helpers/task-report';
import { readTaskRunningWork } from '../../../../src/main/ipc/helpers/task-running-work';
import { closeTaskWindows } from '../../../../src/main/ipc/helpers/task-windows';
import type { IpcContext } from '../../../../src/main/ipc/ipc-context';
import { withTaskLock } from '../../../../src/main/ipc/task-lifecycle-lock';
import { hostAccessFor } from '../../../../src/main/remote/host-transfer';
import { retrievalClient } from '../../../../src/main/retrieval/retrieval-client';
import { resolveOwnerApproval } from '../../../../src/main/running-work-approval/owner-approval';
import { DEFAULT_CONFIG, type Project } from '../../../../src/shared/types';
import { scenarios, textOf, type Call, type Log, type Methods } from '../../../automations/fixtures/record/steps';

type Stubs = Record<string, unknown>;

/** An answer: plain data, or one of these. `$after` settles that many milliseconds later. */
type Told = { $throws: string } | { $after: number; $value?: unknown; $throws?: string };

interface World {
  /** By the number of the read, for the scenes of the resolver, which make no context first. */
  projects?: Array<Record<string, Partial<Project>>>;
  /** What project `p1` has besides its name and folder. */
  project?: Partial<Project>;
  /** The project that is on screen. */
  open?: string;
  windowGone?: boolean;
  /** What the settings have besides their defaults, for the project and for the app. */
  settings?: Record<string, object>;
  answers?: Record<string, unknown | Told>;
}

const names = (): Stubs => ({
  RequestResolver, reportUnrecognisedArtifactDomains, endDesignAgentFor, designGuideSourceOf, saveAgentGuideChange, storedDesignGuideChanges,
  relayArtifactNotes, deliverMessageAfterMove, isOwnersCall, applyProjectBoardPromptChange, readProjectPromptFiles, prepareWorktreeForRemoval,
  WorktreeManager, deliverTaskEditNote, taskAgentState, readTaskChanges, waitForChurnRead, buildColumnStrategyChanges,
  propagateBoardProfileChange, propagateStrategyToLiveSessions, handleTaskMove, applyTaskSettingsToLiveSession, autoSpawnForTask,
  reapTaskLeftovers, runAutomationAgain, readRunGroups, getProjectRepos, removeSessionFolders, resolveEffectiveBaseBranch, readTaskReport,
  readTaskRunningWork, closeTaskWindows, withTaskLock, hostAccessFor, resolveOwnerApproval,
});

/** The recorder's bundle has every function in one scope, so an assignment reaches each caller. */
function assign(values: Stubs): void {
  for (const [name, value] of Object.entries(values)) {
    (globalThis as Stubs).portStub = value;
    eval(`${name} = globalThis.portStub`);
    if (names()[name] !== value) throw new ReferenceError(`${name} is not replaced.`);
  }
}

const isTold = (answer: unknown): answer is { $after?: number; $value?: unknown; $throws?: string } => typeof answer === 'object' && answer !== null && ('$after' in answer || '$throws' in answer);

function app(world: World, log: Log): Methods {
  const answer = (name: string): unknown => {
    const told = structuredClone(world.answers?.[name]);
    if (isTold(told)) {
      if (told.$throws !== undefined) throw new Error(told.$throws);
      return told.$value;
    }
    return told;
  };
  /** Writes a question down, and answers it. */
  const ask = (name: string, ...values: unknown[]): unknown => {
    log([name, ...values]);
    return answer(name);
  };
  const later = async (name: string, ...values: unknown[]): Promise<unknown> => {
    log([name, ...values]);
    const told = world.answers?.[name];
    if (isTold(told) && told.$after !== undefined) {
      await new Promise((resolve) => { setTimeout(resolve, told.$after); });
      log([`${name} settles`]);
    }
    return answer(name);
  };

  let reads = 0;
  const projectAt = (id: string): Project | undefined => {
    const lists = world.projects ?? [{ p1: world.project ?? {}, p2: {} }];
    const found = lists[Math.min(reads, lists.length - 1)][id];
    reads += 1;
    return found && ({ id, name: `Project ${id}`, path: `/work/${id}`, ...found } as Project);
  };
  const settings = (of: string) => (path?: string) => {
    log([of, ...(path === undefined ? [] : [path])]);
    const defaults = DEFAULT_CONFIG as unknown as Record<string, object | undefined>;
    const given = Object.entries(world.settings ?? {}).map(([name, values]) => [name, { ...defaults[name], ...values }]);
    return { ...defaults, ...Object.fromEntries(given) };
  };
  const context = {
    currentProjectId: world.open ?? null,
    projectRepo: { getById: projectAt },
    mainWindow: { isDestroyed: () => world.windowGone ?? false, webContents: { send: (channel: string, ...values: unknown[]) => { log(['push', channel, ...values]); } } },
    boardEvents: { emitBoardChanged: (event: unknown) => { log(['board event', event]); } },
    configManager: { getEffectiveConfig: settings('effective settings'), load: settings('settings'), save: (values: unknown) => ask('save settings', values) },
    boardConfigManager: {
      getDefaultBaseBranchForPath: (path: string) => ask('board base branch', path),
      getBoardProfiles: (path: string) => ask('profiles', path),
      setBoardProfiles: (profiles: unknown, path: string) => ask('save profiles', profiles, path),
      writeBackForProject: (project: string, path: string) => ask('write board file', project, path) ?? null,
      removeLocalColumn: (project: string, path: string, column: string) => ask('remove local column', project, path, column),
    },
    sessionManager: {
      agentSlotsInUse: 3,
      queuedCount: 2,
      workTurnStartedAt: (id: string) => ask('turn started', id) ?? null,
      kill: (id: string) => ask('kill', id),
      awaitExit: (id: string) => later('exit', id),
      remove: (id: string) => ask('remove', id),
      removeByTaskId: (id: string) => later('remove by task', id),
      drainQueue: () => ask('drain queue'),
      hasLiveOrStartingSession: (id: string) => ask('live session', id) ?? false,
    },
  } as unknown as IpcContext;

  class Worktrees {
    constructor(private readonly path: string) {}
    async withLock(work: () => Promise<void>, options: unknown): Promise<void> {
      log(['git queue', this.path, options]);
      await work();
      log(['git queue ends']);
    }
    removeWorktree(path: string, options: unknown) { return later('remove worktree', path, options); }
    pruneWorktrees() { return later('prune worktrees'); }
    removeBranch(name: string) { return later('remove branch', name); }
  }
  class Resolver {
    constructor(readonly parts: { defaultContext: CommandContext; defaultProjectId: string; defaultProjectName: string }) {}
  }
  const original = names();
  assign({
    RequestResolver: Resolver,
    WorktreeManager: Worktrees,
    reportUnrecognisedArtifactDomains: (urls: string[], source: string) => ask('report domains', urls, source),
    endDesignAgentFor: (_context: unknown, project: string, task: string) => later('end design agent', project, task),
    designGuideSourceOf: (_sessions: unknown, session: string) => later('guide source', session),
    saveAgentGuideChange: (_context: unknown, summary: string, change: (current: unknown[]) => unknown[]) => ask('save guide', summary, change([rule('kept')])),
    storedDesignGuideChanges: () => ask('guide changes'),
    relayArtifactNotes: (_context: unknown, project: string, task: { id: string }, relay: unknown) => later('relay notes', project, task.id, relay),
    deliverMessageAfterMove: (_context: unknown, ...values: unknown[]) => later('deliver message', ...values),
    isOwnersCall: async (_sessions: unknown, session?: string) => (await later('owner asked', session ?? null)) ?? false,
    applyProjectBoardPromptChange: (_context: unknown, path: string, change: unknown) => ask('change prompts', path, change),
    readProjectPromptFiles: (_context: unknown, path: string) => ({ files: ask('prompts', path) }),
    prepareWorktreeForRemoval: (path: string, profile: string) => later('prepare worktree', path, profile),
    deliverTaskEditNote: (_context: unknown, project: string, task: { id: string }, note: string) => ask('edit note', project, task.id, note),
    taskAgentState: (_context: unknown, project: string, task: { id: string }, role: unknown) => ask('agent state', project, task.id, role),
    readTaskChanges: (_context: unknown, ...values: unknown[]) => later('task changes', ...values),
    waitForChurnRead: (path: string) => later('churn read', path),
    buildColumnStrategyChanges: ({ projectId, before, after }: { projectId: string; before: unknown; after: unknown }) => ask('column changes', projectId, before, after),
    propagateBoardProfileChange: (_context: unknown, ...values: unknown[]) => ask('spread profiles', ...values),
    propagateStrategyToLiveSessions: (_context: unknown, ...values: unknown[]) => ask('spread column', ...values),
    handleTaskMove: async (_context: unknown, input: unknown, origin: string, project: string, path: string, { ownerRequested, ...options }: { ownerRequested: Promise<unknown> }) => {
      ask('move', input, origin, project, path, options);
      log(['move learns', await ownerRequested]);
      return later('move ends');
    },
    applyTaskSettingsToLiveSession: (_context: unknown, ...values: unknown[]) => later('apply settings', ...values),
    autoSpawnForTask: (_context: unknown, project: string, task: { id: string }, column: string) => later('start agent', project, task.id, column),
    reapTaskLeftovers: async (_context: unknown, ...values: unknown[]) => ({ tasksLeftRunningInWorktree: new Set((await later('reap', ...values)) as string[]) }),
    runAutomationAgain: (_context: unknown, ...values: unknown[]) => later('run automation', ...values),
    readRunGroups: (_sessions: unknown, project: string) => ask('run groups', project),
    getProjectRepos: (_context: unknown, project: string) => ({
      tasks: { getById: (id: string) => ask('task row', project, id) },
      swimlanes: { getById: (id: string) => ask('column row', project, id) },
    }),
    removeSessionFolders: ({ projectPath, sessionIds }: { projectPath: string; sessionIds: string[] }) => later('remove session folders', projectPath, sessionIds),
    resolveEffectiveBaseBranch: (_context: unknown, task: { id: string }, path: string) => ask('base branch', task.id, path),
    readTaskReport: (_context: unknown, ...values: unknown[]) => later('task report', ...values),
    readTaskRunningWork: async (task: { id: string }, parts: { hasLiveOrStartingSession: (id: string) => boolean; defaultBaseBranchOf: (task: unknown) => unknown }) => ({ live: parts.hasLiveOrStartingSession(task.id), base: parts.defaultBaseBranchOf(task) }),
    closeTaskWindows: (project: string, task: string) => ask('close windows', project, task),
    withTaskLock: async (task: string, work: () => Promise<unknown>) => {
      log(['lock', task]);
      try {
        return await work();
      } finally {
        log(['unlock', task]);
      }
    },
    hostAccessFor: (host: string) => ({ accessTo: host }),
    resolveOwnerApproval: (_parts: unknown, session: string, tasks: unknown) => later('approval', session, tasks),
  });
  const call = retrievalClient.call;
  retrievalClient.call = ((method: string, parameters: unknown) => later('ask index', method, parameters)) as typeof call;
  const { warn, error } = console;
  const written = (level: string) => (...values: unknown[]) => { log([level, values.map((value) => (value instanceof Error ? textOf(value) : value)).join(' ')]); };
  console.warn = written('warn');
  console.error = written('error');

  const calls: Methods = {
    end: () => {
      assign(original);
      retrievalClient.call = call;
      Object.assign(console, { warn, error });
    },
    /** `null` for a project that is not there. The context is made here, so that its reads count. */
    resolver: (id: string) => {
      const made = createRequestResolver(context, id) as unknown as Resolver | null;
      return made && { id: made.parts.defaultProjectId, name: made.parts.defaultProjectName, path: made.parts.defaultContext.getProjectPath() };
    },
  };
  if (world.projects) return calls;
  const commands = buildCommandContextForProject(context, 'p1')!;
  const members = commands as unknown as Methods;
  const guide = commands.designGuide!;
  return {
    ...calls,
    ...Object.fromEntries(Object.entries(members).filter(([, member]) => typeof member === 'function')),
    agentFolder: () => commands.agentPaths!().toAgent('/work/p1/src'),
    guideChanges: guide.changes,
    saveGuide: (summary: string) => guide.save(summary, (current) => [...current, rule('added')] as never),
    guideSource: guide.sourceOf,
    // Nothing is waited for here, so what the call did by then is recorded before the rest.
    onTaskDeleted: (task: never, sessions: string[]) => { commands.onTaskDeleted(task, sessions); log(['returns']); },
    onTaskCreated: (...values: Parameters<CommandContext['onTaskCreated']>) => { commands.onTaskCreated(...values); log(['returns']); },
    onTaskSettingsChanged: (...values: Parameters<NonNullable<CommandContext['onTaskSettingsChanged']>>) => { commands.onTaskSettingsChanged!(...values); log(['returns']); },
  };
}

/** A rule of the design guide. */
function rule(id: string) {
  return { id, at: null, text: `The rule ${id}.`, after: null };
}

type Scene = [World, Call[]];
const scene = (world: World, ...calls: Call[]): Scene => [world, calls];

const TASK = { id: '0123456789abcdef', title: 'A task' };
const link = (url: string, source: string) => ({ url, name: null, source, added_at: '2026-01-01T00:00:00.000Z' });
const LINKED = { ...TASK, artifacts: [link('https://example.org/a', 'agent'), link('https://example.org/b', 'user'), link('https://example.org/c', 'agent')] };
const COLUMN = { id: 'c1', name: 'Doing' };
const BEFORE = { id: 'c1', name: 'To do' };
const fails = (why: string) => ({ $throws: why });
const READS: Call[] = [['getBacklogDisplayConfig'], ['getDevServerPortRange'], ['getDefaultBaseBranch'], ['getPrResolveOptions'], ['getPrRepollInFlight'], ['readAgentSlots']];

const settingsScenes: Scene[] = [
  scene({}, ...READS),
  scene({
    settings: {
      agent: { maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 7 },
      backlog: { priorities: [{ label: 'Low', color: '#111111' }], labelColors: { bug: '#ff0000' } },
      devServer: { portRangeStart: 4000, portRangeEnd: 4100 },
      git: { defaultBaseBranch: 'develop', prBypassCountsAsReady: true, prAutoRefresh: true },
    },
  }, ...READS),
  scene({ settings: { git: { defaultBaseBranch: 'develop' } }, answers: { 'board base branch': 'release' } }, ['getDefaultBaseBranch']),
  scene({ settings: { git: { defaultBaseBranch: 'develop' } }, answers: { 'board base branch': '' } }, ['getDefaultBaseBranch']),
  scene({ settings: { git: { defaultBaseBranch: '' } } }, ['getDefaultBaseBranch']),
  scene({ settings: { agent: { maxConcurrentSessionsEnabled: false } } }, ['readAgentSlots']),
  scene({ answers: { 'turn started': 1_700_000_000_000 } }, ['getProjectPath'], ['getSessionTurnStartedAt', 's1']),
  scene({}, ['getSessionTurnStartedAt', 's1'], ['hostAccess'], ['agentFolder']),
  scene({ project: { remote: { hostId: 'host-1', path: '/home/dev/shop' } } }, ['getProjectPath'], ['hostAccess'], ['agentFolder']),
];

const boardScenes: Scene[] = [
  scene({ answers: { profiles: [{ id: 'old' }] } }, ['getBoardProfiles'], ['setBoardProfiles', [{ id: 'new' }]]),
  scene({ open: 'p1', answers: { profiles: [{ id: 'old' }] } }, ['setBoardProfiles', [{ id: 'new' }]]),
  scene({ open: 'p1', answers: { 'save profiles': fails('disk full') } }, ['setBoardProfiles', []]),
  scene({ answers: { prompts: { team: [], local: [] }, 'change prompts': { ok: false, reason: 'stale' } } }, ['getBoardPromptFiles'], ['applyBoardPromptChange', { kind: 'delete', id: 'x' }]),
  scene({}, ['onSwimlaneUpdated', COLUMN], ['onSwimlaneUpdated', COLUMN, BEFORE], ['onSwimlaneDeleted', COLUMN], ['onTasksReordered', COLUMN, ['t2', 't1']]),
  scene({ open: 'p1', answers: { 'column changes': ['a change'], 'write board file': 'The file is newer.' } }, ['onSwimlaneUpdated', COLUMN, BEFORE], ['onSwimlaneUpdated', COLUMN, null], ['onSwimlaneDeleted', COLUMN]),
  scene({ open: 'p2' }, ['onSwimlaneUpdated', COLUMN, BEFORE]),
  scene({}, ['onBacklogChanged'], ['onLabelColorsChanged', { bug: '#ff0000' }]),
  scene({ windowGone: true }, ['onBacklogChanged']),
];

const taskScenes: Scene[] = [
  scene({}, ['onTaskUpdated', LINKED], ['onTaskPrLinkChanged', LINKED]),
  scene({}, ['onTaskUpdated', TASK], ['onTaskUpdated', { ...TASK, artifacts: [link('https://example.org/b', 'user')] }]),
  ...[null, ''].map((session) => scene({}, ['onTaskSettingsChanged', { ...TASK, session_id: session }, { model: true, effort: false }])),
  ...[{ ok: true, mode: 'persisted' }, { ok: true, mode: 'restart' }, { ok: false, reason: 'It is paused.' }, fails('no session')]
    .map((result) => scene({ answers: { 'apply settings': result } }, ['onTaskSettingsChanged', { ...TASK, session_id: 's1' }, { model: true, effort: false }])),
  scene({ answers: { 'agent state': 'running', 'edit note': 'queued' } }, ['readTaskAgentState', TASK, 'todo'], ['readTaskAgentState', TASK, null], ['notifyTaskAgentOfEdit', TASK, 'It changed.']),
  scene({ answers: { 'relay notes': 'sent', 'guide source': 'owner', 'guide changes': [rule('one')], 'save guide': true } }, ['relayArtifactNotes', TASK, { artifactId: 'a1', version: 2, notes: 'Bigger.' }], ['guideChanges'], ['saveGuide', 'Rounder corners'], ['guideSource', 's1']),
  scene({ answers: { 'relay notes': fails('It is queued.') } }, ['relayArtifactNotes', TASK, { artifactId: 'a1', version: 2, notes: 'Bigger.' }]),
];

const WITH_WORKTREE = { ...TASK, session_id: 's1', worktree_path: '/work/p1/.kangentic/worktrees/1', branch_name: 'a-task' };
const CLEANS = { settings: { git: { autoCleanup: true } } };
const deleteScenes: Scene[] = [
  scene({}, ['onTaskDeleted', { ...TASK, session_id: null, worktree_path: null }, []]),
  scene({ ...CLEANS, answers: { 'remove worktree': true } }, ['onTaskDeleted', WITH_WORKTREE, ['s0', 's1']]),
  scene({ ...CLEANS, answers: { exit: { $after: 100 }, 'remove by task': { $after: 200 }, 'end design agent': { $after: 50 }, reap: { $after: 50, $value: [] }, 'remove worktree': true } }, ['onTaskDeleted', WITH_WORKTREE, ['s1']], ['tick', 100], ['tick', 100], ['tick', 50], ['tick', 50]),
  scene({ ...CLEANS, answers: { reap: [TASK.id], 'remove worktree': false } }, ['onTaskDeleted', WITH_WORKTREE, []]),
  scene({ settings: { git: { autoCleanup: false } }, answers: { 'remove worktree': true } }, ['onTaskDeleted', WITH_WORKTREE, []]),
  scene({ ...CLEANS, answers: { 'remove worktree': true } }, ['onTaskDeleted', { ...WITH_WORKTREE, branch_name: null }, []]),
  scene({ ...CLEANS, answers: { 'remove worktree': true, 'prune worktrees': fails('locked') } }, ['onTaskDeleted', WITH_WORKTREE, []]),
  scene({ answers: { kill: fails('dead') } }, ['onTaskDeleted', { ...WITH_WORKTREE, worktree_path: null }, []]),
  scene({ answers: { remove: fails('gone') } }, ['onTaskDeleted', { ...WITH_WORKTREE, worktree_path: null }, []]),
  ...['end design agent', 'close windows', 'reap', 'remove session folders', 'churn read', 'prepare worktree', 'remove worktree']
    .map((name) => scene({ answers: { [name]: fails(`${name} failed`) } }, ['onTaskDeleted', WITH_WORKTREE, []])),
  scene({ ...CLEANS, answers: { 'remove worktree': true, 'remove branch': fails('checked out') } }, ['onTaskDeleted', WITH_WORKTREE, []]),
  scene({}, ['onTaskDeleted', { ...WITH_WORKTREE, worktree_path: '/home/dev/.kangentic/worktrees/1', worktree_host: 'host-1' }, []]),
];

const MOVE = { taskId: 't1', targetSwimlaneId: 'c2', targetPosition: 0 };
const landed = { 'task row': { swimlane_id: 'c2' }, 'column row': { name: 'Review' } };
const moveScenes: Scene[] = [
  scene({ answers: { 'owner asked': true } }, ['onTaskMove', MOVE]),
  scene({ answers: { 'owner asked': { $after: 100, $value: false }, ...landed } }, ['onTaskMove', MOVE, { message: '  Go on.\n', moverIsTaskAgent: true, moverSessionId: 's1', callerSessionId: 's1' }], ['tick', 100]),
  scene({ answers: landed }, ['onTaskMove', MOVE, { message: '  \n', moverIsTaskAgent: false, moverSessionId: '' }]),
  scene({ answers: { ...landed, 'task row': { swimlane_id: 'c1' } } }, ['onTaskMove', MOVE, { message: 'Go on.' }]),
  scene({ answers: { 'column row': { name: 'Review' } } }, ['onTaskMove', MOVE, { message: 'Go on.' }]),
  scene({ answers: { 'task row': { swimlane_id: 'c2' } } }, ['onTaskMove', MOVE, { message: 'Go on.' }]),
  scene({ answers: { ...landed, 'deliver message': { $after: 100 } } }, ['onTaskMove', MOVE, { message: 'Go on.' }], ['tick', 100]),
  scene({ answers: { ...landed, 'move ends': fails('It is running.') } }, ['onTaskMove', MOVE, { message: 'Go on.' }]),
  scene({ answers: { 'owner asked': { $after: 100, $value: true }, move: fails('The column is gone.') } }, ['onTaskMove', MOVE, { message: 'Go on.' }]),
];

const KNOWN = { summary: { text: 'It works.', writtenAt: '2026-01-01T00:00:00.000Z' }, commits: [], commitCount: 0, changedFiles: ['src/a.ts'], changedFileCount: 1 };
const SUMMARY = {
  sessionId: 's1', totalCostUsd: 1.5, designAgentCostUsd: 0, totalInputTokens: 10, totalOutputTokens: 20, modelDisplayName: 'A model', durationMs: 1000,
  toolCallCount: 3, compactionCount: 0, linesAdded: 1, linesRemoved: 2, filesChanged: 1, taskCreatedAt: '2026-01-01T00:00:00.000Z',
  startedAt: '2026-01-01T00:00:00.000Z', exitedAt: null, exitCode: null, toolBreakdown: [],
};
const CHANGES = { range: null, commits: [], truncated: false, files: [], totals: null, emptyReason: 'no-commits', branchName: null, baseBranch: 'main', projectPath: '/work/p1', webProviderName: null };
const knowledge = (settings: object, answers: World['answers'] = {}) => scene({ settings, answers }, ['readTaskKnowledge', ['t1', 't2']]);
const readScenes: Scene[] = [
  knowledge({ knowledgeGraph: { indexingEnabled: false } }),
  knowledge({}, { 'ask index': { t1: KNOWN } }),
  knowledge({ knowledgeGraph: { indexingEnabled: true, taskSummaries: false } }, { 'ask index': {} }),
  knowledge({}, { 'ask index': fails('The index restarts.') }),
  scene({ answers: { 'ask index': { t1: SUMMARY } } }, ['listSessionSummaries']),
  scene({ answers: { 'ask index': fails('The index restarts.') } }, ['listSessionSummaries']),
  scene({ answers: { approval: { kind: 'unapproved', reply: 'Ask again.' } } }, ['resolveOwnerApproval', 's1', [{ taskId: 't1', displayId: 1, projectId: 'p1' }]]),
  scene({ answers: { 'task changes': CHANGES } }, ['readTaskChanges', 't1']),
  scene({ answers: { 'task changes': fails('git ended with 128') } }, ['readTaskChanges', 't1']),
];

/** What goes through the helpers of the app's services. */
const serviceScenes: Scene[] = [
  scene({}, ['onTaskCreated', LINKED, 'To Do', 'c1']),
  scene({ answers: { 'start agent': { $after: 50 } } }, ['onTaskCreated', TASK, 'To Do', 'c1'], ['tick', 50]),
  scene({ answers: { 'start agent': fails('no worktree') } }, ['onTaskCreated', TASK, 'To Do', 'c1']),
  scene({ answers: { 'live session': true, 'base branch': 'main' } }, ['readTaskRunningWork', TASK], ['readTaskRunningWork', TASK, 'p1'], ['readTaskRunningWork', TASK, 'p2'], ['readTaskRunningWork', TASK, 'gone']),
  scene({ answers: { 'run groups': 'groups', 'task report': 'a report', 'run automation': { ok: true } } }, ['readRunGroups'], ['readTaskReport', 't1', { commitLimit: 5 }], ['onRunAutomation', 'a1', 't1']),
];

const resolverScenes: Scene[] = [
  scene({ projects: [{}] }, ['resolver', 'p1']),
  scene({ projects: [{ p1: {} }, {}] }, ['resolver', 'p1']),
  scene({ projects: [{ p1: { name: 'Shop', path: '/work/shop' } }] }, ['resolver', 'p1'], ['resolver', 'p2']),
];

export const recordings = {
  'context-settings': scenarios(app, settingsScenes),
  'context-board': scenarios(app, boardScenes),
  'context-tasks': scenarios(app, taskScenes),
  'context-deletes': scenarios(app, deleteScenes),
  'context-moves': scenarios(app, moveScenes),
  'context-reads': scenarios(app, readScenes),
  'context-services': scenarios(app, serviceScenes),
  'request-resolver': scenarios(app, resolverScenes),
};
