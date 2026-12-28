// What an agent is asked, and how that gets to it.
import { mock } from 'node:test';
import Database from 'better-sqlite3';
import type { PermissionMode, SessionUsage, SubmissionContext, Swimlane, Task } from '../../../../../../src/shared/types';
import type { AgentAdapter } from '../../../../../../src/main/agent/agent-adapter';
import { isSlashCommand } from '../../../../../../src/main/pty/slash-command';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import { SessionRepository, type IsolatedRunRecord } from '../../../../../../src/main/db/repositories/session-repository';
import { handlerStepReporter } from '../../../../../../src/main/ipc/helpers/handler-step-report';
import {
  prepareInjectionPlan,
  resolveReportedEffort,
  resolveRestartReason,
  resolveSourceEffort,
  resolveTargetSettings,
  restartPhaseFor,
} from '../../../../../../src/main/transition-engine/injection-plan';
import {
  freshPromptRidesCommandLine,
  freshPromptTypedForLength,
  promptMayBeTypedInstead,
  promptRidesCommandLine,
  resumePromptRidesCommandLine,
  textLeftToType,
} from '../../../../../../src/main/transition-engine/resume-prompt-delivery';
import {
  formatReturnRecap,
  gatherReturnRecap,
  mainConversationLeftAt,
  returnRecapOpeningFor,
  withinBudget,
  type ReturnRecapFacts,
} from '../../../../../../src/main/transition-engine/return-recap';
import { isResumeEligible, resolveSpawnIntent, type SpawnIntentOptions } from '../../../../../../src/main/transition-engine/spawn-intent';
import type { SpawnPreambleProjectDefaults } from '../../../../../../src/main/transition-engine/spawn-preamble';
import {
  __resetSpawnProgressForTest,
  beginSpawnStaleProbe,
  claimSpawnProgress,
  clearSpawnProgress,
  createProgressCallback,
  emitSpawnProgress,
  emitSpawnWaiting,
  getInFlightSpawnProgress,
  onSpawnProgressChange,
  onSpawnProgressTransition,
  phaseLabel,
  setSpawnStaleNote,
  touchSpawnStaleProbe,
  type SpawnPhase,
  type SpawnProgressClaim,
} from '../../../../../../src/main/transition-engine/spawn-progress';
import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { NOW, session, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { lane, record, task } from './rows';

const TASK = 'task-1234567890';

function onSessions<T>(statements: string[], read: (sessions: SessionRepository, db: Database.Database) => T): T {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  for (const statement of statements) db.exec(statement);
  return read(new SessionRepository(db), db);
}

const TASK_ROW = taskRow(TASK);
const own = (sessionId: string, fields: Record<string, unknown> = {}): string =>
  session(sessionId, TASK, { agent_session_id: `conversation-${sessionId}`, status: 'running', ...fields });

/** `verifier` lists the conversations that show the command. `null` is an agent without one. */
interface AgentFacts {
  delivery: AgentAdapter['resumePromptDelivery'];
  statedModeWins?: boolean;
  resumeKeepsModel?: boolean;
  verifiesSlash?: boolean;
  escalates?: boolean;
  needsId?: boolean;
  verifier: string[] | null;
}

interface PlanInput {
  agent: AgentFacts | null;
  /** `null` is a move with no database. */
  rows: string[] | null;
  task: Task;
  toLane: Swimlane | null;
  project: SpawnPreambleProjectDefaults | null;
  autoCommand?: string;
  liveEffort: string | null;
  firstReportedEffort: string | null;
  planMode: { reported: boolean; globalPermissionMode: PermissionMode } | null;
  /** Asks of the plan's verifier, `[statement]` changes the rows, and a number moves the clock. */
  asks?: Array<[text: string, sentAt: number, mode: 'command-match' | 'submitted' | 'none'] | [statement: string] | number>;
}

async function planStory(input: PlanInput): Promise<unknown> {
  const asked: SubmissionContext[] = [];
  const facts = input.agent;
  const adapter = facts === null ? undefined : {
    resumePromptDelivery: facts.delivery,
    statedPermissionModeWinsOnResume: facts.statedModeWins,
    resumeKeepsSessionModel: facts.resumeKeepsModel,
    canVerifySlashSubmission: facts.verifiesSlash === undefined ? undefined : () => facts.verifiesSlash,
    canEscalateOnVerificationFailure: facts.escalates === undefined ? undefined : () => facts.escalates,
    requiresAgentSessionIdForVerification: facts.needsId === undefined ? undefined : () => facts.needsId,
    getSubmissionVerifier: () => (facts.verifier === null ? null : async (context: SubmissionContext) => {
      asked.push(context);
      return context.type === 'command-injection' && (facts.verifier ?? []).includes(context.agentSessionId ?? '');
    }),
  } as unknown as AgentAdapter;
  const db = new Database(':memory:');
  runProjectMigrations(db);
  for (const statement of input.rows ?? []) db.exec(statement);
  const plan = prepareInjectionPlan({
    adapter,
    sessionRepo: input.rows === null ? null : new SessionRepository(db),
    task: input.task,
    toLane: input.toLane,
    project: input.project,
    autoCommand: input.autoCommand,
    liveEffort: input.liveEffort,
    firstReportedEffort: input.firstReportedEffort,
    planMode: input.planMode,
  });
  if (plan === null) return null;
  const answers: boolean[] = [];
  for (const ask of input.asks ?? []) {
    if (typeof ask === 'number') mock.timers.setTime(Date.now() + ask);
    else if (ask.length === 1) db.exec(ask[0]);
    else answers.push(await plan.verifier!(...ask));
  }
  return { sequence: plan.sequence, verifies: plan.verifier !== null, restartReason: plan.restartReason, answers, asked };
}

const CLI: AgentFacts = { delivery: 'command-line', verifier: ['conversation-one'] };
const PROJECT: SpawnPreambleProjectDefaults = { default_agent: 'claude', default_model: 'opus', default_effort: 'high' };
const ROWS = [TASK_ROW, own('one', { applied_model: 'opus', applied_effort: 'high' })];
const plan = (fields: Partial<PlanInput> = {}): PlanInput => ({
  agent: CLI, rows: ROWS, task: task({ session_id: 'one' }), toLane: lane(), project: PROJECT,
  liveEffort: null, firstReportedEffort: null, planMode: null, ...fields,
});
const planMode = (reported: boolean, globalPermissionMode: PermissionMode = 'default') => ({ reported, globalPermissionMode });
const GO = { autoCommand: 'go' };
const ASK = ['go', 5, 'submitted'] as [string, number, 'submitted'];

const PLANS: PlanInput[] = [
  plan(),
  plan(GO),
  plan({ autoCommand: ' \n\ufeff' }),
  plan({ autoCommand: '  /review the change\u00a0' }),
  plan({ autoCommand: '/review', agent: { ...CLI, verifiesSlash: false } }),
  plan({ autoCommand: 'review', agent: { ...CLI, verifiesSlash: false } }),
  plan({ autoCommand: '/review', agent: { ...CLI, verifiesSlash: true, escalates: true } }),
  plan({ ...GO, agent: { ...CLI, escalates: false } }),
  plan({ ...GO, agent: { ...CLI, delivery: 'typed' } }),
  plan({ ...GO, agent: { ...CLI, delivery: 'no-resume' } }),
  plan({ autoCommand: '/go', agent: null }),
  plan({ ...GO, rows: null }),
  plan({ ...GO, agent: { ...CLI, verifier: null } }),
  plan({ ...GO, rows: [TASK_ROW] }),
  // The model and the effort.
  plan({ toLane: lane({ model_override: 'sonnet' }) }),
  plan({ toLane: lane({ effort_override: 'low' }) }),
  plan({ toLane: lane({ model_override: 'sonnet', effort_override: 'low' }), agent: { ...CLI, resumeKeepsModel: true } }),
  plan({ toLane: lane({ model_override: 'sonnet' }), task: task({ session_id: 'one', model_override: 'opus' }) }),
  plan({ toLane: lane({ effort_override: 'low' }), task: task({ session_id: 'one', effort_override: 'max' }) }),
  plan({ rows: null }),
  plan({ rows: null, project: null }),
  plan({ rows: null, toLane: null }),
  plan({ toLane: lane({ agent_override: 'codex' }) }),
  plan({ liveEffort: 'medium', firstReportedEffort: 'medium' }),
  plan({ liveEffort: 'low', firstReportedEffort: 'medium' }),
  plan({ rows: [TASK_ROW, own('one'), own('two', { applied_model: 'opus', applied_effort: 'high' })], task: task({ session_id: 'gone' }) }),
  // Plan mode.
  ...([true, false] as const).flatMap((statedModeWins) => [
    plan({ agent: { ...CLI, statedModeWins }, toLane: lane({ permission_mode: 'plan' }), planMode: planMode(false) }),
    plan({ agent: { ...CLI, statedModeWins }, toLane: lane({ permission_mode: 'acceptEdits' }), planMode: planMode(true) }),
  ]),
  plan({ agent: { ...CLI, statedModeWins: true }, toLane: lane({ permission_mode: 'plan' }), planMode: planMode(true) }),
  plan({ agent: { ...CLI, statedModeWins: true }, planMode: planMode(true) }),
  plan({ agent: { ...CLI, statedModeWins: true }, planMode: planMode(true, 'acceptEdits') }),
  plan({ agent: { ...CLI, statedModeWins: true }, toLane: null, planMode: planMode(true, 'acceptEdits') }),
  plan({ agent: { ...CLI, statedModeWins: true }, toLane: lane({ permission_mode: 'plan' }), task: task({ session_id: 'one', permission_mode: 'acceptEdits' }), planMode: planMode(true) }),
  plan({ agent: { ...CLI, statedModeWins: true, resumeKeepsModel: true }, toLane: lane({ permission_mode: 'plan', model_override: 'sonnet' }), planMode: planMode(false) }),
  // The verifier.
  plan({ ...GO, asks: [ASK, ['go', 5, 'none'], ['/model opus', 7, 'command-match']] }),
  plan({ ...GO, asks: [ASK, ["UPDATE sessions SET agent_session_id = 'conversation-new', cwd = '/moved', transcript_path = '/new.jsonl'"], 249, ASK, 1, ASK] }),
  plan({ ...GO, asks: [["UPDATE sessions SET agent_session_id = 'conversation-new'"], ASK], agent: { ...CLI, verifier: ['conversation-new'] } }),
  plan({ ...GO, asks: [["UPDATE sessions SET agent_session_id = 'conversation-new'"], ASK], agent: { ...CLI, verifier: [] } }),
  plan({ ...GO, asks: [["UPDATE sessions SET agent_session_id = ''"], ASK] }),
  plan({ ...GO, asks: [['DELETE FROM sessions'], ASK] }),
  plan({ ...GO, asks: [ASK], rows: [TASK_ROW, own('one', { agent_session_id: null })] }),
  plan({ ...GO, asks: [ASK, ["UPDATE sessions SET agent_session_id = 'conversation-new'"], 300, ASK], rows: [TASK_ROW, own('one', { agent_session_id: null, transcript_path: '/a.jsonl' })], agent: { ...CLI, needsId: false } }),
  plan({ ...GO, asks: [ASK], agent: { ...CLI, needsId: true } }),
  plan({ ...GO, asks: [ASK], rows: [TASK_ROW, own('one', { cwd: '' })] }),
  plan({ ...GO, asks: [["UPDATE sessions SET agent_session_id = 'conversation-new', cwd = '/moved'"], ASK], rows: [TASK_ROW, own('one', { cwd: '' })] }),
  plan({ ...GO, asks: [ASK], rows: [TASK_ROW, own('one', { cli_target: '{"kind":"wsl","distro":"Ubuntu"}' })] }),
  plan({ ...GO, rows: [TASK_ROW, own('one', { cli_target: '{"kind":"ssh","hostId":"host-1"}' })] }),
  plan({ ...GO, asks: [['UPDATE sessions SET agent_session_id = NULL, transcript_path = NULL'], ASK], rows: [TASK_ROW, own('one', { transcript_path: '/a.jsonl' })] }),
  plan({ ...GO, asks: [["UPDATE sessions SET agent_session_id = 'conversation-new', transcript_path = NULL"], ASK], rows: [TASK_ROW, own('one', { transcript_path: '/a.jsonl' })] }),
  plan({ ...GO, asks: [['DELETE FROM sessions'], ASK], rows: [TASK_ROW, own('one', { transcript_path: '/a.jsonl', cli_target: '{"kind":"wsl","distro":"Ubuntu"}' })] }),
  plan({ ...GO, asks: [[`UPDATE sessions SET agent_session_id = 'conversation-new', cli_target = '{"kind":"wsl","distro":"Debian"}'`], ASK], rows: [TASK_ROW, own('one', { cli_target: '{"kind":"wsl","distro":"Ubuntu"}' })] }),
];

const usage = (effort?: string | null) => ({
  contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 200_000 },
  cost: { totalCostUsd: 0, totalDurationMs: 0 },
  model: { id: 'm', displayName: 'M', effort },
}) as unknown as SessionUsage;

