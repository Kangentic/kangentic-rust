// A board, a platform and a git that answer from a script, and a time that only passes when a step says so.
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import type Database from 'better-sqlite3';
import { setAccountService } from '../../../../src/main/accounts/account-service';
import { agentRegistry } from '../../../../src/main/agent/agent-registry';
import { resetAutomationAgentCacheForTests } from '../../../../src/main/automations/automation-agent';
import { PATHS } from '../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../src/main/db/database';
import { TaskRepository } from '../../../../src/main/db/repositories/task-repository';
import { getCurrentProjectLogName } from '../../../../src/main/diagnostics/project-log-context';
import { resolveGitTarget } from '../../../../src/main/git-actions/action-target';
import { draftGitText, resetGitDraftsForTests } from '../../../../src/main/git-actions/draft-text';
import { gitActionsReporter } from '../../../../src/main/git-actions/failure-delivery';
import { commitTarget, createPullRequestForTarget, pullPullRequestForTarget, pushTarget } from '../../../../src/main/git-actions/git-actions';
import { invalidateRemoteUrlsCache } from '../../../../src/main/git/git-remotes';
import type { IpcContext } from '../../../../src/main/ipc/ipc-context';
import { PasteSubmitError } from '../../../../src/main/pty/paste-engine';
import { forgetPRLinkOnTodoReset } from '../../../../src/main/pr/pr-link-reset';
import {
  autoLinkPRForTask, cancelPendingVerdictRepolls, cancelVerdictRepollsForTask, lastPRCheckAt, linkPR, linkPRForTask, recordPushedBranchForSession,
  type PRLinkDeps, type PRLinkResult,
} from '../../../../src/main/pr/pr-linking';
import { listRefreshEligibleTasks } from '../../../../src/main/pr/pr-refresh';
import { prRefreshScheduler } from '../../../../src/main/pr/pr-refresh-scheduler';
import { listTaskPrChecks, sendFailedPrChecks } from '../../../../src/main/pr/failed-checks-delivery';
import { registeredPRConnectors } from '../../../../src/main/pr/pr-registry';
import { prReporter } from '../../../../src/main/pr/pr-report';
import { linkPromotedPullRequest } from '../../../../src/main/pr/promoted-pull-request';
import type { PRChecks, PRConnector, PRCreateBlock, PRResolveOptions, ResolvedPR } from '../../../../src/main/pr/shared/pr-connector';
import { PRCreateError, PRResolverTransientError, PRResolverUnavailableError, PRSignInRequiredError } from '../../../../src/main/pr/shared/pr-errors';
import { setOffMainCliSpawner, type CliChildProcess } from '../../../../src/main/utility-process/off-main-cli';
import { setOffMainExecutor } from '../../../../src/main/utility-process/off-main-exec';
import type { GitActionTarget } from '../../../../src/shared/git/git-work-state';
import { stripAnsiControlCodes } from '../../../../src/shared/terminal/ansi-strip';
import type { Project, Session, Task } from '../../../../src/shared/types';
import { folderInMemory, outcomeOf, START, type Step } from './outside';

type Row = Record<string, unknown>;

/** What the platform knows of a pull request, how a lookup fails, what git prints, or how it fails. A lookup with `after` takes that long. */
export type Reply =
  | { number: number; state?: string; repository?: string; ready?: string; head?: unknown; after?: number }
  | { fails: 'transient' | 'unavailable' | 'sign-in' | 'refused' | 'broken'; text: string; after?: number }
  | { list: PRChecks }
  | { log: string }
  | { blocked: PRCreateBlock }
  /** What the Automation agent answers. */
  | { says: string }
  | { after: number }
  | string
  | { stderr: string; stdout?: string; exitCode?: number }
  /** While git runs, a session starts or the board changes. */
  | { prints: string; starts?: string; sql?: string };

/** The Automation agent of Settings, and what is wrong with it. */
export interface Helper { lacks?: 'model' | 'cli' | 'answers' | 'home'; account?: boolean }

