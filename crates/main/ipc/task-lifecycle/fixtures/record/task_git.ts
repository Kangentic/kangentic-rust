// A task's worktree and its branch: how a start gets them, and what the user hears of it.
import { AgentCliNotFoundError } from '../../../../../../src/main/agent/shared/agent-cli-not-found';
import { projectDbs } from '../../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { refResolvesLocally } from '../../../../../../src/main/git/base-branch';
import { classifyBaseRef, preferredBranchStartPoint, type BaseRef } from '../../../../../../src/main/git/base-ref';
import { fetchIfStale, type FetchIfStaleOutcome } from '../../../../../../src/main/git/fetch-throttle';
import { hasCommits, isGitRepo } from '../../../../../../src/main/git/git-checks';
import { gitAt, GitDirectoryMissingError } from '../../../../../../src/main/git/git-client';
import { runGitWithTimeout } from '../../../../../../src/main/git/git-spawn';
import { remoteWorktreeBackendFor } from '../../../../../../src/main/git/remote-worktree';
import { isWorktreeCreationInFlight, registerBackgroundSetup, runWorktreeCreation } from '../../../../../../src/main/git/worktree-creation-registry';
import { ProjectFolderMissingError, WorktreeSetupScriptError } from '../../../../../../src/main/git/worktree-errors';
import { readLocalBranchSha } from '../../../../../../src/main/git/worktree-head';
import { prepareStaleWorktreeForCreation, WorktreeManager, worktreeSkipBeforeBase, type WorktreeSetup } from '../../../../../../src/main/git/worktree-manager';
import { avoidFolderOfAnotherTask } from '../../../../../../src/main/git/worktree-task-mark';
import { holdTaskMessage } from '../../../../../../src/main/held-messages/held-messages';
import * as expired from '../../../../../../src/main/ipc/helpers/pending-conversation-expired';
import { reportMoveSpawnFailure, spawnFailureOf } from '../../../../../../src/main/ipc/helpers/spawn-failure';
import * as taskGit from '../../../../../../src/main/ipc/helpers/task-git';
import { wrapWorktreeSetupError } from '../../../../../../src/main/ipc/helpers/worktree-setup-error';
import { reportPreflightFailure } from '../../../../../../src/main/pty/agent-launch-report';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { createEarlyAgentHandle } from '../../../../../../src/main/transition-engine/early-agent';
import { __resetSpawnProgressForTest, clearSpawnProgress, emitSpawnProgress } from '../../../../../../src/main/transition-engine/spawn-progress';
import { DEFAULT_CONFIG, type LaunchStartPath, type Session, type SpawnWarningKind, type Task } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { task as wholeTask } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import { session } from './small';
import { contextOf, Fake, openDatabases, replace, type World } from './world';

interface GitWorld extends Omit<World, 'projects'> {
  projects?: Array<{ id: string; name?: string; path: string; default_agent?: string }>;
  files?: Record<string, string>;
}

const TASK = 'task-1234567890';
const ABORTED = 'This operation was aborted';

/** The errors that have a kind of their own, by what an answer throws. */
const failed = (error: unknown): never => {
  if (error instanceof Error && error.message === ABORTED) throw new DOMException(ABORTED, 'AbortError');
  if (error instanceof Error && error.message === 'no folder') throw new GitDirectoryMissingError();
  throw error;
};

/** What the caller of a start gives it. */
interface Options { projectId?: string; mode?: 'hold-prompt' | 'background'; heard?: boolean; signal?: boolean }
type Told = { onProgress?: (phase: string) => void; signal?: AbortSignal; onFetchOutcome?: (outcome: FetchIfStaleOutcome) => void };

/** An error by its kind. */
type Fault = { kind: string; message?: string; id?: string; title?: string | null };
function errorOf({ kind, message = '', id = 'blocking-task-id', title = null }: Fault): Error {
  switch (kind) {
    case 'blocked': return new taskGit.BranchCheckoutBlockedError('/app', id, title);
    case 'terminal': return new taskGit.BranchCheckoutBlockedError('/app', id, title, 'command-terminal');
    case 'cli': return new AgentCliNotFoundError('codex', 'Codex CLI');
    case 'folder': return new ProjectFolderMissingError();
    case 'script': return new WorktreeSetupScriptError(message);
    case 'wrapped': return wrapWorktreeSetupError(new Error(message));
    case 'wrapped folder': return wrapWorktreeSetupError(new ProjectFolderMissingError());
    default: return new Error(message);
  }
}