const VARS = { title: 'Fix it', description: 'All of it' };
const intent = (statements: string[], fields: Partial<SpawnIntentOptions> = {}): [string[] | null, Omit<SpawnIntentOptions, 'sessionRepo'>] =>
  [[TASK_ROW, ...statements], { taskId: TASK, sessionType: 'claude_agent', promptTemplate: '{{title}}: {{description}} {{other}}', templateVars: VARS, resumePrompt: 'Go on', ...fields }];

/** What the original's slash-command check says of this message, which the port asks somebody else. */
const rulesOf = (prompt: string | undefined) => ({ isSlashCommand: isSlashCommand(prompt ?? '') });

/** A long prompt as its pieces, each with how often it comes. */
type Pieces = Array<[piece: string, count: number]>;
const textOf = (pieces: Pieces): string => pieces.map(([piece, count]) => piece.repeat(count)).join('');
/** What a function answers for a prompt that is recorded as its pieces. */
const spelledOut = <Input extends { prompt: string }>(answer: (input: Input) => boolean) =>
  (input: Omit<Input, 'prompt'> & { prompt: Pieces }, _rules?: unknown): boolean => answer({ ...input, prompt: textOf(input.prompt) } as unknown as Input);

const LIMIT_PROMPTS: Pieces[] = [
  [['Fix it', 1]],
  [],
  [['x', 5_691]],
  [['x', 5_692]],
  [['x', 5_600], ['"', 45]],
  [['x', 5_600], ['"', 46]],
  [['x', 5_600], ['\u00e9', 91]],
  [['x', 5_600], ['\u{1F680}', 46]],
  [['x', 30_267]],
  [['x', 30_268]],
  [['x', 128_572]],
  [['x', 128_573]],
  [["'", 32_143]],
  [["'", 32_144]],
  [['\u00e9', 64_286]],
  [['\u00e9', 64_287]],
  [['"\\\n', 21_429]],
];
const FRESH_LAUNCHES = [
  { agentPath: 'C:\\bin\\claude.exe', shell: 'powershell.exe', platform: 'win32' },
  { agentPath: 'C:\\bin\\claude.cmd', shell: 'powershell.exe', platform: 'win32' },
  { agentPath: 'C:\\bin\\claude.exe', shell: 'cmd.exe', platform: 'win32' },
  { agentPath: '/usr/bin/claude', shell: 'wsl.exe -d Ubuntu', platform: 'win32' },
  { agentPath: '/usr/bin/claude', shell: '/bin/bash', platform: 'linux' },
  { agentPath: '/usr/bin/claude', shell: '/bin/zsh', platform: 'darwin' },
] as const;
const RESUME_PROMPTS = ['Go on', '-p x', '', 'two\nlines', 'two\r\nlines', 'cr\r', 'x'.repeat(6_000), 'x'.repeat(6_001), '"'.repeat(3_001), '\u00e9'.repeat(6_001)];