/** A session, and what the app knows of it. It takes keys unless writable says no. Its agent launched when launches says yes, never does when it says no, and else is still at it. */
export type Running = Partial<Session> & { id: string; commandCwd?: string; activity?: string; held?: boolean; writable?: boolean; launches?: boolean; starting?: boolean; agent?: string };

export interface Board {
  /** The columns of each task that are not empty. */
  tasks: Row[];
  /** Null when git cannot say. */
  remotes?: string[] | null;
  /** A part of a question, then its answers. The last one stays. Without one a lookup finds nothing, and git fails. */
  answers?: Array<[string, ...Reply[]]>;
  /** What the project's settings say. */
  git?: { prAutoRefresh?: boolean; prBypassCountsAsReady?: boolean; defaultBaseBranch?: string };
  /** The base branch in the board file. */
  boardBase?: string;
  /** What the platform does not have. */
  lacks?: string[];
  sessions?: Running[];
  /** Pasting into a terminal fails, runs out of time, or stops before the first byte. */
  pasteFails?: 'odd' | 'timeout' | 'unwritten';
  helper?: Helper;
}

export const APP = 'https://git.test/team/app.git';
export const pull = (number: number, repository = 'team/app') => `https://git.test/${repository}/pull/${number}`;

const TABLE = 'SELECT * FROM tasks ORDER BY rowid';
const PROJECTS = [{ id: 'p', name: 'App', path: '/repo' }, { id: 'q', name: 'Other', path: '/repo' }] as Project[];

/** What the work state reads. The crate git-worktrees proves which reads those are, so a step on a checkout does not note them. */
const WORK_STATE = /^git (--no-optional-locks status|rev-list --count|for-each-ref|rev-parse --verify --quiet|merge-tree|merge-base|diff-tree|cat-file)/;

/** The sessions as the session manager tells of them. */
export const sessionsOf = (sessions: Running[]) => {
  const live = () => sessions.filter(({ status }) => status === 'running' || status === 'queued');
  const session = (id: string) => sessions.find((each) => each.id === id);
  return {
    listSessions: () => sessions,
    getSession: session,
    isWritable: (id: string) => session(id)?.writable !== false,
    findLiveSessionByTaskId: (id: string) => live().find((each) => each.taskId === id),
    findLiveCommandTerminalSession: (project: string, slot: string) => live().find((each) => each.projectId === project && each.commandTerminalSlot === slot),
    getSessionCommandCwd: (id: string) => session(id)?.commandCwd,
    getActivityCache: () => Object.fromEntries(sessions.map((each) => [each.id, each.activity])),
    getSessionActivity: (id: string) => session(id)?.activity,
    isTurnHeldByBackgroundWork: (id: string) => session(id)?.held ?? false,
    getSessionAgentName: (id: string) => session(id)?.agent,
    agentStartPending: (id: string) => session(id)?.starting ?? false,
    awaitAgentLaunched: (id: string) => (({ launches }) => (launches === undefined ? new Promise(() => undefined) : Promise.resolve(launches)))(session(id)!),
    awaitInputReady: () => Promise.resolve(true),
    on: () => undefined,
    off: () => undefined,
  };
};

const resultOf = ({ status, task, message }: PRLinkResult) => [status, task && [task.id, task.pr_number, task.pr_state, task.pr_merge_readiness], message ?? null];
const turns = async () => {
  for (let turn = 0; turn < 50; turn++) await new Promise((resolve) => setImmediate(resolve));
};

let casesPlayed = 0;
let hintsFlushed = 0;

