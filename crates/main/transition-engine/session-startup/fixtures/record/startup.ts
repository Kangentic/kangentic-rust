import os from 'node:os';
import type { AgentAdapter, SpawnCommandOptions } from '../../../../../../src/main/agent/agent-adapter';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import type { ExpiredConversationRecapSources } from '../../../../../../src/main/agent/shared/expired-conversation-recap';
import { setAccountService, type AccountService } from '../../../../../../src/main/accounts/account-service';
import { resetIntervalSweepForTests } from '../../../../../../src/main/activity-engine/activity-interval-store';
import { initAnalytics } from '../../../../../../src/main/analytics/analytics';
import { UmamiClient } from '../../../../../../src/main/analytics/umami';
import { recapKindOf, resetRecapSessionsForTests } from '../../../../../../src/main/automations/turn-end/recap-turns';
import { onKangenticText } from '../../../../../../src/main/automations/turn-end/typed-message-ledger';
import type { ConfigManager } from '../../../../../../src/main/config/config-manager';
import { PATHS } from '../../../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../../../src/main/db/database';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { SwimlaneRepository } from '../../../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { setRemoteGitResolver, type RemoteGitRunner } from '../../../../../../src/main/git/remote-git';
import { setRemoteWorktreeResolver, type RemoteWorktreeBackend } from '../../../../../../src/main/git/remote-worktree';
import { registerMoveController, releaseMoveController } from '../../../../../../src/main/ipc/handlers/task-move-controllers';
import { registerResumeController, releaseResumeController } from '../../../../../../src/main/ipc/handlers/session-resume-controllers';
import { forgetPlanApprovalSpawn, setPlanApprovalModeResolver, spawnedSessionFor } from '../../../../../../src/main/plan-approval/plan-approval-spawns';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { resetHostFileSyncState } from '../../../../../../src/main/remote/host-file-sync';
import { createRemoteLaunchResolver, setRemoteLaunchResolver, type RemoteLaunchResolverDeps } from '../../../../../../src/main/remote/remote-launch';
import { setShuttingDown } from '../../../../../../src/main/shutdown-state';
import { autoSpawnTasks } from '../../../../../../src/main/transition-engine/session-startup/auto-spawn';
import { canRecreateWorktree } from '../../../../../../src/main/transition-engine/session-startup/missing-worktree';
import { prepareAgentSpawn, type StartupResume } from '../../../../../../src/main/transition-engine/session-startup/prepare-spawn';
import { resumeSuspendedSessions } from '../../../../../../src/main/transition-engine/session-startup/resume-suspended';
import { DEFAULT_CONFIG, type AppConfig, type Swimlane, type Task } from '../../../../../../src/shared/types';
import { Outside, scripts, settle, type Choices } from '../../../../accounts/fixtures/record/script';

/** One agent. `tests/recordings/agent.rs` of `accounts` builds the same from it. */
interface Agent {
  name: string;
  displayName: string;
  /** A conversation id before the start. */
  createsId?: boolean;
  freshPromptDelivery?: 'typed';
  resumePromptDelivery: 'command-line' | 'typed' | 'no-resume';
  restoresMode?: boolean;
  approvesPlans?: boolean;
  launchOptions?: Array<{ id: string; label: string; description: string; default: boolean }>;
  remoteCliName?: string;
  readsStatus?: boolean;
  /** What it says of a conversation that may be gone. */
  gone?: boolean | 'refused';
  exitSequence?: string[];
  env?: Record<string, string>;
  typesFirstPrompt?: boolean;
  /** A file in the home folder of a host that it writes for each start. */
  hostFile?: string;
}

/** What the rest of the app is and answers. */
interface World {
  agents: Agent[];
  /** Laid over the default settings. */
  config: object;
  defaults: { agent: string | null; model: string | null; effort: string | null };
  profiles: unknown[];
  mcp: { url: string; token: string } | null;
  shell: string;
  cliPaths: Record<string, string | null>;
  sessions: Array<{ id: string; taskId: string; status: string }>;
  moving: string[];
  resuming: string[];
  /** The state a started session is in, or how its start ends. */
  spawned: 'running' | 'queued' | 'exited' | 'aborted';
  account: { id: string; agent: string; kind: string; env: Record<string, string> } | null;
  /** The host the project is on. */
  host: string | null;
  /** Whose the worktree is there. */
  hostOwner: 'ours' | 'not-ours' | 'gone';
  /** The commit a branch is at in the repository. */
  branchSha: string | null;
  /** The sessions that run on the host. */
  alive: string[];
  adopts: boolean;
  planMode: string | null;
  recap: { summary: string | null; tail: string | null; git: { branch: string | null; commits: string[]; changes: string[] } | null };
  startsFirstAgents: boolean;
}

type Step =
  | { call: string; values: unknown[] }
  | { set: Partial<World> }
  | { sql: string }
  | { write: string; text: string }
  | { remove: string }
  | { hold: string }
  | { release: string }
  | { fail: string }
  /** No folder can be made from now on. */
  | { noFolders: true }
  | { shutdown: true };

type Plain = Record<string, unknown>;

const NOW = '2026-02-03T04:05:06.007Z';
const PROJECT = 'project-1';
const REPO = '/repo';
const TREES = '/repo/.kangentic/worktrees';
const MIRROR = '/config/mirror';

const diskNow = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer>; folders: Set<string> } }).portRecordFiles;

const world = (): World => ({
  agents: [
    { name: 'claude', displayName: 'Claude Code', createsId: true, resumePromptDelivery: 'command-line', restoresMode: true, approvesPlans: true, remoteCliName: 'claude', readsStatus: true, gone: false, exitSequence: ['\x03', '/exit\r'], env: { AGENT: 'claude' }, typesFirstPrompt: true },
    { name: 'codex', displayName: 'Codex', createsId: true, freshPromptDelivery: 'typed', resumePromptDelivery: 'typed', readsStatus: true, gone: true, launchOptions: [{ id: 'screen', label: 'Screen', description: 'A screen.', default: true }] },
    { name: 'gemini', displayName: 'Gemini', resumePromptDelivery: 'no-resume' },
  ],
  config: {},
  defaults: { agent: null, model: null, effort: null },
  profiles: [],
  mcp: { url: 'http://127.0.0.1:4100/mcp', token: 'secret' },
  shell: '/bin/bash',
  cliPaths: { claude: '/bin/claude', codex: '/bin/codex', gemini: '/bin/gemini' },
  sessions: [],
  moving: [],
  resuming: [],
  spawned: 'running',
  account: null,
  host: null,
  hostOwner: 'ours',
  branchSha: null,
  alive: [],
  adopts: true,
  planMode: null,
  recap: { summary: null, tail: null, git: null },
  startsFirstAgents: true,
});

/** Lays the members of `over` on `base`, objects into objects. */
function laid(base: unknown, over: unknown): unknown {
  if (typeof over !== 'object' || over === null || Array.isArray(over) || typeof base !== 'object' || base === null) return over;
  const all: Plain = { ...base };
  for (const [key, value] of Object.entries(over)) all[key] = laid(all[key], value);
  return all;
}

/** With the ids that were made up on the way counted in the order they are seen. A new database makes some of its own. */
function renamed(value: unknown): unknown {
  const seen: string[] = [];
  return JSON.parse(JSON.stringify(value).replace(/00000000-0000-4000-8000-\d{12}/g, (id) => {
    if (!seen.includes(id)) seen.push(id);
    return `id-${seen.indexOf(id) + 1}`;
  }));
}

/** With its keys in order, and without what is undefined. */
function sorted(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).filter(([, member]) => member !== undefined).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

/**
 * A failed start gives the host its files back in the background and reports the failure, and nothing waits for one
 * of the two before the other. So the report comes first here, whichever the engine of the day ran first. A pass asks
 * git for a recap in steps, and the first that names the base comes after the end of the conversation was asked for.
 */
function lined(told: unknown[]): unknown[] {
  const list = [...told] as unknown[][];
  for (let index = 1; index < list.length; index += 1) {
    if (list[index][0] === 'gitState' && list[index - 1][0] === 'tail') [list[index - 1], list[index]] = [list[index], list[index - 1]];
    if (list[index][0] === 'preflight' && list[index - 1][0] === 'readHostFile' && ['release', 'abandon'].includes(String(list[index - 2]?.[0]))) [list[index - 1], list[index]] = [list[index], list[index - 1]];
  }
  return list;
}