/** The worktrees and the git of a world, in the place of the original's. */
export function standInGit(fake: Fake, log: Log) {
  const work = (name: string, ...values: unknown[]) => fake.later(name, ...values).catch(failed);
  let script: AbortController | undefined;

  const tellFetch = (name: string, first: string, onOutcome?: (outcome: FetchIfStaleOutcome) => void) => {
    const answer = (fake.quiet(name, first) ?? {}) as { reason?: string };
    onOutcome?.((answer.reason ? { kind: 'failed', reason: answer.reason, message: 'git said no' } : { kind: 'fetched' }) as FetchIfStaleOutcome);
  };
  const withGitLock = async (path: string, job: () => Promise<unknown>, options: { label: string; priority?: number; onWaitProgress?: (info: unknown) => void }) => {
    const line = fake.quiet('line', path);
    if (line) options.onWaitProgress?.(line);
    await work('lock', path, options.label, options.priority === 10);
    try {
      return await job();
    } finally {
      log(['unlock']);
    }
  };
  const setupOf = (setup: WorktreeSetup) => [setup.copyFiles, setup.linkNodeModules, setup.linkFolders, setup.initScript];
  class Manager {
    constructor(readonly path: string) {
      try {
        fake.quiet('manager');
      } catch (error) {
        failed(error);
      }
    }

    static withGitLock = withGitLock;

    withLock(job: () => Promise<unknown>, options: { label: string }) { return withGitLock(this.path, job, options); }

    async ensureWorktree(asked: Task, git: { worktreesEnabled: boolean; defaultBaseBranch: string }, told: Told) {
      const made = work('ensure', this.path, asked.id, asked.worktree_folder, git.worktreesEnabled, git.defaultBaseBranch);
      told.onProgress?.('creating-worktree');
      tellFetch('base-fetch', '', told.onFetchOutcome);
      return made;
    }

    async setUpWorktree(path: string, setup: WorktreeSetup, told: Told) {
      const done = work('set-up', path, setupOf(setup), told.signal !== undefined);
      told.onProgress?.('init-script');
      await done;
    }

    async prepareWorktreeFiles(path: string, setup: WorktreeSetup, told: Told) { await work('prepare-files', path, setupOf(setup), told.signal !== undefined); }

    async copyWorktreeFiles(path: string, setup: WorktreeSetup, told: Told) { await work('copy-files', path, setupOf(setup), told.signal !== undefined); }

    async linkFolders(path: string, setup: WorktreeSetup) { await work('link-folders', path, setupOf(setup)); }

    async runWorktreeInitScript(path: string, setup: WorktreeSetup, told: Told) {
      const done = work('script', path, setupOf(setup), told.signal !== undefined);
      told.onProgress?.('init-script');
      await done;
      told.signal?.throwIfAborted();
    }

    async checkoutBranch(branch: string) { await work('switch', this.path, branch); }
  }
  const restore = replace({
    WorktreeManager: Manager,
    remoteWorktreeBackendFor: () => (fake.quiet('on-host') ? {} : null),
    isWorktreeCreationInFlight: (path: string) => fake.quiet('in-flight', path) ?? false,
    runWorktreeCreation: async (path: string, _signal: unknown, creation: (waited: boolean) => Promise<unknown>) => {
      try {
        return await creation(Boolean(fake.quiet('waited', path)));
      } catch (error) {
        return failed(error);
      }
    },
    registerBackgroundSetup: (path: string, controller: AbortController) => {
      log(['setup-begins', path]);
      script = controller;
      return () => { log(['setup-ends']); };
    },
    avoidFolderOfAnotherTask: async (asked: Task, projectPath: string) => {
      const folder = await work('avoid-folder', projectPath, asked.worktree_folder);
      if (folder) asked.worktree_folder = String(folder);
    },
    prepareStaleWorktreeForCreation: async (asked: Task, projectPath: string, git: { worktreesEnabled: boolean }, onProgress?: (phase: string) => void) => {
      const prepared = work('stale', asked.id, projectPath, git.worktreesEnabled);
      if (fake.quiet('stale-says')) onProgress?.('fetching');
      await prepared;
    },
    worktreeSkipBeforeBase: () => fake.quiet('skip-before') ?? null,
    readLocalBranchSha: async (path: string, branch: string) => (await work('branch-sha', path, branch)) ?? null,
    isGitRepo: () => fake.quiet('is-repo') ?? true,
    hasCommits: async () => fake.quiet('has-commits') ?? true,
    classifyBaseRef: async (path: string, base: string) => (await work('classify', path, base) ?? { kind: 'unresolved' }) as BaseRef,
    fetchIfStale: async (_git: unknown, path: string, branch: string, told: { signal?: AbortSignal; onOutcome?: (outcome: FetchIfStaleOutcome) => void }) => {
      const fetched = await work('fetch', path, branch, told.signal !== undefined) as { start?: string } | undefined;
      tellFetch('fetch', branch, told.onOutcome);
      return fetched?.start ?? branch;
    },
    refResolvesLocally: async (path: string, reference: string) => (await work('resolves', path, reference)) ?? false,
    preferredBranchStartPoint: async (path: string, name: string, known: { localSha: string | null }) => (await work('preferred', path, name, known.localSha)) ?? null,
    gitAt: (path: string) => ({ raw: (args: string[]) => work('git', args.join(' '), path) }),
    runGitWithTimeout: async (path: string, args: string[], options: { timeoutMs: number; signal?: AbortSignal }) => ({ stdout: await work('git-briefly', args.join(' '), path, options.timeoutMs, options.signal !== undefined) }),
  }, () => ({
    WorktreeManager, remoteWorktreeBackendFor, isWorktreeCreationInFlight, runWorktreeCreation, registerBackgroundSetup, avoidFolderOfAnotherTask, prepareStaleWorktreeForCreation, worktreeSkipBeforeBase,
    readLocalBranchSha, isGitRepo, hasCommits, classifyBaseRef, fetchIfStale, refResolvesLocally, preferredBranchStartPoint, gitAt, runGitWithTimeout,
  }));
  return { restore, work, tellFetch, script: () => script };
}