const freshInputs = FRESH_LAUNCHES.flatMap((launch) => LIMIT_PROMPTS.map((prompt) => {
  const input = { prompt, ...launch };
  return [input] as const;
}));

const RIDES = ([
  [['Fix it', 1]], [['/review it', 1]], [['x', 200_000]], [['/review ', 1], ['x', 200_000]],
] as Pieces[]).flatMap((prompt) => ([true, false]).flatMap((resuming) => ([true, false]).flatMap((mayBeTyped) => ([true, false]).flatMap((onHost) => (['prompt', 'typed'] as const).map((freshPromptDelivery) => {
  const input = {
    prompt, resuming, mayBeTyped, onHost, launchStrategy: 'unchanged' as const, agentPath: 'claude', shell: '/bin/bash',
    adapter: { resumePromptDelivery: 'command-line', freshPromptDelivery: freshPromptDelivery === 'typed' ? 'typed' : undefined } as Pick<AgentAdapter, 'resumePromptDelivery' | 'freshPromptDelivery'>,
  };
  return [input, rulesOf(textOf(prompt))] as const;
})))));

const run = (id: string, fields: Partial<IsolatedRunRecord> = {}): IsolatedRunRecord =>
  ({ id, isolated_swimlane_id: 'review', agent_session_id: `conversation-${id}`, start_head_sha: null, started_at: '2026-01-02T03:04:05.678Z', ...fields });
