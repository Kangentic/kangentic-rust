// What a start of an agent asks of the rest of the app, in which order, and what it leaves in the project. The
// database, its repositories and all the engine calls inside the app are the original's. The agent, the terminals,
// the accounts and the hosts are made up, and write down what they are asked.
import { mock } from 'node:test';
import type Database from 'better-sqlite3';
import { setAccountService } from '../../../../../../src/main/accounts/account-service';
import type { AgentAdapter, SpawnCommandOptions } from '../../../../../../src/main/agent/agent-adapter';
import { onKangenticText } from '../../../../../../src/main/automations/turn-end/typed-message-ledger';
import { recapKindOf, resetRecapSessionsForTests } from '../../../../../../src/main/automations/turn-end/recap-turns';
import { projectDbs } from '../../../../../../src/main/db/database';
import { AttachmentRepository } from '../../../../../../src/main/db/repositories/attachment-repository';
import { devPortRepository } from '../../../../../../src/main/db/repositories/dev-port-repository';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { setPlanApprovalModeResolver, spawnedSessionFor } from '../../../../../../src/main/plan-approval/plan-approval-spawns';
import { HostFileSync, resetHostFileSyncState } from '../../../../../../src/main/remote/host-file-sync';
import { setRemoteProjectLookup } from '../../../../../../src/main/remote/host-paths';
import { setHostAccessLookup } from '../../../../../../src/main/remote/host-transfer';
import { setRemoteLaunchResolver } from '../../../../../../src/main/remote/remote-launch';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import type { TerminalSubmit } from '../../../../../../src/main/pty/terminal-submit';
import type { EarlyAgentHandle } from '../../../../../../src/main/transition-engine/early-agent';
import { TransitionEngine, type SpawnOverrides } from '../../../../../../src/main/transition-engine/transition-engine';
import type { ActionConfig, ExitSequenceStep, PermissionMode, SessionIdCreation, SpawnSessionInput, Task } from '../../../../../../src/shared/types';
import { EXECUTING, NOW, row, session, task as unnumberedTask } from '../../../../db/repositories/fixtures/record/harness';
import { agentRegistry } from './agents';
import { openProject } from './cleanup';

const PROJECT = '/repo';
const TASK = 'task-1234567890';

/** What the made-up agent can do. A member that is left out is one its adapter does not have. */
interface AgentFacts {
  cli?: { found: boolean; path: string | null; version: string | null };
  trustFails?: string;
  buildFails?: string;
  /** Whether its input box takes a first message, once it runs. */
  inputBox?: boolean;
  typesFreshPrompt?: boolean;
  typesResumePrompt?: boolean;
  callerId?: boolean;
  creates?: SessionIdCreation | string;
  restoresMode?: boolean;
  approvesPlans?: boolean;
  exitSequence?: ExitSequenceStep[];
  env?: Record<string, string>;
  launchOptions?: Array<{ id: string; default: boolean }>;
  /** Edits files on the host. */
  hostFiles?: boolean;
}

/** What the rest of the app answers. */
interface OutsideFacts {
  shell?: string;
  /** The agent runs on a host. A text is why it cannot. */
  host?: true | string;
  pullFails?: string;
  pushFails?: string;
  account?: { id: string; kind: 'default' | 'folder'; env: Record<string, string> };
  accountFails?: string;
  spawns?: 'running' | 'queued' | 'exited';
  spawnFails?: string;
  transcript?: string;
  /** The commit the folder is at. False fails, and one that is left out has nobody to ask. */
  head?: string | null | false;
  planMode?: PermissionMode;
  freeSlots?: number;
  hasSession?: boolean;
  columnFull?: boolean;
  /** Of an early agent: whether it still runs unseen, shows its input box, and can be taken over. */
  hidden?: boolean;
  atInput?: boolean;
  adopts?: boolean;
  reportedAgentSessionId?: string;
  devPort?: number;
}

type Overrides = Omit<SpawnOverrides, 'owedPromptOpening' | 'earlyAgent'> & {
  /** What an owed prompt becomes. `<owed>` is the prompt, and null is nothing. */
  owedOpening?: string | null;
};

interface Start {
  permission?: PermissionMode | null;
  skipTemplate?: boolean;
  resumePrompt?: string;
  agent?: string;
  prefix?: string;
  overrides?: Overrides;
}

type Step =
  | { early: { permission?: PermissionMode | null; agent?: string; overrides?: Overrides; startPath?: 'workflow'; folder?: string } }
  | { start: Start }
  | { legacy: { config: ActionConfig; permission?: PermissionMode | null; agent?: string; overrides?: Overrides } }
  /** Builds the command of the last session again, with other settings. */
  | { rebuild: { model: string | null; effort: string | null } }
  /** The time that goes by, in milliseconds. */
  | { wait: number }
  | { sql: string };

interface Story {
  sql?: string[];
  config?: Record<string, unknown>;
  agent?: AgentFacts;
  outside?: OutsideFacts;
  /** The start is called off as soon as this is asked. */
  callOffAt?: string;
  steps: Step[];
}