function app(world: GitWorld, log: Log): Methods {
  const fake = new Fake(world as World, log);
  openDatabases(world as World);
  __resetSpawnProgressForTest();
  taskGit.__resetSpawnWarningCooldownsForTest();
  expired.__resetPendingConversationExpiredForTest();
  const caller = new AbortController();
  const git = standInGit(fake, log);
  const { work, tellFetch } = git;

  const pool = {
    claim: async (asked: { projectPath: string; task: Task; inputs: object; referencedFolders: () => Set<string>; signal?: AbortSignal } & Omit<Told, 'signal'> & { onFetchOutcome: (outcome: FetchIfStaleOutcome) => void }) => {
      const claimed = work('claim', asked.projectPath, asked.task.id, asked.task.title, asked.inputs, asked.signal !== undefined);
      asked.onProgress?.('fetching');
      tellFetch('base-fetch', '', asked.onFetchOutcome);
      const taken = await claimed as object | null;
      return taken && { ...taken, release: () => { log(['release']); } };
    },
    discard: async (projectPath: string, worktreePath: string) => { await work('discard', projectPath, worktreePath); },
    yieldBuilds: () => { log(['yield-builds']); },
    noteCatchUp: async (projectPath: string, initScript: string, catchUpMs: number, buildInstallMs: number | null) => { await work('catch-up', projectPath, initScript, catchUpMs, buildInstallMs); },
    request: (projectPath: string) => { log(['request-spare', projectPath]); },
  };
  const context = contextOf(fake, {}, {
    projectRepo: {
      list: () => world.projects ?? [],
      getById: (id: string) => world.projects?.find((project) => project.id === id),
    },
    configManager: {
      getEffectiveConfig: () => ({
        ...DEFAULT_CONFIG,
        git: { ...DEFAULT_CONFIG.git, ...(fake.quiet('git') as object | undefined) },
        agent: { ...DEFAULT_CONFIG.agent, execution: fake.quiet('execution') ?? {} },
      }),
    },
    boardConfigManager: { getDefaultBaseBranchForPath: () => fake.quiet('board-branch') ?? 'trunk', getBoardProfiles: (path?: string) => fake.ask('profiles', path ?? null) ?? [] },
    spareWorktrees: fake.quiet('spares') ? pool : undefined,
  });
  const restore = replace({
    holdTaskMessage: (_context: unknown, asked: { projectId: string; taskId: string; message: string }) => {
      const refused = fake.ask('hold', asked.projectId, asked.taskId, asked.message);
      return refused ? { status: 'refused', error: refused } : { status: 'held' };
    },
    reportPreflightFailure: (failure: { cause: string; error: Error; agent: string | null; startPath: string; alreadyCounted?: boolean }) => {
      log(['preflight', failure.cause, failure.error.message, failure.agent ?? null, failure.startPath, failure.alreadyCounted ?? false]);
    },
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
  }, () => ({ holdTaskMessage, reportPreflightFailure, isShuttingDown }));

  const tasks = world.sql?.p ? new TaskRepository(projectDbs.get('p')!) : null;
  const started = tasks?.getById(TASK) ?? wholeTask();
  const placed = ({ worktree_path, worktree_folder, branch_name, resolved_base_branch, worktree_skip_reason, head_sha, title }: Task) => (
    { worktree_path, worktree_folder, branch_name, resolved_base_branch, worktree_skip_reason, head_sha, title }
  );
  const launch = async (path: string) => {
    const launched = await work('launch', path);
    return launched ? createEarlyAgentHandle({
      sessionId: String(launched), taskId: TASK, agentName: 'claude', agentSessionId: null, command: 'claude', cwd: path, launchKey: 'key', launchedAt: 0,
      teardown: async () => { await work('teardown', launched); },
    }) : null;
  };
  const told = (options: Options) => ({
    projectId: options.projectId ?? null,
    signal: options.signal ? caller.signal : undefined,
    onProgress: options.heard ? (phase: string) => { log(['progress', phase]); } : undefined,
    onWaitProgress: options.heard ? (info: unknown) => { log(['waiting', info]); } : undefined,
  });
  return {
    end: () => {
      restore();
      git.restore();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (statement: string) => { projectDbs.get('p')!.exec(statement); },
    ensure: async (path: string | null, options: Options) => {
      const initScript = options.mode === 'hold-prompt' ? { mode: options.mode, launchAgent: launch } : options.mode && { mode: options.mode };
      const agent = await taskGit.ensureTaskWorktree(context, started, tasks!, path, { ...told(options), initScript });
      return agent?.sessionId;
    },
    // The caller's task, and the row it came from.
    look: () => [placed(started), projectDbs.get('p')!.prepare('SELECT worktree_path, worktree_folder, branch_name, resolved_base_branch, fork_point_sha, worktree_skip_reason, head_sha FROM tasks').all()],
    checkout: (path: string | null, changes: Partial<Task>, options: Options) => taskGit.ensureTaskBranchCheckout(context, { ...started, ...changes }, path, told(options)),
    abort: () => { caller.abort(); },
    'stop-script': () => { git.script()!.abort(); },
    label: () => { emitSpawnProgress(context.mainWindow, TASK, 'starting-agent'); },
    clear: () => { clearSpawnProgress(context.mainWindow, TASK); },
    occupant: (directory: string, excludeTaskId: string | null) => {
      const occupant = taskGit.findLiveSessionInDirectory(context, directory, excludeTaskId === null ? undefined : { excludeTaskId });
      return occupant && [occupant.taskId, occupant.transient ?? false];
    },
    blocked: (step: taskGit.SpawnFailureStep, fault: Fault, projectId: string | null, changes: Partial<Task>, startPath?: LaunchStartPath) => {
      taskGit.notifySpawnBlocked(context, { ...started, ...changes }, step, errorOf(fault), projectId, startPath);
    },
    warning: (message: string, projectId: string | null, key: string, kind?: SpawnWarningKind) => { taskGit.notifySpawnWarning(context, started, message, projectId, key, kind); },
    expired: (notice: Parameters<typeof taskGit.notifyConversationExpired>[1]) => { taskGit.notifyConversationExpired(context, notice); },
    'take-expired': (projectId: string) => expired.takeConversationExpired(projectId),
    'move-failure': (fault: Fault, changes: Partial<Task>, startPath?: LaunchStartPath) => {
      const { step, cause } = spawnFailureOf(errorOf(fault));
      reportMoveSpawnFailure({ ...started, ...changes }, errorOf(fault), startPath);
      return [step, (cause as Error).message];
    },
  };
}

const now = (name: string, answer: unknown): Call => ['now', name, answer];
const by = (answers: Record<string, unknown>) => ({ $by: answers });
const throws = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value?: unknown) => ({ $after: milliseconds, ...(value === undefined ? {} : { $value: value }) });