export async function playBoard(board: Board, steps: Step[]): Promise<unknown[]> {
  // The code remembers when it looked, so each case has a day of its own.
  const start = START + 86_400_000 * ++casesPlayed;
  let clock = start;
  let asked: string[] = [];
  // The steps that end later. They are told after what was asked, because how the two mix is chance.
  let ends: string[] = [];
  let currentProjectId: string | null = 'p';
  let timers: Array<{ at: number; work: () => void }> = [];
  let remotes: string[] | null = [APP];
  const real = { now: Date.now, setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, report: prReporter.report, gitReport: gitActionsReporter.report, log: console.log, warn: console.warn, error: console.error };
  const connectors = registeredPRConnectors as PRConnector[];
  const realConnectors = [...connectors];

  /** Lets time pass, and does what comes due in its order. */
  const pass = async (milliseconds: number) => {
    const until = clock + milliseconds;
    for (;;) {
      const next = timers.reduce<(typeof timers)[number] | null>((first, timer) => (timer.at <= until && (!first || timer.at < first.at) ? timer : first), null);
      if (!next) break;
      timers = timers.filter((timer) => timer !== next);
      clock = Math.max(clock, next.at);
      next.work();
      await turns();
    }
    clock = until;
  };
  const answers = (board.answers ?? []).map(([part, ...rest]) => ({ part, left: rest }));
  let isOnCheckout = false;
  const replyTo = (line: string, folder?: string): Reply | undefined => {
    if (!isOnCheckout || !WORK_STATE.test(line)) asked.push(folder ? `${folder.replaceAll('\\', '/')}> ${line}` : line);
    const found = answers.find(({ part }) => line.includes(part));
    return found && (found.left.length > 1 ? found.left.shift()! : found.left[0]);
  };
  const answer = async (line: string): Promise<Record<string, unknown>> => {
    const reply = (replyTo(line) ?? {}) as Record<string, unknown>;
    if (reply.after) await new Promise<void>((resolve) => setTimeout(resolve, reply.after as number));
    const text = reply.text as string;
    if (reply.fails === 'transient') throw new PRResolverTransientError(text);
    if (reply.fails === 'unavailable') throw new PRResolverUnavailableError(text);
    if (reply.fails === 'sign-in') throw new PRSignInRequiredError(text);
    if (reply.fails === 'refused') throw new PRCreateError(text);
    if (reply.fails) throw new TypeError(text);
    return reply;
  };
  const lookup = async (line: string, options: PRResolveOptions | undefined): Promise<ResolvedPR | null> => {
    const reply = await answer(`${line} for ${options?.lookupCaller ?? 'nobody'}${options?.bypassCountsAsReady ? ' bypassing' : ''}`);
    if (reply.number === undefined) return null;
    return {
      number: reply.number, state: reply.state ?? 'open', url: pull(reply.number as number, reply.repository as string | undefined),
      ...(reply.ready ? { mergeReadiness: reply.ready } : {}), ...(reply.head ? { head: reply.head } : {}),
    } as ResolvedPR;
  };
  const platform: PRConnector = {
    name: 'Git',
    matchesRemote: (urls) => urls.some((url) => url.includes('git.test')),
    matchesCommand: (command) => command.includes('open-pull'),
    // Without the control codes, as the real platforms do.
    extract: (text) => {
      const found = [...stripAnsiControlCodes(text).matchAll(/https:\/\/git\.test\/[\w/-]+\/pull\/(\d+)/g)].at(-1);
      return found ? { url: found[0], number: Number(found[1]) } : null;
    },
    pullRequestRepository: (url) => /^https:\/\/git\.test\/(.+)\/pull\/\d+$/.exec(url)?.[1] ?? null,
    remoteRepository: (url) => /^https:\/\/git\.test\/(.+)\.git$/.exec(url)?.[1] ?? null,
    commitWebUrl: ([url], sha) => `${url.replace(/\.git$/, '')}/commit/${sha}`,
    headRepositoryUrl: (_origin, repository) => `https://git.test/${repository}.git`,
    verifiesCommitOwnership: true,
    resolveForBranch: (cwd, branch, base, options) => lookup(`${cwd}> branch ${branch} into ${base ?? 'any'}`, options),
    resolveByNumber: (cwd, number, options) => lookup(`${cwd}> number ${number}`, options),
    resolveByCommit: (cwd, sha, hint, options) => lookup(`${cwd}> commit ${sha} of ${hint ?? 'any'}`, options),
    resolveByUrl: (url, cwd, options) => lookup(`${cwd}> url ${url}`, options),
    listChecks: async (cwd, number) => ((await answer(`${cwd}> checks of ${number}`)).list ?? null) as PRChecks | null,
    fetchCheckLog: async (cwd, number, check, maxChars) => ((await answer(`${cwd}> log of ${check.id} of ${number} up to ${maxChars}`)).log ?? null) as string | null,
    createPullRequest: async (cwd, input) => ((number) => ({ number, url: pull(number) }))((await answer(`${cwd}> create ${JSON.stringify(input)}`)).number as number),
    createBlockedReason: async (cwd) => ((await answer(`${cwd}> blocked`)).blocked ?? null) as PRCreateBlock | null,
  };
  for (const method of board.lacks ?? []) Reflect.deleteProperty(platform, method);

  const gone = new Set<string>();
  const read = (): Row[] => (gone.has('p') ? [] : getProjectDb('p').prepare(TABLE).all() as Row[]);
  let before: Row[] = [];
  /** The messages that wait for a task's next agent since the last step. */
  const held = () => {
    if (gone.has('p')) return {};
    const rows = getProjectDb('p').prepare('SELECT task_id, message FROM session_messages_sent').all() as Row[];
    getProjectDb('p').exec('DELETE FROM session_messages_sent');
    return rows.length > 0 ? { held: rows.map((row) => [row.task_id, row.message]) } : {};
  };
  /** The runs of the Automation agent that were written down since the last step. */
  const calls = () => {
    if (gone.has('p')) return {};
    const rows = getProjectDb('p').prepare('SELECT job, task_id, swimlane_id, agent, requested_model, model, effort, input_tokens, outcome, detail FROM background_calls').all() as Row[];
    getProjectDb('p').exec('DELETE FROM background_calls');
    return rows.length > 0 ? { calls: rows.map((row) => Object.values(row)) } : {};
  };
  /** The columns that changed since the last step, by task. */
  const changes = () => {
    const after = read();
    const changed = after.flatMap((row, index) => {
      const columns = Object.entries(row).filter(([column, value]) => column !== 'updated_at' && value !== before[index]?.[column]);
      return columns.length > 0 ? [[row.id, Object.fromEntries(columns)]] : [];
    });
    before = after;
    return Object.fromEntries(changed);
  };
  const tasks = () => new TaskRepository(getProjectDb('p'));
  const sessions = (board.sessions ?? []).map((session) => ({ ...session }));
  const context = {
    get currentProjectId() { return currentProjectId; },
    get currentProjectPath() { return currentProjectId && '/repo'; },
    mainWindow: { isDestroyed: () => false, webContents: { send: (...sent: unknown[]) => asked.push(`send ${JSON.stringify(sent)}`) } },
    boardEvents: { emitBoardChanged: (event: unknown) => asked.push(`changed ${JSON.stringify(event)}`) },
    sessionManager: { ...sessionsOf(sessions), getSessionProjectId: (id: string) => (id.startsWith('session') ? 'p' : undefined) },
    terminalSubmitScheduler: { hasPending: () => false },
    terminalSubmit: {
      submitContent: async (id: string, message: string, { bracketed, source, verifier, automated, clearanceTimeoutMs }: Record<string, unknown>) => {
        asked.push(`submit to ${id} ${JSON.stringify([source, bracketed ?? false, automated ?? false, clearanceTimeoutMs ?? null, verifier !== undefined])} ${message}`);
        if (board.pasteFails === 'timeout') throw new PasteSubmitError('timeout', 'too late');
        if (board.pasteFails === 'unwritten') throw new PasteSubmitError('aborted', 'too early', { beforeWrite: true });
        if (board.pasteFails) throw new TypeError('no terminal');
      },
    },
    projectRepo: { getById: (id: string) => PROJECTS.find((project) => project.id === id) },
    configManager: { getEffectiveConfig: () => ({ agent: { cliPaths: {} }, automation: board.helper && { agent: 'helper', model: board.helper.lacks === 'model' ? null : 'small', effort: 'low' }, git: { defaultBaseBranch: 'main', prAutoRefresh: false, prBypassCountsAsReady: false, ...board.git } }) },
    boardConfigManager: { getDefaultBaseBranchForPath: () => board.boardBase },
  } as unknown as IpcContext;

  const run = async ([step, ...given]: Step): Promise<unknown> => {
    const [first, second] = given as string[];
    const resolved = () => resolveGitTarget(context, given[0] as GitActionTarget);
    switch (step) {
      case 'link': return resultOf(await linkPR(context, { caller: 'person', ...(given[0] as object) }));
      // As a caller with settings of its own does it.
      case 'link with': return resultOf(await linkPRForTask(first, {
        tasks: tasks(), projectPath: '/repo', onLinked: (task) => asked.push(`linked ${task.id}`), onRepollLinked: (task) => asked.push(`linked later ${task.id}`), ...(given[1] as object),
      } as PRLinkDeps));
      case 'auto': return autoLinkPRForTask(context, first, second);
      case 'pushed': return recordPushedBranchForSession(context, first, second);
      case 'forget': return forgetPRLinkOnTodoReset(context, tasks(), { ...tasks().getById(first)!, ...(given[1] as object) } as Task, 'p');
      case 'promote': return (await linkPromotedPullRequest(tasks(), first, second, given[2] as string | null))?.pr_url;
      case 'checks': return listTaskPrChecks(context, first, second);
      case 'commit': return commitTarget(context, resolved(), given[1] as never);
      case 'push': return pushTarget(context, resolved());
      case 'pull': return pullPullRequestForTarget(context, resolved());
      case 'create': return createPullRequestForTarget(context, resolved(), given[1] as never);
      case 'draft': return draftGitText(context, resolved(), given[1] as never);
      case 'send checks': return sendFailedPrChecks(context, first, second);
      // No agent runs, so the message is held, and read back from there.
      case 'checks message': {
        const { count } = await sendFailedPrChecks(context, first, second);
        const messages = getProjectDb('p').prepare('SELECT message FROM session_messages_sent').all() as Row[];
        getProjectDb('p').exec('DELETE FROM session_messages_sent');
        return [count, ...messages.map(({ message }) => message)];
      }
      case 'eligible': return listRefreshEligibleTasks(context, first).map((task) => task.id);
      case 'checked': return ((at) => (at === undefined ? null : at - start))(lastPRCheckAt(first));
      case 'cancel': return first ? cancelVerdictRepollsForTask(first) : cancelPendingVerdictRepolls();
      case 'start': return prRefreshScheduler.startForProject(context, PROJECTS.find((project) => project.id === first)!);
      case 'stop': return prRefreshScheduler.stop(first);
      case 'open': currentProjectId = given[0] as string | null; return undefined;
      case 'sql': getProjectDb('p').exec(first); return undefined;
      case 'delete project': closeProjectDb('p'); gone.add('p'); return undefined;
      default: throw new Error(step);
    }
  };

  Object.assign(PATHS, { configDir: '/data', projectDb: (id: string) => { if (id === 'broken') throw new Error('no database'); return ':memory:'; } });
  Date.now = () => clock;
  globalThis.setTimeout = ((work: () => void, delay = 0) => {
    const timer = { at: clock + delay, work, unref: () => timer };
    timers.push(timer);
    return timer;
  }) as unknown as typeof setTimeout;
  globalThis.clearTimeout = ((timer: unknown) => { timers = timers.filter((other) => other !== timer); }) as typeof clearTimeout;
  const noting = (level: string) => (...parts: unknown[]) => {
    const text = parts.map((part) => (part instanceof Error ? part.message : String(part))).join(' ');
    if (/^\[(pr-|TASK_MOVE)/.test(text)) asked.push(`${level}${getCurrentProjectLogName() ? ` ${getCurrentProjectLogName()}` : ''}: ${text}`);
  };
  Object.assign(console, { log: noting('info'), warn: noting('warn'), error: noting('error') });
  const noteReport = ((error: unknown, { tags }: { tags: Record<string, string> }) => asked.push(`report ${tags.stage} ${(error as Error).name}`)) as unknown as typeof prReporter.report;
  prReporter.report = noteReport;
  gitActionsReporter.report = noteReport;
  // git as a run whose output is followed.
  setOffMainCliSpawner((command, given, { cwd }) => {
    const child = Object.assign(new EventEmitter(), { stdout: new EventEmitter(), stderr: new EventEmitter(), stdin: { end: () => undefined }, pid: 1, exitCode: null, signalCode: null, kill: () => true });
    const args = given.map((argument, index) => (given[index - 1] === '-F' ? `<${fs.readFileSync(argument, 'utf8')}>` : argument));
    const line = `${command} ${args.join(' ')}`;
    const reply = replyTo(line, cwd) ?? { stderr: 'no' };
    const { prints, stdout, stderr, exitCode, starts, sql } = (typeof reply === 'string' ? { prints: reply } : reply) as { prints?: string; stdout?: string; stderr?: string; exitCode?: number; starts?: string; sql?: string };
    if (sql) getProjectDb('p').exec(sql);
    for (const session of sessions) if (session.id === starts) session.status = 'running';
    setImmediate(() => {
      child.stdout.emit('data', Buffer.from(prints ?? stdout ?? ''));
      child.stderr.emit('data', Buffer.from(stderr ?? ''));
      child.emit('close', prints === undefined ? exitCode ?? 1 : 0, null);
    });
    return child as unknown as CliChildProcess;
  });
  Object.defineProperty(Object.prototype, 'mkdtemp', { configurable: true, writable: true, value: folderInMemory });
  setOffMainExecutor(async (request) => {
    if (request.kind !== 'execFile') throw new Error(request.kind);
    if (request.args.includes('remote')) {
      if (remotes) return { ok: true, stdout: remotes.map((url, index) => `${index === 0 ? 'origin' : `other${index}`}\t${url} (fetch)`).join('\n'), stderr: '' };
      return { ok: false, error: { message: 'no', exitCode: 128, killed: false, signal: null, stdout: '', stderr: 'no' } } as never;
    }
    const reply = replyTo(`${request.file} ${request.args.join(' ')}`, request.options.cwd as string | undefined);
    if (typeof reply === 'string') return { ok: true, stdout: reply, stderr: '' };
    return { ok: false, error: { message: 'no', exitCode: 1, killed: false, signal: null, stdout: '', stderr: (reply as { stderr?: string })?.stderr ?? 'no' } } as never;
  });
  const { helper } = board;
  const adapter = {
    name: 'helper', displayName: 'Helper', accounts: { kind: 'folder' }, answerCapabilities: { streaming: false, search: false, model: true, effort: true, defaultEffort: 'low' },
    detect: async () => (helper?.lacks === 'cli' ? { found: false, path: null } : { found: true, path: '/bin/helper' }),
    discoverCapabilities: async () => ({ effortLevels: ['low'] }),
    getSubmissionVerifier: (kind: string) => (kind === 'paste' ? async () => true : null),
    answerFromContext: async (prompt: string, cliPath: string, cwd: string, model: string, { effort, runDirectory, onUsage, accountEnv }: { effort: string; runDirectory: string; onUsage: (usage: unknown) => void; accountEnv?: object }) => {
      onUsage({ model: 'small-1', inputTokens: 5, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null });
      const reply = await answer(`helper ${JSON.stringify([cliPath, path.basename(cwd), path.basename(runDirectory), model, effort, accountEnv ?? null])} ${prompt}`);
      return reply.says as string;
    },
  };
  if (helper?.lacks === 'answers') Reflect.deleteProperty(adapter, 'answerFromContext');
  Object.assign(agentRegistry, { list: () => ['helper'], get: (name: string) => (name === 'helper' ? adapter : undefined) });
  setAccountService(helper?.account ? { agentAccountKind: () => 'folder', runsWhereHomesDoNotReach: async () => false, resolveForSpawn: async () => ({ id: 'two', env: { HELPER_HOME: '/two' } }), checkPlanWhenInDoubt: async (id: string, why: string) => { asked.push(`check the plan of ${id} after a ${why}`); } } as never : null);
  const { mkdir } = fs.promises;
  if (helper?.lacks === 'home') fs.promises.mkdir = async () => { throw new Error('no room'); };
  resetAutomationAgentCacheForTests();
  resetGitDraftsForTests();
  const told: unknown[] = [];
  try {
    prRefreshScheduler.stop();
    invalidateRemoteUrlsCache();
    // The hints of earlier cases give way to 32 others.
    connectors.splice(0, connectors.length, { ...platform, resolveForBranch: async () => { throw new PRResolverUnavailableError(`flush ${hintsFlushed++}`); } } as PRConnector);
    for (let count = 0; count < 32; count++) {
      await linkPRForTask('flush', { tasks: { getById: () => ({ id: 'flush', branch_name: 'work', worktree_path: null }) } as unknown as TaskRepository, projectPath: '/repo', onLinked: () => undefined, force: true });
    }
    invalidateRemoteUrlsCache();
    if (board.remotes !== undefined) remotes = board.remotes;
    prRefreshScheduler.stop();
    connectors.splice(0, connectors.length, platform);

    for (const { id } of PROJECTS) closeProjectDb(id);
    const db = getProjectDb('p');
    setUp(db, board.tasks);
    before = read();
    for (const [index, step] of steps.entries()) {
      asked = [];
      ends = [];
      isOnCheckout = ['commit', 'push', 'pull', 'create', 'draft'].includes(step[0]);
      if (step[0] === 'wait') {
        await pass(step[1] as number);
        await pass(1);
        told.push({ asked: [...asked, ...ends], changes: changes(), ...held(), ...calls() });
        continue;
      }
      let outcome: object | null = null;
      let isWaited = true;
      void outcomeOf(() => run(step)).then((ended) => {
        outcome = ended;
        // It took so long that other steps came first.
        if (!isWaited) ends.push(`ended ${index} ${JSON.stringify(ended)}`);
      });
      await turns();
      isWaited = false;
      const ended = outcome;
      await pass(1);
      told.push({ asked: [...asked, ...ends], ...(ended ?? { goesOn: true }), changes: changes(), ...held(), ...calls() });
    }
    prRefreshScheduler.stop();
  } finally {
    connectors.splice(0, connectors.length, ...realConnectors);
    setOffMainExecutor(null);
    for (const { id } of PROJECTS) closeProjectDb(id);
    Date.now = real.now;
    Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout });
    Object.assign(console, { log: real.log, warn: real.warn, error: real.error });
    prReporter.report = real.report;
    gitActionsReporter.report = real.gitReport;
    setOffMainCliSpawner(null);
    fs.promises.mkdir = mkdir;
    Reflect.deleteProperty(agentRegistry, 'list');
    Reflect.deleteProperty(agentRegistry, 'get');
    setAccountService(null);
    Reflect.deleteProperty(Object.prototype, 'mkdtemp');
  }
  return told;
}

/** Three columns, and the tasks in Doing unless they say otherwise. */
export function setUp(db: Database.Database, tasks: Row[]): void {
  db.exec('DELETE FROM swimlanes');
  for (const [position, [id, role]] of [['todo', 'todo'], ['doing', null], ['done', 'done']].entries()) {
    db.prepare('INSERT INTO swimlanes (id, name, role, position, created_at) VALUES (?, ?, ?, ?, ?)').run(id, id, role, position, 't');
  }
  for (const [position, task] of tasks.entries()) {
    const row = { title: `Task ${task.id}`, swimlane_id: 'doing', position, display_id: position + 1, created_at: 't', updated_at: 't', ...task };
    const columns = Object.keys(row);
    db.prepare(`INSERT INTO tasks (${columns.join(', ')}) VALUES (${columns.map(() => '?').join(', ')})`).run(...Object.values(row));
  }
}
