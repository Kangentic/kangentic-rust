// What a column does to a task's agent: where a plan goes, what a move does to a running session, who waits for a slot,
// and what became of the messages the column sent.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { deliverAgentMessageInBackground } from '../../../../../../src/main/automations/turn-end/agent-message-delivery';
import { sentMessageRunReporter } from '../../../../../../src/main/automations/sent-message-runs';
import { projectDbs } from '../../../../../../src/main/db/database';
import { reportAutoCommandOutcome } from '../../../../../../src/main/ipc/helpers/auto-command-outcome';
import { positionsInRunOrder, readRunGroups } from '../../../../../../src/main/ipc/helpers/column-run-groups';
import { decideLiveSessionFate, readLiveSessionFate, type LiveSessionFate, type LiveSessionFateFacts } from '../../../../../../src/main/ipc/helpers/live-session-fate';
import { exitAgentEndingReason, moveEndsAgent } from '../../../../../../src/main/ipc/helpers/move-ends-agent';
import * as owed from '../../../../../../src/main/ipc/helpers/owed-message-delivery';
import { planExitTargetFor } from '../../../../../../src/main/ipc/helpers/plan-exit-target';
import { getProjectRepos } from '../../../../../../src/main/ipc/helpers/project-repos';
import { readQueueSnapshot } from '../../../../../../src/main/ipc/helpers/queue-snapshot';
import { loadTaskProfile } from '../../../../../../src/main/ipc/helpers/task-profile';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { __resetSpawnProgressForTest, emitSpawnProgress } from '../../../../../../src/main/transition-engine/spawn-progress';
import type { OwedMessage } from '../../../../../../src/main/transition-engine/owed-messages';
import type { InjectionReport } from '../../../../../../src/main/transition-engine/terminal-submit-scheduler';
import type { Project, Session, Swimlane, Task } from '../../../../../../src/shared/types';
import { scenarios, sorted, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { DONE, EXECUTING, id as rowId, PLANNING, row, session as sessionRow, task as taskRow, TESTS, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { lane, task } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import { session } from './small';
import { contextOf, Fake, openDatabases, replace, reportsTo, type World } from './world';

type Report = InjectionReport;
type Sent = { taskId: string; sessionId: string; message: string; mode: string; verifier: unknown; freshlySpawned?: boolean; onOutcome: (report: Report) => void };

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  __resetSpawnProgressForTest();
  let onOutcome: ((report: Report) => void) | undefined;
  const context = contextOf(fake, {
    getSession: (id: string) => ((fake.quiet('sessions') ?? []) as Session[]).find((one) => one.id === id),
    reportedPlanMode: (id: string) => fake.quiet('plan-mode', id) ?? null,
    getUsageCache: () => fake.quiet('usage') ?? {},
    getFirstReportedEffort: (id: string) => fake.quiet('first-effort', id) ?? null,
    columnBlocks: ({ projectId, taskId }: { projectId: string; taskId: string }) => fake.ask('blocks', projectId, taskId) ?? false,
    listColumnHolders: () => fake.ask('holders') ?? [],
    listColumnClaims: (projectId: string) => new Set((fake.ask('claims', projectId) ?? []) as string[]),
    listQueuedInputs: () => fake.quiet('queued') ?? [],
  }, {
    boardConfigManager: { getBoardProfiles: (projectPath?: string) => fake.ask('profiles', projectPath ?? null) ?? [] },
  });
  Object.assign(sentMessageRunReporter, { report: reportsTo(log, 'sent_message_run') });
  Object.assign(agentRegistry, { get: (name: string) => fake.quiet('agents', name) ?? undefined });
  const restore = replace({
    deliverAgentMessageInBackground: (_context: unknown, sent: Sent) => {
      fake.ask('message', sent.taskId, sent.sessionId, sent.message, sent.mode, sent.verifier !== null, sent.freshlySpawned === true);
      onOutcome = sent.onOutcome;
    },
  }, () => ({ deliverAgentMessageInBackground }));
  const rows = (query: string) => projectDbs.get('p')!.prepare(query).all();
  const sessionsOf = (projectId: string) => new SessionRepository(projectDbs.get(projectId)!);
  const silent = { isDestroyed: () => false, webContents: { send: () => {} } } as never;
  return {
    end: () => {
      restore();
      Reflect.deleteProperty(agentRegistry, 'get');
      Reflect.deleteProperty(sentMessageRunReporter, 'report');
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (projectId: string, statement: string) => { projectDbs.get(projectId)!.exec(statement); },
    profile: (profileId: string | null, projectPath: string | null) => loadTaskProfile(context, { id: 'task-1234567890', profile_id: profileId }, projectPath)?.name ?? null,
    'plan-exit': (asked: Task, from: string, projectPath: string | null) => planExitTargetFor(context, asked, from, getProjectRepos(context, 'p').swimlanes, projectPath)?.name ?? null,
    fate: (projectId: string, asked: Task, toLane: Swimlane | null, project: Partial<Project> | null) => readLiveSessionFate({
      context, sessionRepo: sessionsOf(projectId), task: asked, liveSessionId: 's', toLane: toLane ?? undefined, project: (project ?? undefined) as Project | undefined, projectId,
      globalPermissionMode: () => fake.ask('global-mode') as never,
    }),
    starting: (taskId: string) => { emitSpawnProgress(silent, taskId, 'starting-agent'); },
    groups: (projectId: string, taskIds: string[]) => {
      const groupOf = readRunGroups(context.sessionManager, projectId);
      return taskIds.map(groupOf);
    },
    positions: (tasks: Task[], lanes: Swimlane[]) => positionsInRunOrder(tasks, lanes, () => readRunGroups(context.sessionManager, 'p')).map(({ id, position }) => [id, position]),
    queue: () => readQueueSnapshot(context),
    report: (projectId: string | null, report: Report) => reportAutoCommandOutcome(context, getProjectRepos(context, projectId ?? undefined).tasks, { id: 'task-1234567890', title: 'Fix it' }, report, projectId),
    recorded: () => rows('SELECT id, auto_command_state, auto_command_text, auto_command_error, auto_command_at FROM tasks'),
    owe: (projectId: string, sessionId: string, swimlaneId: string, messages: OwedMessage[]) => owed.oweMessagesWhileQueued(context, sessionsOf(projectId), { sessionId, swimlaneId, messages }),
    owed: () => rows('SELECT id, owed_messages FROM sessions ORDER BY id'),
    deliver: (projectId: string, taskId: string, messages: OwedMessage[], verifies: boolean) => owed.deliverOwedMessages(context, sessionsOf('p'), {
      projectId, taskId, sessionId: 's', messages, verifier: verifies ? {} as never : null,
    }),
    outcome: (report: Report) => { onOutcome!(report); },
    runs: () => rows('SELECT id, status, detail FROM automation_runs ORDER BY id'),
  };
}

const now = (name: string, answer: unknown): Call => ['now', name, answer];
const TASK = 'task-1234567890';

const profile = (id: string, columns: object) => ({ id, name: `Profile ${id}`, columns });
const profiles = [
  profile('fast', { [PLANNING]: { planExitTarget: 'Done' } }), profile('none', { [PLANNING]: { planExitTarget: '' } }), profile('lost', { [PLANNING]: { planExitTarget: 'No such column' } }), profile('other', { [EXECUTING]: { modelOverride: 'opus' } }),
];
const goes = (to: string | null) => `UPDATE swimlanes SET plan_exit_target_id = ${to === null ? 'NULL' : `'${to}'`} WHERE id = '${PLANNING}'`;
const plan = (fields: Partial<Task>, from = PLANNING, path: string | null = '/p'): Call => ['plan-exit', task({ swimlane_id: from, ...fields }), from, path];
const PLANS: Array<[World, Call[]]> = [
  [{ answers: { profiles } }, [
    ['profile', null, '/p'], ['profile', '', '/p'], ['profile', 'fast', '/p'], ['profile', 'fast', null], ['profile', 'gone', '/p'],
    now('profiles', { $throws: 'The board file cannot be read' }), ['profile', 'fast', '/p'],
  ]],
  [{ sql: { p: [goes(EXECUTING)] }, answers: { profiles } }, [
    ...[null, 'fast', 'none', 'lost', 'other', 'gone'].map((id) => plan({ profile_id: id })), plan({ profile_id: 'fast' }, PLANNING, null), plan({}, TO_DO), plan({}, 'gone'),
    plan({ workflow_id: 'w' }), plan({ workflow_id: 'w', profile_id: 'fast' }), plan({ workflow_id: '' }), plan({ workflow_id: 'w', skipped_swimlane_ids: [EXECUTING] }),
    plan({ workflow_id: 'w', route_last_swimlane_id: PLANNING }), plan({ workflow_id: 'w' }, DONE), plan({ workflow_id: 'w' }, 'gone'),
    ['sql', 'p', goes(null)], plan({}), plan({ profile_id: 'fast' }),
  ]],
];

const running = session('s', { taskId: TASK });
const PROJECT = { id: 'p', name: 'Project', path: '/p', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't' };
const worked = task({ agent: 'claude', session_id: 's' });
const plainBoard = [taskRow(TASK, { display_id: 1 })];
const recordOf = (values: object = {}) => sessionRow('s', TASK, { status: 'running', applied_model: 'opus', applied_effort: 'high', ...values });
const fate = (toLane: Partial<Swimlane> | null, asked: Partial<Task> = {}, project: object | null = PROJECT): Call => ['fate', 'p', { ...worked, ...asked }, toLane && lane(toLane), project];
const claude = { statedPermissionModeWinsOnResume: true, resumePromptDelivery: 'command-line' };
const alive = { sessions: [running], agents: { $by: { claude, opencode: { ...claude, resumeKeepsSessionModel: true }, codex: { resumePromptDelivery: 'command-line' } } }, 'global-mode': 'acceptEdits' };
const usage = (effort: string | null) => ({ s: { model: { id: 'm', displayName: 'M', ...(effort === null ? {} : { effort }) }, contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0 }, cost: { totalCostUsd: 0, totalDurationMs: 0 } } });
const FATES: Array<[World, Call[]]> = [
  [{ sql: { p: [...plainBoard, recordOf()] }, answers: alive }, [
    fate({}), fate(null), fate({}, {}, null), fate({ session_target: 'isolated' }), fate({ session_spawn_strategy: 'always_spawn_new' }), fate({ agent_override: 'codex' }), fate({ agent_override: 'codex' }, { agent_override: 'claude' }),
    fate({}, { agent: null }), fate({}, { agent: '' }), fate({}, { agent: 'nobody' }), fate({}, {}, { ...PROJECT, default_agent: 'codex' }),
    fate({ model_override: 'sonnet' }), fate({ model_override: 'opus' }), fate({ effort_override: 'low' }), fate({ model_override: 'sonnet', effort_override: 'low' }), fate({}, {}, { ...PROJECT, default_model: 'sonnet' }),
    fate({ model_override: 'sonnet' }, { model_override: 'haiku' }),
    now('usage', usage('low')), fate({ effort_override: 'low' }), fate({ effort_override: 'high' }), now('first-effort', 'low'), fate({ effort_override: 'high' }), now('usage', usage(null)), fate({ effort_override: 'high' }),
  ]],
  // The boundary of plan mode.
  [{ sql: { p: [...plainBoard, recordOf()] }, answers: { ...alive, 'plan-mode': true } }, [
    fate({}), fate({ permission_mode: 'plan' }), fate({ permission_mode: 'default' }), fate(null), fate({ permission_mode: 'acceptEdits' }, { permission_mode: 'plan' }), fate({}, { agent: 'codex', agent_override: 'codex' }),
    now('global-mode', 'plan'), fate({}), now('plan-mode', false), fate({}), fate({ permission_mode: 'plan' }), fate({ permission_mode: 'acceptEdits' }), fate({ session_target: 'isolated' }),
  ]],
  // A column with no room.
  [{ sql: { p: [...plainBoard, recordOf()] }, answers: { ...alive, blocks: true } }, [
    fate({}), fate(null), fate({ model_override: 'sonnet' }), fate({ agent_override: 'codex' }), fate({ session_target: 'isolated' }), now('sessions', [{ ...running, status: 'queued' }]), fate({}), now('sessions', []), fate({}),
  ]],
  [{ sql: { p: [...plainBoard, recordOf({ isolated_swimlane_id: 'lane-1' })] }, answers: alive }, [fate({}), fate({ session_target: 'isolated' }), fate({ id: 'lane-2', session_target: 'isolated' }), fate(null)]],
  [{ sql: { p: plainBoard }, answers: alive }, [fate({}), fate({ model_override: 'sonnet' }), fate({}, { agent: 'opencode', agent_override: 'opencode' }), fate({ model_override: 'sonnet' }, { agent: 'opencode', agent_override: 'opencode' })]],
  [{ answers: alive }, [['fate', 'nowhere', worked, lane(), PROJECT]]],
];

/** The same numbers in every run. */
function chance(seed: number) {
  let state = seed;
  const next = () => {
    state = (Math.imul(state, 1_103_515_245) + 12_345) & 0x7fffffff;
    return state / 0x80000000;
  };
  const below = (limit: number) => Math.floor(next() * limit);
  return { below, oneOf: <Value>(...values: Value[]): Value => values[below(values.length)] };
}

const limit = (column: string, most: number | null) => `UPDATE swimlanes SET max_agents = ${most} WHERE id = '${column}'`;
const start = (taskId: string, projectId = 'p', more: object = {}) => ({ id: `session-${taskId}`, taskId, projectId, ...more });
const holder = (taskId: string, projectId = 'p', sessionId: string | null = `session-${taskId}`) => ({ projectId, taskId, sessionId });

function lineByChance(seed: number): [World, Call[]] {
  const { below, oneOf } = chance(seed);
  // The columns of the second project have the seven ids after those of the first.
  const boards = Object.fromEntries(['p', 'q'].map((project, place) => [project, [
    ...[3, 4, 5].map((column) => limit(rowId(place * 7 + column), oneOf(null, 0, 1, 2, 3))),
    ...Array.from({ length: 10 }, (_, index) => taskRow(`t${index}`, { display_id: index + 1, position: below(5), swimlane_id: rowId(place * 7 + oneOf(2, 3, 3, 4, 5)), archived_at: oneOf(null, null, null, 't') })),
  ]]));
  const some = (count: number) => Array.from({ length: count }, () => [`t${below(12)}`, oneOf('p', 'p', 'q', 'closed')] as const);
  const queued = some(8).map(([taskId, project]) => start(taskId, project, oneOf({}, {}, {}, {}, { transient: true })));
  const holders = some(6).map(([taskId, project]) => holder(taskId, project, oneOf(null, 'a session')));
  return [{ projects: [{ id: 'p', name: 'Sample app', path: '/p' }], sql: boards, answers: { queued, holders } }, [['queue']]];
}

const QUEUES: Array<[World, Call[]]> = [
  [{}, [['queue']]],
  [{ projects: [{ id: 'p', name: 'Sample app', path: '/p' }], sql: { p: [limit(EXECUTING, 1), limit(TESTS, 2), taskRow('late', { display_id: 1, position: 9, swimlane_id: EXECUTING }), taskRow('early', { display_id: 2, position: 5, swimlane_id: EXECUTING }), taskRow('low', { display_id: 3, position: 4, swimlane_id: EXECUTING }), taskRow('top', { display_id: 4, position: 1, swimlane_id: EXECUTING }), taskRow('elsewhere', { display_id: 5, swimlane_id: TESTS }), taskRow('free', { display_id: 6 })] },
    answers: { queued: [start('late'), start('free'), start('early'), start('elsewhere', 'p', { transient: true }), start('gone')], holders: [holder('low'), holder('top'), holder('early'), holder('elsewhere'), holder('top', 'q')] } },
  [['queue'], now('queued', [start('early', 'closed')]), ['queue'], now('queued', [start('early', 'nowhere')]), ['queue']]],
  // A paused card lies ahead of the one that waits.
  [{ projects: [{ id: 'p', name: 'Sample app', path: '/p' }], sql: { p: [limit(EXECUTING, 1), taskRow('paused', { display_id: 1, position: 0, swimlane_id: EXECUTING }), sessionRow('s-paused', 'paused', { status: 'suspended' }), taskRow('waits', { display_id: 2, position: 1, swimlane_id: EXECUTING }), taskRow('works', { display_id: 3, position: 2, swimlane_id: EXECUTING })] },
    answers: { queued: [start('waits')], holders: [holder('works')] } }, [['queue']]],
  ...Array.from({ length: 25 }, (_, index) => lineByChance(index + 1)),
];

const card = (id: string, position: number, column = 'lane-1') => task({ id, position, swimlane_id: column });
const cards = [card('a', 4), card('b', 3), card('c', 2), card('d', 1), card('e', 1), card('x', 7, 'lane-2'), card('y', 3, 'lane-2'), card('z', 9, 'lane-3')];
const lanes = (...limits: Array<number | null>) => limits.map((max_agents, index) => lane({ id: `lane-${index + 1}`, max_agents }));
const GROUPS: Array<[World, Call[]]> = [
  [{ answers: { holders: [holder('a'), holder('b', 'q'), holder('y')], claims: ['a', 'c'] } }, [
    ['groups', 'p', ['a', 'b', 'c', 'd', '']], ['groups', 'q', ['a', 'b', 'c']], ['starting', 'd'], ['starting', 'a'], ['groups', 'p', ['a', 'b', 'c', 'd']],
    ['positions', cards, lanes(null, null, null)], ['positions', cards, lanes(0, null, null)], ['positions', cards, lanes(1, null, null)], ['positions', cards, lanes(2, 1, null)], ['positions', cards, []], ['positions', [], lanes(1)],
  ]],
];

const ended = (outcome: Report['outcome'], more: Partial<Report> = {}): Report => ({
  taskId: TASK, sessionId: 's', commands: ['/review'], outcome, unconfirmedCommands: [], discardedDraft: null, interruptedTurn: false, escalated: false, ...more,
});
const report = (projectId: string | null, ...values: Parameters<typeof ended>): Call => ['report', projectId, ended(...values)];
const look: Call = ['recorded'];
const outcomes = (['confirmed', 'unconfirmed', 'failed', 'cancelled'] as const).flatMap((outcome): Call[] => [
  report('p', outcome), look, report('p', outcome, { interruptedTurn: true }), report('p', outcome, { discardedDraft: 'a draft', reason: 'A reason' }), look, report('p', outcome, { discardedDraft: '', reason: '' }), look, report('p', outcome, { escalated: true }), look,
]);
const keepTasks = "CREATE TRIGGER keep_tasks BEFORE UPDATE ON tasks BEGIN SELECT RAISE(ABORT, 'The rows are kept'); END";
const OUTCOMES: Array<[World, Call[]]> = [
  [{ sql: { p: plainBoard } }, [...outcomes, report('p', 'failed', { commands: ['/effort high', 'Go on'] }), look, report('p', 'failed', { commands: [] }), look]],
  [{ sql: { p: plainBoard }, open: { id: 'p', path: '/p' } }, [report(null, 'failed'), look]],
  [{ sql: { p: [...plainBoard, keepTasks] } }, [report('p', 'failed'), report('p', 'confirmed')]],
  [{ sql: { p: plainBoard }, windowGone: true }, [report('p', 'failed'), look]],
  [{ sql: { p: plainBoard }, answers: { send: { $throws: 'The page is gone' } } }, [report('p', 'failed'), look]],
];

const ask = (message: string, more: Partial<OwedMessage> = {}): OwedMessage => ({ message, mode: 'immediate', ...more });
const run = (runId: string, status = 'succeeded') => row('automation_runs', { id: runId, automation_id: 'a', automation_name: 'Ask', type: 'send_message', task_id: TASK, swimlane_id: 'l', trigger: 'enter', status, detail: 'Sent.', started_at: 't' });
const boardOf = (status: string) => [taskRow(TASK, { display_id: 1, swimlane_id: EXECUTING }), recordOf({ status }), run('r1'), run('r2'), run('r3')];
const board = boardOf('running');
const waits = (): World => ({ sql: { p: boardOf('queued') }, answers: { sessions: [{ ...running, status: 'queued' }] } });
const three = [ask('/one', { runId: 'r1' }), ask('two', { runId: 'r2', mode: 'deferred' }), ask('three', { runId: 'r3' })];
const outcome = (...values: Parameters<typeof ended>): Call => ['outcome', ended(...values)];
const seen: Call[] = [['recorded'], ['runs']];
const paused = "UPDATE sessions SET status = 'suspended'";
const OWED: Array<[World, Call[]]> = [
  [waits(), [
    ['owe', 'p', 's', EXECUTING, []], ['owe', 'p', 'gone', EXECUTING, three], ['owe', 'p', 's', EXECUTING, [three[0]]], ['owed'], ['owe', 'p', 's', EXECUTING, [ask('more'), three[1]]], ['owed'],
    ['owe', 'p', 's', TESTS, [ask('there')]], ['owed'], now('sessions', [running]), ['owe', 'p', 's', EXECUTING, three], ['owed'], now('sessions', [{ ...running, id: 'unknown', status: 'queued' }]), ['owe', 'p', 'unknown', EXECUTING, three],
  ]],
  [{ sql: { p: board } }, [
    ['deliver', 'p', TASK, [], true], ['deliver', 'p', 'nobody', three, true], ['deliver', 'p', TASK, three, true], outcome('confirmed'), ...seen, outcome('unconfirmed'), ...seen, outcome('failed', { reason: 'No sign of it' }), ...seen,
  ]],
  // The first one does not arrive, so the others are not sent.
  ...([['cancelled', {}], ['cancelled', { textReachedAgent: false }], ['failed', { textReachedAgent: false, reason: 'The agent exited', discardedDraft: 'a draft', interruptedTurn: true }]] as Array<[Report['outcome'], Partial<Report>]>)
    .map((values): [World, Call[]] => [{ sql: { p: board } }, [['deliver', 'p', TASK, three, false], outcome(...values), ...seen]]),
  [{ sql: { p: board } }, [['deliver', 'p', TASK, [ask('alone')], false], outcome('failed'), ...seen, ['deliver', 'p', TASK, three, false], outcome('failed'), outcome('cancelled', { textReachedAgent: false }), ...seen]],
  // The next agent gets them, as long as the task stays in the column.
  ...([[], [`UPDATE tasks SET swimlane_id = '${TESTS}'`], ['DELETE FROM sessions'], ["UPDATE sessions SET owed_messages = 'not JSON'"]] as string[][]).map((then): [World, Call[]] => [
    waits(),
    [['owe', 'p', 's', EXECUTING, three], ['deliver', 'p', TASK, three, false], ['sql', 'p', paused], ...then.map((statement): Call => ['sql', 'p', statement]), outcome('cancelled', { textReachedAgent: false }), ...seen],
  ]),
  [waits(), [['owe', 'p', 's', EXECUTING, three], ['deliver', 'p', TASK, three, false], ['sql', 'p', paused], outcome('cancelled'), ...seen]],
  // What a handler fails with ends the delivery.
  [{ sql: { p: board }, answers: { send: { $throws: 'The page is gone' } } }, [['deliver', 'p', TASK, three, false], outcome('failed'), ...seen]],
  [{ sql: { p: [...board, "CREATE TRIGGER keep_runs BEFORE UPDATE ON automation_runs BEGIN SELECT RAISE(ABORT, 'The runs are kept'); END"] } }, [['deliver', 'p', TASK, three, false], outcome('failed'), ...seen]],
  [{}, [['deliver', 'nowhere', TASK, three, false]]],
];

const KEEP: LiveSessionFateFacts = {
  hasDestination: true, activeIsolatedSwimlaneId: null, targetIsolatedSwimlaneId: null, targetForceFresh: false, targetAgent: 'claude', isAgentChange: false, restartReason: null, sessionRunning: true, columnBlocks: false,
};
const both = [false, true];
const DECIDED = both.flatMap((hasDestination) => [null, 'lane'].flatMap((activeIsolatedSwimlaneId) => [null, 'lane'].flatMap((targetIsolatedSwimlaneId) => both.flatMap((targetForceFresh) =>
  both.flatMap((isAgentChange) => ([null, 'model', 'effort', 'plan-mode'] as const).flatMap((restartReason) => both.flatMap((sessionRunning) => both.map((columnBlocks) => (
    [{ ...KEEP, hasDestination, activeIsolatedSwimlaneId, targetIsolatedSwimlaneId, targetForceFresh, isAgentChange, restartReason, sessionRunning, columnBlocks }] as [LiveSessionFateFacts]
  )))))))));

const FATE_KINDS: Array<LiveSessionFate | null> = [null, { kind: 'switch' }, { kind: 'handoff', targetAgent: 'codex' }, { kind: 'restart', reason: 'model' }, { kind: 'yield' }, { kind: 'keep' }];
const ENDINGS = [null, lane(), lane({ role: 'todo' }), lane({ role: 'done', auto_spawn: false }), lane({ auto_spawn: false }), lane({ role: 'todo', auto_spawn: false }), lane({ role: 'of tomorrow' as never })];

const pasted = async (message: string, sessionStatus: string, failure: string | null) => {
  let heard: Report | undefined;
  const context = {
    sessionManager: { getSession: () => ({ status: sessionStatus }), awaitAgentLaunched: async () => true, awaitInputReady: async () => true, pasteQueuesMidTurn: () => true, readPendingDraft: async () => null },
    terminalSubmitScheduler: { awaitIdle: async () => 'idle', hasPending: () => false },
    terminalSubmit: { submitContent: async () => { if (failure !== null) throw new Error(failure); } },
  } as never;
  await new Promise<void>((resolve) => {
    deliverAgentMessageInBackground(context, { taskId: 't', sessionId: 's', message, mode: 'immediate', verifier: null, onOutcome: (one) => { heard = one; resolve(); } });
  });
  return sorted({ ...heard, textReachedAgent: heard?.textReachedAgent !== false });
};

export default {
  'plan-exits': scenarios(app, PLANS),
  'live-session-fates': scenarios(app, FATES),
  'run-groups': scenarios(app, GROUPS),
  'queue-snapshots': scenarios(app, QUEUES),
  'auto-command-outcomes': scenarios(app, OUTCOMES),
  'owed-messages': scenarios(app, OWED),
  'decided-fates': { call: (facts: LiveSessionFateFacts) => decideLiveSessionFate(facts), inputs: DECIDED },
  'moves-that-end-agents': {
    call: (toLane: Swimlane | null, moved: LiveSessionFate | null) => {
      const ending = moveEndsAgent(toLane ?? undefined);
      return [ending, exitAgentEndingReason(ending, toLane ?? undefined, moved) ?? null];
    },
    inputs: ENDINGS.flatMap((toLane) => FATE_KINDS.map((moved) => [toLane, moved] as [Swimlane | null, LiveSessionFate | null])),
  },
  'paste-reports': { call: pasted, inputs: [['one\ntwo', 'running', null], ['one\ntwo', 'exited', null], ['one\ntwo', 'running', 'The terminal is gone']] as Array<[string, string, string | null]>, now: '2026-12-23T09:08:07.654Z' },
};