const board = (values: Record<string, unknown> = {}) => [taskRow(TASK, { display_id: 12, title: 'Fix it', swimlane_id: EXECUTING, ...values })];
const HOME = '/app/.kangentic/worktrees/12';
const created = { worktreePath: HOME, branchName: 'fix-it-task-123', worktreeFolder: '12', baseBranch: 'trunk', forkPointSha: 'f00d' };
const skipped = (reason: string) => ({ skipped: true, reason });
const withScript = { initScript: ' npm ci ' };
const onDisk = { '/app/.git/HEAD': '' };
/** A world with one project, whose board has one task. */
const given = (answers: Record<string, unknown> = {}, values: Record<string, unknown> = {}, more: Partial<GitWorld> = {}): GitWorld => ({
  open: { id: 'p', path: '/app' }, projects: [{ id: 'p', path: '/app', default_agent: 'claude' }], sql: { p: board(values) }, files: onDisk, answers: { ensure: created, ...answers }, ...more,
});
const ensure = (options: Options = {}, path: string | null = '/app'): Call => ['ensure', path, options];
const heard: Options = { projectId: 'p', heard: true };
const look: Call = ['look'];
const label: Call = ['label'];

const failures = ['timeout', 'auth', 'network', 'other', 'abort', 'no-remote', 'branch-missing'];
const keep = "CREATE TRIGGER keep BEFORE UPDATE ON tasks BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END";
const remote = { codex: { mode: 'remote', workingDirectory: null } };
const profile = { id: 'fast', name: 'Fast', columns: { [EXECUTING]: { agentOverride: 'codex' } } };
const laneAgent = (agent: string) => `UPDATE swimlanes SET agent_override = '${agent}' WHERE id = '${EXECUTING}'`;
const WITH_WORKTREE = { worktree_path: HOME, worktree_folder: '12', branch_name: 'fix-it', resolved_base_branch: 'trunk' };

const WORKTREES: Array<[GitWorld, Call[]]> = [
  // Made, set up and written down.
  [given({ line: { jobsAhead: 1, runningLabel: 'remove-worktree:x', runningElapsedMs: 5 }, 'stale-says': true }), [ensure(heard), look]],
  [given({ git: { ...withScript, copyFiles: ['.env'], linkFolders: ['big'], linkNodeModules: false, worktreesEnabled: true, defaultBaseBranch: 'develop' } }), [ensure({ signal: true }), look]],
  [given(), [ensure({}, null), look]],
  [given({}, {}, { open: { id: null, path: null } }), [ensure({}, null), look]],
  [given({}, {}, { open: { id: null, path: null } }), [ensure({}, ''), look]],
  // A folder that is there may be another task's.
  [given({ 'avoid-folder': '12-task-123' }, {}, { files: { ...onDisk, [`${HOME}/a`]: '' } }), [ensure(), look]],
  [given({ 'on-host': true, git: withScript }, {}, { files: { [`${HOME}/a`]: '' } }), [ensure({ mode: 'hold-prompt' }), look]],
  // A task from before folders were numbers.
  [given({}, {}, { sql: { p: [...board(), sessionRow('s', TASK, { cwd: '/app/.kangentic/worktrees/fix-it-task-123' })] } }), [ensure(), look]],
  // Another start is making it, or has made it.
  [given({ 'in-flight': by({ [HOME]: true }) }), [ensure(heard)]],
  [given({ waited: by({ [HOME]: true }), ensure: skipped('reused') }), [['sql', "UPDATE tasks SET worktree_path = '/other', title = 'New name'"], ensure(), look]],
  [given({ waited: by({ [HOME]: true }) }), [['sql', "UPDATE tasks SET title = 'New name'"], ensure(), look]],
  [given({ waited: throws(ABORTED) }), [ensure(), look]],
  // The base could not be fetched.
  ...failures.map((reason): [GitWorld, Call[]] => [given({ 'base-fetch': { reason } }), [label, ensure({ projectId: 'p' }), label]]),
  [given({ 'base-fetch': { reason: 'network' } }, { base_branch: 'release' }), [ensure(), now('ensure', skipped('disabled')), ensure(), ['tick', 60_000], ensure()]],
  [given({ 'base-fetch': { reason: 'network' }, 'board-branch': '' }), [ensure()]],
  // It makes none.
  ...['disabled', 'not-a-repo', 'nested-worktree', 'no-commits'].map((reason): [GitWorld, Call[]] => [given({ ensure: skipped(reason) }), [ensure(), look, ensure(), look]]),
  [given({ ensure: skipped('disabled'), 'branch-sha': 'c0ffee' }, WITH_WORKTREE), [ensure(), look]],
  [given({ ensure: skipped('disabled') }, WITH_WORKTREE), [ensure(), look]],
  [given({ ensure: skipped('disabled') }, { ...WITH_WORKTREE, branch_name: null }), [ensure(), look]],
  [given({ ensure: skipped('disabled') }, WITH_WORKTREE, { files: { ...onDisk, [`${HOME}/a`]: '' } }), [ensure(), look]],
  [given({ ensure: skipped('disabled') }, WITH_WORKTREE, { files: {} }), [ensure(), look]],
  [given({ ensure: skipped('disabled'), 'on-host': true }, WITH_WORKTREE), [ensure(), look]],
  [given({ ensure: skipped('disabled') }, WITH_WORKTREE), [['sql', 'UPDATE tasks SET worktree_path = NULL'], ensure(), look]],
  [given({ ensure: skipped('disabled') }, { ...WITH_WORKTREE, worktree_skip_reason: 'disabled' }), [['sql', keep], ensure(), look]],
  [given({ ensure: skipped('disabled') }), [['sql', keep], ensure(), look]],
  // The agent works on another computer.
  [given({ execution: remote }, { agent_override: 'codex' }), [ensure(), look]],
  [given({ execution: remote }, {}, { projects: [{ id: 'p', path: '/app', default_agent: 'codex' }] }), [ensure(), look, ['sql', laneAgent('claude')], ensure()]],
  [given({ execution: remote }, {}, { projects: [{ id: 'p', path: '/elsewhere', default_agent: 'codex' }] }), [ensure()]],
  [given({ execution: { claude: { mode: 'remote', workingDirectory: null } } }, {}, { projects: [] }), [ensure()]],
  [given({ execution: { ...remote, claude: { mode: 'local', workingDirectory: null } } }), [ensure(), ['sql', laneAgent('codex')], ensure()]],
  [given({ execution: remote, profiles: [profile] }, { profile_id: 'fast' }), [ensure()]],
  [given({ profiles: throws('The board file cannot be read') }, { profile_id: 'fast' }), [ensure()]],
  [given({ execution: remote }, { agent_override: 'codex', ...WITH_WORKTREE }), [ensure(), look]],
  // It fails.
  [given({ manager: throws('no folder') }), [ensure(), look, now('on-host', true), ensure()]],
  [given({ manager: throws('It is locked') }), [ensure()]],
  [given({ lock: throws('Git queue cleared (project closed)') }), [ensure()]],
  [given({ ensure: throws('git said no') }), [ensure(), look]],
  [given({ 'set-up': throws('The script failed') }), [ensure(), look]],
  [given(), [['sql', keep], ensure(), look]],
  // It is called off.
  [given(), [['abort'], ensure({ signal: true })]],
  [given({ 'avoid-folder': after(100) }, {}, { files: { ...onDisk, [`${HOME}/a`]: '' } }), [ensure({ signal: true }), ['abort'], ['tick', 100]]],
];