function adapterOf(agent: Agent, facts: () => World, outside: Outside): AgentAdapter {
  const { name } = agent;
  const adapter = {
    name,
    displayName: agent.displayName,
    sessionType: `${name}_agent`,
    supportsCallerSessionId: false,
    resumePromptDelivery: agent.resumePromptDelivery,
    ...(agent.freshPromptDelivery ? { freshPromptDelivery: agent.freshPromptDelivery } : {}),
    ...(agent.restoresMode ? { restoresPermissionModeOnResume: true } : {}),
    ...(agent.approvesPlans ? { supportsPlanAutoApproval: true } : {}),
    ...(agent.launchOptions ? { launchOptions: agent.launchOptions } : {}),
    ...(agent.remoteCliName ? { remoteCliName: agent.remoteCliName } : {}),
    ...(agent.exitSequence ? { getExitSequence: () => agent.exitSequence } : {}),
    ...(agent.typesFirstPrompt ? { firstPromptMayBeTyped: (options: SpawnCommandOptions) => options.prompt === undefined } : {}),
    runtime: agent.readsStatus ? { statusFile: { parseStatus: (raw: string) => (raw.startsWith('{') ? JSON.parse(raw) : null) } } : {},
    detect: (override: string | null) => outside.later('detect', [name, override], () => {
      const path = override ?? facts().cliPaths[name] ?? null;
      return { found: path !== null, path, version: path === null ? null : `${name} 1.2.3` };
    }),
    ensureTrust: (folder: string) => outside.later('trust', [name, folder], () => undefined),
    ...(agent.createsId ? {
      createSessionId: (cliPath: string, folder: string, place?: { kind: string } | null, target?: { url: string }, launch?: unknown) =>
        outside.later('createId', [name, cliPath, folder, place?.kind ?? null, target?.url ?? null, launch === undefined ? null : sorted(launch)], () => ({ agentSessionId: `new-${name}-talk`, outcome: 'ok' })),
    } : {}),
    abandonFreshSession: (id: string, target: { url: string }) => { outside.now('abandon', [name, id, target.url], () => undefined); },
    locateSessionHistoryFile: (id: string, folder: string) => outside.later('locate', [name, id, folder], () => `/home/dev/${id}.jsonl`),
    ...(agent.gone === undefined ? {} : {
      proveConversationGone: ({ agentSessionId, reportedPaths }: { agentSessionId: string; reportedPaths: string[] }) =>
        outside.later('gone', [name, agentSessionId, reportedPaths], () => (agent.gone === 'refused' ? { gone: false, refusedBy: 'root_unreadable' } : agent.gone)),
    }),
    ...(agent.hostFile ? { remoteFiles: () => ({ home: [agent.hostFile], project: [] }) } : {}),
    buildCommand: (options: SpawnCommandOptions) => outside.now('command', [name, sorted({
      ...options, cliTarget: options.cliTarget ? options.cliTarget.kind : options.cliTarget,
    })], () => {
      if (agent.hostFile && options.cliTarget) diskNow().files.set(`${MIRROR}/${agent.hostFile}`, Buffer.from('{"trusted":true}'));
      return `${options.agentPath} ${options.resume ? '--resume' : '--start'} ${options.sessionId ?? '-'}`;
    }),
    buildEnv: (options: SpawnCommandOptions) => outside.now('env', [name, options.ptySessionId], () => agent.env ?? null),
    removeHooks: (folder: string, id?: string) => { outside.now('release', [name, folder, id], () => undefined); },
  };
  return adapter as unknown as AgentAdapter;
}

function hostOf(facts: () => World, outside: Outside): RemoteLaunchResolverDeps {
  const refuse = (): never => { throw new Error('not asked here'); };
  return {
    remoteOfProjectPath: () => { const { host } = facts(); return host === null ? null : { hostId: host, path: '/srv/repo' }; },
    hostInfo: (hostId) => outside.later('hostInfo', [hostId], () => ({ home: '/home/dev', shellName: 'zsh' } as never)),
    readFile: (hostId, path) => outside.later('readHostFile', [hostId, path], () => ({ exists: false, content: null } as never)),
    writeFiles: (hostId, files) => outside.later('writeHostFiles', [hostId, files.map((file) => [file.path, file.content])], () => ({ written: files.length })),
    jsonPatch: refuse, removeFiles: refuse, pathPresence: refuse, runCommand: refuse,
    homeMirror: () => MIRROR,
    probeAgent: async () => ({ status: 'found' } as never),
    hostName: () => 'Lab box',
  };
}

const TABLES = { tasks: 'SELECT * FROM tasks ORDER BY rowid', sessions: 'SELECT * FROM sessions ORDER BY rowid', intervals: 'SELECT * FROM session_activity_intervals ORDER BY rowid' };

