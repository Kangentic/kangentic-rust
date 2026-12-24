// A board, a platform and a git that answer from a script, and a time that only passes when a step says so.
import type Database from 'better-sqlite3';
import { PATHS } from '../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../src/main/db/database';
import { TaskRepository } from '../../../src/main/db/repositories/task-repository';
import { getCurrentProjectLogName } from '../../../src/main/diagnostics/project-log-context';
import { invalidateRemoteUrlsCache } from '../../../src/main/git/git-remotes';
import type { IpcContext } from '../../../src/main/ipc/ipc-context';
import { forgetPRLinkOnTodoReset } from '../../../src/main/pr/pr-link-reset';
import {
  autoLinkPRForTask, cancelPendingVerdictRepolls, cancelVerdictRepollsForTask, lastPRCheckAt, linkPR, linkPRForTask, recordPushedBranchForSession,
  type PRLinkDeps, type PRLinkResult,
} from '../../../src/main/pr/pr-linking';
import { listRefreshEligibleTasks } from '../../../src/main/pr/pr-refresh';
import { prRefreshScheduler } from '../../../src/main/pr/pr-refresh-scheduler';
import { listTaskPrChecks, sendFailedPrChecks } from '../../../src/main/pr/failed-checks-delivery';
import { registeredPRConnectors } from '../../../src/main/pr/pr-registry';
import { prReporter } from '../../../src/main/pr/pr-report';
import { linkPromotedPullRequest } from '../../../src/main/pr/promoted-pull-request';
import type { PRChecks, PRConnector, PRCreateBlock, PRResolveOptions, ResolvedPR } from '../../../src/main/pr/shared/pr-connector';
import { PRCreateError, PRResolverTransientError, PRResolverUnavailableError, PRSignInRequiredError } from '../../../src/main/pr/shared/pr-errors';
import { setOffMainExecutor } from '../../../src/main/utility-process/off-main-exec';
import type { Project, Task } from '../../../src/shared/types';
import { outcomeOf, START, type Step } from './outside';

type Row = Record<string, unknown>;

/** What the platform knows of a pull request, how a lookup fails, what git prints, or how it fails. A lookup with `after` takes that long. */
export type Reply =
  | { number: number; state?: string; repository?: string; ready?: string; head?: unknown; after?: number }
  | { fails: 'transient' | 'unavailable' | 'sign-in' | 'refused' | 'broken'; text: string; after?: number }
  | { list: PRChecks }
  | { log: string }
  | { blocked: PRCreateBlock }
  | { after: number }
  | string
  | { stderr: string };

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
}

export const APP = 'https://git.test/team/app.git';
export const pull = (number: number, repository = 'team/app') => `https://git.test/${repository}/pull/${number}`;

const TABLE = 'SELECT * FROM tasks ORDER BY rowid';
const PROJECTS = [{ id: 'p', name: 'App', path: '/repo' }, { id: 'q', name: 'Other', path: '/repo' }] as Project[];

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
  const real = { now: Date.now, setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, report: prReporter.report, log: console.log, warn: console.warn, error: console.error };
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
  const replyTo = (line: string): Reply | undefined => {
    asked.push(line);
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
    extract: (text) => {
      const found = [...text.matchAll(/https:\/\/git\.test\/[\w/-]+\/pull\/(\d+)/g)].at(-1);
      return found ? { url: found[0], number: Number(found[1]) } : null;
    },
    pullRequestRepository: (url) => /^https:\/\/git\.test\/(.+)\/pull\/\d+$/.exec(url)?.[1] ?? null,
    remoteRepository: (url) => /^https:\/\/git\.test\/(.+)\.git$/.exec(url)?.[1] ?? null,
    commitWebUrl: ([url], sha) => `${url.replace(/\.git$/, '')}/commit/${sha}`,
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
  const context = {
    get currentProjectId() { return currentProjectId; },
    get currentProjectPath() { return currentProjectId && '/repo'; },
    mainWindow: { isDestroyed: () => false, webContents: { send: (...sent: unknown[]) => asked.push(`send ${JSON.stringify(sent)}`) } },
    boardEvents: { emitBoardChanged: (event: unknown) => asked.push(`changed ${JSON.stringify(event)}`) },
    sessionManager: { getSessionProjectId: (id: string) => (id.startsWith('session') ? 'p' : undefined), findLiveSessionByTaskId: () => undefined },
    projectRepo: { getById: (id: string) => PROJECTS.find((project) => project.id === id) },
    configManager: { getEffectiveConfig: () => ({ git: { defaultBaseBranch: 'main', prAutoRefresh: false, prBypassCountsAsReady: false, ...board.git } }) },
    boardConfigManager: { getDefaultBaseBranchForPath: () => board.boardBase },
  } as unknown as IpcContext;

  const run = async ([step, ...given]: Step): Promise<unknown> => {
    const [first, second] = given as string[];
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
      // No agent runs, so the message is held, and read back from there.
      case 'checks message': {
        const { count } = await sendFailedPrChecks(context, first, second);
        const held = getProjectDb('p').prepare('SELECT message FROM session_messages_sent').all() as Row[];
        getProjectDb('p').exec('DELETE FROM session_messages_sent');
        return [count, ...held.map(({ message }) => message)];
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
  prReporter.report = ((error: unknown, { tags }: { tags: Record<string, string> }) => asked.push(`report ${tags.stage} ${(error as Error).name}`)) as unknown as typeof prReporter.report;
  setOffMainExecutor(async (request) => {
    if (request.kind !== 'execFile') throw new Error(request.kind);
    if (request.args.includes('remote')) {
      if (remotes) return { ok: true, stdout: remotes.map((url, index) => `${index === 0 ? 'origin' : `other${index}`}\t${url} (fetch)`).join('\n'), stderr: '' };
      return { ok: false, error: { message: 'no', exitCode: 128, killed: false, signal: null, stdout: '', stderr: 'no' } } as never;
    }
    const reply = replyTo(`${request.file} ${request.args.join(' ')}`);
    if (typeof reply === 'string') return { ok: true, stdout: reply, stderr: '' };
    return { ok: false, error: { message: 'no', exitCode: 1, killed: false, signal: null, stdout: '', stderr: (reply as { stderr?: string })?.stderr ?? 'no' } } as never;
  });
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
      if (step[0] === 'wait') {
        await pass(step[1] as number);
        await pass(1);
        told.push({ asked: [...asked, ...ends], changes: changes() });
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
      told.push({ asked: [...asked, ...ends], ...(ended ?? { goesOn: true }), changes: changes() });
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