const commits = (count: number, omitted = 0) =>
  ({ head: 'abc1234', omitted, commits: Array.from({ length: count }, (_, index) => ({ sha: `sha${index}`, subject: index === 1 ? '' : `Commit ${index}` })) });

interface Sources {
  columns: Record<string, string>;
  commits: ReturnType<typeof commits> | null | 'throws';
  replies: Record<string, string | 'throws'>;
}

async function gatherStory(runs: IsolatedRunRecord[], includeReplies: boolean, sources: Sources): Promise<unknown> {
  const asked: unknown[] = [];
  const failOr = async <T>(value: T | 'throws'): Promise<T> => {
    if (value === 'throws') throw new Error('cannot read');
    return value as T;
  };
  const facts = await gatherReturnRecap({ cwd: '/repo', isolatedRuns: runs, includeReplies }, {
    readCommitsSince: (...values) => { asked.push(values); return failOr(sources.commits); },
    readFinalReply: (of) => { asked.push(of.id); return failOr(sources.replies[of.id] ?? null); },
    columnName: (id) => sources.columns[id] ?? null,
  });
  return { facts, asked };
}

const COLUMNS = { review: 'Code Review', tests: 'Tests', blank: '' };
const facts = (fields: Partial<ReturnRecapFacts> = {}): ReturnRecapFacts => ({ columns: ['Code Review'], commits: null, replies: [], ...fields });

async function budgetStory(settlesAfter: number | null, fails: boolean, budget: number): Promise<unknown> {
  const time = new VirtualTime();
  const restore = time.install();
  const reports: unknown[] = [];
  const real = handlerStepReporter.report;
  Object.assign(handlerStepReporter, { report: (error: Error, details: { tags: unknown }) => reports.push([time.now, error.name, details.tags]) });
  let answer: unknown = null;
  try {
    const work = new Promise<string>((resolve, reject) => {
      if (settlesAfter !== null) setTimeout(() => (fails ? reject(new Error('no git')) : resolve('read')), settlesAfter);
    });
    void withinBudget(work, budget, 'fallback').then((value) => { answer = [time.now, value]; });
    await time.advanceAsync(10_000);
  } finally {
    restore();
    Object.assign(handlerStepReporter, { report: real });
  }
  return { answer, reports };
}

type ProgressStep =
  | ['wait', number]
  | ['emit', string, SpawnPhase]
  | ['waiting', string, number, { label: string; elapsedMs: number }?]
  | ['callback', string, string]
  | ['clear', string]
  | ['claim', string, string]
  | ['claimed', string, string]
  | ['release', string]
  | ['probe', string]
  | ['touch', string]
  | ['note', string, string, number?]
  | ['labels']
  | ['stopListening']
  /** From here on a listener adds a note to each start as it begins. */
  | ['noteOnceBegun', string]
  /** From here on a listener stops the ones after it when it is told of a label. */
  | ['stopLater'];