/** Drives the start of an app with the steps. The project's rows are in a database, and its folders on a disk, both in memory. */
async function runStartup(sql: string, start: Partial<World>, steps: Step[]): Promise<unknown[]> {
  const memory = diskNow();
  const outside = new Outside();
  const facts: World = { ...world(), ...start };
  const known = (): World => facts;
  const adapters = facts.agents.map((agent) => adapterOf(agent, known, outside));
  const real = {
    Proxy: globalThis.Proxy, get: agentRegistry.get, bySessionType: agentRegistry.getBySessionType, projectDb: PATHS.projectDb,
    warn: console.warn, track: UmamiClient.prototype.track, telemetry: process.env.KANGENTIC_TELEMETRY, homedir: os.homedir, retrieval: retrievalClient.call,
  };
  os.homedir = () => '/home/dev';
  // Whether the app is packaged is all that is asked of Electron. A packaged app logs no times.
  globalThis.Proxy = new Proxy(real.Proxy, {
    construct: (target, [inner, handler]) => new target(inner, {
      ...handler, get: (owner: object, key: string | symbol, receiver: unknown) => (key === 'isPackaged' ? true : handler.get ? handler.get(owner, key, receiver) : Reflect.get(owner, key, receiver)),
    }),
  });
  process.env.KANGENTIC_TELEMETRY = '1';
  initAnalytics();
  UmamiClient.prototype.track = (name?: string, props?: unknown) => {
    // What the report of a failed start counts belongs to that report.
    if (['unknown_agent', 'cli_not_found'].includes(String((props as { reason?: string } | undefined)?.reason))) outside.told.push(['count', name, props]);
  };
  console.warn = (...parts: unknown[]) => {
    const line = String(parts[0]);
    const failure = /^\[AGENT-LAUNCH\] stage=preflight cause=(\S+) agent=(\S+) agent_cli_version=(\S+)/.exec(line);
    if (failure) outside.told.push(['preflight', ...failure.slice(1), / error_type=(\S+)/.exec(line)?.[1] ?? null, / errno=(\S+)/.exec(line)?.[1] ?? null]);
  };
  Object.assign(agentRegistry, {
    get: (name: string) => adapters.find((adapter) => adapter.name === name),
    getBySessionType: (type: string) => adapters.find((adapter) => adapter.sessionType === type),
  });
  Object.defineProperty(PATHS, 'projectDb', { value: () => ':memory:', configurable: true });
  const commands = new Set<string>();
  const controllers = { moves: new Map<string, AbortController>(), resumes: new Map<string, AbortController>() };
  const holdTasks = (): void => {
    for (const [id, controller] of controllers.moves) releaseMoveController(id, controller);
    for (const [id, controller] of controllers.resumes) releaseResumeController(id, controller);
    controllers.moves = new Map(facts.moving.map((id) => [id, new AbortController()]));
    controllers.resumes = new Map(facts.resuming.map((id) => [id, new AbortController()]));
    for (const [id, controller] of controllers.moves) registerMoveController(id, controller);
    for (const [id, controller] of controllers.resumes) registerResumeController(id, controller);
  };
  try {
    closeProjectDb(PROJECT);
    resetIntervalSweepForTests();
    resetRecapSessionsForTests();
    resetHostFileSyncState();
    holdTasks();
    const db = getProjectDb(PROJECT);
    db.exec(sql);
    onKangenticText({ given: (project, session, text) => { outside.told.push(['typed', project, session, text]); }, notDelivered: () => undefined });
    setPlanApprovalModeResolver(() => facts.planMode as never);
    setRemoteLaunchResolver(createRemoteLaunchResolver(hostOf(known, outside)));
    setRemoteWorktreeResolver((path) => (facts.host === null ? null : {
      worktreeOwnership: (worktree: string, owner: unknown) => outside.later('ownership', [path, worktree, owner], () => facts.hostOwner),
    } as unknown as RemoteWorktreeBackend));
    // A pass makes the sources of its recaps itself, over the worker that reads conversations and over git.
    retrievalClient.call = ((method: string, asked: { taskId: string; agentSessionId: string; maxChars: number }) => (method === 'summary.forTask'
      ? outside.later('summary', [asked.taskId], () => facts.recap.summary)
      : outside.later('tail', [asked.agentSessionId, asked.maxChars], () => facts.recap.tail))) as unknown as typeof retrievalClient.call;
    const gitOfRecap = (directory: string, args: readonly string[]): string[] | null => {
      const { git } = facts.recap;
      if (git && args.includes('--abbrev-ref')) return [git.branch ?? ''];
      if (git && args.includes('log')) return git.commits;
      if (git && args.includes('status')) return git.changes;
      const base = String(args.at(-1));
      if (!git || !base.startsWith('origin/')) return null;
      outside.told.push(['gitState', directory, base.slice('origin/'.length)]);
      return ['c'.repeat(40)];
    };
    // Else the commit of a branch is all that is asked of git.
    setRemoteGitResolver((directory) => ({
      run: async (args: readonly string[]) => {
        const lines = gitOfRecap(directory, args);
        return lines ? { code: 0, stdout: Buffer.from(lines.join('\n')), stderr: '' } : branchSha(directory, args);
      },
    } as unknown as RemoteGitRunner));
    const branchSha = (directory: string, args: readonly string[]) => outside.later('branchSha', [directory, String(args.at(-1)).replace('refs/heads/', '')], () => (
        facts.branchSha === null ? { code: 1, stdout: Buffer.from(''), stderr: '' } : { code: 0, stdout: Buffer.from(`${facts.branchSha}\n`), stderr: '' }));
    setAccountService({
      resolveForSpawn: (...values: unknown[]) => outside.later('account', values.map((value) => (value === undefined ? 'none' : value)), () => facts.account),
      // A lookup that fails is reported and the session starts without an account. The service's own recordings cover the report.
      reportProblem: () => undefined,
    } as unknown as AccountService);
    const startSession = (session: { id: string; taskId: string }, status: string): { id: string; status: string } => {
      facts.sessions.push({ id: session.id, taskId: session.taskId, status });
      return { id: session.id, status };
    };
    const shown = ({ agentParser, ...input }: Plain): unknown => sorted({ ...input, hasParser: agentParser !== undefined });
    const manager = {
      listSessions: () => facts.sessions,
      hasSessionForTask: (id: string) => facts.sessions.some((session) => session.taskId === id),
      findLiveSessionByTaskId: (id: string) => facts.sessions.find((session) => session.taskId === id && ['running', 'queued'].includes(session.status)),
      registerSuspendedPlaceholder: (placeholder: Plain) => outside.now('placeholder', [sorted(placeholder)], () => { startSession({ id: `paused-${String(placeholder.taskId)}`, taskId: String(placeholder.taskId) }, 'suspended'); }),
      getShell: () => outside.later('shell', [], () => facts.shell),
      spawn: (input: Plain) => outside.later('spawn', [shown(input)], () => {
        if (facts.spawned === 'aborted') throw new DOMException('ended', 'AbortError');
        return startSession(input as { id: string; taskId: string }, facts.spawned);
      }),
      adoptRemoteSession: (input: Plain) => outside.later('adopt', [shown(input)], () => (facts.adopts ? startSession(input as { id: string; taskId: string }, 'running') : null)),
      reannounceOpenTurn: (id: string) => outside.now('reannounce', [id], () => undefined),
    } as unknown as SessionManager;
    const config = (): AppConfig => laid(DEFAULT_CONFIG, facts.config) as AppConfig;
    const configManager = {
      load: () => outside.now('loadConfig', [], config),
      getEffectiveConfig: (path: string) => outside.now('config', [path], config),
    } as unknown as ConfigManager;
    const recapSources: ExpiredConversationRecapSources = {
      readTaskSummary: (id) => outside.later('summary', [id], () => facts.recap.summary),
      readConversationTail: (id, most) => outside.later('tail', [id, most], () => facts.recap.tail),
      readGitState: (folder, base) => outside.later('gitState', [folder, base], () => facts.recap.git),
    };
    const server = () => (facts.mcp && { urlForProject: (id: string) => `${facts.mcp!.url}/${id}`, token: facts.mcp.token }) as never;
    const shared = () => [facts.defaults.agent, server(), facts.defaults.model, facts.defaults.effort, facts.profiles as never] as const;
    const calls: Record<string, (...values: never[]) => Promise<unknown>> = {
      auto: (lost: { tasks: string[]; sessions: string[] } | null) => autoSpawnTasks(PROJECT, REPO, manager, configManager, ...shared(), {
        ...(lost ? { lostScope: { taskIds: new Set(lost.tasks), lostSessionIds: new Set(lost.sessions) } } : {}),
        ...(facts.startsFirstAgents ? { startFirstAgent: (task: unknown, lane: string) => outside.later('firstAgent', [task, lane], () => undefined) } : {}),
      }),
      resume: (only: string[] | null, more: { regardless?: boolean; rejoins?: boolean; base?: string } = {}) => resumeSuspendedSessions(PROJECT, REPO, manager, configManager, ...shared(), {
        ...(only ? { onlySessionIds: new Set(only) } : {}),
        ...(more.regardless ? { resumeRegardless: true } : {}),
        ...(more.base ? { boardDefaultBaseBranch: more.base } : {}),
        ...(more.rejoins ? { rejoinRemote: { snapshot: (host) => outside.later('snapshot', [host], () => ({ sessions: facts.alive.map((sessionId) => ({ sessionId, alive: !sessionId.startsWith('dead') })) } as never)) } } : {}),
        onConversationExpired: (notice) => outside.now('expired', [notice], () => undefined),
        onOwedPromptReplayed: (replay) => outside.now('replayed', [replay], () => undefined),
        onMessagesOwed: (owed) => outside.now('owed', [owed], () => undefined),
      }),
      prepare: async (taskId: string, laneId: string | null, resume: StartupResume | null, more: { cwd?: string; base?: string; hasRecord?: boolean } = {}) => {
        const task = new TaskRepository(db).getById(taskId) as Task;
        const lane = laneId === null ? null : new SwimlaneRepository(db).getById(laneId) ?? null;
        const { agent, model, effort } = facts.defaults;
        const prepared = await prepareAgentSpawn({
          task, swimlane: lane, cwd: more.cwd ?? REPO, projectId: PROJECT, projectPath: REPO, effectiveConfig: config(),
          projectDefaultAgent: agent, projectDefaultModel: model, projectDefaultEffort: effort, resolvedShell: facts.shell, mcpServerHandle: server(), resume,
          sessionRepo: new SessionRepository(db), recapSources,
          boardDefaultBaseBranch: more.base ?? null, hasSessionRecord: more.hasRecord ?? resume !== null, tasks: new TaskRepository(db), boardProfiles: facts.profiles as never,
        });
        if (!prepared.ok) return prepared;
        const { adapter, ...data } = prepared.data;
        return { ok: true, adapter: adapter.name, data: sorted(data) };
      },
      recreate: async (task: Task, lane: Swimlane | null, path: string) => canRecreateWorktree(task, lane, facts.defaults.agent, path, config()),
    };
    const rows = (): Map<string, Plain> => new Map(Object.entries(TABLES).flatMap(([table, query]) => (db.prepare(query).all() as Plain[]).map((row) =>
      [`${table} ${String(row.id)}`, row] as [string, Plain])));
    let before = rows();
    let recaps = '[]';
    let noted = '{}';
    const steady: unknown[] = [];
    for (const step of steps) {
      if ('call' in step) outside.answer(() => calls[step.call](...step.values as never[]));
      else if ('set' in step) { Object.assign(facts, step.set); holdTasks(); }
      else if ('sql' in step) db.exec(step.sql);
      else if ('write' in step) memory.files.set(step.write, Buffer.from(step.text));
      else if ('remove' in step) for (const file of [...memory.files.keys()]) { if (file === step.remove || file.startsWith(`${step.remove}/`)) memory.files.delete(file); }
      else if ('hold' in step) outside.hold(step.hold);
      else if ('release' in step) outside.release(step.release);
      else if ('fail' in step) outside.fail(step.fail);
      else if ('noFolders' in step) memory.folders.add = () => { throw Object.assign(new Error('EACCES: permission denied, mkdir'), { code: 'EACCES' }); };
      else setShuttingDown();
      await settle();
      const taken = outside.take();
      const after = rows();
      const made = [...memory.folders].filter((folder) => folder.startsWith(`${REPO}/`)).sort();
      memory.folders.clear();
      for (const entry of taken.told as unknown[][]) if (entry[0] === 'command') commands.add((entry[2] as { ptySessionId: string }).ptySessionId);
      const recapsNow = JSON.stringify([...after.keys()].filter((key) => key.startsWith('sessions ') && recapKindOf(key.slice(9)) === 'expired').map((key) => key.slice(9)));
      const notedNow = JSON.stringify(Object.fromEntries([...commands].flatMap((id) => { const session = spawnedSessionFor(id); return session ? [[id, sorted(session)]] : []; })));
      steady.push({
        ...taken,
        told: lined(taken.told),
        rows: [...after].flatMap(([key, row]) => {
          const was = before.get(key);
          const changed = Object.fromEntries(Object.entries(row).filter(([column, value]) => (was ? was[column] !== value : value !== null)));
          return Object.keys(changed).length > 0 ? [[key, changed]] : [];
        }),
        ...(made.length > 0 ? { made } : {}),
        ...(recapsNow === recaps ? {} : { recaps: JSON.parse(recapsNow) }),
        ...(notedNow === noted ? {} : { noted: JSON.parse(notedNow) }),
      });
      [before, recaps, noted] = [after, recapsNow, notedNow];
    }
    return renamed(steady);
  } finally {
    outside.releaseAll();
    await settle();
    for (const entry of outside.take().told as unknown[][]) if (entry[0] === 'command') commands.add((entry[2] as { ptySessionId: string }).ptySessionId);
    globalThis.Proxy = real.Proxy;
    Object.assign(agentRegistry, { get: real.get, getBySessionType: real.bySessionType });
    Object.defineProperty(PATHS, 'projectDb', { value: real.projectDb, configurable: true });
    console.warn = real.warn;
    os.homedir = real.homedir;
    retrievalClient.call = real.retrieval;
    UmamiClient.prototype.track = real.track;
    if (real.telemetry === undefined) delete process.env.KANGENTIC_TELEMETRY;
    else process.env.KANGENTIC_TELEMETRY = real.telemetry;
    [facts.moving, facts.resuming] = [[], []];
    holdTasks();
    setAccountService(null);
    setRemoteLaunchResolver(null);
    setRemoteWorktreeResolver(null);
    setRemoteGitResolver(null);
    setPlanApprovalModeResolver(null);
    onKangenticText(null);
    // The next case counts its ids from the start again.
    for (const id of commands) forgetPlanApprovalSpawn(id);
    closeProjectDb(PROJECT);
  }
}

const quoted = (value: unknown): string => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${(typeof value === 'string' ? value : JSON.stringify(value)).replaceAll("'", "''")}'`);
const insert = (table: string, row: Plain): string => `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(quoted).join(', ')});`;

/** A column in place of the ones a new board has. */
const lane = (id: string, more: Plain = {}): string => insert('swimlanes', { id, name: id, position: 0, created_at: NOW, ...more });
/** Every task of the app has a number of its own. */
const numberOf = (id: string): number => [...id].reduce((sum, letter) => sum * 128 + letter.charCodeAt(0), 0);
const task = (id: string, laneId: string, more: Plain = {}): string => insert('tasks', { id, display_id: numberOf(id), title: `Task ${id}`, swimlane_id: laneId, position: 0, created_at: NOW, updated_at: NOW, ...more });
const record = (id: string, taskId: string, more: Plain = {}): string => insert('sessions', {
  id, task_id: taskId, session_type: 'claude_agent', agent_session_id: `talk-${id}`, command: 'claude', cwd: REPO, permission_mode: 'default', status: 'suspended', started_at: '2026-02-01T00:00:00.000Z', ...more,
});
const board = (...rows: string[]): string => ['DELETE FROM swimlanes;', ...rows].join('\n');