/** With its keys in order, because the port has an order of its own. */
function sorted(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object') return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined);
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

const HOST = { hostId: 'host-1234567', cwd: '/home/dev/project', shellName: 'bash' };

function ofAgent(name: string, facts: AgentFacts, note: (step: string, ...asked: unknown[]) => void): AgentAdapter {
  const creates = facts.creates;
  return {
    name,
    displayName: 'Fake Agent',
    sessionType: 'fake_agent',
    supportsCallerSessionId: facts.callerId ?? false,
    resumePromptDelivery: facts.typesResumePrompt ? 'typed' : 'command-line',
    remoteCliName: 'fake',
    runtime: {},
    ...(facts.typesFreshPrompt ? { freshPromptDelivery: 'typed' } : {}),
    ...(facts.inputBox === undefined ? {} : { firstPromptMayBeTyped: () => facts.inputBox }),
    ...(facts.approvesPlans ? { supportsPlanAutoApproval: true } : {}),
    ...(facts.restoresMode ? { restoresPermissionModeOnResume: true } : {}),
    ...(facts.launchOptions ? { launchOptions: facts.launchOptions } : {}),
    ...(facts.exitSequence ? { getExitSequence: () => facts.exitSequence } : {}),
    ...(facts.hostFiles ? { remoteFiles: () => ({ home: ['.fake.json'], project: [] }) } : {}),
    detect: async (override: string | null) => {
      note('detect', override);
      return facts.cli ?? { found: true, path: '/usr/bin/fake', version: '1.2.3' };
    },
    ensureTrust: async (folder: string, place: { kind: string } | null) => {
      note('trust', folder, place?.kind ?? null);
      if (facts.trustFails) throw new Error(facts.trustFails);
    },
    ...(creates === undefined ? {} : {
      createSessionId: async (cli: string, folder: string, place: { kind: string } | null | undefined, server: { url: string } | undefined, launch: unknown) => {
        note('create-id', cli, folder, place?.kind ?? null, server?.url ?? null, launch ?? null);
        if (typeof creates === 'string') throw new Error(creates);
        return creates;
      },
    }),
    abandonFreshSession: (id: string, server: { url: string }) => note('abandon-id', id, server.url),
    buildCommand: (options: SpawnCommandOptions) => {
      const { cliTarget, ...others } = options;
      note('build', sorted({ ...others, place: cliTarget?.kind ?? null }));
      if (facts.buildFails) throw new Error(facts.buildFails);
      const flags = [options.resume ? '--resume' : '--session-id', options.sessionId ?? 'none', options.model ?? '-', options.effort ?? '-'];
      return `"${options.agentPath}" ${flags.join(' ')}${options.prompt === undefined ? '' : ` "${options.prompt}"`}`;
    },
    buildEnv: () => facts.env ?? null,
    removeHooks: (folder: string, id: string) => note('release', folder, id),
  } as unknown as AgentAdapter;
}

async function tell(story: Story) {
  const { sql = [], config = {}, agent = {}, outside = {}, callOffAt, steps } = story;
  const db = openProject([...BOARD, ...sql]);
  const log: unknown[] = [];
  const stop = new AbortController();
  const note = (step: string, ...asked: unknown[]) => {
    log.push([step, ...asked]);
    if (step === callOffAt) stop.abort();
  };
  listenTo(db, outside, note);
  for (const name of ['fake', 'other']) agentRegistry.register(ofAgent(name, agent, note));

  const spawned: SpawnSessionInput[] = [];
  const sessions = {
    getShell: async () => { note('shell'); return outside.shell ?? 'bash'; },
    spawn: async (input: SpawnSessionInput & { rebuildCommand?: unknown; agentParser?: AgentAdapter }) => {
      const { rebuildCommand, agentParser, ...facts } = input;
      note('spawn', sorted({ ...facts, rebuilds: rebuildCommand !== undefined, parsedBy: agentParser?.name ?? null }));
      spawned.push(input);
      if (outside.spawnFails) throw new Error(outside.spawnFails);
      return { id: input.id, status: outside.spawns ?? 'running' };
    },
    markIdleAuthoritative: (id: string) => note('idle', id),
    getAgentReportedTranscriptPath: (id: string) => { note('transcript', id); return outside.transcript ?? null; },
    reannounceOpenTurn: (id: string) => note('reannounce', id),
    isHiddenUntilAdopted: (id: string) => { note('is-hidden', id); return outside.hidden ?? true; },
    // No time left is the same to it, however long ago that was.
    awaitAltScreen: async (id: string, budget: number) => { note('await-screen', id, Math.max(0, budget)); return outside.atInput ?? true; },
    adoptSession: (id: string) => { note('adopt', id); return outside.adopts ?? true; },
    getSession: (id: string) => (outside.reportedAgentSessionId ? { id, agentSessionId: outside.reportedAgentSessionId } : undefined),
    getFreeAgentSlots: () => outside.freeSlots ?? 1,
    hasSessionForTask: () => outside.hasSession ?? false,
    columnBlocks: (input: unknown) => { note('column-blocks', input); return outside.columnFull ?? false; },
    kill: (id: string) => note('kill', id),
    awaitExit: async (id: string) => note('await-exit', id),
    remove: (id: string) => note('remove', id),
  };
  const engineConfig = {
    permissionMode: 'default',
    projectPath: PROJECT,
    projectId: 'project-1',
    projectName: 'Repo',
    designGuide: '',
    gitConfig: { defaultBaseBranch: 'main' },
    mcpServerEnabled: true,
    browserAutomationEnabled: false,
    mcpServerUrl: 'http://127.0.0.1:4000/mcp/project-1',
    mcpServerToken: 'token',
    defaultAgent: 'fake',
    cliPathOverrides: {},
    executionServers: {},
    execution: {},
    launchOptions: {},
    ...config,
  };
  const tasks = new TaskRepository(db);
  const engine = new TransitionEngine(
    sessions as unknown as SessionManager,
    {} as TerminalSubmit,
    tasks,
    () => engineConfig as never,
    new SessionRepository(db),
    new AttachmentRepository(db),
    undefined,
    undefined,
    {
      onConversationExpired: (notice) => note('expired', notice),
      ...(outside.head === undefined ? {} : {
        readStartHead: async (folder: string) => {
          note('head', folder);
          if (outside.head === false) throw new Error('no git');
          return outside.head as string | null;
        },
      }),
    },
  );

  const answers: unknown[] = [];
  let early: EarlyAgentHandle | null = null;
  const withFunctions = (overrides: Overrides | undefined): SpawnOverrides | undefined => {
    if (!overrides && !early) return undefined;
    const { owedOpening, ...plain } = overrides ?? {};
    return {
      ...plain,
      ...(early ? { earlyAgent: early } : {}),
      ...(owedOpening === undefined ? {} : { owedPromptOpening: (owed: string | null) => owedOpening?.replace('<owed>', owed ?? 'nothing') }),
    };
  };
  const take = async (step: Step): Promise<unknown> => {
    const card = tasks.getById(TASK) as Task;
    if ('sql' in step) { db.exec(step.sql); return null; }
    if ('wait' in step) { mock.timers.setTime(Date.now() + step.wait); return null; }
    if ('rebuild' in step) return spawned.at(-1)?.rebuildCommand?.(step.rebuild);
    if ('legacy' in step) {
      const { config: row, permission, agent: other, overrides } = step.legacy;
      return engine.runLegacySpawnAgent(row, card, permission, stop.signal, other, withFunctions(overrides));
    }
    if ('start' in step) {
      const { permission, skipTemplate, resumePrompt, agent: other, prefix, overrides } = step.start;
      return engine.resumeSuspendedSession(card, permission, skipTemplate, resumePrompt, stop.signal, other, prefix, withFunctions(overrides));
    }
    const { permission, agent: other = 'fake', overrides, startPath, folder } = step.early;
    early = await engine.launchEarlyAgent({
      task: card, worktreePath: folder ?? PROJECT, permissionOverride: permission, agentOverride: other,
      spawnOverrides: withFunctions(overrides), startPath, signal: stop.signal,
    });
    if (!early) return null;
    const { sessionId, taskId, agentName, agentSessionId, command, cwd, launchKey, launchedAt } = early;
    return { sessionId, taskId, agentName, agentSessionId, command, cwd, launchKey, launchedAt };
  };
  try {
    for (const step of steps) {
      try {
        answers.push(await take(step));
      } catch (error) {
        if (error instanceof TypeError || error instanceof ReferenceError) throw error;
        const { name, message } = error as Error;
        answers.push({ threw: name === 'AbortError' ? 'called off' : message });
      }
    }
  } finally {
    stopListening();
  }
  const ids = spawned.map((input) => input.id ?? '');
  return {
    answers,
    log,
    task: db.prepare('SELECT session_id, agent FROM tasks WHERE id = ?').get(TASK),
    sessions: db.prepare(`SELECT id, session_type, isolated_swimlane_id, agent_session_id, command, cwd, permission_mode, prompt, status, exit_code,
      started_at, suspended_at, exited_at, suspended_by, cli_target, start_head_sha, account_id, transcript_path, agent_never_ran_at,
      prompt_owed_swimlane_id, applied_model, applied_effort FROM sessions ORDER BY rowid`).all(),
    noted: ids.map((id) => spawnedSessionFor(id) ?? null),
    recaps: ids.map((id) => recapKindOf(id)),
    early: (early as EarlyAgentHandle | null)?.isSettled() ?? null,
  };
}

/** Puts the made-up rest of the app in place. */
function listenTo(db: Database.Database, outside: OutsideFacts, note: (step: string, ...asked: unknown[]) => void): void {
  resetRecapSessionsForTests();
  resetHostFileSyncState();
  projectDbs.clear();
  projectDbs.set('project-1', db);
  onKangenticText({ given: (project, id, text) => note('typed', project, id, text), notDelivered: () => undefined });
  setPlanApprovalModeResolver(() => outside.planMode ?? null);
  Object.assign(devPortRepository, { getByTaskId: () => (outside.devPort ? { port: outside.devPort } : null) });
  setAccountService({
    resolveForSpawn: async (agent: string, override?: string | null, conversation?: string | null, resume?: unknown) => {
      // The difference between no conversation and one on the agent's own login matters here.
      note('account', agent, override ?? null, conversation === undefined ? 'no conversation' : conversation, resume ?? null);
      if (outside.accountFails) throw new Error(outside.accountFails);
      const { account } = outside;
      return account ? { id: account.id, agent, kind: account.kind, env: account.env } : null;
    },
    reportProblem: () => undefined,
  } as never);
  setRemoteProjectLookup(outside.host ? () => ({ hostId: HOST.hostId, path: HOST.cwd }) as never : null);
  setHostAccessLookup(null);
  setRemoteLaunchResolver(outside.host ? {
    resolve: async ({ cwd }: { cwd: string }) => {
      note('host', cwd);
      if (typeof outside.host === 'string') throw new Error(outside.host);
      const place = {
        kind: 'ssh' as const, hostId: HOST.hostId, home: '/home/dev', shellName: 'bash', localHome: '/mirror',
        roots: [{ local: PROJECT, host: HOST.cwd }], linuxCliPath: 'fake',
      };
      return { place, remote: { ...HOST, cwd: cwd.replace(PROJECT, HOST.cwd) } };
    },
    resolveShell: async () => null,
  } : null);
  Object.assign(HostFileSync, {
    pull: async (_declaration: unknown, folder: string) => {
      note('pull', folder);
      if (outside.pullFails) throw new Error(outside.pullFails);
      return {
        push: async () => { note('push'); if (outside.pushFails) throw new Error(outside.pushFails); },
        abandon: () => note('abandon-files'),
        settle: async () => note('settle-files'),
      };
    },
  });
}

function stopListening(): void {
  onKangenticText(null);
  setPlanApprovalModeResolver(null);
  setAccountService(null);
  setRemoteProjectLookup(null);
  setRemoteLaunchResolver(null);
}

const BOARD = [unnumberedTask(TASK, { display_id: 12, title: 'Fix the login', description: 'It loses the text.', swimlane_id: EXECUTING })];
const CONVERSATION = 'conversation-1234';

/** A session of the task that can be gone on with. */
const paused = (values: object = {}) => session('session-old', TASK, {
  session_type: 'fake_agent', status: 'suspended', suspended_at: '2026-12-02T00:00:00.000Z', suspended_by: 'system', agent_session_id: CONVERSATION,
  permission_mode: 'plan', last_pty_cols: 100, last_pty_rows: 30, prompt: 'What it was asked', ...values,
});
/** Nothing was ever written in it, and what it was asked is owed. */
const neverRan = (values: object = {}) => paused({ agent_never_ran_at: '2026-12-01T00:00:00.000Z', ...values });
/** Its conversation was of a CLI elsewhere, so it is gone. */
const elsewhere = (values: object = {}) => paused({ total_cost_usd: 1.5, cli_target: JSON.stringify({ kind: 'wsl', distro: 'Ubuntu' }), ...values });

const PLAIN: Start = {};
const LONG = 'x'.repeat(130_000);
const LONG_SQL = [`UPDATE tasks SET description = '${LONG}'`];
const SERVER = { executionServers: { fake: { url: 'http://server:1', auth: { kind: 'none' } } }, execution: { fake: { mode: 'remote', workingDirectory: '/srv' } } };
const MINTED: SessionIdCreation = { outcome: 'ok', agentSessionId: 'minted-id-12345' } as SessionIdCreation;
const start = (values: Start = PLAIN): Step => ({ start: values });

const FRESH: Story[] = [
  { steps: [start(), { rebuild: { model: 'opus', effort: null } }, { rebuild: { model: null, effort: 'high' } }] },
  { agent: { callerId: true }, steps: [start({ permission: 'acceptEdits', overrides: { model: 'sonnet', effort: 'low', startPath: 'workflow', sessionStartContext: 'You are back.' } })] },
  { agent: { creates: MINTED, env: { FAKE: '1' }, exitSequence: ['\x1b', { delayMs: 100 }, '/exit\r'] }, outside: { spawns: 'queued' }, steps: [start()] },
  { agent: { creates: { outcome: 'timeout', agentSessionId: null } as SessionIdCreation }, steps: [start()] },
  { agent: { creates: 'no answer' }, steps: [start()] },
  { agent: { creates: MINTED }, config: SERVER, steps: [start()] },
  { agent: { creates: MINTED }, config: { ...SERVER, executionServers: {} }, steps: [start()] },
  // Which agent, and what it is started with.
  { config: { defaultAgent: 'nobody' }, steps: [start(), start({ agent: 'fake' }), start({ overrides: { agent: 'fake' } }), start({ agent: 'nobody', overrides: { agent: 'fake' } })] },
  { agent: { cli: { found: false, path: null, version: null } }, config: { cliPathOverrides: { fake: '/opt/fake' } }, steps: [start()] },
  { agent: { cli: { found: true, path: '', version: null } }, steps: [start()] },
  {
    agent: { launchOptions: [{ id: 'zoom', default: true }, { id: 'quiet', default: false }] },
    config: { launchOptions: { fake: { quiet: true } }, projectPath: '', mcpServerUrl: undefined, mcpServerEnabled: undefined, projectName: null },
    sql: [`UPDATE tasks SET worktree_path = '/repo/.kangentic/worktrees/12', permission_mode = 'dontAsk'`],
    steps: [start({ permission: 'plan' })],
  },
  { agent: { approvesPlans: true }, outside: { planMode: 'bypassPermissions' }, steps: [start({ permission: 'plan' }), start({ permission: 'default' })] },
  { outside: { account: { id: 'account-1', kind: 'folder', env: { FAKE_HOME: '/accounts/1' } } }, agent: { env: { FAKE: '1', FAKE_HOME: '/own' } }, steps: [start({ overrides: { accountId: 'account-1' } })] },
  { outside: { accountFails: 'the list is gone' }, steps: [start()] },
  // What it opens on.
  { steps: [start({ skipTemplate: true })] },
  { steps: [start({ skipTemplate: true, resumePrompt: '/review' })] },
  { steps: [start({ skipTemplate: true, resumePrompt: '  ' })] },
  { steps: [start({ skipTemplate: true, prefix: 'Read the notes first.' })] },
  { steps: [start({ prefix: 'Read the notes first.' })] },
  { steps: [start({ skipTemplate: true, resumePrompt: '/review', prefix: 'Read the notes first.' })] },
  { steps: [start({ resumePrompt: 'Also look here.' })] },
  { steps: [start({ resumePrompt: 'Also look here.', overrides: { carriedMessageJoinsTemplate: true } })] },
  { steps: [start({ resumePrompt: ' ', overrides: { carriedMessageJoinsTemplate: true } })] },
  { outside: { devPort: 7301 }, steps: [start({ overrides: { firstMessage: '{{title}} on {{devPort}} in {{projectName}}' } })] },
  { steps: [start({ overrides: { firstMessage: '' } }), start({ resumePrompt: 'Alone.', overrides: { firstMessage: '' } })] },
  {
    sql: [row('task_attachments', { id: 'file', task_id: TASK, filename: 'a.png', file_path: '/repo/.kangentic/tasks/a.png', media_type: 'image/png', size_bytes: 1, created_at: 't' })],
    steps: [start({ overrides: { firstMessage: '{{title}}{{attachments}}' } })],
  },
  // What the command line has no room for is typed, and when nothing can be typed it goes there anyway.
  { sql: LONG_SQL, agent: { inputBox: true }, steps: [start({ overrides: { firstMessage: '{{description}}' } })] },
  { sql: LONG_SQL, agent: { inputBox: false }, steps: [start({ overrides: { firstMessage: '{{description}}' } })] },
  { sql: LONG_SQL, agent: { inputBox: true }, steps: [start({ overrides: { firstMessage: '/{{description}}' } })] },
  { agent: { typesFreshPrompt: true, inputBox: true }, steps: [start({ resumePrompt: 'Also look here.' })] },
  { agent: { inputBox: false }, steps: [start({ resumePrompt: LONG, overrides: { firstMessage: '{{title}}', carriedMessageJoinsTemplate: true } })] },
  { agent: { inputBox: true }, steps: [start({ resumePrompt: LONG, overrides: { firstMessage: '{{title}}', carriedMessageJoinsTemplate: true } })] },
  { agent: { typesFreshPrompt: true }, steps: [start({ resumePrompt: 'Also look here.', overrides: { carriedMessageJoinsTemplate: true } })] },
  // A start of its own conversation notes where the work is.
  { outside: { head: 'abc123' }, steps: [start({ overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { outside: { head: false }, steps: [start({ overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { outside: { head: 'abc123', transcript: '/fake/log.jsonl' }, steps: [start()] },
  { steps: [start({ overrides: { isolatedSwimlaneId: EXECUTING } })] },
  {
    steps: [
      { legacy: { config: { agent: 'fake', promptTemplate: 'Look at {{title}}.', nonInteractive: true } } },
      { legacy: { config: { agent: 'nobody' }, agent: 'fake', permission: 'plan', overrides: { model: 'opus' } } },
      { legacy: { config: { agent: 'nobody' } } },
    ],
  },
  // An automation's own agent, which nobody types to.
  { sql: LONG_SQL, agent: { inputBox: true }, steps: [{ legacy: { config: { agent: 'fake', promptTemplate: '{{description}}', nonInteractive: true } } }] },
  // A terminal that failed to start: the program has not run.
  { agent: { callerId: true }, outside: { spawns: 'exited' }, steps: [start()] },
];

const RESUMES: Story[] = [
  { sql: [paused()], steps: [start()] },
  { sql: [paused()], steps: [start({ resumePrompt: 'Go on.', prefix: 'Read the notes first.' })] },
  { sql: [paused()], outside: { spawns: 'queued' }, steps: [start({ resumePrompt: 'Go on.' })] },
  { sql: [paused()], outside: { spawns: 'queued' }, agent: { typesResumePrompt: true }, steps: [start({ resumePrompt: 'Go on.' })] },
  { sql: [paused()], agent: { typesResumePrompt: true }, steps: [start({ resumePrompt: 'Go on.' })] },
  { sql: [paused()], steps: [start({ resumePrompt: `${LONG}` })] },
  { sql: [paused()], agent: { restoresMode: true }, steps: [start({ permission: 'plan', overrides: { keepSessionMode: true } }), start({ permission: 'plan' })] },
  { sql: [paused()], agent: { restoresMode: true }, steps: [start({ permission: 'acceptEdits', overrides: { keepSessionMode: true } })] },
  { sql: [paused()], steps: [start({ overrides: { forceFresh: true } })] },
  { sql: [paused({ isolated_swimlane_id: EXECUTING })], steps: [start(), start({ overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { sql: [paused({ last_pty_cols: null })], steps: [start({ overrides: { resumeOnly: true } })] },
  { steps: [start({ overrides: { resumeOnly: true } })] },
  // The account the conversation is of.
  { sql: [paused({ account_id: 'account-1' })], outside: { account: { id: 'account-1', kind: 'folder', env: {} } }, steps: [start()] },
  { sql: [paused({ account_id: 'account-1' })], outside: { account: { id: 'account-2', kind: 'folder', env: { FAKE_HOME: '/accounts/2' } } }, steps: [start()] },
  { sql: [paused()], outside: { account: { id: 'own', kind: 'default', env: {} } }, steps: [start({ overrides: { accountId: null } })] },
  // A conversation that never began.
  { sql: [neverRan()], steps: [start()] },
  { sql: [neverRan()], steps: [start({ resumePrompt: 'Go on.', overrides: { owedOpening: 'Again: <owed>' } })] },
  { sql: [neverRan({ prompt: null })], steps: [start({ overrides: { owedOpening: 'Again: <owed>' } })] },
  { sql: [neverRan()], steps: [start({ prefix: 'Read the notes first.', overrides: { owedOpening: null } })] },
  { sql: [neverRan()], steps: [start({ overrides: { resumeOnly: true } })] },
  { sql: [paused({ launch_failed_at: '2026-12-01T00:00:00.000Z' })], steps: [start({ resumePrompt: 'Go on.', overrides: { owedOpening: 'Again: <owed>' } })] },
  // A conversation that is gone.
  { sql: [elsewhere()], steps: [start()] },
  { sql: [elsewhere()], steps: [start({ resumePrompt: 'Go on.', prefix: 'Read the notes first.' })] },
  // Nothing was ever said in it, so there is nothing to recap: it opens on the task.
  { sql: [neverRan({ cli_target: JSON.stringify({ kind: 'wsl', distro: 'Ubuntu' }) })], steps: [start({ resumePrompt: 'Go on.', overrides: { owedOpening: 'Again: <owed>' } })] },
  { sql: [elsewhere({ total_cost_usd: null })], steps: [start({ resumePrompt: 'Go on.', overrides: { owedOpening: 'Again: <owed>' } })] },
  { sql: [elsewhere({ isolated_swimlane_id: EXECUTING })], steps: [start({ resumePrompt: 'Go on.', overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { sql: [elsewhere({ isolated_swimlane_id: EXECUTING })], steps: [start({ skipTemplate: true, overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { sql: [elsewhere()], steps: [start({ overrides: { resumeOnly: true } })] },
  { sql: [elsewhere(), 'UPDATE tasks SET base_branch = \'develop\''], agent: { typesFreshPrompt: true }, steps: [start()] },
  { sql: [elsewhere()], agent: { inputBox: true }, steps: [start({ resumePrompt: LONG })] },
  { sql: [elsewhere()], agent: { inputBox: false }, steps: [start({ resumePrompt: LONG })] },
  { sql: [paused()], outside: { spawns: 'queued' }, steps: [start()] },
];

/** Everything a start asks, for one that is called off there. */
const STEPS_OF_A_START = ['detect', 'trust', 'shell', 'account', 'create-id', 'build', 'spawn'];
const NO_SESSION_ROW = "CREATE TRIGGER no_insert BEFORE INSERT ON sessions BEGIN SELECT RAISE(ABORT, 'locked'); END";

const FAILURES: Story[] = [
  ...STEPS_OF_A_START.map((callOffAt): Story => ({ agent: { creates: MINTED }, config: SERVER, callOffAt, steps: [start()] })),
  { sql: [paused()], callOffAt: 'build', steps: [start()] },
  { callOffAt: 'detect', steps: [start(), start()] },
  { agent: { trustFails: 'cannot write' }, steps: [start()] },
  { agent: { creates: MINTED, buildFails: 'no such option' }, config: SERVER, steps: [start()] },
  { agent: { creates: MINTED }, config: SERVER, outside: { spawnFails: 'no terminal' }, steps: [start()] },
  { agent: { callerId: true }, outside: { spawnFails: 'no terminal' }, steps: [start()] },
  { sql: [paused()], outside: { spawnFails: 'no terminal' }, steps: [start()] },
  { sql: [NO_SESSION_ROW], steps: [start()] },
  { outside: { head: 'abc123' }, callOffAt: 'head', steps: [start({ overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { agent: { hostFiles: true, creates: MINTED }, config: SERVER, outside: { host: true }, callOffAt: 'push', steps: [start()] },
];
const NO_FOLDER: Story[] = [{ agent: { creates: MINTED }, config: SERVER, steps: [start()] }];

const HOSTS: Story[] = [
  { agent: { callerId: true, hostFiles: true }, outside: { host: true, account: { id: 'own', kind: 'default', env: {} } }, steps: [start()] },
  { agent: { callerId: true }, outside: { host: true }, steps: [start({ prefix: '<handoff><session_history_path>/repo/.kangentic/log.jsonl</session_history_path></handoff>' })] },
  {
    sql: [row('task_attachments', { id: 'file', task_id: TASK, filename: 'a.png', file_path: '/repo/.kangentic/tasks/a.png', media_type: 'image/png', size_bytes: 1, created_at: 't' })],
    outside: { host: true }, steps: [start({ overrides: { firstMessage: '{{title}}{{attachments}}' } })],
  },
  { sql: [paused({ cli_target: JSON.stringify({ kind: 'ssh', hostId: HOST.hostId, home: '/home/dev', shellName: 'bash', localHome: '/mirror', roots: [] }) })], outside: { host: true }, steps: [start({ resumePrompt: 'Go on.' })] },
  { outside: { host: 'the host is away' }, steps: [start(), { early: {} }] },
  { agent: { hostFiles: true }, outside: { host: true, pullFails: 'too large' }, steps: [start()] },
  { agent: { hostFiles: true, creates: MINTED }, config: SERVER, outside: { host: true, pushFails: 'changed on the host' }, steps: [start()] },
  { agent: { hostFiles: true, trustFails: 'cannot write' }, outside: { host: true }, steps: [start()] },
  { agent: { hostFiles: true }, outside: { host: true, spawnFails: 'no terminal' }, steps: [start()] },
  { agent: { hostFiles: true }, outside: { host: true }, callOffAt: 'build', steps: [start()] },
  { sql: LONG_SQL, agent: { inputBox: true }, outside: { host: true }, steps: [start({ overrides: { firstMessage: '{{description}}' } })] },
  { agent: { inputBox: false }, outside: { host: true }, steps: [start({ resumePrompt: LONG, overrides: { firstMessage: '{{title}}', carriedMessageJoinsTemplate: true } })] },
  { agent: { inputBox: true }, outside: { host: true }, steps: [{ early: {} }] },
];

const early = (values: Extract<Step, { early: unknown }>['early'] = {}): Step => ({ early: values });
const BOXED: AgentFacts = { inputBox: true, callerId: true };

const EARLY: Story[] = [
  { agent: BOXED, steps: [early({ startPath: 'workflow' }), start()] },
  { agent: { inputBox: true, env: { FAKE: '1' } }, outside: { head: 'abc123', reportedAgentSessionId: 'reported-id' }, steps: [early({ permission: 'plan', overrides: { isolatedSwimlaneId: EXECUTING } }), start({ permission: 'plan', resumePrompt: 'Also look here.', overrides: { isolatedSwimlaneId: EXECUTING } })] },
  { agent: BOXED, outside: { head: false, account: { id: 'account-1', kind: 'folder', env: {} } }, steps: [early({ overrides: { isolatedSwimlaneId: EXECUTING } }), start({ resumePrompt: 'Also look here.', overrides: { isolatedSwimlaneId: EXECUTING, carriedMessageJoinsTemplate: true } })] },
  { agent: BOXED, steps: [early(), start({ skipTemplate: true })] },
  { agent: BOXED, steps: [early(), start({ skipTemplate: true, resumePrompt: ' ' }), start()] },
  // A long first message, all of it.
  { agent: BOXED, sql: [`UPDATE tasks SET description = '${'word '.repeat(4_000)}end'`], steps: [early(), start({ overrides: { firstMessage: '{{description}}' } })] },
  // One that is not started.
  { steps: [early()] },
  { agent: BOXED, steps: [early({ agent: 'nobody' })] },
  { agent: { inputBox: false }, steps: [early()] },
  { agent: BOXED, outside: { freeSlots: 0 }, steps: [early()] },
  { agent: BOXED, outside: { hasSession: true }, steps: [early()] },
  { agent: BOXED, outside: { columnFull: true }, steps: [early()] },
  { agent: BOXED, sql: [paused()], steps: [early(), early({ overrides: { forceFresh: true } })] },
  { agent: { ...BOXED, cli: { found: false, path: null, version: null } }, steps: [early()] },
  { agent: BOXED, outside: { spawns: 'queued' }, steps: [early(), start()] },
  { agent: BOXED, outside: { spawnFails: 'no terminal' }, steps: [early()] },
  ...['detect', 'trust', 'build'].map((callOffAt): Story => ({ agent: BOXED, callOffAt, steps: [early()] })),
  // One that is not taken over.
  { agent: BOXED, steps: [early({ folder: '/elsewhere' }), start()] },
  { agent: BOXED, outside: { hidden: false }, steps: [early(), start()] },
  { agent: BOXED, steps: [early(), start({ overrides: { model: 'opus' } })] },
  { agent: BOXED, outside: { atInput: false }, steps: [early(), start()] },
  { agent: BOXED, outside: { adopts: false }, steps: [early(), start()] },
  { agent: BOXED, steps: [early(), start({ prefix: 'Read the notes first.' })] },
  { agent: BOXED, steps: [early(), { sql: paused() }, start()] },
  { agent: BOXED, steps: [early(), { sql: neverRan() }, start()] },
  { agent: BOXED, steps: [early(), { sql: elsewhere() }, start()] },
  { agent: BOXED, callOffAt: 'await-screen', steps: [early(), start()] },
  { agent: BOXED, sql: [NO_SESSION_ROW], steps: [early(), start()] },
  { agent: BOXED, steps: [early(), start({ agent: 'other' })] },
  { agent: BOXED, steps: [early({ agent: 'other' }), start({ agent: 'other' })] },
  { agent: BOXED, steps: [early(), start({ overrides: { effort: 'high' } })] },
  { agent: BOXED, steps: [early({ overrides: { sessionStartContext: 'You are back.' } }), start()] },
  // Its input box has 15 seconds from its launch.
  ...[4_000, 14_999, 15_000, 60_000].map((wait): Story => ({ agent: BOXED, steps: [early(), { wait }, start()] })),
];

/** Whether a `.cmd` that cannot be read past gets its message typed, or without what was joined to it. */
const SHIM = { cli: { found: true, path: 'C:\\npm\\fake.cmd', version: '1.2.3' } };
const SHIMS: Story[] = [
  { agent: SHIM, outside: { shell: 'cmd.exe' }, steps: [start({ overrides: { firstMessage: 'Look' } })] },
  { agent: { ...SHIM, inputBox: true }, outside: { shell: 'cmd.exe' }, steps: [start({ overrides: { firstMessage: '{{title}} & go' } })] },
  { agent: SHIM, outside: { shell: 'cmd.exe' }, steps: [start({ overrides: { firstMessage: '{{title}} & go' } })] },
  { agent: SHIM, outside: { shell: 'cmd.exe' }, steps: [start({ resumePrompt: 'Mind 100% of it.\nAll.', overrides: { firstMessage: 'Look', carriedMessageJoinsTemplate: true } })] },
  { agent: SHIM, outside: { shell: 'powershell.exe' }, steps: [start({ resumePrompt: 'Mind 100% of it.\nAll.', overrides: { firstMessage: 'Look', carriedMessageJoinsTemplate: true } })] },
  { agent: { ...SHIM, inputBox: true }, outside: { shell: 'powershell.exe' }, steps: [start({ resumePrompt: 'Mind 100% of it.\nAll.', overrides: { firstMessage: 'Look', carriedMessageJoinsTemplate: true } })] },
  { agent: SHIM, outside: { shell: 'cmd.exe' }, steps: [start({ resumePrompt: 'y'.repeat(9_000), overrides: { firstMessage: 'Look', carriedMessageJoinsTemplate: true } })] },
  // Past what cmd takes typed in bytes, and not in characters, so it runs.
  { agent: SHIM, outside: { shell: 'cmd.exe' }, steps: [start({ resumePrompt: 'é'.repeat(3_600), overrides: { firstMessage: 'Look', carriedMessageJoinsTemplate: true } })] },
  { agent: { ...SHIM, inputBox: true }, outside: { shell: 'cmd.exe' }, steps: [start({ resumePrompt: 'é'.repeat(3_600), overrides: { firstMessage: 'Look', carriedMessageJoinsTemplate: true } })] },
  { agent: { ...SHIM, inputBox: true }, outside: { shell: 'powershell.exe' }, steps: [start({ resumePrompt: '100% of it', overrides: { firstMessage: '/look', carriedMessageJoinsTemplate: true } })] },
  { sql: [paused()], agent: SHIM, outside: { shell: 'powershell.exe' }, steps: [start({ resumePrompt: '100% of it' })] },
  { sql: [paused()], agent: SHIM, outside: { shell: 'powershell.exe', spawns: 'queued' }, steps: [start({ resumePrompt: '100% of it' }), { rebuild: { model: 'opus', effort: null } }] },
  { agent: { ...SHIM, inputBox: true }, outside: { shell: 'cmd.exe' }, steps: [{ legacy: { config: { agent: 'fake', promptTemplate: '{{title}} & go', nonInteractive: true } } }] },
  // The project is on a host.
  { agent: { callerId: true, hostFiles: true }, outside: { host: true, shell: 'cmd.exe' }, steps: [start({ overrides: { firstMessage: '{{title}} & go' } })] },
  // Too long for cmd, with nothing put under it that could be left out.
  { agent: SHIM, outside: { shell: 'cmd.exe' }, steps: [start({ overrides: { firstMessage: 'y'.repeat(9_000) } })] },
];

const recorded = (stories: Story[], values: object = {}) => ({ call: tell, inputs: stories.map((story) => [story]), files: {}, platform: 'linux', now: NOW, ...values });

export const recordings = {
  'fresh-starts': recorded(FRESH),
  'resumed-starts': recorded(RESUMES),
  'failed-starts': recorded(FAILURES),
  'starts-on-a-host': recorded(HOSTS),
  'early-starts': recorded(EARLY),
  // A file has the name of the session's folder.
  'starts-with-no-folder': recorded(NO_FOLDER, { files: { '/repo/.kangentic/sessions/00000000-0000-4000-8000-000000000008': 'a file' } }),
  'starts-through-a-shim': recorded(SHIMS, { platform: 'win32', files: { 'C:\\npm\\fake.cmd': '@echo off\r\nrem not one that npm wrote\r\n' } }),
};