const both: Array<Options['mode']> = ['hold-prompt', 'background'];
const LONG = Array.from({ length: 700 }, (_, index) => `line ${index}`).join('\n');
const SCRIPTS: Array<[GitWorld, Call[]]> = [
  // A project with no script does not start its agent early.
  ...both.flatMap((mode) => [{}, { initScript: '  ' }].map((git): [GitWorld, Call[]] => [given({ git }), [ensure({ mode })]])),
  [given({ git: withScript }), [ensure({ ...heard })]],
  // The agent starts beside the script.
  [given({ git: withScript, launch: 'early' }), [ensure({ ...heard, mode: 'hold-prompt', signal: true }), look]],
  [given({ git: withScript, launch: after(300, 'early'), script: after(100) }), [ensure({ mode: 'hold-prompt' }), ['tick', 100], look, ['tick', 200], look]],
  [given({ git: withScript, launch: after(100, 'early'), script: after(300) }), [ensure({ mode: 'hold-prompt' }), ['tick', 100], ['tick', 200], look]],
  ...[null, throws('It does not start'), throws(ABORTED)].map((launch): [GitWorld, Call[]] => [given({ git: withScript, launch }), [ensure({ mode: 'hold-prompt' }), look]]),
  [given({ git: withScript, launch: after(300, 'early'), script: throws('exited with code 1') }), [ensure({ mode: 'hold-prompt' }), ['tick', 300], look]],
  [given({ git: withScript, launch: 'early', teardown: throws('It stays'), script: throws('exited with code 1') }), [ensure({ mode: 'hold-prompt' })]],
  [given({ git: withScript, launch: throws('It does not start'), script: throws('exited with code 1') }), [ensure({ mode: 'hold-prompt' })]],
  [given({ git: withScript, launch: 'early', script: after(100) }), [ensure({ mode: 'hold-prompt', signal: true }), ['abort'], ['tick', 100], look]],
  [given({ git: withScript, launch: 'early' }), [['sql', keep], ensure({ mode: 'hold-prompt' })]],
  [given({ git: withScript, launch: null }), [['sql', keep], ensure({ mode: 'hold-prompt' })]],
  ...both.map((mode): [GitWorld, Call[]] => [given({ git: withScript, 'prepare-files': throws('The disk is full') }), [ensure({ mode }), look]]),
  // The start does not wait for the script.
  [given({ git: withScript, script: after(500), 'prepare-files': after(100) }), [ensure({ ...heard, mode: 'background', signal: true }), ['tick', 100], look, ['abort'], ['tick', 500]]],
  [given({ git: withScript, script: after(500) }), [ensure({ projectId: 'p', mode: 'background' }), ['stop-script'], ['tick', 500]]],
  [given({ git: withScript, script: throws(ABORTED) }), [ensure({ projectId: 'p', mode: 'background' })]],
  [given({ git: withScript }), [['sql', keep], ensure({ mode: 'background' })]],
  [given({ git: withScript, ensure: skipped('disabled') }), [ensure({ mode: 'background' }), look]],
  [given({ git: withScript, ensure: throws('git said no') }), [ensure({ mode: 'background' })]],
  // The script fails later.
  ...[
    'exited with code 1', '  \n ', `first line\n${LONG}`, `${'word '.repeat(60)}`, `${'A sentence. '.repeat(20)}`, 'x'.repeat(250), 'It printed ```js``` and ````.', `ab\u{1F680}${'y'.repeat(2999)}`, `${'z'.repeat(199)}\u{1F680} more`, `${'z'.repeat(130)} ${'q'.repeat(100)}`,
    `${'z'.repeat(110)} ${'q'.repeat(100)}`, `${'z'.repeat(98)}. ${'q'.repeat(120)}`, `${'z'.repeat(100)}! ${'q'.repeat(120)}`, `${'z'.repeat(101)}? ${'q'.repeat(120)}`,
  ].map((message): [GitWorld, Call[]] => [given({ git: withScript, script: throws(message) }), [ensure({ projectId: 'p', mode: 'background' })]]),
  [given({ git: withScript, script: throws('It failed') }), [ensure({ mode: 'background' })]],
  [given({ git: withScript, script: throws('It failed'), hold: 'No task found.' }), [ensure({ projectId: 'p', mode: 'background' })]],
  [given({ git: withScript, script: throws('It failed'), hold: throws('The board is locked') }), [ensure({ projectId: 'p', mode: 'background' })]],
  [given({ git: withScript, script: throws('It failed'), 'shutting-down': true }), [ensure({ projectId: 'p', mode: 'background' })]],
];