const workflow = (id: string, state: string, more: Plain = {}): string => insert('workflows', { id, title: id, state, created_at: NOW, ...more });
const interval = (session: string): string => insert('session_activity_intervals', {
  session_id: session, task_id: 'a', disposition: 'active', state: 'thinking', previous_state: 'idle', enter_trigger: 'prompt', started_ms: 1_769_000_000_000, started_at: '2026-01-21T12:53:20.000Z', recorded_at: '2026-01-21T12:53:20.000Z',
});
const enterRun = (taskId: string, laneId: string, startedAt: string): string => insert('automation_runs', {
  id: `run-${taskId}`, automation_id: 'auto-1', automation_name: 'Hello', type: 'send_message', task_id: taskId, swimlane_id: laneId, trigger: 'enter', status: 'succeeded', started_at: startedAt,
});
const move = (taskId: string, laneId: string, at: string): string => insert('task_moves', { id: `move-${taskId}`, task_id: taskId, to_swimlane_id: laneId, origin: 'user', at });

const AUTO: Step = { call: 'auto', values: [null] };
const RESUME: Step = { call: 'resume', values: [null] };
const resumeWith = (more: Plain, only: string[] | null = null): Step => ({ call: 'resume', values: [only, more] });
const prepare = (resume: Plain | null, more: Plain = {}, taskId = 'a', laneId: string | null = 'doing'): Step => ({ call: 'prepare', values: [taskId, laneId, resume, more] });
const ended = { status: 'exited', exit_code: 0 };
const killed = { status: 'exited', exit_code: 137 };
const crashed = { status: 'running' };
const TREE = `${TREES}/tree`;
const LOST = `${TREES}/lost`;
const SSH = { kind: 'ssh', hostId: 'host-1' };
const refused = (name: string, change: string): string => `CREATE TRIGGER ${name} BEFORE ${change} ON sessions BEGIN SELECT RAISE(ABORT, '${name}'); END;`;
const NO_ROW = refused('no_row', 'INSERT');
const NO_CHANGE = refused('no_change', 'UPDATE');
const base = world();
const agentsWith = (name: string, more: Partial<Agent>): Partial<World> => ({ agents: base.agents.map((agent) => (agent.name === name ? { ...agent, ...more } : agent)) });
const oneTask = (more: Plain = {}, old: Plain | null = {}, laneMore: Plain = {}): string => board(lane('doing', laneMore), task('a', 'doing', more), ...(old ? [record('old', 'a', old)] : []));
const files: Record<string, string> = {
  [`${REPO}/.git/HEAD`]: 'ref: refs/heads/main\n',
  [`${TREE}/.git`]: 'gitdir: /repo/.git/worktrees/tree\n',
  '/home/dev/here.jsonl': '{}\n',
  [`${REPO}/.kangentic/sessions/moved/status.json`]: JSON.stringify({
    sessionId: 'talk-reported', transcriptPath: '/home/dev/gone.jsonl',
    contextWindow: { usedPercentage: 1, usedTokens: 100, cacheTokens: 0, totalInputTokens: 90, totalOutputTokens: 10, contextWindowSize: 200_000 }, cost: { totalCostUsd: 0.1, totalDurationMs: 1 }, model: { id: 'big', displayName: 'Big' },
  }),
};

type Case = [string, Partial<World>, Step[]];

const remoteServer = (url: string | null) => ({ agent: { execution: { claude: { mode: 'remote', workingDirectory: '/srv/work' } }, executionServers: { claude: { url, auth: { kind: 'none' } } } } });
const profile = (columns: object) => [{ id: 'fast', name: 'Fast', columns }];

/** The column's line runs the other way round than the board lists the tasks, and one start fails. */
const line = (old: Plain, laneMore: Plain = {}): string => board(
  lane('free', { position: 0 }), lane('capped', { position: 1, max_agents: 2, ...laneMore }),
  ...['a', 'b', 'c'].map((id, index) => task(id, 'capped', { position: index })), task('z', 'free'),
  ...['a', 'b', 'c', 'z'].map((id, index) => record(`old-${id}`, id, { started_at: `2026-02-01T00:00:0${3 - index}.000Z`, ...old })),
);

const autoCases: Case[] = [
  [oneTask({}, ended), {}, [AUTO]],
  [oneTask({}, ended), { spawned: 'queued' }, [AUTO]],
  [oneTask({}, ended), { spawned: 'exited' }, [AUTO]],
  [oneTask({}, ended), { spawned: 'aborted' }, [AUTO]],
  ...['shell', 'config', 'detect', 'trust', 'createId', 'account', 'command', 'env', 'spawn', 'reannounce', 'release'].map((name): Case => [oneTask({}, ended), {}, [{ fail: name }, AUTO, AUTO]]),
  [oneTask({}, ended), { cliPaths: { claude: null } }, [AUTO]],
  [oneTask({}, ended), { config: { agent: { cliPaths: { claude: '/opt/claude' } } } }, [AUTO]],
  [oneTask({ agent: 'nobody' }, ended), {}, [AUTO]],
  [oneTask({ agent_override: 'nobody' }, ended), {}, [AUTO]],
  [oneTask({ agent_override: 'gemini' }, ended), { mcp: null }, [AUTO]],
  [oneTask({}, ended, { agent_override: 'codex', permission_mode: 'plan', model_override: 'big', effort_override: 'high', session_target: 'isolated' }), {}, [AUTO]],
  [oneTask({ permission_mode: 'bypassPermissions', model_override: 'small' }, ended, { model_override: 'big', effort_override: 'high' }), { account: { id: 'acc-1', agent: 'claude', kind: 'folder', env: { CLAUDE_CONFIG_DIR: '/acc/1' } } }, [AUTO]],
  [oneTask({}, ended), { defaults: { agent: 'claude', model: 'mid', effort: 'low' } }, [AUTO]],
  [oneTask({}, ended, { agent_override: 'codex' }), { defaults: { agent: 'claude', model: 'mid', effort: 'low' }, config: { agent: { launchOptions: { codex: { screen: false } } } } }, [AUTO]],
  [oneTask({ run_mode: 'agent_override' }, null), { defaults: { agent: 'codex', model: 'mid', effort: null } }, [AUTO]],
  // Which columns and tasks are looked at.
  [board(lane('todo', { role: 'todo' }), lane('done', { role: 'done', position: 1 }), task('a', 'todo'), task('b', 'done')), {}, [AUTO]],
  [board(lane('quiet', { auto_spawn: 0 }), lane('doing', { position: 1 }), task('a', 'quiet'), task('b', 'doing'), record('old', 'b', ended)), {}, [AUTO]],
  [board(lane('quiet', { auto_spawn: 0 }), lane('loud', { position: 1 }), task('a', 'quiet', { profile_id: 'fast' }), task('b', 'quiet', { position: 1 }), task('c', 'loud', { profile_id: 'fast' }), task('d', 'loud', { position: 1, profile_id: 'unknown' }),
    ...['a', 'b', 'c', 'd'].map((id) => record(`old-${id}`, id, ended))),
  { profiles: profile({ quiet: { autoSpawn: true, agentOverride: 'codex' }, loud: { autoSpawn: false } }) }, [AUTO]],
  [oneTask({}, ended), { sessions: [{ id: 'live', taskId: 'a', status: 'running' }] }, [AUTO, { call: 'auto', values: [{ tasks: ['a'], sessions: ['live'] }] }, { call: 'auto', values: [{ tasks: ['a'], sessions: ['live'] }] }]],
  [oneTask({}, ended), {}, [{ call: 'auto', values: [{ tasks: [], sessions: [] }] }, { call: 'auto', values: [{ tasks: ['b'], sessions: [] }] }, { call: 'auto', values: [{ tasks: ['a'], sessions: [] }] }]],
  [oneTask({}, ended), { moving: ['a'] }, [AUTO, { set: { moving: [], resuming: ['a'] } }, AUTO, { set: { resuming: [] } }, AUTO]],
  ...[['paused', null], ['paused', [{ taskId: 'a' }]], ['paused', [{ taskId: 'b' }]], ['running', null]].map(([state, reopened]): Case => [
    [oneTask({ workflow_id: 'flow' }, ended), workflow('flow', String(state), { reopened_tasks: reopened })].join('\n'), {}, [{ call: 'auto', values: [null] }, { call: 'auto', values: [{ tasks: ['a'], sessions: [] }] }],
  ]),
  [oneTask({ workflow_id: 'nowhere' }, ended), {}, [AUTO]],
  [oneTask({}, { status: 'running', cli_target: SSH }), {}, [AUTO, { call: 'auto', values: [{ tasks: ['a'], sessions: [] }] }]],
  [oneTask({}, { status: 'suspended', suspended_by: 'user' }), {}, [AUTO]],
  [oneTask({ worktree_path: TREE }, { status: 'suspended', suspended_by: 'low_memory' }), {}, [AUTO]],
  [oneTask({}, { status: 'suspended', suspended_by: 'system' }), {}, [AUTO]],
  // The first agent of a task.
  [oneTask({}, null), {}, [AUTO]],
  [oneTask({}, null), { startsFirstAgents: false }, [AUTO]],
  [[oneTask({}, null), enterRun('a', 'doing', '2026-02-02T00:00:00.000Z')].join('\n'), {}, [AUTO]],
  [[oneTask({}, null), move('a', 'doing', '2026-02-02T12:00:00.000Z'), enterRun('a', 'doing', '2026-02-02T00:00:00.000Z')].join('\n'), {}, [AUTO]],
  [[oneTask({}, null), move('a', 'doing', '2026-02-02T00:00:00.000Z'), enterRun('a', 'doing', '2026-02-02T12:00:00.000Z')].join('\n'), {}, [AUTO]],
  [oneTask({ session_id: 'stale' }, null), {}, [AUTO]],
  [board(lane('doing'), ...['a', 'b', 'c', 'd'].map((id, index) => task(id, 'doing', { position: index, session_id: id === 'c' ? 'stale' : null }))), {}, [
    { hold: 'firstAgent' }, AUTO, { set: { moving: ['b'], sessions: [{ id: 's', taskId: 'c', status: 'running' }] } }, { release: 'firstAgent' }, { fail: 'firstAgent' }, { release: 'firstAgent' }, { release: 'firstAgent' },
  ]],
  [board(lane('doing'), task('a', 'doing', { session_id: 'stale' }), task('b', 'doing', { position: 1, session_id: 'stale' })), {}, [{ hold: 'firstAgent' }, AUTO, { sql: "DELETE FROM tasks WHERE id = 'b';" }, { release: 'firstAgent' }, { release: 'firstAgent' }]],
  [board(lane('doing'), task('a', 'doing'), task('b', 'doing', { position: 1 }), record('old', 'b', ended)), {}, [AUTO]],
  // A worktree that is gone, or another task's.
  [oneTask({ worktree_path: LOST, branch_name: 'x', session_id: 'was' }, ended), {}, [AUTO]],
  [oneTask({ worktree_path: LOST }, ended), { config: { git: { worktreesEnabled: false } } }, [AUTO]],
  [oneTask({ worktree_path: LOST, use_worktree: 0, resolved_base_branch: 'main' }, ended), {}, [AUTO]],
  ...['a'.repeat(40), null].map((branchSha): Case => [oneTask({ worktree_path: LOST, branch_name: 'x', use_worktree: 0, head_sha: 'b'.repeat(40) }, ended), { branchSha }, [AUTO]]),
  [oneTask({ worktree_path: LOST }, ended), { config: remoteServer('http://server') }, [AUTO]],
  [oneTask({ worktree_path: TREE }, ended), { host: 'host-1' }, [AUTO]],
  [oneTask({ worktree_path: TREE }, ended), { host: 'host-1', hostOwner: 'gone' }, [AUTO]],
  [oneTask({ worktree_path: TREE, branch_name: 'x' }, ended), { host: 'host-1', hostOwner: 'not-ours' }, [AUTO]],
  ...[{ sql: "UPDATE tasks SET session_id = 'other';" }, { sql: "UPDATE tasks SET worktree_path = NULL;" }, { set: { moving: ['a'] } }, { set: { sessions: [{ id: 's', taskId: 'a', status: 'exited' }] } }, { sql: 'DELETE FROM sessions; DELETE FROM tasks;' }].map((change): Case => [
    oneTask({ worktree_path: TREE }, ended), { host: 'host-1', hostOwner: 'not-ours' }, [{ hold: 'ownership' }, AUTO, change, { release: 'ownership' }],
  ]),
  [oneTask({ worktree_path: TREE }, ended), { host: 'host-1' }, [{ fail: 'ownership' }, AUTO]],
  // What changed while the start was prepared.
  ...[
    { sql: "UPDATE tasks SET session_id = 'other';" }, { sql: "UPDATE tasks SET swimlane_id = 'next';" }, { sql: "UPDATE tasks SET worktree_path = '/elsewhere';" }, { remove: TREE },
    { set: { sessions: [{ id: 's', taskId: 'a', status: 'exited' }] } }, { set: { resuming: ['a'] } }, { sql: 'DELETE FROM sessions; DELETE FROM tasks;' }, { sql: "UPDATE tasks SET title = 'New';" },
  ].map((change): Case => [[oneTask({ worktree_path: TREE }, ended), lane('next', { position: 1 })].join('\n'), {}, [{ hold: 'account' }, AUTO, change, { release: 'account' }]]),
  [board(lane('doing'), task('a', 'doing'), task('b', 'doing', { position: 1 }), record('old-a', 'a', ended), record('old-b', 'b', ended)), {}, [{ hold: 'detect' }, AUTO, { set: { sessions: [{ id: 's', taskId: 'b', status: 'exited' }] } }, { release: 'detect' }]],
  [line(ended), {}, [{ fail: 'spawn' }, AUTO]],
  [line(ended), {}, [{ hold: 'spawn' }, AUTO, { release: 'spawn' }, { fail: 'spawn' }, { release: 'spawn' }, { release: 'spawn' }, { release: 'spawn' }]],
  [line(ended), { spawned: 'aborted' }, [AUTO]],
  // The free task goes first, though the board lists it last, and its agent is another one.
  [board(lane('capped', { max_agents: 2 }), lane('free', { position: 1 }), task('a', 'capped'), task('z', 'free', { agent_override: 'codex' }), record('old-a', 'a', ended), record('old-z', 'z', ended)), {}, [{ fail: 'spawn' }, AUTO]],
  // What the database and the disk refuse.
  ...['task_moves', 'automation_runs'].map((table): Case => [[oneTask({}, null), `DROP TABLE ${table};`].join('\n'), {}, [AUTO]]),
  [[oneTask({ workflow_id: 'flow' }, ended), 'DROP TABLE workflows;'].join('\n'), {}, [AUTO]],
  [[oneTask({}, ended), NO_ROW].join('\n'), {}, [AUTO]],
  [oneTask({}, ended), {}, [{ noFolders: true }, AUTO]],
  [oneTask({}, ended), {}, [{ remove: REPO }, AUTO]],
  [oneTask({}, { suspended_by: 'user' }), {}, [{ fail: 'placeholder' }, AUTO, AUTO]],
  [oneTask({ worktree_path: LOST }, ended), {}, [{ fail: 'placeholder' }, AUTO]],
  // The task no longer points at the session, or a record of it came, before its first agent.
  ...["UPDATE tasks SET session_id = NULL WHERE id = 'b';", record('late', 'b')].map((sql): Case => [
    board(lane('doing'), task('a', 'doing', { session_id: 'stale' }), task('b', 'doing', { position: 1, session_id: 'stale' })), {}, [{ hold: 'firstAgent' }, AUTO, { sql }, { release: 'firstAgent' }, { release: 'firstAgent' }],
  ]),
  [[oneTask({ worktree_path: TREE }, ended), lane('next', { position: 1 })].join('\n'), { host: 'host-1', hostOwner: 'not-ours' }, [{ hold: 'ownership' }, AUTO, { sql: "UPDATE tasks SET swimlane_id = 'next';" }, { release: 'ownership' }]],
  [oneTask({ effort_override: 'low' }, ended, { effort_override: 'high' }), {}, [AUTO]],
];

