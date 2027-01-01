// The messages that make, change, delete and restore tasks, and those that change a task's branch. The rows, the refusals
// and the notices are the original's. The worktrees, git, the agents, workflows and what is cleaned up are made up.
import os from 'node:os';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { trackMilestone } from '../../../../../../src/main/analytics/usage';
import { reportAddedArtifactDomains } from '../../../../../../src/main/artifacts/artifact-domain-report';
import { removeTaskArtifacts } from '../../../../../../src/main/artifacts/local/local-artifact-service';
import { projectDbs } from '../../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { refResolvesLocally } from '../../../../../../src/main/git/base-branch';
import { classifyBaseRef } from '../../../../../../src/main/git/base-ref';
import { fetchIfStale } from '../../../../../../src/main/git/fetch-throttle';
import { gitAt } from '../../../../../../src/main/git/git-client';
import { WorktreeManager, writeWorktreeBaseBranch } from '../../../../../../src/main/git/worktree-manager';
import { clearHeldMessages } from '../../../../../../src/main/held-messages/held-messages';
import { registerTaskArchiveHandlers } from '../../../../../../src/main/ipc/handlers/task-archive';
import { carryUncommittedChanges, registerTaskBranchHandlers } from '../../../../../../src/main/ipc/handlers/task-branch';
import { registerTaskCrudHandlers } from '../../../../../../src/main/ipc/handlers/task-crud';
import { createTransitionEngine, spawnAgent } from '../../../../../../src/main/ipc/helpers/agent-spawn';
import { cleanupTaskResources, cleanupTaskSession } from '../../../../../../src/main/ipc/helpers/task-cleanup';
import { deleteTaskWithCleanup } from '../../../../../../src/main/ipc/helpers/task-delete';
import { ensureTaskBranchCheckout, ensureTaskWorktree, resolveEffectiveBaseBranch } from '../../../../../../src/main/ipc/helpers/task-git';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { readyIssueLinkServers } from '../../../../../../src/main/issue-links/issue-link-servers';
import { resolveIssueLink } from '../../../../../../src/main/issue-links/resolve-issue-link';
import { linkPR } from '../../../../../../src/main/pr/pr-linking';
import { reportPreflightFailure } from '../../../../../../src/main/pty/agent-launch-report';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { __resetSpawnProgressForTest } from '../../../../../../src/main/transition-engine/spawn-progress';
import { notifyWorkflowOfTask } from '../../../../../../src/main/workflows/workflow-changed';
import { checkWorkflowMove, isReopenMove, taskHoldRefusal } from '../../../../../../src/main/workflows/workflow-lock-check';
import { pauseForReopen, undoReopen } from '../../../../../../src/main/workflows/workflow-reopen';
import { wakeWorkflowEngine } from '../../../../../../src/main/workflows/workflow-wake';
import type { Swimlane, Task, TaskArtifact } from '../../../../../../src/shared/types';
import { closeDatabase, contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { DONE, EXECUTING, id, PLANNING, row, session as sessionRow, task, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { Messages, type Page } from '../../../task-handlers/fixtures/record/messages';
import { live } from './small';

interface TaskWorld extends World {
  files?: Record<string, string>;
  folders?: string[];
  temp?: string;
}

interface Told { onProgress?: (phase: string) => void; projectId?: string | null }

/** What a worktree's start learns about the task, and what it writes. */
interface Learned { task?: Partial<Task>; sql?: string }

const MAIN: Page = { id: 1 };

function app(world: TaskWorld, log: Log): Methods {
  const fake = new Fake(world, log);
  openDatabases(world);
  __resetSpawnProgressForTest();
  const slashed = (path: string) => path.replaceAll('\\', '/');
  const files = new Map(Object.entries(world.files ?? {}).map(([path, text]) => [slashed(path), Buffer.from(text)]));
  const memory = globalThis as { portRecordFiles?: unknown };
  const filesBefore = memory.portRecordFiles;
  memory.portRecordFiles = { files, folders: new Set((world.folders ?? []).map(slashed)) };
  const { tmpdir } = os;
  os.tmpdir = () => world.temp ?? '/tmp';

  const locked = async (path: string, job: () => Promise<unknown>, { label }: { label: string }) => {
    await fake.later('lock-git', path, label);
    try {
      return await job();
    } finally {
      log(['unlock-git']);
    }
  };
  class Manager {
    constructor(readonly path: string) {}

    static withGitLock = locked;

    withLock(job: () => Promise<unknown>, options: { label: string }) { return locked(this.path, job, options); }

    async renameBranch(taskId: string, branch: string, title: string) { return (await fake.later('rename', taskId, branch, title)) ?? null; }
  }
  const restore = replace({
    WorktreeManager: Manager,
    withTaskLock: async (taskId: string, job: () => Promise<unknown>) => {
      await fake.later('lock-task', taskId);
      try {
        return await job();
      } finally {
        log(['unlock-task', taskId]);
      }
    },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    ensureTaskWorktree: async (_context: unknown, task: Task, _tasks: unknown, path: string | null, told: Told) => {
      const making = fake.later('worktree', task.id, task.base_branch, task.worktree_skip_reason, path, told.projectId);
      told.onProgress?.('creating-worktree');
      const { task: learned = {}, sql } = ((await making) ?? {}) as Learned;
      Object.assign(task, learned);
      if (sql) projectDbs.get('p')!.exec(sql);
    },
    ensureTaskBranchCheckout: async (_context: unknown, task: Task, path: string | null, told: Told) => {
      const checking = fake.later('checkout', task.id, task.worktree_path, path, told.projectId);
      told.onProgress?.('checking-out');
      await checking;
    },
    createTransitionEngine: () => ({}),
    spawnAgent: async (start: { task: Task; fromSwimlaneId: string; toLane: Swimlane; projectId: string; projectPath: string; skipPromptTemplate?: boolean; suppressAutoCommand?: boolean }) => {
      // A start locks the agent it took on the task before it fails.
      const locked = fake.quiet('locks-agent') as string | null;
      if (locked) {
        start.task.agent_override = locked;
        projectDbs.get('p')!.prepare('UPDATE tasks SET agent_override = ? WHERE id = ?').run(locked, start.task.id);
      }
      await fake.later('start', start.task.id, start.task.worktree_path, start.fromSwimlaneId, start.toLane.id, start.toLane.model_override, start.projectId, start.projectPath, start.skipPromptTemplate ?? false, start.suppressAutoCommand ?? false);
    },
    resolveEffectiveBaseBranch: (_context: unknown, task: Task, path: string) => fake.ask('effective-base', task.id, path) ?? 'main',
    cleanupTaskResources: async (_context: unknown, task: Task, _tasks: unknown, projectId: string | null, path: string | null) => { await fake.later('clean-up', task.id, projectId, path); },
    cleanupTaskSession: async (_context: unknown, task: Task, _tasks: unknown, projectId: string | null, path: string | null) => { await fake.later('end-session', task.id, projectId, path); },
    deleteTaskWithCleanup: async (_context: unknown, projectId: string | null, path: string | null, taskId: string) => { await fake.later('delete', taskId, projectId, path); },
    removeTaskArtifacts: (path: string | null, taskId: string) => fake.later('remove-artifacts', path, taskId),
    trackEvent: (name: string, props: object) => { fake.ask('track', name, props); },
    trackMilestone: (step: string) => { fake.ask('milestone', step); },
    reportPreflightFailure: ({ cause, error, agent, startPath, alreadyCounted }: { cause: string; error: Error; agent?: string | null; startPath: string; alreadyCounted?: boolean }) => {
      log(['preflight', cause, error.message, agent ?? null, startPath, alreadyCounted ?? false]);
    },
    linkPR: (_context: unknown, asked: { taskId: string; projectId: string | null }) => fake.later('link-pr', asked.taskId, asked.projectId),
    reportAddedArtifactDomains: (before: TaskArtifact[], after: TaskArtifact[], source: string) => { log(['artifact-domains', before.map(({ url }) => url), after.map(({ url }) => url), source]); },
    readyIssueLinkServers: async () => ({ gitlab: new Set((await fake.later('issue-servers')) as string[] ?? []) }),
    resolveIssueLink: (text: string, path: string | null, _dependencies: object, task: { ownPullRequestUrl?: string | null }) => fake.later('resolve-issue', text, path, task.ownPullRequestUrl ?? null),
    wakeWorkflowEngine: () => { fake.ask('wake-workflows'); },
    notifyWorkflowOfTask: (task: Task | undefined, projectId: string | null) => { fake.ask('tell-workflow', task?.id ?? null, projectId); },
    taskHoldRefusal: (task: Task, projectId: string) => fake.ask('hold', task.id, projectId) ?? null,
    checkWorkflowMove: (_context: unknown, move: { projectId: string; task: Task; toSwimlaneId: string; origin: string; moverIsTaskAgent: boolean }) =>
      fake.ask('check-move', move.task.id, move.projectId, move.toSwimlaneId, move.origin, move.moverIsTaskAgent) ?? null,
    isReopenMove: (projectId: string, task: Task, toSwimlaneId: string) => fake.ask('reopens', task.id, projectId, toSwimlaneId) ?? false,
    pauseForReopen: async (_context: unknown, projectId: string, tasks: Task[]) => (await fake.later('pause-for-reopen', projectId, tasks.map((task) => task.id))) ?? [],
    undoReopen: async (_context: unknown, projectId: string, records: Array<{ workflowId: string }>) => { await fake.later('undo-reopen', projectId, records.map((record) => record.workflowId)); },
    clearHeldMessages: (projectId: string, taskId: string) => { fake.ask('clear-held', projectId, taskId); },
    gitAt: (directory: string) => {
      const refusal = fake.quiet('no-folder', directory) as string | null;
      if (refusal) throw new Error(refusal);
      return {
        directory,
        status: async () => (await fake.later('git-status', directory)) ?? { files: [], not_added: [] },
        diff: async (args: string[]) => (await fake.later('git-diff', directory, args.join(' '))) ?? '',
        raw: async (args: string[]) => (await fake.later('git', args.join(' '), directory)) ?? '',
        revparse: async (args: string[]) => (await fake.later('git-revparse', args.join(' '), directory)) ?? '',
      };
    },
    writeWorktreeBaseBranch: async (git: { directory: string }, base: string) => { await fake.later('write-base', git.directory, base); },
    classifyBaseRef: async (path: string, base: string) => (await fake.later('classify', path, base)) ?? { kind: 'unresolved' },
    fetchIfStale: async (_git: unknown, path: string, branch: string, told: { onOutcome?: (outcome: unknown) => void }) => {
      const { start = `origin/${branch}`, outcome = { kind: 'fetched' } } = ((await fake.later('fetch', path, branch)) ?? {}) as { start?: string; outcome?: unknown };
      told.onOutcome?.(outcome);
      return start;
    },
    refResolvesLocally: async (path: string, reference: string) => (await fake.later('resolves', path, reference)) ?? true,
  }, () => ({
    WorktreeManager, withTaskLock, isShuttingDown, ensureTaskWorktree, ensureTaskBranchCheckout, createTransitionEngine, spawnAgent, resolveEffectiveBaseBranch, cleanupTaskResources, cleanupTaskSession,
    deleteTaskWithCleanup, removeTaskArtifacts, trackEvent, trackMilestone, reportPreflightFailure, linkPR, reportAddedArtifactDomains, readyIssueLinkServers, resolveIssueLink, wakeWorkflowEngine,
    notifyWorkflowOfTask, taskHoldRefusal, checkWorkflowMove, isReopenMove, pauseForReopen, undoReopen, clearHeldMessages, gitAt, writeWorktreeBaseBranch, classifyBaseRef, fetchIfStale, refResolvesLocally,
  }));
  // Another recording has what goes with a task's row.
  const { delete: deleteRow } = TaskRepository.prototype;
  TaskRepository.prototype.delete = function remove(this: TaskRepository, taskId: string) {
    fake.ask('delete-row', taskId);
    projectDbs.get('p')!.prepare('DELETE FROM tasks WHERE id = ?').run(taskId);
  };

  const context = contextOf(fake, {
    getActivityCache: () => fake.quiet('activity') ?? {},
    drainQueue: () => { fake.ask('drain-queue'); },
  }, {
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
    boardConfigManager: { getBoardProfiles: (path?: string | null) => fake.ask('profiles', path ?? null) ?? [] },
    configManager: {
      load: () => ({ autoNameAskedTaskIds: fake.quiet('asked-ids') ?? [] }),
      save: (change: { autoNameAskedTaskIds: string[] }) => { fake.ask('save-asked-ids', change.autoNameAskedTaskIds); },
    },
  });
  const messages = new Messages(() => {
    registerTaskCrudHandlers(context);
    registerTaskArchiveHandlers(context);
    registerTaskBranchHandlers(context);
  });
  return {
    end: () => {
      restore();
      TaskRepository.prototype.delete = deleteRow;
      memory.portRecordFiles = filesBefore;
      os.tmpdir = tmpdir;
    },
    send: (channel: string, ...values: unknown[]) => messages.send(MAIN, channel, ...values),
    /** `send` for a message that the original answers with a `TypeError`, which the steps take for a mistake of the recorder. */
    'send-wrong': async (channel: string, ...values: unknown[]) => { try { return await messages.send(MAIN, channel, ...values); } catch (error) { throw new Error((error as Error).message); } },
    from: (page: Page, channel: string, ...values: unknown[]) => messages.send(page, channel, ...values),
    carry: (projectPath: string, worktreePath: string, slug: string) => carryUncommittedChanges(projectPath, worktreePath, slug),
    rows: (query: string) => projectDbs.get('p')!.prepare(query).all(),
    close: (project: string) => { closeDatabase(project); },
    files: () => Object.fromEntries([...files].map(([path, bytes]) => [path, bytes.toString()])),
  };
}

const [A, B, C] = ['aaaaaaaa-1', 'bbbbbbbb-2', 'cccccccc-3'];
const NEW = id(8);
/** Every row the app writes has a number of its own. */
const NUMBERS = [A, B, C, 'x', 'y', 'z'];
const taskRow = (taskId: string, values: object = {}) => task(taskId, { display_id: NUMBERS.indexOf(taskId) + 1, ...values });
const PLACE: Call = ['rows', 'SELECT id, swimlane_id, position, archived_at FROM tasks ORDER BY swimlane_id, position, id'];
/** The project is removed while a message waits. */
const CLOSED: Call[] = [['close', 'p'], ['tick', 50]];
const failed = (message: string) => ({ $throws: message });
const later = (after: number, value?: unknown) => ({ $after: after, $value: value });

const board = (statements: string[], more: Partial<TaskWorld> = {}): TaskWorld => ({
  open: { id: 'p', path: '/p' },
  projects: [{ id: 'p', path: '/p' }, { id: 'q', path: '/q' }],
  sql: { p: statements },
  ...more,
});
const answering = (statements: string[], answers: World['answers'], more: Partial<TaskWorld> = {}) => board(statements, { answers, ...more });
const NONE_OPEN: TaskWorld = { sql: { p: [] }, answers: { 'resolve-issue': { ok: false, refusal: 'no-remote', message: 'None.' } } };
const NO_PATH = { open: { id: 'p', path: null }, projects: [] };
const fastProfile = (entry: object) => [{ id: 'fast', name: 'Fast', columns: { [EXECUTING]: entry } }];
const LIVE = (changes: object) => live('s', changes);

const create = (values: object = {}, ...more: unknown[]): Call => ['send', 'task:create', { title: 'New', description: 'What to do', swimlane_id: EXECUTING, ...values }, ...more];

const creating: Array<[TaskWorld, Call[]]> = [
  [board([taskRow(A), taskRow(B, { swimlane_id: PLANNING })]), [
    ['send', 'task:list'], ['send', 'task:list', PLANNING], ['send', 'task:list', DONE],
  ]],
  [NONE_OPEN, [
    ['send', 'task:list'], create(), ['send', 'task:update', { id: A }], ['send', 'task:setDetailViewState', A, { tab: 'x' }], ['send', 'task:resolveIssueLink', '#5', null, A], ['send', 'task:delete', A], ['send', 'task:bulk-delete', [A]],
    ['send', 'task:list-archived'], ['send', 'task:unarchive', { id: A, targetSwimlaneId: TO_DO }], ['send', 'task:bulk-unarchive', [A], TO_DO],
    ['send', 'task:switchBranch', { taskId: A, newBaseBranch: 'x' }], ['send', 'task:updateFromBase', { taskId: A }],
  ]],
  // A task that runs on its own settings, with none picked, is stored without any until its first start.
  [board([`UPDATE swimlanes SET agent_override = 'gemini', model_override = 'flash', effort_override = 'high', permission_mode = 'plan' WHERE id = '${TO_DO}'`]), [
    create({ swimlane_id: TO_DO, run_mode: 'agent_override' }), ['rows', 'SELECT agent_override, model_override, effort_override, permission_mode, run_mode FROM tasks'],
  ]],
  // A column without an agent.
  [board([]), [
    create({ swimlane_id: TO_DO }), create({ swimlane_id: TO_DO, title: 'Second' }), ['from', { id: 2 }, 'task:create', { title: 'Third', description: '', swimlane_id: TO_DO }, 'p'],
    ['from', { id: 1, gone: true }, 'task:create', { title: 'Fourth', description: '', swimlane_id: TO_DO }, 'p'], PLACE,
  ]],
  [board([]), [create({ swimlane_id: TO_DO, description: 'x'.repeat(27_500) }), create({ swimlane_id: TO_DO, description: 'x'.repeat(27_503) }), PLACE]],
  // Who named an artifact is not the page's to say.
  [board([]), [
    create({ swimlane_id: TO_DO, artifactSource: 'agent', artifacts: [{ url: 'https://example.com/a', name: 'A page', nameFrom: 'page', accountId: 'account' }] }), ['rows', 'SELECT artifacts FROM tasks'],
  ]],
  [board([]), [
    create({ swimlane_id: TO_DO, pendingAttachments: [{ filename: 'a note.txt', data: 'aGVsbG8=', media_type: 'text/plain' }, { filename: 'b.png', data: 'AAEC', media_type: 'image/png' }] }), ['files'],
    ['rows', 'SELECT task_id, filename, file_path, media_type, size_bytes FROM task_attachments ORDER BY rowid'],
  ]],
  // A project without a folder keeps no attachment, and starts no agent.
  [board([], NO_PATH), [create({ pendingAttachments: [{ filename: 'a.txt', data: 'aGVsbG8=', media_type: 'text/plain' }] }), ['files']]],
  [board([], { open: { id: 'p', path: '' }, projects: [] }), [create()]],
  // The folder of the attachments is a file.
  [board([], { files: { [`/p/.kangentic/tasks/${NEW}/attachments`]: '' } }), [
    create({ pendingAttachments: [{ filename: 'a.txt', data: 'aGVsbG8=', media_type: 'text/plain' }] }), PLACE,
  ]],
  // An agent starts.
  [answering([], { worktree: { task: { worktree_path: '/w' }, sql: "UPDATE tasks SET worktree_path = '/w'" } }), [create(), ['from', { id: 2 }, 'task:create', { title: 'x', description: '', swimlane_id: PLANNING }, 'p']]],
  [board([], { open: { id: 'q', path: '/q' } }), [create({}, 'p')]],
  [answering([], { profiles: fastProfile({ modelOverride: 'haiku' }) }), [create({ profile_id: 'fast' }), create({ profile_id: 'other' })]],
  [answering([], { profiles: fastProfile({ autoSpawn: false }) }), [create({ profile_id: 'fast' })]],
  [answering([], { profiles: failed('The board cannot be read') }), [create({ profile_id: 'fast' })]],
  // What does not start is told on the card.
  [answering([], { worktree: failed('fatal: could not create work tree dir') }), [create(), create({ agent_override: 'codex' })]],
  [answering([], { worktree: failed('no'), 'shutting-down': true }), [create()]],
  [answering([], { checkout: failed('error: pathspec did not match') }), [create()]],
  [answering([], { start: failed('claude is not installed') }), [create(), create({ agent_override: 'codex' })]],
  [answering([`UPDATE swimlanes SET agent_override = 'gemini' WHERE id = '${EXECUTING}'`], { start: failed('gemini is not installed') }), [create()]],
  [answering([], { start: failed('no'), worktree: failed('no') }, { windowGone: true }), [create()]],
  // The agent that the start took counts before the one that was asked for.
  [answering([], { 'locks-agent': 'codex', start: failed('codex is not installed') }), [create()]],
  [answering([`UPDATE swimlanes SET agent_override = 'gemini' WHERE id = '${EXECUTING}'`], { 'locks-agent': 'codex', start: failed('codex is not installed') }), [create()]],
  [answering([], { profiles: fastProfile({ agentOverride: 'gemini' }), start: failed('gemini is not installed') }), [create({ profile_id: 'fast' })]],
  // An empty id names no project. The rows are those of the open one, and no agent starts.
  [board([]), [create({}, ''), create({ swimlane_id: TO_DO }, ''), PLACE]],
  // The task goes while its agent starts.
  [answering([], { start: later(50) }), [create(), ['rows', 'DELETE FROM tasks RETURNING id'], ['tick', 50]]],
  [answering([], { 'board-changed': failed('A listener failed') }), [create({ swimlane_id: TO_DO })]],
  [answering([], { worktree: later(50, failed('The project is gone')) }), [create(), ...CLOSED]],
  [answering([], { start: later(50) }), [create(), ...CLOSED]],
];

const AUTO = { title: 'Fix it', branch_name: 'fix-it-aaaaaaaa', worktree_path: '/w', description: 'Old' };
const update = (values: object, ...more: unknown[]): Call => ['send', 'task:update', { id: A, ...values }, ...more];
const renamed: Call = update({ title: 'Make it fast' });
const inFolder = { folders: ['/w'] };
const link = (number: number, more: object = {}) => ({ tracker: 'github', url: `https://github.com/a/b/issues/${number}`, issue_id: String(number), display_id: `#${number}`, repository: 'a/b', title: null, ...more });

const updating: Array<[TaskWorld, Call[]]> = [
  [board([taskRow(A, { description: 'Old' })]), [
    update({ title: 'Other', description: 'New', priority: 2 }), ['from', { id: 2 }, 'task:update', { id: A, labels: ['x'] }, 'p'], ['send', 'task:update', { id: 'none', title: 'x' }], update({ title: '' }), PLACE,
  ]],
  // The longest description. One that was longer before may stay as long.
  [board([taskRow(A, { description: 'x'.repeat(28_000) }), taskRow(B)]), [
    update({ description: 'x'.repeat(28_001) }), update({ description: 'x'.repeat(28_000) }), update({ description: 'x'.repeat(27_600) }), ['send', 'task:update', { id: B, description: 'x'.repeat(27_501) }],
  ]],
  [answering([taskRow(A)], { hold: { $each: ['A workflow runs it.', null] } }), [
    update({ automations_disabled: true }), update({ automations_disabled: true }), update({ automations_disabled: false }), ['send', 'task:update', { id: 'none', automations_disabled: true }],
  ]],
  [answering([taskRow(A)], { hold: 'A workflow runs it.' }), [update({ automations_disabled: true }, ''), update({ title: 'x' }, '')]],
  // A branch that the app named follows the title.
  [answering([taskRow(A, AUTO)], { rename: 'make-it-fast-aaaaaaaa' }, inFolder), [renamed, ['rows', 'SELECT title, branch_name FROM tasks']]],
  [answering([taskRow(A, AUTO)], { rename: null }, inFolder), [renamed, ['rows', 'SELECT title, branch_name FROM tasks']]],
  [answering([taskRow(A, AUTO)], { rename: failed('The branch is locked') }, inFolder), [renamed, ['rows', 'SELECT title, branch_name FROM tasks']]],
  [answering([taskRow(A, AUTO)], { 'lock-git': failed('No git here') }, inFolder), [renamed]],
  [board([taskRow(A, AUTO)]), [renamed]],
  [board([taskRow(A, AUTO)], inFolder), [update({ title: 'Fix it' }), update({ title: '' }), update({ description: 'x' })]],
  [board([taskRow(A, { ...AUTO, branch_name: 'my-own' })], inFolder), [renamed]],
  [board([taskRow(A, { ...AUTO, branch_name: null })], inFolder), [renamed]],
  [board([taskRow(A, { ...AUTO, worktree_path: null })], inFolder), [renamed]],
  [board([taskRow(A, { ...AUTO, pr_url: 'https://github.com/a/b/pull/1' })], inFolder), [renamed]],
  [board([taskRow(A, AUTO)], { ...inFolder, ...NO_PATH }), [renamed]],
  // An agent that works keeps its branch.
  ...([
    [LIVE({ taskId: A }), 'thinking'], [LIVE({ taskId: A, status: 'queued' }), 'thinking'], [LIVE({ taskId: A, status: 'suspended' }), 'thinking'], [LIVE({ taskId: A }), 'idle'], [LIVE({ taskId: B }), 'thinking'],
  ] as const).map(([session, activity]): [TaskWorld, Call[]] => [answering([taskRow(A, AUTO)], { sessions: [session], activity: { s: activity }, rename: 'x-aaaaaaaa' }, inFolder), [renamed]]),
  [answering([taskRow(A, AUTO)], { sessions: [LIVE({ taskId: A })] }, inFolder), [renamed]],
  [answering([taskRow(A, AUTO)], { rename: later(50, 'x-aaaaaaaa') }, inFolder), [renamed, ...CLOSED]],
  // Artifacts and issue links.
  [board([taskRow(A)]), [
    update({ artifactChanges: { add: [{ url: 'https://example.com/a', name: 'A', nameFrom: 'page', accountId: 'account' }], source: 'agent' } }),
    update({ artifactChanges: { add: [{ url: 'https://example.com/b' }], remove: ['https://example.com/a'] } }), update({ artifactChanges: { remove: ['https://example.com/b'] } }), ['rows', 'SELECT artifacts FROM tasks'],
  ]],
  [answering([taskRow(A)], { 'issue-servers': ['https://git.example.com'] }), [
    update({ issueLinkChanges: { add: [link(5, { title: 'x'.repeat(600), issue_id: 'wrong', display_id: 'wrong', repository: null, tracker: 'linear' }), link(6), { ...link(7), url: 'https://example.com/nothing' }, { ...link(8), url: 'https://git.example.com/a/b/-/issues/8' }] } }),
    update({ issueLinkChanges: { remove: ['https://github.com/a/b/issues/6', 'other'] } }), update({ issueLinkChanges: { add: [], remove: [] } }), update({ issueLinkChanges: {} }),
    ['rows', 'SELECT tracker, url, title FROM task_issue_links ORDER BY rowid'],
  ]],
  [answering([taskRow(A)], { 'issue-servers': later(50, []) }), [update({ issueLinkChanges: { add: [link(5)] } }), ...CLOSED]],
  // A pull request that the user puts on a task.
  [answering([taskRow(A)], { 'link-pr': { $each: [later(20), failed('gh is not installed')] } }), [
    update({ pr_url: 'https://github.com/a/b/pull/1' }), update({ pr_number: 5 }), ['tick', 20], update({ pr_url: ' ' }), update({ pr_url: null, pr_number: null }), update({ pr_url: '', pr_number: 0 }),
  ]],
  [board([taskRow(A)], { open: { id: 'q', path: '/q' } }), [update({ title: 'x' }, 'p'), update({ title: 'x' }, 'nowhere'), update({ title: 'x' }, 'broken')]],
  [answering([taskRow(A)], {}, { windowGone: true }), [['from', { id: 2 }, 'task:update', { id: A, title: 'x' }]]],
  // Which tab a task's window shows.
  [board([taskRow(A)]), [
    ['send', 'task:setDetailViewState', A, { tab: 'changes', width: 3.5, open: [1, null] }], ['rows', 'SELECT detail_view_state FROM tasks'], ['send', 'task:setDetailViewState', A, null, 'p'], ['rows', 'SELECT detail_view_state FROM tasks'],
    ['send', 'task:setDetailViewState', 'none', { tab: 'x' }], ['send', 'task:setDetailViewState', A, { tab: 'x' }, 'nowhere'],
  ]],
  [board([taskRow(A)]), [true, false, 1, 0, 'x', '', []].flatMap((state): Call[] => [['send', 'task:setDetailViewState', A, state], ['rows', 'SELECT detail_view_state FROM tasks']])],
  [answering([taskRow(A, { pr_url: 'https://github.com/a/b/pull/1' }), taskRow(B)], { 'resolve-issue': { $by: { '#5': { ok: true, link: link(5) }, '#6': { ok: false, refusal: 'not-found', message: 'No such issue.' } } } }), [
    ['send', 'task:resolveIssueLink', '#5', null, A], ['send', 'task:resolveIssueLink', '#6', 'p', B], ['send', 'task:resolveIssueLink', '#5', 'q'], ['send', 'task:resolveIssueLink', '#6', null, 'none'],
  ]],
  [answering([], { 'resolve-issue': { ok: false, refusal: 'no-remote', message: 'None.' } }, NO_PATH), [['send', 'task:resolveIssueLink', '#5']]],
];

const attached = (attachmentId: string, taskId: string) => row('task_attachments', { id: attachmentId, task_id: taskId, filename: 'a.txt', file_path: `/p/.kangentic/tasks/${taskId}/attachments/a.txt`, media_type: 'text/plain', size_bytes: 1, created_at: 't' });
const LEFT: Call = ['rows', 'SELECT tasks.id, task_attachments.id AS attachment FROM tasks LEFT JOIN task_attachments ON task_attachments.task_id = tasks.id ORDER BY tasks.id'];
const several = [taskRow(A, { worktree_path: '/w' }), taskRow(B), taskRow(C), attached('one', A), attached('two', C)];

/** Two deletions that end at one moment take turns in the original, which says nothing of what it does. */
const ONE_BY_ONE = { 'clean-up': { $by: { [B]: later(1) } } };

const deleting: Array<[TaskWorld, Call[]]> = [
  [answering([taskRow(A)], { delete: { $each: [null, failed('The task is busy')] } }), [['send', 'task:delete', A], ['from', { id: 2 }, 'task:delete', A, 'p'], ['send', 'task:delete', A, 'q']]],
  [answering(several, { ...ONE_BY_ONE, 'asked-ids': ['x', A, B, 'y'] }), [['send', 'task:bulk-delete', []], ['from', { id: 2 }, 'task:bulk-delete', [A, B], 'p'], ['tick', 1], LEFT]],
  [answering(several, { 'lock-task': { $by: { [C]: later(1) } }, 'asked-ids': ['x'] }), [['send', 'task:bulk-delete', ['none', C]], ['tick', 1], LEFT]],
  // Two at once.
  [answering(several, { 'clean-up': { $by: { [A]: later(300), [B]: later(50), [C]: later(100) } } }), [['send', 'task:bulk-delete', [A, B, C]], ['tick', 50], ['tick', 100], ['tick', 150], LEFT]],
  // The window hears of it ten times a second at most.
  [answering(several, { 'clean-up': { $by: { [A]: later(99), [B]: later(100), [C]: later(199) } } }), [['send', 'task:bulk-delete', [A, B, C]], ['tick', 99], ['tick', 1], ['tick', 198]]],
  [answering(several, { 'clean-up': { $by: { [A]: failed('The folder is locked'), [B]: later(1) } }, 'asked-ids': [A, B] }), [['send', 'task:bulk-delete', [A, B]], ['tick', 1], LEFT]],
  // The folder is still there.
  [answering(several, ONE_BY_ONE, { ...inFolder, files: { [`/p/.kangentic/tasks/${A}/attachments/a.txt`]: 'x' } }), [['send', 'task:bulk-delete', [A, B]], ['tick', 1], LEFT, ['files']]],
  // A cleanup that takes too long. The next one ends later than its row.
  [answering(several, { 'clean-up': { $by: { [A]: later(90_000), [B]: later(59_999) } } }), [['send', 'task:bulk-delete', [A, B]], ['tick', 59_999], ['tick', 1], LEFT, ['tick', 40_000]]],
  [answering(several, { 'clean-up': later(70_000, failed('Too late')) }), [['send', 'task:bulk-delete', [A]], ['tick', 60_000], ['tick', 60_000]]],
  [answering(several, { ...ONE_BY_ONE, 'delete-row': { $by: { [B]: failed('The database is locked') } }, 'asked-ids': [A, B] }), [['send', 'task:bulk-delete', [A, B]], ['tick', 1], LEFT]],
  [answering(several, { ...ONE_BY_ONE, 'remove-artifacts': later(10) }, { windowGone: true }), [['send', 'task:bulk-delete', [A, B]], ['tick', 10]]],
  [board(several, NO_PATH), [['send', 'task:bulk-delete', [B]]]],
  [board(several), [['send', 'task:bulk-delete', [B], ''], LEFT]],
  ...['lock-task', 'clean-up'].map((step): [TaskWorld, Call[]] => [answering(several, { [step]: later(50) }), [['send', 'task:bulk-delete', [A]], ...CLOSED]]),
];

const finished = (taskId: string, values: object = {}) => taskRow(taskId, { swimlane_id: DONE, archived_at: '2026-12-01T00:00:00.000Z', ...values });
const restore = (values: object = {}, ...more: unknown[]): Call => ['send', 'task:unarchive', { id: A, targetSwimlaneId: EXECUTING, ...values }, ...more];
const restoreAll = (ids: string[], lane: string, ...more: unknown[]): Call => ['send', 'task:bulk-unarchive', ids, lane, ...more];
const inLane = (lane: string) => [taskRow('x', { swimlane_id: lane, position: 0 }), taskRow('y', { swimlane_id: lane, position: 5 }), taskRow('z', { swimlane_id: lane, position: 9 })];
const paused = (values: object = {}) => sessionRow('s1', A, { status: 'suspended', ...values });
const SESSIONS: Call = ['rows', 'SELECT id, status, exited_at, agent_session_id FROM sessions ORDER BY rowid'];
const KEPT = paused({ agent_session_id: 'conversation', agent_never_ran_at: 't' });
const QUIET_LANE = `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${PLANNING}'`;
const both = (statements: string[], answers: World['answers'], more: Partial<TaskWorld> = {}): Array<[TaskWorld, Call[]]> => [
  [answering(statements, structuredClone(answers), more), [restore(), PLACE]],
  [answering(statements, structuredClone(answers), more), [restoreAll([A], EXECUTING), PLACE]],
];

const archive: Array<[TaskWorld, Call[]]> = [
  [board([finished(A), finished(B, { archived_at: '2026-12-02T00:00:00.000Z' }), taskRow(C)]), [['send', 'task:list-archived'], ['send', 'task:list-archived-preview', 1], ['send', 'task:list-archived-preview', 0]]],
  // To Do starts over, whatever the reset says.
  [answering([finished(A), finished(B)], { 'end-session': { $each: [null, failed('The session is busy')] } }), [restore({ targetSwimlaneId: TO_DO }), ['send', 'task:unarchive', { id: B, targetSwimlaneId: TO_DO }], PLACE]],
  [answering([finished(A), finished(B)], { 'end-session': { $each: [failed('The session is busy'), null] } }), [restoreAll([A, B], TO_DO), PLACE]],
  // Where the task lands.
  ...[0, 1, 3, 4, -1, 1.5].map((position): [TaskWorld, Call[]] => [board([finished(A), ...inLane(TO_DO)]), [restore({ targetSwimlaneId: TO_DO, position }), PLACE]]),
  [board([finished(A), finished(B), ...inLane(TO_DO)]), [restoreAll([A, B], TO_DO, 'p'), PLACE]],
  [board([taskRow(A), ...inLane(TO_DO)]), [restore({ targetSwimlaneId: TO_DO, position: 2 }), PLACE]],
  // A column without an agent ends a start that was kept for later.
  ...[paused(), paused({ agent_never_ran_at: 't' }), paused({ agent_never_ran_at: 't', launch_failed_at: 't' }), paused({ agent_session_id: 'conversation' }), paused({ status: 'exited' }), KEPT, paused({ agent_session_id: 'conversation', agent_never_ran_at: 't', launch_failed_at: 't' })].map((record): [TaskWorld, Call[]] =>
    [board([QUIET_LANE, finished(A), record]), [restore({ targetSwimlaneId: PLANNING }), SESSIONS]]),
  [board([QUIET_LANE, finished(A), paused()]), [restoreAll([A], PLANNING), SESSIONS]],
  [board([QUIET_LANE, finished(A), KEPT]), [restoreAll([A], PLANNING), SESSIONS]],
  [board([finished(A), KEPT]), [restore({ targetSwimlaneId: TO_DO }), SESSIONS]],
  [board([QUIET_LANE, finished(A)]), [restore({ targetSwimlaneId: PLANNING })]],
  // An agent goes on.
  ...both([finished(A)], { worktree: { task: { worktree_path: '/w' }, sql: "UPDATE tasks SET worktree_path = '/w'" } }),
  ...both([finished(A)], { worktree: failed('fatal: no space') }),
  ...both([finished(A)], { checkout: failed('error: pathspec') }),
  ...both([finished(A)], { start: failed('claude is not installed') }),
  ...both([finished(A)], {}, NO_PATH),
  ...both([finished(A), `UPDATE swimlanes SET role = NULL WHERE id = '${DONE}'`], {}),
  ...both([finished(A, { profile_id: 'fast' })], { profiles: fastProfile({ modelOverride: 'haiku' }) }),
  ...both([finished(A, { profile_id: 'fast' })], { profiles: fastProfile({ autoSpawn: false }) }),
  // Several, and the first that cannot come back ends it.
  [board([finished(A), finished(B)]), [['from', { id: 2 }, 'task:bulk-unarchive', [A, B], EXECUTING, 'p'], PLACE]],
  [board([finished(A)]), [restoreAll([], TO_DO), restore({ targetSwimlaneId: TO_DO }, 'nowhere'), restoreAll([A], TO_DO, 'nowhere')]],
  // A task that is not there, and one that goes meanwhile.
  [board([finished(A)]), [['send-wrong', 'task:unarchive', { id: 'none', targetSwimlaneId: TO_DO }], ['send-wrong', 'task:bulk-unarchive', [A, 'none'], TO_DO], PLACE]],
  ...['worktree', 'start'].flatMap((step) => [['send-wrong', 'task:unarchive', { id: A, targetSwimlaneId: EXECUTING }], ['send-wrong', 'task:bulk-unarchive', [A], EXECUTING]].map((call): [TaskWorld, Call[]] =>
    [answering([finished(A)], { [step]: later(50) }), [call as Call, ['rows', 'DELETE FROM tasks RETURNING id'], ['tick', 50]]])),
  // The column changes in between.
  [answering([finished(A), finished(B)], { worktree: { sql: `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${EXECUTING}'` } }), [restoreAll([A, B], EXECUTING), PLACE]],
  ...['lock-task', 'worktree', 'checkout', 'start'].map((step): [TaskWorld, Call[]] => [answering([finished(A)], { [step]: later(50) }), [restore(), ...CLOSED]]),
  [answering([finished(A), finished(B)], { worktree: later(50) }), [restoreAll([A, B], EXECUTING), ...CLOSED]],
  [answering([finished(A)], { 'end-session': later(50) }), [restore({ targetSwimlaneId: TO_DO }), ...CLOSED]],
  // Restoring several reads none of them again, so only the next one fails.
  ...[[A], [A, B]].map((ids): [TaskWorld, Call[]] => [answering([finished(A, { workflow_id: 'w' }), finished(B)], { start: later(50), reopens: true, 'pause-for-reopen': [{ homeProjectId: 'p', workflowId: 'w', entries: [] }] }), [restoreAll(ids, EXECUTING), ...CLOSED]]),
  [answering([finished(A)], { 'end-session': later(50) }), [restoreAll([A], TO_DO), ...CLOSED]],
  ...['worktree', 'checkout'].flatMap((step) => [restore(), restoreAll([A], EXECUTING)].map((call): [TaskWorld, Call[]] => [answering([finished(A)], { [step]: later(50, failed('The project is gone')) }), [call, ...CLOSED]])),
  // Workflows have a say.
  ...both([finished(A, { workflow_id: 'w' })], { 'check-move': '' }),
  ...both([finished(A, { workflow_id: 'w' })], { 'check-move': 'A workflow holds it.' }),
  ...both([finished(A, { workflow_id: 'w' })], { 'check-move': { $each: [null, 'It is locked now.'] }, reopens: true, 'pause-for-reopen': [{ homeProjectId: 'p', workflowId: 'w', entries: [] }] }),
  ...both([finished(A, { workflow_id: 'w' })], { 'check-move': { $each: [null, 'It is locked now.'] }, reopens: true, 'pause-for-reopen': [] }),
  ...both([finished(A, { workflow_id: 'w' })], { reopens: true, 'pause-for-reopen': failed('It cannot pause') }),
  ...both([finished(A, { workflow_id: 'w' })], { 'check-move': failed('The board cannot be read') }),
  [answering([finished(A, { workflow_id: 'w' }), finished(B), finished(C, { workflow_id: 'v' })], { reopens: { $by: { [A]: true, [C]: true } } }), [restoreAll([A, B, C], TO_DO), PLACE]],
  [answering([finished(A, { workflow_id: 'w' }), finished(C, { workflow_id: 'v' })], { 'check-move': { $by: { [C]: 'It is locked.' } }, reopens: true }), [restoreAll([A, C], TO_DO), PLACE]],
  // Two restores at once into one column.
  [answering([finished(A), finished(B), ...inLane(TO_DO)], { 'end-session': { $by: { [A]: later(50), [B]: later(60) } } }), [restoreAll([A], TO_DO), restoreAll([B], TO_DO), ['tick', 50], ['tick', 10], PLACE]],
];

const switchTo = (newBaseBranch: string, more: object = {}, ...rest: unknown[]): Call => ['send', 'task:switchBranch', { taskId: A, newBaseBranch, ...more }, ...rest];
const intoWorktree = (base = 'next') => switchTo(base, { enableWorktree: true });
const BASES: Call = ['rows', 'SELECT base_branch, use_worktree, worktree_path, worktree_skip_reason FROM tasks'];
const made = { task: { worktree_path: '/w' }, sql: "UPDATE tasks SET worktree_path = '/w'" };
const BEFORE = { base_branch: 'old', use_worktree: 0, worktree_skip_reason: 'disabled' };
const changedFile = (path: string, index = ' ', working = 'M') => ({ path, index, working_dir: working });
const dirty = (files: object[], untracked: string[] = []) => ({ files, not_added: untracked });

const branches: Array<[TaskWorld, Call[]]> = [
  [board([taskRow(A, { base_branch: 'old' })]), [switchTo('next'), switchTo(''), switchTo('next', { enableWorktree: false }), ['from', { id: 2 }, 'task:switchBranch', { taskId: A, newBaseBranch: 'x' }, 'p'], BASES]],
  [board([]), [switchTo('next'), switchTo('next', {}, 'nowhere')]],
  [board([taskRow(A, { session_id: 's' })], { answers: { sessions: { $each: [[LIVE({})], [LIVE({ status: 'queued' })], [LIVE({ status: 'suspended' })], [live('other', {})]] } } }), [switchTo('a'), switchTo('b'), switchTo('c'), switchTo('d'), BASES]],
  // It has a worktree.
  [board([taskRow(A, { worktree_path: '/w' })], inFolder), [switchTo('next'), switchTo('', { enableWorktree: true }), BASES]],
  [board([taskRow(A, { worktree_path: '/w' })]), [switchTo('next'), BASES]],
  [answering([taskRow(A, { worktree_path: '/w' })], { 'write-base': failed('No config here') }, inFolder), [switchTo('next'), BASES]],
  // It gets one.
  [answering([taskRow(A, BEFORE)], { worktree: made }), [intoWorktree(), BASES]],
  [answering([taskRow(A, BEFORE)], { worktree: made }), [intoWorktree(''), BASES]],
  [answering([taskRow(A, BEFORE)], { worktree: made, 'write-base': failed('No config here') }), [intoWorktree(), BASES]],
  [board([taskRow(A, BEFORE)], NO_PATH), [intoWorktree(), BASES]],
  [answering([taskRow(A, BEFORE)], { worktree: failed('fatal: no space') }), [intoWorktree(), BASES]],
  ...['disabled', 'not-a-repo', 'nested-worktree', 'no-commits', 'remote-agent', 'worktree-missing'].map((reason): [TaskWorld, Call[]] =>
    [answering([taskRow(A, BEFORE)], { worktree: { task: { worktree_skip_reason: reason }, sql: `UPDATE tasks SET worktree_skip_reason = '${reason}'` } }), [intoWorktree(), BASES]]),
  [answering([taskRow(A, BEFORE)], {}), [intoWorktree(), BASES]],
  [answering([taskRow(A, { ...BEFORE, base_branch: null, use_worktree: null, worktree_skip_reason: null })], { worktree: { task: { worktree_skip_reason: 'no-commits' } } }), [intoWorktree(), BASES]],
  // A conversation that waits goes on in it.
  ...['suspended', 'exited'].map((status): [TaskWorld, Call[]] => [answering([taskRow(A), sessionRow('s1', A, { status })], { worktree: made }), [intoWorktree(), ['rows', 'SELECT cwd FROM sessions']]]),
  // The project goes meanwhile.
  [answering([taskRow(A, { worktree_path: '/w' })], { 'write-base': later(50) }, inFolder), [switchTo('next'), ...CLOSED]],
  ...[later(50), later(50, failed('fatal: no space'))].map((worktree): [TaskWorld, Call[]] => [answering([taskRow(A, BEFORE)], { worktree }), [intoWorktree(), ...CLOSED]]),
  ...['git-status', 'write-base'].map((step): [TaskWorld, Call[]] => [answering([taskRow(A, BEFORE)], { worktree: made, [step]: later(50) }), [intoWorktree(), ...CLOSED]]),
  // The task goes meanwhile.
  [answering([taskRow(A, { worktree_path: '/w' })], { 'write-base': later(50) }, inFolder), [switchTo('next'), ['rows', 'DELETE FROM tasks RETURNING id'], ['tick', 50]]],
  // The uncommitted changes come along.
  [answering([taskRow(A)], { worktree: made, 'git-status': dirty([changedFile('a.txt')], ['b.txt']), 'git-diff': 'the patch' }, { files: { '/p/b.txt': 'b' }, folders: ['/tmp', '/w'] }), [intoWorktree(), ['files']]],
];

const carry: Call = ['carry', '/p', '/w', 'aaaaaaaa'];
const carrying = (answers: World['answers'], files: Record<string, string> = {}, folders = ['/tmp', '/w']): [TaskWorld, Call[]] => [answering([], answers, { files, folders }), [carry, ['files']]];
const carriesLinux: Array<[TaskWorld, Call[]]> = [
  carrying({}),
  carrying({ 'git-status': failed('Not a git repository') }),
  carrying({ 'git-status': dirty([changedFile('a.txt')]), 'git-diff': failed('bad revision HEAD') }),
  carrying({ 'git-status': dirty([changedFile('a.txt')]) }),
  carrying({ 'git-status': dirty([changedFile('a.txt')]), 'git-diff': 'the patch' }),
  carrying({ 'git-status': dirty([changedFile('a.txt')]), 'git-diff': 'the patch', git: failed('patch does not apply') }),
  // The worktree's folder is gone, which matters only to a patch.
  ...['the patch', ''].map((diff) => carrying({ 'git-status': dirty([changedFile('a.txt')], ['b.txt']), 'git-diff': diff, 'no-folder': { $by: { '/w': 'Cannot use simple-git on a directory that does not exist' } } }, { '/p/b.txt': 'b' })),
  // The folder for such files is gone.
  carrying({ 'git-status': dirty([changedFile('a.txt')]), 'git-diff': 'the patch' }, {}, ['/w']),
  carrying({ 'git-status': dirty([], ['b.txt', 'deep/er/c.txt', 'gone.txt', '.claude/commands/x', '.claude/commands-y', '.kangentic/y', '../outside.txt']) },
    { '/p/b.txt': 'b', '/p/deep/er/c.txt': 'c', '/p/.claude/commands/x': 'x', '/p/.claude/commands-y': 'y', '/p/.kangentic/y': 'z', '/outside.txt': 'o' }),
];
const carriesWindows: Array<[TaskWorld, Call[]]> = [
  [answering([], { 'git-status': dirty([changedFile('a.txt')], ['deep/b.txt', '../outside.txt']), 'git-diff': 'the patch' }, { files: { 'C:/p/deep/b.txt': 'b', 'C:/outside.txt': 'o' }, folders: ['C:/tmp', 'C:/w'], temp: 'C:\\tmp' }),
    [['carry', 'C:\\p', 'C:\\w', 'aaaaaaaa'], ['files']]],
];

const fromBase: Call = ['send', 'task:updateFromBase', { taskId: A }];
const HEAD = '--abbrev-ref HEAD';
const COUNT = 'rev-list --left-right --count origin/main...HEAD';
const MERGE = 'merge --ff-only origin/main';
const behind = (count: string, more: object = {}) => ({ git: { $by: { [COUNT]: count, ...more } } });
const updatingFromBase = (answers: World['answers'], task: object = {}): [TaskWorld, Call[]] => [answering([taskRow(A, { worktree_path: '/w', ...task })], answers, inFolder), [fromBase]];
const outcome = (reason: string) => ({ start: 'main', outcome: { kind: 'failed', reason, message: `It failed: ${reason}` } });

const fromBases: Array<[TaskWorld, Call[]]> = [
  [board([taskRow(A, { worktree_path: '/w' }), taskRow(B)]), [
    fromBase, ['send', 'task:updateFromBase', { taskId: B }], ['send', 'task:updateFromBase', { taskId: 'none' }], ['send', 'task:updateFromBase', { taskId: A }, 'nowhere'], ['from', { id: 2 }, 'task:updateFromBase', { taskId: B }, 'p'],
  ]],
  [board([taskRow(A, { worktree_path: '/w' })], { ...NO_PATH, ...inFolder }), [fromBase]],
  updatingFromBase({ sessions: [LIVE({})] }, { session_id: 's' }),
  updatingFromBase({ 'lock-git': failed('No git here') }),
  updatingFromBase({ classify: { kind: 'tag', ref: 'refs/tags/v1', sha: 'abc' }, 'effective-base': 'v1' }),
  updatingFromBase({ classify: { kind: 'commit', sha: 'abc' }, 'effective-base': 'abc' }),
  updatingFromBase({ classify: { kind: 'branch', localSha: 'abc', remoteSha: null }, ...behind('0\t0\n') }),
  ...['no-remote', 'timeout', 'branch-missing'].map((reason) => updatingFromBase({ fetch: outcome(reason) })),
  updatingFromBase({ fetch: { start: 'main', outcome: { kind: 'throttled' } } }),
  updatingFromBase({ fetch: { outcome: { kind: 'failed', reason: 'timeout', message: 'It failed.' } }, resolves: false }),
  updatingFromBase({ resolves: false }),
  updatingFromBase({ 'git-revparse': { $by: { [HEAD]: 'mine\n' } }, ...behind('0 3') }, { branch_name: 'mine' }),
  updatingFromBase({ 'git-revparse': 'other\n' }, { branch_name: 'mine' }),
  updatingFromBase({ 'git-revparse': failed('bad HEAD') }, { branch_name: 'mine' }),
  updatingFromBase({ 'git-status': dirty([changedFile('a.txt')]) }),
  updatingFromBase({ 'git-status': dirty([changedFile('a.txt', 'M', ' ')]) }),
  updatingFromBase({ 'git-status': dirty([changedFile('a.txt', '?', '?')], ['a.txt']), ...behind('2\t0\n') }),
  updatingFromBase({ 'git-status': failed('index.lock exists') }),
  updatingFromBase(behind('2\t1\n')),
  updatingFromBase(behind('')),
  updatingFromBase(behind('x y')),
  updatingFromBase(behind('2x\t1')),
  updatingFromBase({ sessions: [LIVE({ cwd: '/w' })], ...behind('2\t0') }),
  updatingFromBase({ sessions: [LIVE({ cwd: '/elsewhere' })], ...behind('2\t0') }),
  updatingFromBase(behind('2\t1', { [MERGE]: failed('fatal: Not possible to fast-forward, aborting.') })),
  updatingFromBase(behind('2\t0', { [MERGE]: failed('error: The following untracked files Would Be Overwritten by merge') })),
];

const on = (platform: string, inputs: Array<[TaskWorld, Call[]]>) => ({ ...scenarios(app, inputs), platform });

export default {
  'task-create': on('linux', creating),
  'task-update': on('linux', updating),
  'task-delete': on('linux', deleting),
  'task-archive': on('linux', archive),
  'task-branch': on('linux', branches),
  'task-from-base': on('linux', fromBases),
  'task-carry-linux': on('linux', carriesLinux),
  'task-carry-windows': on('win32', carriesWindows),
};