const spareFolder = '/app/.kangentic/worktrees/spare-1';
const spare = { result: { worktreePath: spareFolder, branchName: 'fix-it-task-123', worktreeFolder: 'spare-1', baseBranch: 'trunk', forkPointSha: null }, buildInstallMs: 4000 };
const pooled = (answers: Record<string, unknown> = {}, values: Record<string, unknown> = {}, more: Partial<GitWorld> = {}) => given({ spares: true, git: { ...withScript, copyFiles: ['.env'], linkFolders: ['big'] }, ...answers }, values, more);
const SPARES: Array<[GitWorld, Call[]]> = [
  [pooled({ claim: spare, script: after(700) }), [ensure({ ...heard, signal: true }), ['tick', 700], look]],
  [pooled({ claim: { ...spare, buildInstallMs: null }, launch: 'early', script: after(700) }), [ensure({ mode: 'hold-prompt' }), ['tick', 700], look]],
  [pooled({ claim: spare, 'base-fetch': { reason: 'timeout' } }), [ensure({ mode: 'background', projectId: 'p' }), look]],
  // None is ready, so the next start may find one.
  [pooled({}), [ensure(), look]],
  [pooled({ ensure: skipped('disabled') }), [ensure()]],
  [pooled({ ensure: throws('git said no') }), [ensure()]],
  [pooled({ claim: throws('The pool is broken') }), [ensure()]],
  [pooled({ claim: throws(ABORTED) }), [ensure()]],
  // This task takes none.
  [pooled({ 'skip-before': 'disabled', claim: spare }), [ensure()]],
  ...[{ base_branch: 'release' }, { branch_name: 'mine' }, { worktree_folder: '12' }, WITH_WORKTREE].map((values): [GitWorld, Call[]] => [pooled({ claim: spare }, values), [ensure()]]),
  [pooled({ git: {}, claim: spare }), [ensure()]],
  [pooled({ git: { ...withScript, worktreesEnabled: false }, claim: spare }), [ensure()]],
  [pooled({ 'on-host': true, claim: spare }), [ensure()]],
  // It does not become the task's, so the task gets a new one.
  ...[{ 'copy-files': throws('The disk is full') }, { script: throws('exited with code 1\nmore') }].map((failing): [GitWorld, Call[]] => [
    pooled({ claim: spare, launch: 'early', ...failing }), [ensure({ mode: 'hold-prompt' }), look],
  ]),
  [pooled({ claim: spare, script: { $each: [throws('exited with code 1'), null] }, launch: after(100, 'early') }), [ensure({ mode: 'hold-prompt' }), ['tick', 100], ['tick', 100], look]],
  [pooled({ claim: spare, script: { $each: [throws(ABORTED), null] } }), [ensure()]],
  [pooled({ claim: spare, script: after(100) }), [ensure({ signal: true }), ['abort'], ['tick', 100], look]],
  [pooled({ claim: spare, 'copy-files': after(100, undefined), 'link-folders': null, script: throws('It failed') }), [ensure({ signal: true }), ['abort'], ['tick', 100]]],
  [pooled({ claim: spare, script: throws('It failed'), discard: throws('It stays') }), [ensure()]],
  [pooled({ claim: spare }), [['sql', keep], ensure()]],
  [pooled({ claim: spare, launch: 'early' }), [['sql', keep], ensure({ mode: 'hold-prompt' })]],
];

const reused = (answers: Record<string, unknown> = {}, values: Record<string, unknown> = {}) => given({ ensure: skipped('reused'), 'git-briefly': '3\t1\n', resolves: true, ...answers }, { ...WITH_WORKTREE, ...values });
const DRIFTS: Array<[GitWorld, Call[]]> = [
  [reused({}, { worktree_skip_reason: 'disabled' }), [ensure({ projectId: 'p', signal: true }), look, label]],
  [reused({}, { base_branch: 'release' }), [label, ensure()]],
  ...['0\t4', '', 'x 1', ' 12 0 ', '1e3 0'].map((counted): [GitWorld, Call[]] => [reused({ 'git-briefly': counted }), [ensure(), label]]),
  ...[{ kind: 'tag', ref: 'refs/tags/v1', sha: 'a' }, { kind: 'commit', sha: 'a' }].map((classify): [GitWorld, Call[]] => [reused({ classify }), [ensure(), label]]),
  [reused({ resolves: false }), [ensure(), label]],
  ...['network', 'other', 'branch-missing'].map((reason): [GitWorld, Call[]] => [reused({ fetch: { reason }, resolves: false }), [ensure({ projectId: 'p' }), label]]),
  ...[{ lock: throws('Git queue cleared (project closed)') }, { 'git-briefly': throws('It took too long') }].map((failing): [GitWorld, Call[]] => [
    reused(failing), [ensure(), label],
  ]),
  // The start is over before the look is.
  [reused({ 'git-briefly': after(100, '3 1') }), [label, ensure(), ['clear'], ['tick', 100], label]],
  [reused({ fetch: after(100, { reason: 'network' }), 'git-briefly': after(100, '3 1') }), [label, ensure(), ['clear'], label, ['tick', 100], ['tick', 100]]],
  [reused({ lock: { $each: [null, after(100)] } }), [ensure(), ['sql', 'UPDATE tasks SET worktree_path = NULL'], ['tick', 100], label]],
];

