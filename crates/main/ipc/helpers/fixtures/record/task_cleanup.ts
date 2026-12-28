// The end of a task: its agent, what that leaves running, its worktree and its rows.
import fs from 'node:fs';
import { stopBackgroundSessionOnAccount } from '../../../../../../src/main/accounts/account-background-stop';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { sessionStartOfLine } from '../../../../../../src/main/agent/shared/session-start-hook';
import { isWslDistroRunning, resolveWslDistroFacts } from '../../../../../../src/main/agent/shared/wsl-distro';
import { endDesignAgentFor } from '../../../../../../src/main/artifacts/design-agent';
import { removeTaskArtifacts } from '../../../../../../src/main/artifacts/local/local-artifact-service';
import { discardAnnotationDraft } from '../../../../../../src/main/browser/annotation-drafts';
import { destroyLanesForTask } from '../../../../../../src/main/browser/browser-lane-manager';
import { forgetDesignBrowser } from '../../../../../../src/main/browser/design-browser';
import { forgetAgentControl } from '../../../../../../src/main/browser/passkey-guard';
import { projectDbs, resetGlobalDb } from '../../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { remoteWorktreeBackendFor } from '../../../../../../src/main/git/remote-worktree';
import { scheduleRemovedWorktreeDeletion } from '../../../../../../src/main/git/removed-worktrees';
import { waitForWorktreeCreation } from '../../../../../../src/main/git/worktree-creation-registry';
import { readWorktreeHead } from '../../../../../../src/main/git/worktree-head';
import { prepareWorktreeForRemoval, WorktreeManager, type DoneRetryCaller, type WorktreeRemovalOptions } from '../../../../../../src/main/git/worktree-manager';
import { waitForChurnRead } from '../../../../../../src/main/ipc/handlers/git-stats-capture';
import { leftoverProcessReports } from '../../../../../../src/main/ipc/helpers/leftover-process-reports';
import { removeSessionFolders } from '../../../../../../src/main/ipc/helpers/session-folders';
import * as cleanup from '../../../../../../src/main/ipc/helpers/task-cleanup';
// @ts-expect-error The original keeps it to itself. The recorder's bundle has it.
import { scheduledDoneRetries } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import { deleteTaskWithCleanup, drainAutoNameAskedIds } from '../../../../../../src/main/ipc/helpers/task-delete';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { popOutWindowManager } from '../../../../../../src/main/pop-out/pop-out-window-manager';
import type { LeftoverProcessEntry } from '../../../../../../src/main/pty/process-tag/tagged-reap';
import type { TaskReapCaller } from '../../../../../../src/main/pty/task-reap-failure-report';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { stopBeforeReap } from '../../../../../../src/main/stop-script/terminal-stop';
// @ts-expect-error The original keeps it to itself. The recorder's bundle has it.
import { readSessionStarts } from '../../../../../../src/main/transition-engine/resume-id-reconcile';
import { notifyWorkflowOfTask } from '../../../../../../src/main/workflows/workflow-changed';
import { wakeWorkflowEngine } from '../../../../../../src/main/workflows/workflow-wake';
import type { Session, Task } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { DONE, EXECUTING, row, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { session } from './small';
import { closeDatabase, contextOf, Fake, openDatabases, replace, type World } from './world';

interface CleanupWorld extends World { files?: Record<string, string> }
type Entry = LeftoverProcessEntry;
interface Ended { id: string; worktree_path: string | null; title?: string }
interface ReapOptions { wslDistros?: string[]; skipStopScript?: boolean; signal?: boolean; heard?: boolean; caller: TaskReapCaller; hold?: boolean }
interface AgentFacts { sessionType?: string; stops?: boolean; starts?: boolean; moves?: string[] | 'throws'; forgets?: boolean; sweeps?: boolean; wsl?: boolean }

const TASK = 'task-1234567890';

function app(world: CleanupWorld, log: Log): Methods {
  const fake = new Fake(world, log);
  openDatabases(world);
  resetGlobalDb();
  (scheduledDoneRetries as Map<string, unknown>).clear();
  Object.assign(leftoverProcessReports, { pending: new Map(), identities: new Map(), unreportedLeft: new Map(), reapsInFlight: 0, reportListener: null });
  let onLate: ((entries: Entry[]) => void) | undefined;
  let onIncomplete: (() => void) | undefined;
  const sessionManager = {
    kill: (sessionId: string) => { fake.ask('kill', sessionId); },
    awaitExit: (sessionId: string) => fake.later('await-exit', sessionId),
    remove: (sessionId: string) => { fake.ask('remove', sessionId); },
    removeByTaskId: (taskId: string, options: { keepShellPanes?: boolean }) => fake.later('remove-terminals', taskId, options.keepShellPanes),
    checkReportedProcesses: async (processes: object[]) => (await fake.later('check-processes', processes)) ?? processes.map(() => null),
    reapTaskProcesses: async (projectPath: string | null, tasks: Array<{ id: string; worktreePath: string | null }>, options: {
      stop: boolean; caller: string; reportHold?: object; wslDistros: string[]; onIncomplete: () => void; onLateEntries: (entries: Entry[]) => void;
    }) => {
      onLate = options.onLateEntries;
      onIncomplete = options.onIncomplete;
      return (await fake.later('reap', projectPath, tasks.map((task) => [task.id, task.worktreePath]), options.stop, options.caller, options.reportHold !== undefined, options.wslDistros)) ?? [];
    },
  };
  const context = contextOf(fake, sessionManager, {
    projectRepo: { list: () => world.projects ?? [], getById: (id: string) => world.projects?.find((project) => project.id === id) },
    configManager: {
      load: () => ({ stopLeftoverProcesses: fake.quiet('stopping') ?? true, autoNameAskedTaskIds: fake.quiet('asked-ids') ?? [] }),
      save: (change: { autoNameAskedTaskIds: string[] }) => { fake.ask('save-asked-ids', change.autoNameAskedTaskIds); },
      getEffectiveConfig: () => ({ agent: { cliPaths: fake.quiet('cli-paths') ?? {} }, git: { autoCleanup: fake.quiet('auto-cleanup') ?? true } }),
    },
  });

  const placeName = (place?: { kind: string; distro: string }) => (place ? [place.kind, place.distro] : null);
  const agentOf = (name: string) => {
    const facts = fake.quiet('agents', name) as AgentFacts | undefined;
    if (!facts) return undefined;
    return {
      name,
      sessionType: facts.sessionType,
      supportsWslCli: facts.wsl,
      detect: (override: string | null) => fake.later('detect', override),
      ...(facts.stops ? { stopBackgroundSession: () => {} } : {}),
      ...(facts.starts ? {
        runtime: {
          statusFile: {
            parseSessionStart: (hookContext: string) => JSON.parse(hookContext) as object,
            ...(facts.moves ? {
              confirmsBackgroundMove: async (move: { cwd: string; fromAgentSessionId: string; toAgentSessionId: string; cliTarget: { kind: string } | null }) => {
                log(['confirm-move', move.cwd, move.fromAgentSessionId, move.toAgentSessionId, move.cliTarget?.kind ?? null]);
                if (facts.moves === 'throws') throw new Error('The transcript cannot be read');
                return facts.moves!.includes(move.toAgentSessionId);
              },
            } : {}),
          },
        },
      } : {}),
      ...(facts.forgets ? { onWorktreeRemoved: (path: string, place?: { kind: string; distro: string }) => fake.later(place ? 'forget-in-place' : 'forget-worktree', name, path, placeName(place)) } : {}),
      ...(facts.sweeps ? { sweepRemovedFolderTrust: () => fake.later('sweep-trust', name) } : {}),
    };
  };
  const agentNames = () => (fake.quiet('agent-names') ?? []) as string[];
  Object.assign(agentRegistry, {
    get: agentOf, list: agentNames,
    getBySessionType: (sessionType: string) => agentNames().map(agentOf).find((agent) => agent?.sessionType === sessionType),
  });
  Object.assign(popOutWindowManager, { closeForTask: ({ projectId, taskId }: { projectId: string; taskId: string }) => fake.ask('close-pop-outs', projectId, taskId) ?? 0 });

  class Manager {
    constructor(readonly path: string) { fake.quiet('manager'); }

    async withLock(job: () => Promise<unknown>, options: { label: string; priority?: number }) {
      await fake.later('lock', this.path, options.label, options.priority === 10);
      try {
        return await job();
      } finally {
        log(['unlock']);
      }
    }

    async removeWorktree(path: string, options: WorktreeRemovalOptions) {
      return (await fake.later('remove-worktree', path, options.owner, options.removalProfile, options.caller, options.reapLeftRunning, options.stayedForMs ?? null)) ?? true;
    }

    async moveWorktreeAside(path: string, options: WorktreeRemovalOptions) { return (await fake.later('move-aside', path, options.owner)) ?? false; }

    async pruneWorktrees() { await fake.later('prune', this.path); }

    async removeBranch(branch: string) { await fake.later('remove-branch', branch); }
  }
  const restore = replace({
    WorktreeManager: Manager,
    prepareWorktreeForRemoval: async (path: string, profile: string) => { await fake.later('prepare', path, profile); },
    waitForWorktreeCreation: async (path: string) => { await fake.later('wait-creation', path); },
    scheduleRemovedWorktreeDeletion: (path: string) => { fake.ask('schedule-deletion', path); },
    readWorktreeHead: async (path: string) => (await fake.later('head', path)) ?? { branch: null, sha: null },
    remoteWorktreeBackendFor: () => (fake.quiet('on-host') ? { worktreeOwnership: (path: string, owner: object) => fake.later('ownership', path, owner) } : null),
    waitForChurnRead: async (path: string) => { await fake.later('wait-churn', path); },
    stopBackgroundSessionOnAccount: (adapter: { name: string }, stop: { agentSessionId: string; cliPath: string }, accountId?: string | null) =>
      fake.later('stop-background', adapter.name, stop.agentSessionId, stop.cliPath, accountId ?? null),
    stopBeforeReap: async (_context: unknown, projectPath: string | null, tasks: Ended[], signal?: AbortSignal) => {
      await fake.later('stop-script', projectPath, tasks.map((task) => [task.id, task.worktree_path, task.title ?? null]), signal !== undefined);
    },
    endDesignAgentFor: async (_context: unknown, projectId: string | null, taskId: string) => { await fake.later('end-design-agent', projectId ?? null, taskId); },
    discardAnnotationDraft: (projectPath: string, owner: string, { retire }: { retire: boolean }) => fake.later('discard-draft', projectPath, owner, retire),
    destroyLanesForTask: (taskId: string) => fake.ask('destroy-lanes', taskId) ?? 0,
    forgetDesignBrowser: (taskId: string) => fake.ask('forget-design-browser', taskId) ?? 0,
    forgetAgentControl: (projectId: string | null, taskId: string) => { fake.ask('forget-agent-control', projectId, taskId); },
    // A recording of its own has which folders stay, and that one it cannot remove stops nothing.
    removeSessionFolders: async (input: { projectPath: string; sessionIds: string[]; sessionManager: { listSessions: () => Session[] } }) => {
      const live = input.sessionManager.listSessions().map((one) => one.id);
      await Promise.all(input.sessionIds.filter((id) => !live.includes(id)).map((id) => fake.later('remove-folder', `${input.projectPath}/.kangentic/sessions/${id}`).catch(() => null)));
    },
    // The original reads the events with a stream, which the recorder has none of.
    readSessionStarts: async (hook: Parameters<typeof sessionStartOfLine>[0], file: string) =>
      (hook.parseSessionStart && fs.existsSync(file) ? String(fs.readFileSync(file, 'utf8')).split('\n').flatMap((line) => sessionStartOfLine(hook, line) ?? []) : []),
    isWslDistroRunning: async (distro: string) => (await fake.later('distro-running', distro)) ?? true,
    resolveWslDistroFacts: async (distro: string) => { await fake.later('distro-facts', distro); return { distro }; },
    withTaskLock: async (taskId: string, job: () => Promise<unknown>) => {
      await fake.later('lock-task', taskId);
      try {
        return await job();
      } finally {
        log(['unlock-task', taskId]);
      }
    },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    removeTaskArtifacts: (projectPath: string | null, taskId: string) => fake.later('remove-artifacts', projectPath, taskId),
    wakeWorkflowEngine: () => { fake.ask('wake-workflows'); },
    notifyWorkflowOfTask: (task: Task | undefined, projectId: string | null) => { fake.ask('tell-workflow', task?.id ?? null, projectId); },
  }, () => ({
    WorktreeManager, prepareWorktreeForRemoval, waitForWorktreeCreation, scheduleRemovedWorktreeDeletion, readWorktreeHead, remoteWorktreeBackendFor, waitForChurnRead, stopBackgroundSessionOnAccount,
    stopBeforeReap, endDesignAgentFor, discardAnnotationDraft, destroyLanesForTask, forgetDesignBrowser, forgetAgentControl, removeSessionFolders, readSessionStarts, isWslDistroRunning, resolveWslDistroFacts, withTaskLock,
    isShuttingDown, removeTaskArtifacts, wakeWorkflowEngine, notifyWorkflowOfTask,
  }));

  const db = projectDbs.get('p');
  const tasks = db ? new TaskRepository(db) : null;
  const started = tasks?.getById(TASK);
  const verdict = (reaped: { tasksLeftRunningInWorktree: ReadonlySet<string> }) => [...reaped.tasksLeftRunningInWorktree].sort();
  interface Options { signal?: boolean; keepShellPanes?: boolean }
  const told = ({ signal, keepShellPanes }: Options = {}) => ({ keepShellPanes, signal: signal ? new AbortController().signal : undefined });
  const sweep = (path: string) => cleanup.leftoverSweepOptions(context, path);
  return {
    end: () => {
      restore();
      for (const name of ['get', 'list', 'getBySessionType']) Reflect.deleteProperty(agentRegistry, name);
      Reflect.deleteProperty(popOutWindowManager, 'closeForTask');
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (statement: string) => { db!.exec(statement); },
    close: () => { closeDatabase('p'); },
    look: () => [
      db!.prepare('SELECT id, session_id, worktree_path, worktree_folder, branch_name, resolved_base_branch, head_sha, worktree_skip_reason FROM tasks ORDER BY id').all(),
      db!.prepare('SELECT id FROM sessions ORDER BY id').all(), db!.prepare('SELECT id FROM task_attachments').all(),
    ],
    reap: async (projectPath: string | null, ended: Ended[], { heard, signal, hold, ...options }: ReapOptions) => verdict(await cleanup.reapTaskLeftovers(context, projectPath, ended, {
      ...options, signal: signal ? new AbortController().signal : undefined, onIncomplete: heard ? () => { log(['incomplete']); } : undefined, reportHold: hold ? {} as never : undefined,
    })),
    late: (entries: Entry[]) => { onLate!(entries); },
    'not-finished': () => { onIncomplete!(); },
    session: async (changes: Partial<Task>, projectId: string | null, path: string | null, options?: Options) =>
      verdict(await cleanup.cleanupTaskSession(context, { ...started!, ...changes }, tasks!, projectId, path, told(options))),
    resources: (changes: Partial<Task>, projectId: string | null, path: string | null, options?: Options) =>
      cleanup.cleanupTaskResources(context, { ...started!, ...changes }, tasks!, projectId, path, told(options)),
    worktree: (changes: Partial<Task>, path: string | null, options?: { caller?: DoneRetryCaller; reapLeftRunning?: boolean; stayedForMs?: number }) =>
      cleanup.deleteTaskWorktree(context, { ...started!, ...changes }, tasks!, path, options),
    retry: (path: string | null, taskId: string, options: { caller: DoneRetryCaller; reapLeftRunning?: boolean; stayedForMs?: number }) => cleanup.retryDoneWorktreeRemoval(context, path, taskId, options),
    schedule: (path: string | null, taskId: string, steps: number[] | null, reapLeftRunning: boolean) => { cleanup.scheduleDoneWorktreeRemovalRetry(context, path, taskId, steps ?? undefined, { reapLeftRunning }); },
    'sweep-enabled': (path: string) => sweep(path).stoppingEnabled(),
    'sweep-distros': (path: string, taskIds: string[]) => sweep(path).wslDistrosOf(taskIds),
    'sweep-report': (path: string, entries: Entry[], titles: Record<string, string>) => { sweep(path).onReport(entries, new Map(Object.entries(titles)), true); },
    'sweep-keep': (path: string, entries: Entry[]) => { sweep(path).onKept(entries); },
    removed: (path: string, knowsClis: boolean) => cleanup.notifyAdaptersWorktreeRemoved(path, knowsClis ? (projectPath) => (fake.ask('cli-paths-of', projectPath) ?? null) as never : undefined),
    'sweep-trust': () => cleanup.sweepAdaptersRemovedFolderTrust(),
    delete: (projectId: string | null, path: string | null, taskId: string, onlyIf: boolean | null) =>
      deleteTaskWithCleanup(context, projectId, path, taskId, onlyIf === null ? undefined : (task) => { log(['only-if', task.id]); return onlyIf; }),
    drain: (taskIds: string[]) => { drainAutoNameAskedIds(context, taskIds); },
  };
}

const now = (name: string, answer: unknown): Call => ['now', name, answer];
const by = (answers: Record<string, unknown>) => ({ $by: answers });
const throws = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value?: unknown) => ({ $after: milliseconds, ...(value === undefined ? {} : { $value: value }) });

const HOME = '/app/.kangentic/worktrees/12';
const board = (values: Record<string, unknown> = {}) => [
  taskRow(TASK, { display_id: 12, title: 'Fix it', swimlane_id: DONE, worktree_path: HOME, worktree_folder: '12', branch_name: 'fix-it', resolved_base_branch: 'trunk', worktree_skip_reason: 'disabled', ...values }),
];
const PROJECTS = [{ id: 'p', path: '/app' }, { id: 'closed', path: '/closed' }, { id: 'nowhere', path: '/nowhere' }];
/** A world with one project, whose board has one finished task. */
const given = (answers: Record<string, unknown> = {}, values: Record<string, unknown> = {}, more: Partial<CleanupWorld> = {}): CleanupWorld => ({
  open: { id: 'p', path: '/app' }, projects: PROJECTS, sql: { p: board(values) }, answers, ...more,
});
const look: Call = ['look'];
const left = (pid: number, changes: Partial<Entry> = {}): Entry => ({ taskId: TASK, pid, startKey: `at-${pid}`, label: 'node (vite)', outcome: 'kept', reason: 'window', because: null, place: 'worktree', ...changes });
const keep = "CREATE TRIGGER keep BEFORE UPDATE ON tasks BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END";

const ended = (id: string, worktree: string | null = null, title?: string): Ended => ({ id, worktree_path: worktree, ...(title === undefined ? {} : { title }) });
const reap = (options: Partial<ReapOptions> = {}, tasks: Ended[] = [ended(TASK, HOME, 'Fix it')], path: string | null = '/app'): Call => ['reap', path, tasks, { caller: 'done_move', ...options }];
const stoppedOne = left(1, { outcome: 'stopped', reason: null });
const REAPS: Array<[CleanupWorld, Call[]]> = [
  [given({ reap: [left(1), stoppedOne, left(2, { taskId: 'b' }), left(3, { taskId: 'c', place: 'project' })] }), [
    reap({}, []), reap({ heard: true }, [ended(TASK, HOME, 'Fix it'), ended('b', '/app/.kangentic/worktrees/13', ''), ended('c')]), ['tick', 399], ['tick', 1],
    reap({ skipStopScript: true, wslDistros: ['Ubuntu'], hold: true, caller: 'command_terminal' }, [ended('terminal')], null), reap({ signal: true, caller: 'mcp_delete' }), ['tick', 400],
  ]],
  [given({ stopping: false, reap: [left(1)] }), [reap(), ['tick', 400]]],
  [given({ reap: throws('The host is gone') }), [reap({ heard: true }), ['not-finished'], reap()]],
  [given({ reap: after(500, [left(1)]) }), [reap({ heard: true }), ['not-finished'], ['not-finished'], now('reap', [left(2)]), reap(), ['tick', 499], ['tick', 1], ['tick', 400]]],
  [given({ 'stop-script': after(100) }), [reap(), ['tick', 100]]],
  // What it finds later.
  [given({ 'lock-task': by({ [TASK]: after(5), b: after(10) }), 'move-aside': true }), [
    reap(), ['late', [stoppedOne, left(2, { outcome: 'stopped', reason: null, taskId: 'b' }), left(3, { outcome: 'stopped', reason: null }), left(4, { taskId: 'c' })]], ['tick', 5], ['tick', 5], ['tick', 390], look,
  ]],
  [given(), [reap({}, undefined, null), ['late', [stoppedOne]], ['tick', 400]]],
  // The sweep at a project's open.
  [given(), [['sweep-enabled', '/app'], ['sweep-report', '/app', [left(1), left(2, { taskId: 'b' })], { [TASK]: 'Fix it' }], ['tick', 400], ['sweep-distros', '/app', [TASK]], now('stopping', false), ['sweep-enabled', '/app'], ['sweep-report', '/app', [left(1)], {}], ['tick', 400]]],
];

const [ONE, TWO, THREE, FOUR] = [1, 2, 3, 4].map((count) => `${String(count).repeat(8)}-0000-4000-8000-000000000000`);
const starts = (...ids: string[]) => ids.map((id) => `${JSON.stringify({ ts: 1, type: 'session_start', hookContext: JSON.stringify({ agentSessionId: id, movesConversation: true, inBackgroundSession: true }) })}\n`).join('');
const events = (records: Record<string, string>) => Object.fromEntries(Object.entries(records).map(([id, text]) => [`/app/.kangentic/sessions/${id}/events.jsonl`, text]));
const record = (count: number, values: Record<string, unknown> = {}, taskId = TASK) => sessionRow(`record-${count}`, taskId, { started_at: `2026-12-01T00:00:0${9 - count}.000Z`, status: 'suspended', cwd: HOME, ...values });
const claude: AgentFacts = { sessionType: 'claude_agent', stops: true, starts: true, moves: [TWO, FOUR] };
const agents = by({ claude, codex: { sessionType: 'codex_agent', starts: true }, kimi: { sessionType: 'kimi_agent', stops: true }, grok: { sessionType: 'grok_agent', stops: true, starts: true } });
const known = { agents, 'agent-names': ['codex', 'claude', 'kimi', 'grok'], detect: { found: true, path: '/bin/claude' }, 'stop-background': true };
const withRecords = (answers: Record<string, unknown>, rows: string[], files: Record<string, string>, more: Partial<CleanupWorld> = {}): CleanupWorld => ({ ...given({ ...known, ...answers }), sql: { p: [...board(), ...rows] }, files: events(files), ...more });
const WSL = JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', linuxCliPath: '/usr/bin/claude' });
const HOST = JSON.stringify({ kind: 'ssh', hostId: 'host', home: '/home/dev', shellName: 'bash', localHome: '', roots: [] });
const BACKGROUND: Array<[CleanupWorld, Call[]]> = [
  // Only the three newest records of a task count, and a session is stopped once.
  [withRecords({}, [record(1, { agent_session_id: ONE, account_id: 'work' }), record(2, { agent_session_id: ONE }), record(3, { agent_session_id: THREE, cli_target: WSL }), record(4, { agent_session_id: FOUR })],
    { 'record-1': starts(ONE), 'record-2': starts(ONE), 'record-3': starts(TWO, ONE), 'record-4': starts(FOUR) }), [reap(), reap({}, undefined, null), reap({}, undefined, '/closed'), reap({}, undefined, '/unknown'), reap({}, undefined, '/nowhere'), reap({}, undefined, '')]],
  [withRecords({}, [taskRow('b', { display_id: 13 }), record(1, { agent_session_id: ONE }), record(2, { agent_session_id: TWO }, 'b')], { 'record-1': starts(ONE), 'record-2': starts(TWO) }), [reap({}, [ended('b'), ended(TASK)])]],
  [withRecords({ 'cli-paths': { claude: '/chosen/claude' } }, [record(1, { agent_session_id: ONE })], { 'record-1': starts(ONE) }), [
    reap(), now('detect', { found: false, path: '/bin/claude' }), reap(), now('detect', { found: true, path: null }), reap(), now('detect', throws('No CLI')), reap(),
    now('detect', { found: true, path: '/bin/claude' }), now('stop-background', throws('The stop failed')), reap(), now('agents', by({ claude: { ...claude, moves: 'throws' } })), reap(),
  ]],
  // Agents and records with nothing to stop.
  [withRecords({}, [record(1, { agent_session_id: null }), record(2, { agent_session_id: ONE, session_type: 'codex_agent' }), record(3, { agent_session_id: ONE, session_type: 'kimi_agent' })],
    { 'record-1': starts(ONE), 'record-2': starts(ONE), 'record-3': starts(ONE) }), [reap()]],
  [withRecords({}, [record(1, { agent_session_id: ONE, session_type: 'gone_agent' }), record(2, { agent_session_id: '' }), record(3, { agent_session_id: ONE, session_type: 'grok_agent' })],
    { 'record-1': starts(ONE), 'record-2': starts(ONE), 'record-3': starts(TWO) }), [reap()]],
  [withRecords({ agents: by({ claude: { ...claude, moves: 'throws' } }) }, [record(1, { agent_session_id: ONE })], { 'record-1': starts(TWO) }), [reap()]],
  // Two at a time, and no longer than 20 seconds.
  [withRecords({ 'stop-background': by({ claude: { $each: [after(15_000), after(25_000), after(15_000)] } }) }, [record(1, { agent_session_id: ONE }), record(2, { agent_session_id: TWO }), record(3, { agent_session_id: THREE })],
    { 'record-1': starts(ONE), 'record-2': starts(TWO), 'record-3': starts(THREE) }), [reap(), ['tick', 14_999], ['tick', 1], ['tick', 4_999], ['tick', 1], ['tick', 20_000]]],
  [withRecords({ 'stop-background': after(30_000) }, [record(1, { agent_session_id: ONE }), record(2, { agent_session_id: TWO }), record(3, { agent_session_id: THREE })],
    { 'record-1': starts(ONE), 'record-2': starts(TWO), 'record-3': starts(THREE) }), [reap(), ['tick', 19_999], ['tick', 1], ['tick', 10_000], ['tick', 30_000]]],
];

const rows = [record(1), record(2), record(3)];
const withSessions = (answers: Record<string, unknown> = {}, more: Partial<CleanupWorld> = {}): CleanupWorld => ({ ...given(answers, {}, more), sql: { p: [...board({ session_id: 'record-1' }), ...rows] } });
const end = (changes: Partial<Task> = {}, projectId: string | null = 'p', path: string | null = '/app', options?: object): Call => ['session', changes, projectId, path, ...(options ? [options] : [])];
const SESSIONS: Array<[CleanupWorld, Call[]]> = [
  [withSessions({ reap: [left(1)], 'close-pop-outs': 1 }), [end({}, 'p', '/app', { signal: true, keepShellPanes: true }), look, ['tick', 400]]],
  [withSessions({ sessions: [session('record-2')] }), [end({}, null, null), look]],
  [withSessions({}, { open: { id: null, path: null } }), [end({}, null, null), look, end({}, 'p', null), look]],
  [withSessions({}, { open: { id: '', path: '' } }), [end({}, null, null), look]],
  [withSessions(), [end({}, '', ''), look]],
  [withSessions({ kill: throws('Gone') }), [end(), look]],
  [withSessions({ 'await-exit': throws('Gone') }), [end(), look]],
  [withSessions({ remove: throws('Gone') }), [end(), look]],
  [withSessions({ 'await-exit': after(1500), 'remove-terminals': after(100) }), [end(), ['tick', 1500], ['tick', 100], look]],
  [withSessions(), [end({ session_id: null }), look]],
  [withSessions(), [end({ id: 'gone' }), look]],
  [withSessions({ 'end-design-agent': throws('It will not end') }), [end(), look]],
  [withSessions({ 'remove-folder': throws('The folder is held') }), [end(), look]],
  [withSessions(), [['sql', keep], end(), look]],
  [withSessions(), [end({}, 'nowhere'), look]],
];

const clean = (changes: Partial<Task> = {}, projectId: string | null = 'p', path: string | null = '/app', options?: object): Call => ['resources', changes, projectId, path, ...(options ? [options] : [])];
const head = { branch: 'fix-it', sha: 'c0ffee' };
const RESOURCES: Array<[CleanupWorld, Call[]]> = [
  [given({ head }), [clean({}, 'p', '/app', { signal: true, keepShellPanes: true }), look]],
  [given({ head: { branch: null, sha: null }, 'auto-cleanup': false }), [clean({}, null, null), look]],
  [given({ head: { branch: null, sha: '' } }), [clean({ branch_name: null }), look]],
  [given({ head, 'remove-worktree': false }), [clean(), look]],
  [given({ head, 'remove-worktree': throws('The folder is held') }), [clean(), look]],
  [given({ head, prune: throws('No repository') }), [clean(), look]],
  [given({ head, lock: throws('The queue was cleared') }), [clean(), look]],
  [given({ head, manager: throws('No folder') }), [clean(), look]],
  [given({ head, 'discard-draft': throws('The draft is held') }), [clean(), look]],
  [given({ head, reap: [left(1)] }), [clean()]],
  [given({ head, reap: [left(1, { place: 'project' }), left(2, { taskId: 'b' })] }), [clean()]],
  [given({ head }), [clean({ worktree_path: null }), look]],
  [given({ head }), [clean({ worktree_path: '' }), look]],
  [given({ head }, {}, { open: { id: null, path: null } }), [clean({}, 'p', null), look]],
  [given({ head }), [clean({ id: 'gone' }), look]],
  [given({ head, 'remove-branch': after(10) }), [clean(), ['sql', 'DELETE FROM tasks'], ['tick', 10], look]],
  [given({ 'end-design-agent': throws('It will not end') }), [clean()]],
  // Its project is on another computer.
  ...['ours', 'not-ours', 'gone', throws('The host does not answer')].map((ownership): [CleanupWorld, Call[]] => [given({ head, 'on-host': true, ownership }), [clean(), look]]),
  [given({ head, 'on-host': true, ownership: 'ours', 'remove-worktree': false }), [clean(), look]],
  [given({ 'on-host': true }, { worktree_path: null }), [clean(), look]],
  [given({ 'on-host': true }), [clean({ id: 'gone', worktree_path: null }), look]],
];

const away = (changes: Partial<Task> = {}, options?: object, path: string | null = '/app'): Call => ['worktree', changes, path, ...(options ? [options] : [])];
const WORKTREES: Array<[CleanupWorld, Call[]]> = [
  [given({ head, 'move-aside': true }), [away(), look]],
  [given({ head }), [away({}, undefined, null), look]],
  [given({ head: { branch: 'renamed', sha: null } }), [away({}, { caller: 'done_retry_final', reapLeftRunning: true, stayedForMs: 0 }), look]],
  [given({ head: { branch: 'renamed', sha: 'c0ffee' }, 'remove-worktree': false }), [away({}, { caller: 'done_retry_stop', stayedForMs: 70_000 }), look]],
  [given({ head: { branch: 'renamed', sha: 'c0ffee' } }), [away({ id: 'gone' }), look]],
  [given({ head: { branch: 'renamed' }, 'move-aside': true }), [['sql', keep], away()]],
  [given({ head, 'move-aside': true }), [['sql', keep], away()]],
  ...['manager', 'lock', 'move-aside', 'remove-worktree'].map((name): [CleanupWorld, Call[]] => [given({ head, [name]: throws('It is held') }), [away(), look]]),
  [given({ head }), [away({ worktree_path: null }), away({ worktree_path: '' }), away({}, undefined, '')]],
  [given({ head }, {}, { open: { id: null, path: null } }), [away({}, undefined, null)]],
  ...['ours', 'not-ours', throws('The host does not answer')].map((ownership): [CleanupWorld, Call[]] => [given({ head, 'on-host': true, ownership, 'move-aside': true }), [away(), look]]),
  // Nothing is checked out by name, so the card keeps the name it has.
  [given({ head: { branch: null, sha: 'c0ffee' }, 'move-aside': true }), [away(), look]],
];

const retry = (options: object = {}, taskId = TASK, path: string | null = '/app'): Call => ['retry', path, taskId, { caller: 'done_retry_recheck', ...options }];
const schedule = (steps: number[] | null = null, reapLeftRunning = false, path: string | null = '/app'): Call => ['schedule', path, TASK, steps, reapLeftRunning];
const waits: Call[] = [['tick', 9_999], ['tick', 1], ['tick', 50_000], ['tick', 240_000], ['tick', 1_500_000], ['tick', 3_600_000]];
const RETRIES: Array<[CleanupWorld, Call[]]> = [
  [given({ 'move-aside': true }), [retry(), look, retry()]],
  [given({ 'remove-worktree': false }), [retry({ reapLeftRunning: true, stayedForMs: 5 }), retry({}, 'gone'), retry({}, TASK, null), retry({}, TASK, ''), retry({}, TASK, '/closed'), retry({}, TASK, '/unknown'), retry({}, TASK, '/nowhere')]],
  [given({}, { swimlane_id: EXECUTING }), [retry()]],
  [given({}, { worktree_path: '' }), [retry()]],
  [given(), [['sql', "DELETE FROM tasks; DELETE FROM swimlanes WHERE role = 'done'"], retry()]],
  [given({ 'move-aside': true }), [['sql', keep], retry()]],
  [given({ 'move-aside': true, 'lock-task': after(10) }), [retry(), ['close'], ['tick', 10]]],
  // A program that was left in the worktree, and may be gone since.
  [given({ 'remove-worktree': false, reap: [left(1), left(2)] }), [reap(), retry(), now('check-processes', [false, null]), retry(), now('check-processes', [false, true]), retry(), retry({ reapLeftRunning: true })]],
  [given({ 'remove-worktree': false, 'check-processes': [true] }), [['sweep-keep', '/app', [left(1), stoppedOne, left(2, { place: 'project' })]], retry(), retry({}, 'b')]],
  // The tries after a move to Done.
  [given({ 'remove-worktree': false }), [schedule(null, true), ...waits, schedule()]],
  [given({ 'remove-worktree': { $each: [false, true] } }), [schedule(), ...waits.slice(0, 4), look]],
  [given({ 'remove-worktree': false }), [schedule(), ['tick', 10_000], ['sql', `UPDATE tasks SET swimlane_id = '${EXECUTING}'`], ['tick', 50_000], ['sql', `UPDATE tasks SET swimlane_id = '${DONE}'`], ['tick', 3_600_000]]],
  [given({ 'remove-worktree': false }), [schedule(), ['tick', 5_000], schedule([10_000]), ['tick', 5_000], ['tick', 5_000], ['tick', 3_600_000]]],
  [given({ 'remove-worktree': { $each: [after(1_000, false), false] } }), [schedule(), ['tick', 10_000], schedule([100, 200]), ['tick', 100], ['tick', 100], ['tick', 800], ['tick', 3_600_000]]],
  // The next try is due 1 ms after the slow one ends. A timer that is overdue runs 1 ms later in Node, and at once in its stand-in.
  [given({ 'remove-worktree': { $each: [after(1_000, false), false] } }), [schedule([100, 1_101, 5_000]), ['tick', 100], ['tick', 1_000], ['tick', 1], ['tick', 3_899]]],
  [given({ 'shutting-down': true }), [schedule(), ...waits.slice(0, 3)]],
  [given(), [schedule([]), schedule(null, false, null), schedule(null, false, ''), ['tick', 3_600_000]]],
];

const forgetful = by({ claude: { forgets: true, sweeps: true, wsl: true }, codex: {}, kimi: { forgets: true, sweeps: true }, grok: { forgets: true, sweeps: true, wsl: true } });
const names = { 'agent-names': ['codex', 'claude', 'kimi', 'grok'], agents: forgetful };
const removed = (path: string, knowsClis = true): Call => ['removed', path, knowsClis];
const REMOVED: Array<[CleanupWorld, Call[]]> = [
  [given({ ...names, 'forget-worktree': by({ claude: throws('The file is locked') }), 'cli-paths-of': { claude: 'wsl://Ubuntu/usr/bin/claude' } }), [removed(HOME), removed(HOME, false)]],
  [given({ ...names, 'sweep-trust': by({ claude: 2, kimi: throws('The file is locked'), grok: 0 }) }), [['sweep-trust'], now('sweep-trust', 3), ['sweep-trust'], now('agent-names', []), ['sweep-trust']]],
];
const WINDOWS_HOME = 'C:\\app\\.kangentic\\worktrees\\12';
const IN_WSL = '\\\\wsl.localhost\\Ubuntu\\usr\\bin\\claude';
const IN_WINDOWS: Array<[CleanupWorld, Call[]]> = [
  [given({ ...names, 'cli-paths-of': { claude: IN_WSL, kimi: IN_WSL, grok: 'C:\\bin\\grok.exe' } }), [
    removed(WINDOWS_HOME), removed(WINDOWS_HOME, false), removed('C:\\app\\elsewhere\\12'), removed('C:\\app\\.kangentic\\other\\12'), removed('C:\\app\\other\\worktrees\\12'),
    now('forget-in-place', throws('The file is locked')), removed(WINDOWS_HOME), now('distro-facts', throws('No answer')), removed(WINDOWS_HOME), now('distro-running', false), removed(WINDOWS_HOME), now('cli-paths-of', null), removed(WINDOWS_HOME),
  ]],
  // The distros that the tasks ran a CLI in.
  [{ ...given(), sql: { p: [...board(), taskRow('b', { display_id: 13 }), record(1, { cli_target: WSL }), record(2, { cli_target: HOST }), record(3, { cli_target: '{torn' }), record(4, { cli_target: WSL.replaceAll('Ubuntu', 'Debian') }, 'b'), record(5, { cli_target: WSL }, 'b'), record(6)] } }, [
    reap({ wslDistros: ['Ubuntu'] }, [ended(TASK), ended('b')]), ['sweep-distros', '/app', [TASK]], ['sweep-distros', '/app', ['b', TASK]], ['sweep-distros', '/app', []], ['sweep-distros', '', [TASK]],
    ['sweep-distros', '/closed', [TASK]], ['sweep-distros', '/unknown', [TASK]], ['sweep-distros', '/nowhere', [TASK]], reap({}, undefined, '/nowhere'),
  ]],
];

const attachment = row('task_attachments', { id: 'file', task_id: TASK, filename: 'a.png', file_path: '/app/.kangentic/tasks/12/attachments/a.png', media_type: 'image/png', size_bytes: 1, created_at: 't' });
const remove = (taskId = TASK, onlyIf: boolean | null = null, projectId: string | null = 'p', path: string | null = '/app'): Call => ['delete', projectId, path, taskId, onlyIf];
const DELETED: Array<[CleanupWorld, Call[]]> = [
  [{ ...given({ head, 'asked-ids': ['a', TASK, 'b'] }), sql: { p: [...board({ session_id: 'record-1' }), attachment, ...rows] } }, [remove(), look]],
  [given({ head, 'asked-ids': ['a'] }), [remove(TASK, true), look]],
  [given({ head }), [remove(TASK, false), look, remove(TASK, null, null, null), look]],
  [given({ 'asked-ids': ['gone'] }), [remove('gone'), remove('gone', false), look]],
  [given({ 'end-design-agent': throws('It will not end') }), [remove(), look]],
  // The folder is held, and stays. The card goes all the same.
  ...[false, throws('The folder is held')].map((answer): [CleanupWorld, Call[]] => [given({ head, 'remove-worktree': answer }), [remove(), look]]),
  [given({ head, 'lock-task': after(10) }), [remove(), ['sql', 'DELETE FROM tasks'], ['tick', 10], look]],
  [given({ head, 'lock-task': after(10) }), [remove(), ['close'], ['tick', 10]]],
  [given({ head }), [['sql', "CREATE TRIGGER stay BEFORE DELETE ON tasks BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END"], remove(), look]],
  [given({}, {}, { open: { id: null, path: null } }), [remove(TASK, null, null), remove(TASK, null, 'nowhere')]],
  [given({ 'asked-ids': ['a', 'b', 'a', 'c'] }), [['drain', []], ['drain', ['x']], ['drain', ['a', 'c']], now('asked-ids', []), ['drain', ['a']]]],
];

const onSystem = (platform: string, inputs: Array<[CleanupWorld, Call[]]>) => ({ ...scenarios(app, inputs), files: (world: CleanupWorld) => world.files ?? {}, platform });

export default {
  'cleanup-reaps': onSystem('linux', REAPS),
  'cleanup-background-stops': onSystem('linux', BACKGROUND),
  'cleanup-sessions': onSystem('linux', SESSIONS),
  'cleanup-resources': onSystem('linux', RESOURCES),
  'cleanup-worktrees': onSystem('linux', WORKTREES),
  'cleanup-retries': onSystem('linux', RETRIES),
  'cleanup-removed': onSystem('linux', REMOVED),
  'cleanup-windows': onSystem('win32', IN_WINDOWS),
  'task-deletions': onSystem('linux', DELETED),
};