const turns = { total_input_tokens: 50, total_output_tokens: 5, total_cost_usd: 0.1 };
const gone = { transcript_path: '/home/dev/gone.jsonl', ...turns, suspended_at: '2026-02-02T00:00:00.000Z' };
const recap = { summary: 'It was half done.', tail: 'User: go on', git: { branch: 'x', commits: ['abc One'], changes: ['M a.ts'] } };
const provesGone = agentsWith('claude', { gone: true });
const resumeCases: Case[] = [
  [oneTask({}), {}, [RESUME]],
  [oneTask({ session_id: 'old' }, crashed), {}, [RESUME]],
  [oneTask({}, killed), {}, [RESUME]],
  [oneTask({}, ended), {}, [RESUME]],
  [oneTask({}, null), {}, [RESUME]],
  [oneTask({}, { agent_session_id: null }), {}, [RESUME]],
  [oneTask({}, { ...crashed, agent_session_id: null }), {}, [RESUME]],
  [[oneTask({}, crashed), interval('old'), interval('live')].join('\n'), { sessions: [{ id: 'live', taskId: 'b', status: 'running' }] }, [RESUME, RESUME]],
  [oneTask({}, crashed), { sessions: [{ id: 'live', taskId: 'a', status: 'queued' }] }, [RESUME]],
  [oneTask({}, crashed), { sessions: [{ id: 'live', taskId: 'a', status: 'exited' }] }, [RESUME]],
  ...(['queued', 'exited', 'aborted'] as const).map((spawned): Case => [oneTask({}, crashed), { spawned }, [RESUME]]),
  ...(['queued', 'exited', 'aborted'] as const).map((spawned): Case => [oneTask({}, { ...crashed, agent_session_id: null }), { spawned }, [RESUME]]),
  ...['shell', 'config', 'loadConfig', 'detect', 'trust', 'account', 'command', 'env', 'spawn', 'reannounce', 'release', 'placeholder'].flatMap((name): Case[] => [
    [oneTask({ session_id: 'old' }, crashed), {}, [{ fail: name }, RESUME]],
    [oneTask({ session_id: 'old' }, { ...crashed, agent_session_id: null }), {}, [{ fail: name }, RESUME]],
  ]),
  [oneTask({}, crashed), { cliPaths: { claude: null } }, [RESUME]],
  [oneTask({}, { ...crashed, agent_session_id: null }), { cliPaths: { claude: null } }, [RESUME]],
  [oneTask({ agent_override: 'nobody' }, crashed), {}, [RESUME]],
  // Of two agents, the program of the first is not found. The second comes back all the same.
  [board(lane('doing'), task('a', 'doing', { agent_override: 'codex' }), task('b', 'doing', { position: 1 }), record('old-a', 'a', { ...crashed, session_type: 'codex_agent' }), record('old-b', 'b', crashed)), { cliPaths: { claude: '/bin/claude', codex: null } }, [RESUME]],
  [oneTask({}, { ...crashed, last_pty_cols: 120, last_pty_rows: 40, start_head_sha: 'abc', permission_mode: 'acceptEdits' }), {}, [RESUME]],
  [oneTask({}, { ...crashed, open_turn: { agentSessionId: 'talk-old', byteOffset: 12, startedAt: NOW }, account_id: 'acc-1' }), {}, [RESUME]],
  // The columns.
  [oneTask({ session_id: 'old' }, {}, { auto_spawn: 0 }), {}, [RESUME, resumeWith({ regardless: true }, ['old']), resumeWith({ regardless: true })]],
  [oneTask({ session_id: 'old' }, {}, { auto_spawn: 0 }), {}, [resumeWith({ regardless: true }, ['old'])]],
  [oneTask({ session_id: 'old' }, crashed, { auto_spawn: 0 }), {}, [RESUME]],
  [oneTask({ session_id: 'old' }, killed, { auto_spawn: 0 }), {}, [RESUME]],
  [oneTask({ session_id: 'old' }, {}, { role: 'todo' }), {}, [RESUME, resumeWith({ regardless: true }, ['old'])]],
  [oneTask({ session_id: 'old' }, killed, { role: 'done' }), {}, [RESUME]],
  [oneTask({ session_id: 'old' }, {}, { role: 'done' }), {}, [resumeWith({}, ['other']), resumeWith({}, ['old'])]],
  [oneTask({ profile_id: 'fast' }, {}), { profiles: profile({ doing: { autoSpawn: false } }) }, [RESUME]],
  [oneTask({ profile_id: 'fast' }, {}), { profiles: profile({ doing: { agentOverride: 'codex', sessionTarget: 'isolated' } }) }, [RESUME]],
  [oneTask({ session_id: 'old', worktree_path: LOST }, { suspended_by: 'user' }), {}, [RESUME]],
  [oneTask({ session_id: 'old' }, { suspended_by: 'auto', start_blocked_reason: 'worktree-taken' }), {}, [RESUME]],
  [oneTask({ session_id: 'old' }, crashed), { config: { agent: { autoResumeSessionsOnRestart: false } } }, [RESUME, resumeWith({ regardless: true }, ['old'])]],
  [oneTask({ session_id: 'old' }, { suspended_by: 'user' }), { config: { agent: { autoResumeSessionsOnRestart: false } } }, [RESUME]],
  // Paused for low memory, with a workflow or without.
  ...[['running', 0], ['paused', 0], ['running', 1]].map(([state, off]): Case => [[oneTask({ workflow_id: 'flow', automations_disabled: off }, { suspended_by: 'low_memory' }), workflow('flow', String(state))].join('\n'), {}, [RESUME]]),
  [oneTask({}, { suspended_by: 'low_memory' }), {}, [RESUME]],
  // More than one record of a task.
  [board(lane('doing'), task('a', 'doing'), record('one', 'a', { started_at: '2026-02-01T00:00:01.000Z' }), record('two', 'a', { ...crashed, started_at: '2026-02-01T00:00:02.000Z' }), record('three', 'a', { started_at: '2026-02-01T00:00:02.000Z' })), {}, [RESUME]],
  [board(lane('doing'), task('a', 'doing'), record('one', 'a'), record('two', 'a', { ...crashed, isolated_swimlane_id: 'doing' })), {}, [RESUME]],
  [board(lane('doing', { session_target: 'isolated' }), task('a', 'doing'), record('one', 'a', killed), record('two', 'a', { ...crashed, isolated_swimlane_id: 'doing' })), {}, [RESUME]],
  [board(lane('doing'), task('a', 'doing'), record('one', 'a', { started_at: '2026-02-01T00:00:01.000Z' }), record('two', 'a', { ...ended, started_at: '2026-02-01T00:00:05.000Z', agent_session_id: null })), {}, [RESUME]],
  [board(lane('doing'), task('a', 'doing', { archived_at: NOW }), record('one', 'a')), {}, [RESUME]],
  [board(lane('doing', { agent_override: 'codex' }), task('a', 'doing'), record('one', 'a', { started_at: '2026-02-01T00:00:09.000Z' }), record('two', 'a', { ...ended, session_type: 'codex_agent' })), {}, [RESUME]],
  [board(lane('doing', { agent_override: 'codex' }), task('a', 'doing'), record('one', 'a')), {}, [RESUME]],
  // A folder that is gone.
  [oneTask({}, { cwd: '/elsewhere' }), {}, [RESUME]],
  [oneTask({ worktree_path: LOST, session_id: 'old' }, { ...crashed, cwd: LOST }), {}, [RESUME]],
  [oneTask({ worktree_path: LOST, use_worktree: 0 }, { cwd: LOST }), {}, [RESUME]],
  [oneTask({ worktree_path: TREE }, { cwd: TREE }), { host: 'host-1' }, [RESUME]],
  [oneTask({ worktree_path: TREE }, { ...crashed, cwd: TREE }), { host: 'host-1', hostOwner: 'not-ours' }, [RESUME]],
  ...[
    { sql: "UPDATE tasks SET session_id = 'other';" }, { sql: "UPDATE sessions SET status = 'exited';" }, { sql: 'DELETE FROM sessions;' }, { set: { sessions: [{ id: 's', taskId: 'a', status: 'running' }] } },
    { sql: "UPDATE tasks SET swimlane_id = 'quiet';" }, { sql: "UPDATE tasks SET swimlane_id = 'loud';" }, { sql: "UPDATE tasks SET swimlane_id = 'todo';" }, { sql: "UPDATE tasks SET swimlane_id = 'nowhere';" },
  ].map((change): Case => [
    ['PRAGMA foreign_keys = OFF;', oneTask({ worktree_path: TREE }, { ...crashed, cwd: TREE }), lane('quiet', { position: 1, auto_spawn: 0 }), lane('loud', { position: 2 }), lane('todo', { position: 3, role: 'todo', auto_spawn: 0 })].join('\n'),
    { host: 'host-1', hostOwner: 'not-ours' }, [{ hold: 'ownership' }, RESUME, change, { release: 'ownership' }],
  ]),
  ...[
    { sql: "UPDATE tasks SET session_id = 'other';" }, { sql: "UPDATE sessions SET status = 'exited';" }, { sql: 'DELETE FROM sessions;' }, { set: { sessions: [{ id: 's', taskId: 'a', status: 'queued' }] } }, { sql: "UPDATE tasks SET swimlane_id = 'quiet';" }, { sql: "UPDATE tasks SET title = 'New';" },
  ].map((change): Case => [[oneTask({}, crashed), lane('quiet', { position: 1, auto_spawn: 0 })].join('\n'), {}, [{ hold: 'account' }, RESUME, change, { release: 'account' }]]),
  [oneTask({}, crashed), {}, [{ hold: 'detect' }, { fail: 'detect' }, RESUME, { sql: "UPDATE tasks SET session_id = 'other';" }, { release: 'detect' }]],
  // A start that fails keeps what can be resumed.
  [oneTask({}, crashed), {}, [{ hold: 'spawn' }, RESUME, { sql: "UPDATE tasks SET session_id = 'other';" }, { fail: 'spawn' }, { release: 'spawn' }]],
  [line(crashed), {}, [{ fail: 'spawn' }, RESUME]],
  [line({ ...crashed, agent_session_id: null }), {}, [{ fail: 'spawn' }, RESUME]],
  [[line(crashed), "UPDATE sessions SET agent_session_id = NULL WHERE id IN ('old-a', 'old-z');"].join('\n'), {}, [{ fail: 'spawn' }, RESUME]],
  [[line(crashed), "UPDATE sessions SET queued_at = '2026-02-01T00:00:00.000Z' WHERE id = 'old-a'; UPDATE sessions SET agent_never_ran_at = '2026-02-01T00:00:00.000Z' WHERE id IN ('old-b', 'old-z');"].join('\n'), {}, [{ hold: 'spawn' }, RESUME, { release: 'spawn' }, { fail: 'spawn' }, { release: 'spawn' }, { release: 'spawn' }, { release: 'spawn' }]],
  // What a queued start still owed.
  ...(['running', 'queued'] as const).flatMap((spawned): Case[] => [
    [oneTask({}, { ...crashed, prompt: 'Go on.', prompt_owed_swimlane_id: 'doing' }), { spawned }, [RESUME]],
    [oneTask({}, { ...crashed, prompt: 'Go on.', prompt_owed_swimlane_id: 'other' }), { spawned }, [RESUME]],
    [oneTask({}, { ...crashed, owed_messages: { swimlaneId: 'doing', messages: [{ message: 'One', mode: 'immediate' }, { message: 'Two', mode: 'deferred', runId: 'run-1' }] } }), { spawned }, [RESUME]],
    [oneTask({}, { ...crashed, session_type: 'codex_agent', prompt: 'Go on.', prompt_owed_swimlane_id: 'doing' }, { agent_override: 'codex' }), { spawned }, [RESUME]],
    [oneTask({}, { ...crashed, prompt: 'Start.', launch_failed_at: NOW }), { spawned }, [RESUME]],
    [oneTask({}, { ...crashed, prompt: 'Start.', agent_never_ran_at: NOW, owed_messages: { swimlaneId: 'doing', messages: [{ message: 'One', mode: 'immediate' }] } }), { spawned }, [RESUME]],
    [oneTask({}, { ...crashed, session_type: 'codex_agent', transcript_path: '/home/dev/gone.jsonl', ...turns, suspended_at: '2026-02-02T00:00:00.000Z', owed_messages: { swimlaneId: 'doing', messages: [{ message: 'One', mode: 'immediate' }] } }, { agent_override: 'codex' }), { spawned }, [RESUME]],
  ]),
  [oneTask({}, { ...crashed, prompt: 'Go on.', prompt_owed_swimlane_id: 'doing' }), {}, [{ fail: 'spawn' }, RESUME]],
  // What the database refuses.
  [[oneTask({ workflow_id: 'flow' }, { suspended_by: 'low_memory' }), 'DROP TABLE workflows;'].join('\n'), {}, [RESUME]],
  [[oneTask({ session_id: 'old' }, crashed), NO_ROW].join('\n'), {}, [RESUME]],
  ...['detect', 'spawn'].flatMap((name) => ['talk-old', null].map((agent_session_id): Case => [
    oneTask({ session_id: 'old' }, { ...crashed, agent_session_id }), {}, [{ hold: name }, RESUME, { sql: NO_CHANGE }, { fail: name }, { release: name }],
  ])),
  // The task is deleted meanwhile.
  [oneTask({}, crashed), {}, [{ hold: 'account' }, RESUME, { sql: 'DELETE FROM sessions; DELETE FROM tasks;' }, { release: 'account' }]],
  [oneTask({ worktree_path: TREE }, { ...crashed, cwd: TREE }), { host: 'host-1', hostOwner: 'not-ours' }, [{ hold: 'ownership' }, RESUME, { sql: 'DELETE FROM sessions; DELETE FROM tasks;' }, { release: 'ownership' }]],
  // Two passes at once.
  ...['detect', 'spawn'].map((name): Case => [oneTask({ session_id: 'old' }, crashed), {}, [{ hold: name }, RESUME, RESUME, { release: name }, { release: name }]]),
  // The conversation is gone, and a recap goes on the command line.
  [oneTask({}, { ...crashed, ...gone }), { ...provesGone, recap }, [resumeWith({ base: 'dev' })]],
];