const checkout = (changes: Partial<Task>, options: Options = {}, path: string | null = '/app'): Call => ['checkout', path, changes, options];
const custom = { branch_name: 'feature' };
const gits = (answers: Record<string, unknown>) => ({ git: by(answers) });
const notHere = { 'rev-parse --verify feature': throws('No such ref') };
const nowhere = { ...notHere, 'rev-parse --verify origin/feature': throws('No such ref') };
const works = (taskId: string, changes: Partial<Session> = {}) => session('s', { taskId, cwd: '/app', ...changes });
const BRANCHES: Array<[GitWorld, Call[]]> = [
  // Nothing to switch.
  [given(), [
    checkout(custom, {}, null), checkout(custom, {}, ''), checkout({ ...custom, worktree_path: HOME }), checkout({}), checkout({ branch_name: 'fix-it-task-123' }), checkout({ branch_name: '', base_branch: '' }),
    now('is-repo', false), checkout(custom), now('is-repo', true), now('has-commits', false), checkout(custom), checkout({ base_branch: 'release' }), ['abort'], checkout(custom, { signal: true }, null),
  ]],
  // A branch of its own.
  [given({ line: { jobsAhead: 2, runningLabel: null, runningElapsedMs: 0 } }), [checkout(custom, { ...heard, signal: true })]],
  [given({ fetch: { start: 'origin/feature' }, resolves: true }), [checkout(custom)]],
  [given({ fetch: { start: 'origin/feature' }, resolves: true, ...gits({ 'merge --ff-only origin/feature': throws('It diverged') }) }), [checkout(custom)]],
  [given({ fetch: { start: 'origin/feature' }, resolves: false }), [checkout(custom)]],
  [given({ fetch: { reason: 'auth' } }), [label, checkout(custom, { projectId: 'q' })]],
  [given({ fetch: { start: 'origin/feature' }, resolves: true, ...gits(notHere) }), [checkout(custom)]],
  // One that is nowhere yet begins at the base.
  ...[
    {}, { classify: { kind: 'tag', ref: 'refs/tags/v1', sha: 'a' } }, { classify: { kind: 'commit', sha: 'abcd' } }, { classify: { kind: 'branch', localSha: 'a', remoteSha: null } }, { classify: { kind: 'branch', localSha: null, remoteSha: 'b' } },
    { fetch: by({ trunk: { start: 'origin/trunk' } }), resolves: true, classify: { kind: 'branch', localSha: 'a', remoteSha: 'b' } },
    { fetch: by({ trunk: { start: 'origin/trunk' } }), resolves: true, preferred: 'refs/heads/trunk' },
    { fetch: by({ trunk: { start: 'origin/trunk' } }), classify: { kind: 'branch', localSha: 'a', remoteSha: 'b' } }, { fetch: by({ trunk: { reason: 'network' } }) },
  ].map((answers): [GitWorld, Call[]] => [given({ ...gits(nowhere), ...answers }), [checkout(custom, { projectId: 'p' })]]),
  [given(gits(nowhere)), [checkout({ ...custom, base_branch: 'release' }), checkout({ ...custom, base_branch: 'feature' })]],
  [given({ ...gits(nowhere), fetch: { start: 'origin/feature' }, resolves: true }), [checkout({ ...custom, base_branch: 'feature' })]],
  [given(gits({ ...notHere, 'branch feature origin/feature': throws('git said no') })), [checkout(custom)]],
  // The base branch itself.
  [given({ fetch: { start: 'origin/release' }, resolves: true, line: { jobsAhead: 1, runningLabel: 'a', runningElapsedMs: 1 } }), [checkout({ base_branch: 'release' }, { ...heard, signal: true })]],
  [given({ fetch: { start: 'origin/release' }, resolves: true, ...gits({ 'merge --ff-only origin/release': throws('It diverged') }) }), [checkout({ base_branch: 'release', branch_name: 'fix-it-task-123' })]],
  [given({ fetch: { start: 'origin/release' } }), [checkout({ base_branch: 'release' })]],
  [given({ fetch: { reason: 'timeout' } }), [checkout({ base_branch: 'release' }, { projectId: 'p' })]],
  ...[{ kind: 'tag', ref: 'refs/tags/v1', sha: 'a' }, { kind: 'commit', sha: 'abcd' }].map((classify): [GitWorld, Call[]] => [given({ classify }), [checkout({ base_branch: 'v1' })]]),
  // It fails, or is called off.
  ...[custom, { base_branch: 'release' }].flatMap((changes) => [{ switch: throws('Your local changes would be overwritten') }, { manager: throws('no folder') }, { lock: throws('Git queue cleared (project closed)') }].map((failing): [GitWorld, Call[]] => [
    given(failing), [checkout(changes, { heard: true })],
  ])),
  ...[custom, { base_branch: 'release' }].map((changes): [GitWorld, Call[]] => [given({ fetch: after(100) }), [checkout(changes, { heard: true, signal: true }), ['abort'], ['tick', 100]]]),
  // Another agent works there, from the start or by the time of the switch.
  ...[custom, { base_branch: 'release' }].flatMap((changes): Array<[GitWorld, Call[]]> => [
    [given({ sessions: [works('other-task-long-id')] }), [checkout(changes, { heard: true })]],
    [given({ fetch: after(100) }), [checkout(changes, { heard: true }), now('sessions', [works('other-task-long-id')]), ['tick', 100]]],
  ]),
  [given({ sessions: [works('other-task-long-id')] }, {}, { sql: { p: [...board(), taskRow('other-task-long-id', { display_id: 13, title: 'Add a page' })] } }), [checkout(custom), ['sql', "UPDATE tasks SET title = '' WHERE display_id = 13"], checkout(custom)]],
  [given({ sessions: [works('other-task-long-id')] }, {}, { open: { id: null, path: null } }), [checkout(custom)]],
  [given({ sessions: [works('other-task-long-id')] }, {}, { open: { id: 'nowhere', path: '/x' } }), [checkout(custom)]],
  [given({ sessions: [works('terminal', { transient: true })] }), [checkout(custom)]],
  [given({ sessions: [works(TASK)] }), [checkout(custom)]],
  // Two tasks switch at once. The agent of the first runs by the time the second gets its turn.
  [given({ lock: { $each: [null, after(100)] } }), [checkout(custom, { heard: true }), checkout({ id: 'other-task-long-id', base_branch: 'release' }, { heard: true }), now('sessions', [works(TASK)]), ['tick', 100]]],
  // Neither has an agent yet, so both switch.
  [given({ lock: { $each: [null, after(100)] } }), [checkout(custom), checkout({ id: 'other-task-long-id', base_branch: 'release' }), ['tick', 100]]],
];