function progressStory(steps: ProgressStep[]): unknown[] {
  const time = new VirtualTime();
  const restore = time.install();
  __resetSpawnProgressForTest();
  const log: unknown[] = [];
  const window = {
    isDestroyed: () => false,
    webContents: { isDestroyed: () => false, send: (channel: string, ...values: unknown[]) => log.push([channel, ...values]) },
  } as unknown as Parameters<typeof clearSpawnProgress>[0];
  const listening = [
    onSpawnProgressTransition((id, active) => void log.push(['transition', id, active])),
    onSpawnProgressChange((id, label) => void log.push(['change', id, label])),
  ];
  const claims = new Map<string, SpawnProgressClaim>();
  try {
    for (const step of steps) {
      switch (step[0]) {
        case 'wait': time.advance(step[1]); break;
        case 'emit': emitSpawnProgress(window, step[1], step[2]); break;
        case 'waiting': emitSpawnWaiting(window, step[1], step[2], step[3]); break;
        case 'callback': createProgressCallback(window, step[1])(step[2]); break;
        case 'clear': clearSpawnProgress(window, step[1]); break;
        case 'claim': claims.set(step[1], claimSpawnProgress(window, step[2])); break;
        case 'claimed': claims.get(step[1])!.onProgress(step[2]); break;
        case 'release': claims.get(step[1])!.release(); break;
        case 'probe': log.push(['probe', beginSpawnStaleProbe(step[1])]); break;
        case 'touch': touchSpawnStaleProbe(step[1]); break;
        case 'note': setSpawnStaleNote(window, step[1], step[2], step[3]); break;
        case 'labels': log.push(['labels', getInFlightSpawnProgress()]); break;
        case 'noteOnceBegun': {
          const [, note] = step;
          listening.push(onSpawnProgressTransition((id, active) => { if (active) setSpawnStaleNote(window, id, note); }));
          break;
        }
        case 'stopLater': {
          let stopNext = (): void => {};
          listening.push(onSpawnProgressChange((id) => { log.push(['stops-later', id]); stopNext(); }));
          stopNext = onSpawnProgressChange((id) => void log.push(['later', id]));
          listening.push(stopNext);
          break;
        }
        default: listening.forEach((stop) => stop());
      }
    }
  } finally {
    listening.forEach((stop) => stop());
    __resetSpawnProgressForTest();
    restore();
  }
  return log;
}

const PHASES: SpawnPhase[] = ['resuming', 'fetching', 'creating-worktree', 'init-script', 'switching-branch', 'starting-agent', 'packaging-handoff', 'detecting-agent', 'switching-model', 'switching-agent', 'switching-account', 'applying-settings', 'new-session', 'resending-command', 'queuing-for-column'];
const JOBS = ['remove-worktree', 'cleanup-worktree', 'retry-remove-worktree', 'transition-cleanup', 'stale-cleanup', 'project-delete-worktree', 'mcp-worktree', 'create-worktree', 'transition-ensure', 'checkout-branch', 'rename-branch', 'update-from-base', 'background-prune', 'fetch', ''];

const PROGRESS: ProgressStep[][] = [
  PHASES.map((phase) => ['emit', 'a', phase]),
  [...JOBS.map((job, index): ProgressStep => ['waiting', 'a', 2, { label: `${job}:1a2b:3c`, elapsedMs: index * 499 + 500 }]), ['waiting', 'a', 3], ['waiting', 'a', 0], ['waiting', 'a', 0, { label: 'fetch', elapsedMs: 0 }]],
  [['callback', 'a', 'fetching'], ['callback', 'a', 'Downloading 4%'], ['callback', 'a', ''], ['labels'], ['clear', 'a'], ['labels'], ['clear', 'a']],
  [['emit', 'b', 'fetching'], ['emit', 'a', 'resuming'], ['emit', 'b', 'starting-agent'], ['labels'], ['clear', 'b'], ['emit', 'b', 'fetching'], ['labels']],
  [['emit', 'a', 'fetching'], ['wait', 100_000], ['emit', 'b', 'fetching'], ['wait', 20_000], ['labels'], ['wait', 1], ['labels'], ['emit', 'a', 'fetching'], ['wait', 119_999], ['labels']],
  [['emit', 'a', 'fetching'], ['stopListening'], ['emit', 'a', 'resuming'], ['clear', 'a']],
  // Claims.
  [['claim', 'one', 'a'], ['claimed', 'one', 'fetching'], ['release', 'one'], ['release', 'one']],
  [['claim', 'one', 'a'], ['claim', 'two', 'a'], ['claimed', 'one', 'fetching'], ['claimed', 'two', 'custom'], ['release', 'one'], ['labels'], ['release', 'two'], ['labels']],
  [['claim', 'one', 'a'], ['claimed', 'one', 'fetching'], ['emit', 'a', 'starting-agent'], ['release', 'one'], ['clear', 'a']],
  [['claim', 'one', 'a'], ['claimed', 'one', 'fetching'], ['note', 'a', '3 behind main'], ['release', 'one']],
  [['claim', 'one', 'a'], ['claimed', 'one', 'fetching'], ['wait', 130_000], ['labels'], ['release', 'one']],
  [['claim', 'one', 'a'], ['claimed', 'one', 'fetching'], ['clear', 'a'], ['emit', 'b', 'fetching'], ['release', 'one'], ['labels']],
  // Notes.
  [['emit', 'a', 'fetching'], ['note', 'a', '3 behind main'], ['emit', 'a', 'starting-agent'], ['waiting', 'a', 1], ['note', 'a', ''], ['labels'], ['clear', 'a'], ['emit', 'a', 'fetching']],
  [['note', 'a', 'dropped'], ['emit', 'a', 'fetching']],
  [['probe', 'a'], ['note', 'a', 'kept', 0], ['emit', 'a', 'fetching'], ['emit', 'a', 'resuming']],
  [['probe', 'a'], ['note', 'a', 'void', 0], ['clear', 'a'], ['probe', 'a'], ['emit', 'a', 'fetching']],
  [['emit', 'a', 'fetching'], ['probe', 'a'], ['clear', 'a'], ['note', 'a', 'late', 0], ['emit', 'a', 'fetching'], ['note', 'a', 'late', 0], ['note', 'a', 'in time', 1]],
  [['emit', 'a', 'fetching'], ['note', 'a', 'old'], ['wait', 120_001], ['labels'], ['emit', 'a', 'fetching']],
  [['note', 'a', 'waits', 0], ['wait', 60_000], ['labels'], ['emit', 'a', 'fetching']],
  [['note', 'a', 'too long', 0], ['wait', 60_001], ['labels'], ['emit', 'a', 'fetching']],
  [['clear', 'a'], ['clear', 'a'], ['wait', 50_000], ['probe', 'a'], ['wait', 50_000], ['labels'], ['touch', 'a'], ['wait', 60_000], ['labels'], ['probe', 'a'], ['wait', 60_001], ['labels'], ['probe', 'a'], ['touch', 'a']],
  [['clear', 'a'], ['wait', 50_000], ['note', 'a', 'of the start before', 1], ['wait', 10_001], ['labels'], ['emit', 'a', 'fetching']],
  // A listener that changes something while the others are told.
  [['noteOnceBegun', '3 behind main'], ['emit', 'a', 'fetching'], ['emit', 'a', 'resuming'], ['clear', 'a']],
  [['stopLater'], ['emit', 'a', 'fetching'], ['emit', 'a', 'resuming']],
];