const onHost = { cli_target: SSH, status: 'running' };
const hostCases: Case[] = [
  [oneTask({}, ended), { host: 'host-1' }, [AUTO]],
  [oneTask({}, ended, { agent_override: 'codex' }), { host: 'host-1' }, [AUTO]],
  [oneTask({}, ended), { host: 'host-1' }, [{ fail: 'hostInfo' }, AUTO]],
  [oneTask({}, ended), { host: 'host-1', ...agentsWith('claude', { hostFile: '.claude.json' }) }, [AUTO]],
  ...['readHostFile', 'writeHostFiles', 'command', 'env', 'trust', 'release'].map((name): Case => [oneTask({}, ended), { host: 'host-1', ...agentsWith('claude', { hostFile: '.claude.json' }) }, [{ fail: name }, AUTO, AUTO]]),
  [oneTask({}, { ...onHost, status: 'orphaned' }), { host: 'host-1' }, [RESUME]],
  [oneTask({}, { ...onHost, status: 'orphaned', agent_session_id: null }), { host: 'host-1' }, [{ fail: 'spawn' }, RESUME]],
  // The agents a host kept running.
  ...[{ alive: ['old'] }, { alive: ['dead-old'] }, { alive: [] }, { alive: ['old'], adopts: false }].map((facts): Case => [
    [oneTask({}, { ...onHost, last_pty_cols: 90, last_pty_rows: 30, started_at: '2026-02-01T00:00:05.000Z' }), record('older', 'a'), record('side', 'a', { isolated_swimlane_id: 'other' }), record('newer', 'a', { started_at: '2026-02-01T00:00:09.000Z' })].join('\n'), { host: 'host-1', ...facts }, [resumeWith({ rejoins: true })],
  ]),
  // A record as old as the agent that was taken back is not behind it.
  [[oneTask({}, { ...onHost, started_at: '2026-02-01T00:00:05.000Z' }), record('tied', 'a', { started_at: '2026-02-01T00:00:05.000Z' })].join('\n'), { host: 'host-1', alive: ['old'] }, [resumeWith({ rejoins: true })]],
  ...['snapshot', 'adopt', 'hostInfo'].map((name): Case => [[oneTask({}, onHost), record('older', 'a', { started_at: '2026-01-01T00:00:00.000Z' })].join('\n'), { host: 'host-1', alive: ['old'] }, [{ fail: name }, resumeWith({ rejoins: true })]]),
  [oneTask({}, onHost), { host: 'host-1', alive: ['old'] }, [RESUME]],
  [oneTask({}, onHost), { host: 'host-1', alive: ['old'] }, [resumeWith({ rejoins: true }, ['old'])]],
  [oneTask({}, onHost, { role: 'done' }), { host: 'host-1', alive: ['old'] }, [resumeWith({ rejoins: true })]],
  [oneTask({ archived_at: NOW }, onHost), { host: 'host-1', alive: ['old'] }, [resumeWith({ rejoins: true })]],
  [oneTask({}, onHost), { host: 'host-1', alive: ['old'] }, [{ hold: 'snapshot' }, resumeWith({ rejoins: true }), { sql: "UPDATE tasks SET archived_at = '2026-02-02T00:00:00.000Z';" }, { release: 'snapshot' }]],
  [oneTask({}, onHost), { alive: ['old'] }, [resumeWith({ rejoins: true })]],
  [oneTask({}, ended), { host: 'host-1', config: remoteServer('http://server'), ...agentsWith('claude', { hostFile: '.claude.json' }) }, [{ fail: 'writeHostFiles' }, AUTO]],
  [board(lane('doing'), task('a', 'doing'), task('b', 'doing', { position: 1 }), record('one', 'a', onHost), record('two', 'b', { ...onHost, cli_target: { kind: 'ssh', hostId: 'host-2' } }), record('three', 'b', { started_at: '2026-01-01T00:00:00.000Z' })), { host: 'host-1', alive: ['one', 'two'] }, [{ fail: 'snapshot' }, resumeWith({ rejoins: true })]],
];