const occupant = (directory: string, excluded: string | null = null): Call => ['occupant', directory, excluded];
const there = (...changes: Array<Partial<Session>>) => ({ answers: { sessions: changes.map((change, index) => works(`t${index}`, { id: `s${index}`, ...change })) } });
const OCCUPANTS: Array<[GitWorld, Call[]]> = [
  [{}, [occupant('/app')]],
  [there({ workflowId: 'w' }, { shellFor: { kind: 'task', taskId: 't9' } } as Partial<Session>, { status: 'exited' }, { status: 'suspended' }, { cwd: '' }, { cwd: '/app/sub' }, { status: 'queued' }), [occupant('/app'), occupant('/app/'), occupant('/app/x/..'), occupant('/app/sub'), occupant('/APP'), occupant('/none')]],
  [there({ designAgentFor: 'drawn' } as Partial<Session>, {}), [occupant('/app'), occupant('/app', 'drawn'), occupant('/app', 't0'), occupant('/app', 't1')]],
  [there({ transient: true }), [occupant('/app'), occupant('/app', 't0'), occupant('/app', '')]],
  [there({ workflowId: '' }), [occupant('/app')]],
];
const WINDOWS_OCCUPANTS: Array<[GitWorld, Call[]]> = [
  [there({ cwd: 'C:\\App' }), [occupant('c:/app'), occupant('C:\\app\\'), occupant('C:\\App\\sub'), occupant('D:\\App')]],
];

const blocked = (step: taskGit.SpawnFailureStep, fault: Fault, projectId: string | null = 'q', changes: Partial<Task> = {}, startPath?: LaunchStartPath): Call => ['blocked', step, fault, projectId, changes, ...(startPath ? [startPath] : [])];
const branches = Array.from({ length: 40 }, (_, index) => `feature/branch-number-${index}`).join(', ');
const MESSAGES = [
  "fatal: 'some-branch' is already used by worktree at '/repo'", 'Your local changes would be overwritten', "Cannot create worktree: this task's base branch 'nope' does not exist.", 'cannot checkout it', 'Cannot check out it', 'cannot createit', 'fatal: the first line\nhint: a second line', '',
  '  \nsecond', 'x'.repeat(5000), `Cannot create worktree: this task's base 'nope' is not a branch, tag or commit, locally or on origin. Pick a different base for the task, or create the branch. Branches found: ${branches}`,
  Array.from({ length: 60 }, (_, index) => `token${index}`).join(' '),
];
const notice = { projectId: 'p', taskId: TASK, taskTitle: 'Fix it', lastActiveAt: null };
const warning = (projectId: string | null, key = 'network', kind?: SpawnWarningKind): Call => ['warning', 'It is old', projectId, key, ...(kind ? [kind] : [])];
const NOTICES: Array<[GitWorld, Call[]]> = [
  [given(), (['worktree', 'checkout', 'agent'] as const).flatMap((step) => MESSAGES.map((message) => blocked(step, { kind: 'plain', message })))],
  [given(), [
    ...(['worktree', 'checkout', 'agent'] as const).flatMap((step) => ['blocked', 'terminal', 'cli', 'folder', 'script'].map((kind) => blocked(step, { kind, message: 'It ended' }))),
    blocked('checkout', { kind: 'blocked', title: 'Add a page' }), blocked('checkout', { kind: 'blocked', title: '' }),
    blocked('worktree', { kind: 'plain', message: 'x' }, null, { agent: 'claude' }), blocked('worktree', { kind: 'plain', message: 'x' }, 'q', { agent: 'claude', agent_override: 'codex' }, 'resume'), blocked('worktree', { kind: 'plain', message: 'x' }, '', { agent_override: '', agent: 'claude' }),
    now('shutting-down', true), blocked('worktree', { kind: 'plain', message: 'x' }),
  ]],
  [given({}, {}, { windowGone: true }), [blocked('worktree', { kind: 'plain', message: 'x' }), warning('q'), ['expired', notice], ['take-expired', 'p']]],
  [given({}, {}, { open: { id: null, path: null } }), [blocked('agent', { kind: 'plain', message: 'x' }, null), warning(null), warning('ambient'), warning('')]],
  [given(), [
    warning('q'), warning('q'), warning(null), warning('p'), warning('q', 'auth'), warning('r'), ['tick', 59_999], warning('q'), ['tick', 1], warning('q'), warning('q', 'setup', 'setup-script-failed'),
    now('shutting-down', true), warning('q', 'late'), now('shutting-down', false), warning('q', 'late'),
  ]],
  [given(), [['expired', notice], ['take-expired', 'p'], ['take-expired', 'p'], now('shutting-down', true), ['expired', notice], ['take-expired', 'p']]],
  [given(), ['plain', 'wrapped', 'wrapped folder', 'blocked', 'cli', 'folder'].flatMap((kind) => [['move-failure', { kind, message: 'git said no' }, { agent: 'claude' }], ['move-failure', { kind, message: 'x' }, { agent_override: 'codex' }, 'phone']] as Call[])],
  [given(), [['move-failure', { kind: 'plain', message: 'Worktree setup failed: by hand' }, {}]]],
];

const gitScenarios = (inputs: Array<[GitWorld, Call[]]>, platform = 'linux') => ({ ...scenarios(app, inputs), files: (world: GitWorld) => world.files ?? {}, platform });

/** Git runs nothing until the license of Xcode is accepted, so nobody knows whether there is a commit. */
export const refusedCheckouts = {
  'task-branches-refused': gitScenarios([custom, { base_branch: 'release' }, {}].map((changes) => [given({ 'has-commits': throws("You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license'.\n") }), [checkout(changes, { heard: true })]])),
};

export default {
  'task-worktrees': gitScenarios(WORKTREES),
  'worktree-scripts': gitScenarios(SCRIPTS),
  'spares-adopted': gitScenarios(SPARES),
  'base-drifts': gitScenarios(DRIFTS),
  'task-branches': gitScenarios(BRANCHES),
  'directory-occupants': gitScenarios(OCCUPANTS),
  'directory-occupants-windows': gitScenarios(WINDOWS_OCCUPANTS, 'win32'),
  'spawn-notices': gitScenarios(NOTICES),
};