const SOURCE = { taskEffortOverride: null, liveEffort: null, firstReportedEffort: null, appliedEffort: null, targetEffort: null };
const RESTART = { sourceModel: 'opus', targetModel: 'opus', sourceEffort: 'high', targetEffort: 'high', sourcePlanMode: null, targetPlanMode: null };

export const recordings = {
  'injection-plan': { call: planStory, inputs: PLANS.map((input): [PlanInput] => [input]), now: NOW },
  'reported-effort': {
    call: (reports: Record<string, SessionUsage>, first: Record<string, string>, id: string | null | undefined) =>
      resolveReportedEffort({ getUsageCache: () => reports, getFirstReportedEffort: (of) => first[of] ?? null }, id),
    inputs: [
      [{}, {}, null], [{ '': usage('high') }, { '': 'high' }, ''], [{}, {}, 'one'],
      [{ one: usage('high'), two: usage('low') }, { one: 'medium', two: 'max' }, 'one'], [{ one: usage(null) }, { one: 'medium' }, 'one'], [{ one: usage('high') }, {}, 'one'],
    ] as Array<[Record<string, SessionUsage>, Record<string, string>, string | null | undefined]>,
  },
  'source-effort': {
    call: resolveSourceEffort,
    inputs: [
      [SOURCE],
      [{ ...SOURCE, taskEffortOverride: 'max', liveEffort: 'low' }],
      [{ ...SOURCE, taskEffortOverride: '', liveEffort: 'low' }],
      [{ ...SOURCE, taskEffortOverride: undefined, liveEffort: 'low', appliedEffort: 'high' }],
      [{ ...SOURCE, appliedEffort: 'high' }],
      [{ ...SOURCE, appliedEffort: undefined }],
      [{ ...SOURCE, appliedEffort: 'xhigh', targetEffort: 'xhigh', liveEffort: 'high', firstReportedEffort: 'high' }],
      [{ ...SOURCE, appliedEffort: 'xhigh', targetEffort: 'xhigh', liveEffort: 'low', firstReportedEffort: 'high' }],
      [{ ...SOURCE, appliedEffort: 'xhigh', targetEffort: 'xhigh', firstReportedEffort: 'high' }],
      [{ ...SOURCE, appliedEffort: 'high', targetEffort: 'low', liveEffort: 'medium', firstReportedEffort: 'medium' }],
    ],
  },
  'restart-reason': {
    call: (input: Parameters<typeof resolveRestartReason>[0]) => {
      const reason = resolveRestartReason(input);
      return reason && [reason, restartPhaseFor(reason)];
    },
    inputs: [
      [RESTART],
      [{ ...RESTART, targetModel: 'sonnet', targetEffort: 'low' }],
      [{ ...RESTART, sourceModel: null }],
      [{ ...RESTART, targetModel: null, targetEffort: null }],
      [{ ...RESTART, targetEffort: 'low' }],
      [{ ...RESTART, targetModel: 'sonnet', sourcePlanMode: true, targetPlanMode: false, resumeKeepsSessionModel: true }],
      [{ ...RESTART, sourcePlanMode: true, targetPlanMode: true }],
      [{ ...RESTART, sourcePlanMode: true, targetPlanMode: null }],
      [{ ...RESTART, sourcePlanMode: false, targetPlanMode: true, resumeKeepsSessionModel: false }],
    ],
  },
  'target-settings': {
    call: (row: Task, to: Swimlane | null, project: SpawnPreambleProjectDefaults | null) => resolveTargetSettings({ task: row, lane: to, project }),
    inputs: [
      [task(), lane(), PROJECT],
      [task(), null, null],
      [task(), lane({ agent_override: 'codex' }), PROJECT],
      [task(), lane({ agent_override: 'codex', effort_override: 'low' }), PROJECT],
      [task({ agent_override: 'claude' }), lane({ agent_override: 'codex' }), PROJECT],
      [task({ model_override: 'sonnet' }), lane({ model_override: 'haiku', effort_override: '' }), PROJECT],
      [task(), lane(), { ...PROJECT, default_agent: null }],
      [task({ agent_override: 'codex' }), lane(), { ...PROJECT, default_agent: null }],
      [task(), lane(), { ...PROJECT, default_agent: 'codex', default_effort: null }],
      // The task has its own agent, and the column's model is one of another.
      [task({ agent_override: 'claude' }), lane({ agent_override: 'codex', model_override: 'gpt', effort_override: 'low' }), PROJECT],
    ] as Array<[Task, Swimlane | null, SpawnPreambleProjectDefaults | null]>,
  },
  'is-resume-eligible': {
    call: isResumeEligible,
    inputs: [
      [undefined], [record()], [record({ agent_session_id: null })], [record({ agent_session_id: '' })],
      [record({ session_type: 'run_script' })],
      ...(['running', 'queued', 'exited', 'orphaned'] as const).map((status) => [record({ status })]),
    ],
  },
  'spawn-intent': {
    now: NOW,
    call: (rows: string[] | null, options: Omit<SpawnIntentOptions, 'sessionRepo'>) => onSessions(rows ?? [], (sessions) => {
      const answer = resolveSpawnIntent({ ...options, sessionRepo: rows === null ? null : sessions });
      return {
        mode: answer.mode,
        agentSessionId: answer.agentSessionId,
        prompt: answer.prompt ?? null,
        retireRecordId: answer.retireRecordId,
        resumeFromCwd: answer.resumeFromCwd,
        restoredGrid: answer.restoredGrid ?? null,
        retiredPermissionMode: answer.retiredPermissionMode ?? null,
      };
    }),
    inputs: [
      [null, intent([])[1]],
      intent([]),
      intent([], { promptTemplate: undefined }),
      intent([], { promptTemplate: '', resumePrompt: undefined }),
      intent([own('one', { status: 'suspended', permission_mode: 'plan', last_pty_cols: 120, last_pty_rows: 40 })]),
      intent([own('one', { status: 'suspended', last_pty_cols: 0, last_pty_rows: 40 })], { resumePrompt: undefined }),
      intent([own('one', { status: 'suspended', last_pty_cols: 120, last_pty_rows: 40 })], { forceFresh: true }),
      intent([own('one', { status: 'suspended' })], { forceFresh: true, promptTemplate: undefined }),
      intent([], { forceFresh: true }),
      intent([own('one', { status: 'queued', last_pty_cols: 120, last_pty_rows: 40 })]),
      intent([own('one', { agent_session_id: null })]),
      intent([own('one', { session_type: 'codex_agent' })]),
      intent([own('one', { session_type: 'run_script' })], { sessionType: 'run_script' }),
      intent([own('one'), own('two', { isolated_swimlane_id: 'lane-1', started_at: '2026-12-02T00:00:00.000Z' })]),
      intent([own('one'), own('two', { isolated_swimlane_id: 'lane-1', started_at: '2026-12-02T00:00:00.000Z' })], { isolatedSwimlaneId: 'lane-1' }),
      intent([own('one')], { isolatedSwimlaneId: 'lane-1' }),
      // Too few rows for an agent, and just enough.
      ...[19, 20].map((rows) => intent([own('one', { status: 'suspended', last_pty_cols: 120, last_pty_rows: rows })])),
    ] as Array<[string[] | null, Omit<SpawnIntentOptions, 'sessionRepo'>]>,
  },
  'text-left-to-type': {
    call: textLeftToType,
    inputs: [
      [undefined], [{ unsentPrompt: null }], [{ typedOpening: null, unsentPrompt: 'Go on ' }], [{ typedOpening: 'First', unsentPrompt: ' \n' }],
      [{ typedOpening: 'First\n', unsentPrompt: 'Then' }], [{ typedOpening: '\ufeff', unsentPrompt: '' }],
    ],
  },
  'resume-prompt-rides': {
    call: resumePromptRidesCommandLine,
    inputs: (['command-line', 'typed', 'no-resume'] as const).flatMap((delivery) => (delivery === 'command-line' ? RESUME_PROMPTS : ['Go on']).flatMap((prompt) =>
      (['unchanged', 'ps1-sibling', 'sh-sibling', 'flattened-prompt'] as const).flatMap((launchStrategy) => (prompt.length > 100 && launchStrategy !== 'unchanged' ? [] : ['powershell.exe', 'cmd.exe', '/bin/bash', undefined]).map((shell) =>
        [{ delivery, prompt, launchStrategy, shell }])))) as Array<[Parameters<typeof resumePromptRidesCommandLine>[0]]>,
  },
  'fresh-prompt-rides': { call: spelledOut(freshPromptRidesCommandLine), inputs: freshInputs },
  'prompt-may-be-typed': {
    call: (input: Parameters<typeof promptMayBeTypedInstead>[0], _rules: unknown) => promptMayBeTypedInstead(input),
    inputs: ['Go on', '/review', ' /review it', '/usr/bin is full', '/'].flatMap((prompt) => [true, false].flatMap((resuming) => [true, false].map((mayBeTyped) => {
      const input = { prompt, resuming, mayBeTyped };
      return [input, rulesOf(prompt)] as const;
    }))),
  },
  'fresh-prompt-typed': {
    platform: 'win32',
    call: spelledOut(freshPromptTypedForLength),
    inputs: ([[['Go on', 1]], [['/review', 1]], [['x', 100_000]], [['x', 200_000]], [['/review ', 1], ['x', 200_000]]] as Pieces[]).flatMap((prompt) => [true, false].flatMap((mayBeTyped) => [true, false, undefined].map((onHost) => {
      const input = { prompt, mayBeTyped, onHost, agentPath: 'claude', shell: 'powershell.exe' };
      return [input, rulesOf(textOf(prompt))] as const;
    }))),
  },
  'prompt-rides': {
    platform: 'linux',
    call: spelledOut(promptRidesCommandLine),
    inputs: RIDES,
  },
  'main-conversation-left-at': {
    call: mainConversationLeftAt,
    inputs: [[record()], [record({ exited_at: '2026-01-03' })], [record({ exited_at: '2026-01-03', suspended_at: '2026-01-04' })], [record({ suspended_at: '' })]],
  },
  'gather-return-recap': {
    call: gatherStory,
    inputs: [
      [[], true, { columns: COLUMNS, commits: commits(1), replies: {} }],
      [[run('one', { start_head_sha: 'f00' })], false, { columns: COLUMNS, commits: commits(2), replies: { one: 'Done' } }],
      [[run('one', { start_head_sha: 'f00' })], false, { columns: COLUMNS, commits: commits(0), replies: { one: 'Done' } }],
      [[run('one', { start_head_sha: 'f00' })], true, { columns: COLUMNS, commits: commits(0), replies: { one: ' Done\n' } }],
      [[run('one', { start_head_sha: 'f00' })], false, { columns: COLUMNS, commits: commits(0, 4), replies: {} }],
      [[run('one', { start_head_sha: 'f00' })], false, { columns: COLUMNS, commits: null, replies: {} }],
      [[run('one')], true, { columns: COLUMNS, commits: commits(2), replies: { one: ' \n\ufeff' } }],
      [[run('one', { start_head_sha: '' }), run('two', { isolated_swimlane_id: 'tests', start_head_sha: 'f01' }), run('three', { start_head_sha: 'f02' }), run('four', { isolated_swimlane_id: 'gone' }), run('five', { isolated_swimlane_id: null }), run('six', { isolated_swimlane_id: 'blank' }), run('seven', { isolated_swimlane_id: '' })],
        true, { columns: COLUMNS, commits: commits(1), replies: { one: '1', four: '4', five: '5', seven: '7' } }],
      [[run('one', { start_head_sha: 'f00' })], true, { columns: COLUMNS, commits: 'throws', replies: {} }],
      [[run('one', { start_head_sha: 'f00' })], true, { columns: COLUMNS, commits: commits(1), replies: { one: 'throws' } }],
      ...[
        'x'.repeat(1_500), 'x'.repeat(1_501), `${'x'.repeat(900)} ${'y'.repeat(700)}`, `${'x'.repeat(901)} ${'y'.repeat(700)}`,
        `${'x'.repeat(1_000)}\n\n${'y'.repeat(700)}`, `${'x'.repeat(1_498)}\u{1F680} end`, `${'word '.repeat(400)}`, `${'\u00e9'.repeat(950)} ${'z'.repeat(300)}\n${'z'.repeat(900)}`,
      ].map((text) => [[run('one')], true, { columns: COLUMNS, commits: null, replies: { one: text } }]),
    ] as Array<[IsolatedRunRecord[], boolean, Sources]>,
  },
  'return-recap-opening': {
    call: (lead: string | undefined, held: boolean, _rules: unknown) => returnRecapOpeningFor(lead, held),
    inputs: [undefined, '', ' \ufeff', 'Go on', '/review', ' /review it', '/usr/bin'].flatMap((lead) => [true, false].map((held) => [lead, held, rulesOf(lead)] as const)),
  },
  'format-return-recap': {
    call: formatReturnRecap,
    inputs: [
      [facts(), 'prefix'],
      [facts({ columns: [] }), 'before-command'],
      [facts({ columns: ['A', 'B'], commits: commits(0) }), 'acknowledge'],
      [facts({ columns: ['A', 'B', 'C'], commits: commits(1) }), 'prefix'],
      [facts({ commits: commits(3) }), 'prefix'],
      [facts({ commits: commits(2, 1) }), 'prefix'],
      [facts({ commits: commits(0, 1) }), 'prefix'],
      [facts({ commits: commits(20, 5), replies: [{ column: 'Tests', text: 'All\ngreen' }, { column: 'Code Review', text: 'Ready' }] }), 'before-command'],
    ] as Array<[ReturnRecapFacts, 'prefix' | 'before-command' | 'acknowledge']>,
  },
  'within-budget': {
    call: budgetStory,
    inputs: [[100, false, 3_000], [100, true, 3_000], [3_000, false, 3_000], [3_001, false, 3_000], [5_000, true, 3_000], [null, false, 3_000]] as Array<[number | null, boolean, number]>,
  },
  'spawn-progress': { call: progressStory, inputs: PROGRESS.map((steps): [ProgressStep[]] => [steps]) },
  'phase-label': { call: phaseLabel, inputs: PHASES.map((phase): [SpawnPhase] => [phase]) },
};