const old = (more: Plain = {}): Plain => ({ agentSessionId: 'talk-old', recordId: 'old', recordCwd: REPO, recordPermissionMode: 'default', sessionType: 'claude_agent', isolatedSwimlaneId: null, ...more });
const prepareCases: Case[] = [
  [oneTask(), {}, [prepare(null), prepare(old()), prepare(old(), { cwd: TREE, base: 'dev' })]],
  [oneTask(), {}, [prepare({ agentSessionId: 'talk-old' }), prepare(old({ recordCwd: '/other' })), prepare(null, {}, 'a', null), prepare(old({ sessionType: undefined }))]],
  ...['acceptEdits', 'default', 'plan', 'bypassPermissions'].map((mode): Case => [oneTask({ permission_mode: mode }), {}, [prepare(null), prepare(old({ recordPermissionMode: mode })), prepare(old({ recordPermissionMode: null }))]]),
  ...['plan', 'bypassPermissions'].map((planMode): Case => [oneTask({ permission_mode: 'plan' }), { planMode }, [prepare(null)]]),
  // The conversation a record points at.
  [[oneTask({}, { id: 'moved' })].join('\n'), {}, [prepare(old({ recordId: 'moved', agentSessionId: 'talk-moved' }))]],
  [oneTask({}, { id: 'moved' }), provesGone, [prepare(old({ recordId: 'moved', agentSessionId: 'talk-moved' }))]],
  [oneTask({}, { id: 'moved' }), {}, [{ fail: 'locate' }, prepare(old({ recordId: 'moved', agentSessionId: 'talk-moved' }))]],
  [oneTask({}, { ...gone, transcript_path: '/home/dev/here.jsonl' }), {}, [prepare(old())]],
  [oneTask({}, gone), {}, [prepare(old()), prepare(old({ owedPrompt: 'Go on.' }))]],
  [oneTask({}, gone), agentsWith('claude', { gone: 'refused' }), [prepare(old())]],
  [oneTask({}, gone), provesGone, [{ fail: 'gone' }, prepare(old()), prepare(old())]],
  [oneTask({}, gone), { ...provesGone, recap }, [prepare(old()), prepare(old(), { base: 'dev', cwd: TREE }), prepare(old({ owedPrompt: 'Go on.' }))]],
  [oneTask({ base_branch: 'release', description: 'Do it.' }, gone), { ...provesGone, recap, config: { git: { defaultBaseBranch: 'trunk' } } }, [prepare(old(), { base: 'dev' })]],
  [oneTask({}, gone), { ...provesGone, recap, config: { git: { defaultBaseBranch: 'trunk' } } }, [prepare(old())]],
  [oneTask({}, gone), { ...provesGone, recap, config: { git: { defaultBaseBranch: '' } } }, [prepare(old()), { fail: 'summary' }, { fail: 'tail' }, { fail: 'gitState' }, prepare(old())]],
  [oneTask({}, { ...gone, session_type: 'codex_agent' }, { agent_override: 'codex' }), { recap }, [prepare(old({ sessionType: 'codex_agent' }))]],
  [oneTask({}, { launch_failed_at: NOW, prompt: 'Start.' }), {}, [prepare(old()), prepare(old({ owedPrompt: 'Go on.' }))]],
  [oneTask({}, { launch_failed_at: NOW }), {}, [prepare(old())]],
  [oneTask({}, { launch_failed_at: NOW, prompt: 'Start.', session_type: 'codex_agent' }, { agent_override: 'codex' }), {}, [prepare(old({ sessionType: 'codex_agent' }))]],
  [oneTask({}, { agent_never_ran_at: NOW, prompt: 'Start.' }), {}, [prepare(old())]],
  [oneTask({}, { cli_target: { kind: 'wsl', distro: 'Ubuntu', linuxPath: '/usr/bin/claude' }, ...gone, prompt: 'Start.' }), {}, [prepare(old())]],
  [oneTask({}, { cli_target: { kind: 'wsl', distro: 'Ubuntu', linuxPath: '/usr/bin/claude' }, prompt: 'Start.' }), {}, [prepare(old())]],
  // What the message of the column can ride on.
  [oneTask(), {}, [prepare(old({ owedPrompt: 'Go on.' })), prepare(old({ owedPrompt: '/review' })), prepare(old({ owedPrompt: '' }))]],
  [oneTask({}, { session_type: 'codex_agent' }, { agent_override: 'codex' }), {}, [prepare(old({ sessionType: 'codex_agent', owedPrompt: 'Go on.' }))]],
  [oneTask({}, { session_type: 'gemini_agent' }, { agent_override: 'gemini' }), {}, [prepare(old({ sessionType: 'gemini_agent', owedPrompt: 'Go on.' })), prepare(old({ sessionType: 'gemini_agent' })), prepare(null)]],
  // The record of another agent.
  [oneTask({}, {}, { agent_override: 'codex' }), {}, [prepare(old())]],
  [[oneTask({}, {}, { agent_override: 'codex' }), record('own', 'a', { session_type: 'codex_agent', ...ended }), record('side', 'a', { session_type: 'codex_agent', isolated_swimlane_id: 'doing' })].join('\n'), {}, [
    prepare(old()), prepare(old({ owedPrompt: 'Go on.' })), prepare(old({ isolatedSwimlaneId: 'doing' })), prepare(old({ isolatedSwimlaneId: 'other' })), prepare(old({ owedPrompt: '' })),
  ]],
  [[oneTask({}, {}, { agent_override: 'codex' }), record('own', 'a', { session_type: 'codex_agent', agent_session_id: null })].join('\n'), {}, [prepare(old())]],
  // The account.
  [oneTask({}, { account_id: 'acc-1' }), { account: { id: 'acc-1', agent: 'claude', kind: 'folder', env: { CLAUDE_CONFIG_DIR: '/acc/1' } } }, [prepare(old()), prepare(null)]],
  [oneTask({}, { account_id: 'acc-1' }), { account: { id: 'acc-2', agent: 'claude', kind: 'key-file', env: { AGENT: 'mine' } } }, [prepare(old())]],
  [oneTask({}, { account_id: 'acc-1' }), {}, [prepare(old())]],
  [oneTask({}, {}), { account: { id: 'acc-2', agent: 'claude', kind: 'folder', env: {} } }, [prepare(old())]],
  // An agent on a server of its own.
  [oneTask(), { config: remoteServer('http://server') }, [prepare(null), prepare(old()), { fail: 'env' }, prepare(null), { fail: 'env' }, prepare(old()), { fail: 'command' }, prepare(null), { fail: 'account' }, prepare(null), { fail: 'createId' }, prepare(null)]],
  [oneTask(), { config: remoteServer(null) }, [prepare(null)]],
  // The settings.
  [oneTask(), { config: { mcpServer: { enabled: false }, browserAutomation: { enabled: false }, agent: { permissionMode: 'plan', launchOptions: { claude: { other: true } } } }, shell: 'pwsh', mcp: null }, [prepare(null)]],
  [oneTask({ profile_id: 'fast', model_override: 'mine' }), { profiles: profile({ doing: { modelOverride: 'theirs', effortOverride: 'max', permissionMode: 'plan', agentOverride: 'codex' } }) }, [prepare(null)]],
  [oneTask({ run_mode: 'agent_override' }, null, { role: 'todo', model_override: 'big' }), { defaults: { agent: 'codex', model: 'mid', effort: 'low' } }, [prepare(null), prepare(null, { hasRecord: true })]],
  [oneTask({ agent: 'codex' }), {}, [prepare(null, { hasRecord: true }), { fail: 'detect' }, prepare(null), { set: { cliPaths: {} } }, prepare(null)]],
  [oneTask({ agent_override: 'nobody' }), {}, [prepare(null)]],
  [oneTask(), { host: 'host-1' }, [prepare(null), prepare(old()), prepare(null, { cwd: '/elsewhere' })]],
  [oneTask({}, { cli_target: SSH, ...gone }), { host: 'host-1' }, [prepare(old())]],
  [oneTask({ pr_url: 'https://example.test/pull/7', pr_number: 7 }, gone), { ...provesGone, recap }, [prepare(old())]],
];

/** A made-up board, with settings, failures and waits on it. */
function madeUp(choices: Choices): Case {
  const lanes = ['l1', 'l2', 'l3'];
  const maybe = <Value>(percent: number, value: Value): Value | null => (choices.chance(percent) ? value : null);
  const rows = lanes.map((id, position) => lane(id, {
    position, auto_spawn: choices.chance(80) ? 1 : 0, role: maybe(12, choices.one(['todo', 'done'])), session_target: choices.chance(20) ? 'isolated' : 'main',
    max_agents: maybe(50, 1 + choices.below(3)), agent_override: maybe(25, choices.one(['claude', 'codex', 'gemini'])), permission_mode: maybe(20, choices.one(['plan', 'acceptEdits', 'bypassPermissions'])),
  }));
  const taskIds = ['a', 'b', 'c', 'd', 'e'].slice(0, 2 + choices.below(4));
  const sessions: string[] = [];
  const sessionIds: string[] = [];
  taskIds.forEach((id, index) => {
    const tree = maybe(30, choices.one([TREE, LOST]));
    rows.push(task(id, choices.one(lanes), {
      position: taskIds.length - index, worktree_path: tree, profile_id: maybe(15, 'fast'), agent: maybe(30, choices.one(['claude', 'codex'])), session_id: maybe(30, `${id}-0`), use_worktree: maybe(20, 0), model_override: maybe(15, 'mine'),
    }));
    for (let count = 0; count < choices.below(4); count += 1) {
      const recordId = `${id}-${count}`;
      sessionIds.push(recordId);
      const status = choices.one(['running', 'suspended', 'suspended', 'orphaned', 'exited', 'exited', 'queued']);
      sessions.push(record(recordId, id, {
        status, exit_code: status === 'exited' ? choices.one([0, 1, 137]) : null, suspended_by: status === 'suspended' ? choices.one(['user', 'system', 'auto', 'low_memory']) : null, session_type: `${choices.one(['claude', 'claude', 'codex', 'gemini'])}_agent`,
        agent_session_id: maybe(80, `talk-${recordId}`), cwd: tree && choices.chance(80) ? tree : REPO, isolated_swimlane_id: maybe(15, choices.one(lanes)), started_at: `2026-02-01T00:00:0${choices.below(6)}.000Z`,
        prompt: maybe(30, 'Go on.'), prompt_owed_swimlane_id: maybe(20, choices.one(lanes)), launch_failed_at: maybe(10, NOW), agent_never_ran_at: maybe(10, NOW), queued_at: maybe(15, NOW), account_id: maybe(20, 'acc-1'),
        transcript_path: maybe(30, choices.one(['/home/dev/gone.jsonl', '/home/dev/here.jsonl'])), total_input_tokens: maybe(30, 10), start_blocked_reason: maybe(8, 'worktree-taken'), last_pty_cols: maybe(30, 100), last_pty_rows: maybe(30, 30),
      }));
    }
  });
  const steps: Step[] = [];
  const names = ['spawn', 'spawn', 'detect', 'account', 'command', 'env', 'trust', 'reannounce', 'firstAgent'];
  if (choices.chance(60)) steps.push({ fail: choices.one(names) });
  const held = maybe(45, choices.one(['spawn', 'detect', 'account']));
  if (held) steps.push({ hold: held });
  steps.push(choices.chance(80) ? RESUME : resumeWith({ regardless: choices.chance(50) }, sessionIds.filter(() => choices.chance(60))));
  if (choices.chance(40)) steps.push(AUTO);
  if (held) {
    if (choices.chance(50)) steps.push({ sql: `UPDATE tasks SET ${choices.one(["session_id = 'other'", "swimlane_id = 'l1'", "title = 'New'"])} WHERE id = '${choices.one(taskIds)}';` });
    for (let count = 0; count < 8; count += 1) steps.push(choices.chance(20) ? { fail: choices.one(names) } : { release: held });
  }
  steps.push(AUTO);
  return [board(...rows, ...sessions), {
    spawned: choices.one(['running', 'running', 'running', 'queued', 'exited'] as const),
    config: { agent: { autoResumeSessionsOnRestart: !choices.chance(12) } },
    profiles: profile({ l1: { autoSpawn: choices.chance(50), agentOverride: 'codex' }, l2: { sessionTarget: 'isolated' } }),
    account: choices.chance(40) ? { id: 'acc-1', agent: 'claude', kind: 'folder', env: { CLAUDE_CONFIG_DIR: '/acc/1' } } : null,
    sessions: choices.chance(20) ? [{ id: 'live', taskId: choices.one(taskIds), status: choices.one(['running', 'exited']) }] : [],
    defaults: { agent: maybe(30, choices.one(['claude', 'codex'])), model: maybe(30, 'mid'), effort: maybe(30, 'low') },
  }, steps];
}

const recorded = { call: runStartup, files, now: NOW, platform: 'linux' as const };

const shutdownBoard = board(lane('doing'), ...['a', 'b', 'c', 'd'].map((id, position) => task(id, 'doing', { position })), record('old-a', 'a', ended), record('old-d', 'd'));

/** Recorded in `newer/`, because 0.74.0 does not tell what an agent was opened with that is taken back from a host. */
export const hosts = { 'startup-hosts': { ...recorded, inputs: hostCases } };

export default {
  'startup-auto-spawn': { ...recorded, inputs: autoCases },
  'startup-resume': { ...recorded, inputs: resumeCases },
  'startup-prepare': { ...recorded, inputs: prepareCases },
  'startup-mixed': { ...recorded, inputs: scripts(120, madeUp) },
  /** The app closes once in a process, so this is the only case of its platform. */
  'startup-shutdown': {
    ...recorded,
    platform: 'darwin' as const,
    inputs: [[shutdownBoard, {}, [
      { hold: 'detect' }, { hold: 'firstAgent' },
      { call: 'auto', values: [{ tasks: ['a'], sessions: [] }] }, { call: 'auto', values: [{ tasks: ['b', 'c'], sessions: [] }] }, resumeWith({}, ['old-d']),
      { shutdown: true }, { release: 'detect' }, { release: 'detect' }, { release: 'firstAgent' }, AUTO, RESUME,
    ]]] as Case[],
  },
  'startup-can-recreate': {
    ...recorded,
    inputs: [
      ...[TREE, LOST, REPO, null].flatMap((worktree) => [null, 0, 1].map((use): Case => [oneTask(), {}, [{ call: 'recreate', values: [{ worktree_path: worktree, use_worktree: use, agent_override: null }, null, REPO] }]])),
      ...[null, 'claude', 'codex'].flatMap((own) => [null, 'claude', 'codex'].map((column): Case => [oneTask(), { config: remoteServer(null), defaults: { agent: own === null ? 'codex' : null, model: null, effort: null } }, [
        { call: 'recreate', values: [{ worktree_path: LOST, use_worktree: null, agent_override: own }, column === null ? null : { agent_override: column }, REPO] },
      ]])),
      ...['/plain', TREE].map((project): Case => [oneTask(), {}, [{ call: 'recreate', values: [{ worktree_path: LOST, use_worktree: null, agent_override: null }, null, project] }]]),
      // No agent is named anywhere.
      [oneTask(), { config: remoteServer(null) }, [{ call: 'recreate', values: [{ worktree_path: LOST, use_worktree: null, agent_override: null }, null, REPO] }]],
    ],
  },
};
