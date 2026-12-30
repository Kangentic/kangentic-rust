// What a column does when its agent ends a turn, for a task that no running workflow has. A recording cannot replace a
// workflow's step or its recovery, so `src/tests/runner.rs` has those with the values of the original's own tests.
import { resetHeldMessagesForTests } from '../../../../../src/main/held-messages/held-messages';
import * as abandoned from '../../../../../src/main/automations/turn-end/abandoned-turns';
import * as delivery from '../../../../../src/main/automations/turn-end/agent-message-delivery';
import * as recaps from '../../../../../src/main/automations/turn-end/recap-turns';
import * as passes from '../../../../../src/main/automations/turn-end/turn-end-passes';
import * as runner from '../../../../../src/main/automations/turn-end/turn-end-runner';
import * as typed from '../../../../../src/main/automations/turn-end/typed-message-ledger';
import { __resetAutomationFailureCooldownsForTest } from '../../../../../src/main/automations/automation-run-outcome';
import { projectDbs } from '../../../../../src/main/db/database';
import { markOwnCallSession } from '../../../../../src/main/ipc/handlers/own-call-turn-wait';
import { TransitionEngine } from '../../../../../src/main/transition-engine/transition-engine';
import type { ColumnAutomation, Swimlane, Task } from '../../../../../src/shared/types';
import { contextOf, RECORD, terminal, type GivenSession } from './messages';
import { database, mapOf, reports, type Reply } from './runs';
import { NOW, scenarios, type Call, type Log, type Methods } from './steps';
import { transcripts } from './turn-ends';

interface Anchor { agentSessionId: string; byteOffset: number }

interface World {
  replies?: Record<string, Reply[]>;
  /** `serial` counts the turns. `leftPlanAt` is when the agent left plan mode. */
  sessions?: Record<string, GivenSession & { anchor?: Anchor | null; serial?: number; leftPlanAt?: number }>;
  sql?: string[];
}

/** What the engine does with a group before it answers. */
interface Ran {
  progress?: string;
  deliver?: string;
  move?: object;
  failures?: Array<{ id: string; detail: string }>;
}

function app(world: World, log: Log): Methods {
  const made = terminal(world, log);
  const { ask } = made;
  const sessions = made.sessions as NonNullable<World['sessions']>;
  const manager = made.context.sessionManager;
  Object.assign(manager, {
    currentTurnAnchor: (id: string) => sessions[id]?.anchor ?? null,
    currentWorkSerial: (id: string) => (manager.getSession(id) ? sessions[id].serial ?? 1 : undefined),
    isLatestTurn: (id: string, serial: number) => (sessions[id]?.serial ?? 1) === serial,
    isInternalAgentEvent: (_id: string, event: { detail?: string }) => event.detail === 'internal',
    hadLeftPlanModeBy: (id: string, at: number) => sessions[id]?.leftPlanAt !== undefined && sessions[id].leftPlanAt <= at,
    setTaskStopped: (taskId: string, stop: string | null) => { log(['stopped', taskId, stop]); },
  });
  const mainWindow = { isDestroyed: () => false, webContents: { send: (channel: string, ...values: unknown[]) => { log(['send', channel, ...values]); } } };
  const context = contextOf({ ...made.context, mainWindow });
  const db = database(world.sql);
  projectDbs.clear();
  projectDbs.set('project', db);
  resetHeldMessagesForTests();
  __resetAutomationFailureCooldownsForTest();
  for (const kept of [delivery.pasteChains, passes.groupControllers, passes.followUps, passes.messageDeliveryControllers, runner.passes, runner.heldPassesServed]) kept.clear();
  typed.resetTypedMessageLedgerForTest();
  recaps.resetRecapSessionsForTests();
  abandoned.resetAbandonedTurnsForTests();
  transcripts(world, ask);
  reports(log, runner.turnEndReporter, 'turn_end');
  Object.assign(TransitionEngine.prototype, {
    resolveGroupTemplateVars: () => ({}),
    conditionCheckInput: (task: Task, column: Swimlane, trigger: string, rows: ColumnAutomation[], _variables: object, { agentReply }: { agentReply: string | null }) => ({ task: task.id, column: column.name, trigger, agentReply, rows: rows.map(({ id, name, condition }) => ({ automationId: id, name, condition })) }),
    conditionCheckCall: () => undefined,
    checkConditions: async (input: { task: string; column: string; trigger: string; agentReply: string | null; rows: object[] }, { signal }: { signal: AbortSignal }) => {
      const answer = await ask('check', [input.task, input.column, input.trigger, input.agentReply, input.rows], signal) as { answers?: Record<string, never> } | undefined ?? { ok: false, cause: 'unavailable', reason: 'No agent.' };
      return { ...answer, answers: mapOf((answer as { answers?: Record<string, never> }).answers) };
    },
    executeTransition: async (task: Task, column: Swimlane, trigger: string, options: Record<string, never>) => {
      const given = options as unknown as {
        signal: AbortSignal; onlyIds: Set<string>; agentReply: string | null; userMessage?: unknown; reportsUserMessages?: boolean; conditionAnswers: Map<string, unknown>;
        conditionUnavailableReason?: string; conditionUnavailableCallId: string | null; holdMoves?: string; releaseHeldMoves?: Set<string>;
        onProgress: (phase: string) => void; deliverToAgent: (message: string, mode: string, signal: AbortSignal) => Promise<unknown>; moveTask: (move: object) => Promise<{ columnName: string }>;
      };
      const ran = (await ask('run', [task.id, column.name, trigger, {
        ids: [...given.onlyIds].sort(), reply: given.agentReply, user: given.userMessage ?? null, reports: given.reportsUserMessages ?? null, answers: given.conditionAnswers,
        unavailable: given.conditionUnavailableReason ?? null, call: given.conditionUnavailableCallId, hold: given.holdMoves ?? null, release: [...given.releaseHeldMoves ?? []],
      }], given.signal) ?? {}) as Ran;
      if (ran.progress) given.onProgress(ran.progress);
      const says = (error: unknown) => { log(['refused', (error as Error).message]); };
      if (ran.deliver) await given.deliverToAgent(ran.deliver, 'immediate', given.signal).catch(says);
      if (ran.move) await given.moveTask({ column: null, message: null, reason: 'Why', runId: 'run', ...ran.move }).catch(says);
      const failures = (ran.failures ?? []).map(({ id, detail }) => ({ runId: `run-${id}`, automationId: id, name: `Row ${id}`, type: 'webhook', columnName: column.name, status: 'failed', detail }));
      return { outcomes: failures, failures, startedAgent: false };
    },
  });
  runner.registerTurnEndAutomations(context);
  const turn = (changes: object) => ({ sessionId: 'session', taskId: 'task', projectId: 'project', agentSessionId: 'conversation', isolatedSwimlaneId: null, turnStartedAt: null, workSerial: 1, transcriptAnchor: null, ...changes });
  let release = () => {};
  return {
    ...made.methods,
    ended: (changes: object = {}) => { manager.emit('turn-ended', turn(changes)); },
    'ended-held': (changes: object = {}) => { manager.emit('turn-ended-held', turn(changes)); },
    'anchored': (anchor: Anchor, turnStartedAt: number) => { manager.emit('turn-anchor', { sessionId: 'session', taskId: 'task', projectId: 'project', anchor, turnStartedAt }); },
    resumed: () => { manager.emit('session-resumed', { sessionId: 'session', taskId: 'task', projectId: 'project', agentSessionId: 'conversation', isolatedSwimlaneId: null, workSerial: 1, resumedBy: 'user' }); },
    event: (type: string, detail?: string) => { manager.emit('event', 'session', { ts: 0, type, detail }); },
    removed: () => { manager.emit('session-removed', 'session'); },
    recap: (kind: recaps.RecapKind) => { recaps.markRecapSession('session', kind); },
    supersede: () => { passes.supersedeTurnEndWork('task'); },
    'own-call': (isOn: boolean) => { if (isOn) release = markOwnCallSession('session'); else release(); },
    sql: (statement: string) => { db.exec(statement); },
    runs: () => db.prepare('SELECT automation_id, type, trigger, status, detail, background_call_id FROM automation_runs ORDER BY rowid').all(),
    'turn-row': () => db.prepare('SELECT open_turn, carried_owner_turn FROM sessions').all(),
    end: () => { release(); passes.supersedeTurnEndWork('task'); },
  };
}

const NAMED = (name: string) => `(SELECT id FROM swimlanes WHERE name = '${name}')`;
const REVIEW = NAMED('Code Review');
const AT = '2026-12-23T09:00:00.000Z';
const T = Date.parse(AT);
/** The task is in Code Review, with its agent. */
const PLACED = `UPDATE tasks SET swimlane_id = ${REVIEW}, session_id = 'session'`;
const entered = (origin = 'renderer', from: string | null = 'Planning', at = AT, to = 'Code Review') => `INSERT INTO task_moves (id, task_id, from_swimlane_id, to_swimlane_id, origin, at) VALUES ('${origin}-${at}', 'task', ${from === null ? 'NULL' : NAMED(from)}, ${NAMED(to)}, '${origin}', '${at}')`;
let position = 0;
interface Row { type?: string; condition?: string; line?: string; source?: 'user'; max?: number; filter?: object; column?: string }
const text = (value: string | undefined) => (value === undefined ? 'NULL' : `'${value.replaceAll("'", "''")}'`);
const automation = (id: string, changes: Row = {}) => {
  position += 1;
  const { type = 'webhook', condition, line, source, max, filter, column = 'Code Review' } = changes;
  return `INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, condition, final_line, text_match_source, filter_json, max_runs, created_at, updated_at) VALUES ('${id}', ${NAMED(column)}, 'Row ${id}', '${type}', 'turn_end', ${position}, 1, '{}', ${text(condition)}, ${text(line)}, ${text(source)}, ${text(filter && JSON.stringify(filter))}, ${max ?? 'NULL'}, 't', 't')`;
};
const ran = (id: string, at = '2026-12-23T09:01:00.000Z') => `INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, started_at) VALUES ('${id}-${at}', '${id}', 'Row', 'webhook', 'task', ${REVIEW}, 'turn_end', 'succeeded', '${at}')`;

/** A session at its prompt. */
const LIVE: World['sessions'] = { session: {} };
const board = (sql: string[], replies: World['replies'] = {}, sessions = LIVE): World => ({ sessions, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, entered(), ...sql], replies });
const SETTLED: Call = ['tick', 1_500];
const ENDED: Call[] = [['ended'], SETTLED];
const says = (...texts: string[]): Reply[] => texts.map((said) => ({ value: { text: said, uuid: 'u', ts: 5 } }));
const user = (...messages: string[]): Reply => ({ value: { messages } });
const met = (...ids: string[]) => ({ value: { ok: true, callId: 'call', answers: Object.fromEntries(ids.map((id) => [id, { met: true, reason: 'Yes', callId: 'call' }])) } });
const PERSON = 'column-stop-check';
const FILTER = (priority: number) => ({ priorities: { with: [priority], without: [] }, labels: { with: [], without: [] } });
const DISABLED = 'UPDATE tasks SET automations_disabled = 1';

const guards: Array<[World, Call[]]> = [
  // A turn that no row is for.
  [board([]), [...ENDED, ['runs']]],
  [board([automation('a')]), [['ended', { taskId: 'other' }], ['ended', { sessionId: 'older' }], ['ended', { isolatedSwimlaneId: 'elsewhere' }], ['ended-held'], SETTLED, ['runs']]],
  [board([automation('a'), "UPDATE tasks SET archived_at = 't'"]), ENDED],
  [board([automation('a')]), [['own-call', true], ...ENDED, ['own-call', false], ...ENDED]],
  [board([automation('a', { filter: FILTER(3) })]), [...ENDED, ['runs']]],
  [board([automation('a', { column: 'Testing' }), automation('b', { type: 'later' }), automation('c', { type: 'spawn_agent' })]), [...ENDED, ['runs']]],
  // A row runs once a visit.
  [board([automation('a'), automation('b'), ran('a')]), [...ENDED, ['runs']]],
  [board([automation('a'), ran('a', '2026-12-23T08:59:00.000Z')]), ENDED],
  [{ sessions: LIVE, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, automation('a'), automation('b'), ran('a', '2026-01-01T00:00:00.000Z')] }, ENDED],
  [board([automation('a', { max: 1 }), automation('b'), ran('a', '2026-12-23T08:59:00.000Z')]), [...ENDED, ...ENDED, ['runs']]],
  [board([automation('a', { max: 1 }), ran('a', '2026-12-23T08:59:00.000Z')]), [...ENDED, ['runs']]],
  // Automations that the user paused.
  [board([automation('a'), automation('b', { condition: 'Is it?' }), automation('c', { filter: FILTER(3) }), DISABLED]), [...ENDED, ...ENDED, ['runs']]],
  [board([automation('a', { line: 'Done' })], { reply: [{ after: 10, value: { text: 'Done', uuid: 'u', ts: 5 } }] }), [...ENDED, ['sql', DISABLED], ['tick', 10], ['runs']]],
  [board([automation('a', { line: 'Done' }), automation('b')], { reply: says('Needs owner: a?') }), [['ended'], ['sql', DISABLED], SETTLED, ['runs']]],
];

const started = (turnStartedAt: number, changes: object = {}): Call => ['ended', { turnStartedAt, ...changes }];
const visits: Array<[World, Call[]]> = [
  // The turn began before the task came here.
  ...['renderer', 'agent', 'mobile', 'automation', 'workflow', 'later'].map((origin): [World, Call[]] => [{ sessions: { session: { leftPlanAt: T - 5 } }, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, entered(origin), automation('a'), automation('b')] }, [started(T - 1_000), started(T - 1_000), ['runs']]]),
  ...['renderer', 'agent', 'mobile', 'automation'].flatMap((origin) => [T - 5, T, T + 1, undefined].map((leftPlanAt): [World, Call[]] => [
    { sessions: { session: { leftPlanAt } }, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, `UPDATE swimlanes SET plan_exit_target_id = ${REVIEW} WHERE name = 'Planning'`, entered(origin), automation('a')] }, [started(T - 1_000), SETTLED, ['runs']],
  ])),
  [{ sessions: { session: { leftPlanAt: 0 } }, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, entered('renderer', null), automation('a')] }, [started(T - 1_000), ['runs']]],
  [{ sessions: LIVE, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, entered('auto-move'), automation('a')] }, [started(T - 1_000), SETTLED, ['runs']]],
  [{ sessions: LIVE, sql: [RECORD({ id: 'session', status: 'running' }), PLACED, entered('auto-move', 'Planning', '2026-12-23T08:00:00.000Z'), entered('renderer', 'Testing'), automation('a')] }, [started(T - 1_000), ['runs']]],
  [board([automation('a')]), [started(T), SETTLED]],
  [board([automation('a', { max: 1 }), automation('b'), ran('a', '2026-12-23T08:59:00.000Z')]), [started(T - 1), ['runs']]],
];

const LINE = { line: 'Verdict: Ready' };
const rows: Array<[World, Call[]]> = [
  // What each kind of row is given.
  [board([automation('a'), automation('b', LINE), automation('c', { condition: 'Is it?' })], { reply: says('All good.\nVerdict: Ready'), check: [met('c')] }), [['ended', { transcriptAnchor: { agentSessionId: 'conversation', byteOffset: 9 } }], SETTLED]],
  [board([automation('a', { line: 'ship', source: 'user' }), automation('b')], { user: [user('Please ship')] }), [['ended', { transcriptAnchor: { agentSessionId: 'conversation', byteOffset: 9 } }], SETTLED]],
  [board([automation('a', { line: 'ship', source: 'user' }), "UPDATE sessions SET session_type = 'aider_agent'"]), ENDED],
  [board([automation('a', { line: 'ship', source: 'user' })], { user: [{ value: { messages: [] } }, user('Please ship')] }), [
    ['sql', `UPDATE sessions SET carried_owner_turn = '${JSON.stringify({ agentSessionId: 'conversation', byteOffset: 40, startedAt: '2026-12-23T09:00:30.000Z', recordIds: ['earlier'] })}'`], ['ended', { transcriptAnchor: { agentSessionId: 'conversation', byteOffset: 90 } }], SETTLED, ['turn-row'],
  ]],
  // The agent that checks conditions.
  [board([automation('a', { condition: 'Is it?' }), automation('b')], { check: [{ value: { ok: false, cause: 'failed', reason: 'Nobody answered.', callId: 'call-9' } }] }), ENDED],
  [board([automation('a', { condition: 'Is it?' })], { check: [{ value: { ok: false, cause: 'failed', reason: 'Nobody answered.' } }] }), ENDED],
  [board([automation('a', { condition: 'Is it?' }), `INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, detail, started_at) VALUES ('s', 'a', 'Row a', 'webhook', 'task', ${REVIEW}, 'turn_end', 'skipped', 'Nobody answered.', '2026-12-23T09:01:00.000Z')`], { check: [{ value: { ok: false, cause: 'failed', reason: 'Nobody answered.' } }, { value: { ok: false, cause: 'failed', reason: 'Nobody answered.' } }] }), [...ENDED, ['runs']]],
  [board([automation('a', { condition: 'Is it?' })], { check: [{ heeds: true }] }), [...ENDED, ['supersede'], ['runs']]],
  [board([automation('a', { condition: 'Is it?' })], { check: [{ after: 10, ...met('a') }] }), [...ENDED, ['supersede'], ['tick', 10], ['runs']]],
  [board([automation('a', { condition: 'Is it?' })], { check: [{ after: 10, ...met('a') }] }), [...ENDED, ['sql', `UPDATE tasks SET swimlane_id = ${NAMED('Testing')}`], ['tick', 10], ['runs']]],
  [board([automation('a', { condition: 'Is it?' }), automation('b')], { check: [{ after: 10, ...met('a') }, met(PERSON)] }), [...ENDED, ['activity', 'session', 'thinking'], ['tick', 10], ['runs']]],
  [board([automation('a', { condition: 'Is it?' })], { check: [{ fails: 'It fell over' }, met('a')] }), [...ENDED, ['runs'], ...ENDED]],
  // The engine and what the app hands it.
  [board([automation('a'), automation('b')], { run: [{ value: { progress: 'Running "Row a"...', failures: [{ id: 'a', detail: 'It broke' }] } }, { value: { failures: [{ id: 'a', detail: 'Again' }] } }] }), [...ENDED, ...ENDED, ['runs']]],
  [board([automation('a')], { run: [{ value: { deliver: 'Go on\nwith it' } }] }), [...ENDED, SETTLED, ['runs']]],
  [board([automation('a')], { run: [{ value: { deliver: 'Go on\nwith it' } }], paste: [{ fails: 'It is gone' }] }), [...ENDED, SETTLED, ['runs']]],
  [board([automation('a')], { run: [{ value: { move: { column: 'Nowhere' } } }] }), ENDED],
  [board([automation('a')], { run: [{ fails: 'It fell over' }] }), ENDED],
  [board([automation('a')], { run: [{ heeds: true }] }), [...ENDED, ['supersede']]],
  // One pass at a time. Only the last turn that waits is kept.
  [board([automation('a')], { run: [{ after: 10 }] }), [...ENDED, ['ended', { workSerial: 7 }], ['ended'], ['tick', 10], SETTLED]],
];

const owners: Array<[World, Call[]]> = [
  // An agent that asks for its owner gets no message that says go on.
  [board([automation('a', { type: 'send_message' }), automation('b')], { reply: says('Needs owner: which one?') }), [...ENDED, ['runs']]],
  [board([automation('a', { type: 'send_message' })], { reply: says('Needs owner: which one?', 'Needs owner: which one?', 'On it.') }), [...ENDED, ...ENDED, ...ENDED, ['runs']]],
  [board([automation('a', { type: 'send_message', line: 'Needs owner: x' }), automation('b', { type: 'send_message', condition: 'Is it?' }), automation('c', { type: 'move_to_column' })], { reply: says('Needs owner: which one?'), check: [met('b')] }), [...ENDED, ['runs']]],
  // Whether the task stopped.
  [board([automation('a')], { reply: says('Hm.'), check: [met(PERSON)] }), [...ENDED, ['runs'], ['resumed']]],
  [board([automation('a', { condition: 'Is it?' }), ran('a')], { reply: says('Hm.'), check: [met(PERSON)] }), [...ENDED, ['runs']]],
  [board([automation('a')], { reply: says('Hm.'), check: [{ after: 10, ...met(PERSON) }] }), [...ENDED, ['session', 'session', { serial: 2 }], ['tick', 10], ['runs']]],
  [board([automation('a')], { reply: says('Hm.'), check: [{ after: 10, ...met(PERSON) }] }), [...ENDED, ['activity', 'session', 'thinking'], ['tick', 10], ['runs']]],
  [board([automation('a')], { reply: says('Hm.'), check: [{ after: 10, ...met(PERSON) }] }), [...ENDED, ['sql', `UPDATE tasks SET swimlane_id = ${NAMED('Testing')}`], ['tick', 10], ['runs']]],
  [board([automation('a')], { reply: says('Hm.'), check: [{ after: 10, ...met(PERSON) }] }), [...ENDED, ['supersede'], ['tick', 10], ['runs']]],
  [board([automation('a', { type: 'move_to_column', max: 1 }), ran('a', '2026-12-23T08:59:00.000Z')], { reply: says('Hm.') }), [...ENDED, ['runs']]],
  // A workflow that is paused. Its step reads the turn again when it goes on.
  [board([automation('a', { type: 'send_message' }), "INSERT INTO workflows (id, title, state, created_at) VALUES ('flow', 'Flow', 'paused', 't')", "UPDATE tasks SET workflow_id = 'flow'"], { reply: says('Needs owner: which one?') }), [...ENDED, ['ended-held'], ['resumed'], ['runs']]],
];

const waits: Array<[World, Call[]]> = [
  // The end of the turn is not the end of its output.
  [board([automation('a')]), [['ended'], ['tick', 1_000], ['output', 'session'], ['tick', 1_000], ['tick', 500]]],
  [board([automation('a')]), [['ended'], ['supersede'], ['runs']]],
  [board([automation('a')]), [['ended'], ['emit', 'exit', 'session'], ['runs']]],
  [board([automation('a'), automation('b')], {}, { session: { activity: 'thinking' } }), [['ended'], ['tick', 120_000], ['runs'], ['ended'], ['tick', 120_000], ['runs']]],
  [board([automation('a')]), [['ended'], ...Array.from({ length: 120 }, (): Call[] => [['tick', 1_000], ['output', 'session']]).flat(), ['runs']]],
  [board([automation('a')], {}, { session: { background: true, activity: 'thinking' } }), [['ended-held'], SETTLED, ['activity', 'session', 'idle'], ['ended', { heldReported: true }], SETTLED]],
];

const ANCHOR: Anchor = { agentSessionId: 'conversation', byteOffset: 1_200 };
const BEGINS: Call = ['session', 'session', { serial: 2, anchor: ANCHOR }];
const THINKS: Call = ['activity', 'session', 'thinking'];
const IDLE: Call = ['activity', 'session', 'idle'];
/** The agent works on when the pass wants to run. */
const LEFT: Call[] = [['ended'], BEGINS, SETTLED];
const left = (replies: World['replies'] = {}, sql: string[] = []) => board([automation('a'), ...sql], replies, { session: { activity: 'idle' } });
const nothing: Reply = {};
const reclaims: Array<[World, Call[]]> = [
  // Newer work had already ended.
  [left({ reply: [nothing] }), [...LEFT, SETTLED, IDLE]],
  // It ends later, and says nothing of its own.
  [left({ reply: [nothing] }), [['ended'], ['session', 'session', { serial: 2, anchor: ANCHOR }], ['tick', 1_499], THINKS, ['tick', 120_000], IDLE, SETTLED, IDLE, SETTLED]],
  [left({ reply: says('  ') }), [...LEFT, SETTLED]],
  [left({ reply: says('Something else') }), [...LEFT, SETTLED]],
  [left({ reply: [{ fails: 'broken' }] }), [...LEFT, SETTLED]],
  [left(), [['ended'], ['session', 'session', { serial: 2 }], SETTLED, SETTLED]],
  // What came between.
  ...[['prompt'], ['prompt', 'pty-activity'], ['interrupted'], ['interrupted', 'internal'], ['turn_failed'], ['tool_start']].map((event): [World, Call[]] => [left({ reply: [{ after: 10 }] }), [...LEFT, ['event', ...event] as Call, ['tick', 10], SETTLED]]),
  [left({ reply: [{ after: 10 }] }), [...LEFT, ['ended', { workSerial: 2 }], ['tick', 10], SETTLED]],
  [left({ reply: [{ after: 10 }, nothing] }), [...LEFT, ['session', 'session', { serial: 3 }], ['tick', 10], SETTLED]],
  [left({ reply: [{ after: 10 }, nothing] }), [...LEFT, ['session', 'session', { serial: 3 }], THINKS, ['tick', 10], IDLE, SETTLED]],
  [left({ reply: [{ after: 10 }] }), [...LEFT, ['sql', `UPDATE tasks SET swimlane_id = ${NAMED('Testing')}`], ['tick', 10], SETTLED]],
  [left({}, [automation('b', { column: 'Testing' })]), [['ended'], BEGINS, ['tick', 1_000], ['removed'], SETTLED]],
  [left({ reply: [{ after: 10 }] }), [...LEFT, ['emit', 'session-removed', 'session'], ['tick', 10], SETTLED]],
  // The newer turn waits its turn already.
  [left(), [['ended'], ['ended', { workSerial: 2 }], BEGINS, SETTLED, SETTLED]],
  [left({ reply: [nothing] }), [['ended'], ['resumed'], BEGINS, SETTLED, SETTLED]],
  // It began while a condition was checked.
  [board([automation('b', { condition: 'Is it?' })], { reply: [...says('Done'), nothing, ...says('Done')], check: [{ after: 10, ...met('b') }, met('b')] }), [...ENDED, BEGINS, ['tick', 10], SETTLED]],
];

const NOW_MS = Date.parse(NOW);
const RETURNED = "UPDATE tasks SET title = 'T'";
const recapTurns: Array<[World, Call[]]> = [
  ...(['expired', 'return'] as const).map((kind): [World, Call[]] => [board([automation('a')]), [['recap', kind], IDLE, ['ended', { turnStartedAt: NOW_MS - 10 }], SETTLED, ['runs'], ...ENDED]]),
  [board([automation('a')]), [['recap', 'expired'], ['tick', 100], IDLE, ['event', 'prompt'], ['ended', { turnStartedAt: NOW_MS + 200 }], SETTLED]],
  [board([automation('a')]), [['recap', 'expired'], ['tick', 100], IDLE, ['event', 'prompt', 'pty-activity'], ['ended', { turnStartedAt: NOW_MS + 200 }], SETTLED]],
  [board([automation('a')]), [['recap', 'expired'], ['event', 'prompt'], THINKS, ['tick', 100], IDLE, ['ended', { turnStartedAt: NOW_MS }], SETTLED]],
  [board([automation('a')]), [['recap', 'expired'], ['ended', { turnStartedAt: NOW_MS }], IDLE, SETTLED]],
  [board([automation('a')]), [['recap', 'expired'], ['removed'], ...ENDED]],
  [board([RETURNED]), [['recap', 'expired'], ['ended'], ['sql', automation('a')], ...ENDED]],
  [board([automation('a')]), [['recap', 'expired'], ['ended-held'], ['ended'], SETTLED]],
  // The place where a turn began is kept, for a restart.
  [board([automation('a')]), [['anchored', ANCHOR, T], ['turn-row']]],
];

/** These come last, because each row counts up the positions of the ones after it. */
const reclaimedElsewhere: Array<[World, Call[]]> = [
  // Its turn is not the one of the column that the task is in now, whatever rows that has.
  [left({ reply: [{ after: 10 }] }, [automation('b', { column: 'Testing' })]), [...LEFT, ['sql', `UPDATE tasks SET swimlane_id = ${NAMED('Testing')}`], ['tick', 10], SETTLED, ['runs']]],
];
const heldRecaps: Array<[World, Call[]]> = (['expired', 'return'] as const).map((kind) =>
  // Only the end of the turn answers a recap, not the wait for its background work.
  [board([automation('a')]), [['recap', kind], IDLE, ['ended-held', { turnStartedAt: NOW_MS - 10 }], SETTLED, ['ended', { turnStartedAt: NOW_MS - 10, heldReported: true }], SETTLED, ['runs']]]);

/** They come last too. */
const switchedOff: Array<[World, Call[]]> = [
  // A row that is switched off while the turn goes on.
  [board([automation('a', { type: 'move_to_column' }), automation('b')], {}, { session: { activity: 'thinking' } }), [['sql', "UPDATE column_automations SET enabled = 0 WHERE id = 'a'"], IDLE, ...ENDED, ['runs']]],
];
const askedAgain: Array<[World, Call[]]> = [
  // Its Condition was answered no, which the engine writes down as skipped. The next turn asks again.
  [board([automation('a', { type: 'move_to_column', condition: 'Is it?' })], { check: [{ value: { ok: true, callId: 'call', answers: { a: { met: false, reason: 'Not yet', callId: 'call' } } } }, met('a')] }), [
    ...ENDED, ['sql', `INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, detail, started_at) VALUES ('no', 'a', 'Row a', 'move_to_column', 'task', ${REVIEW}, 'turn_end', 'skipped', 'Not yet', '2026-12-23T09:01:00.000Z')`], ...ENDED, ['runs'],
  ]],
];
/** Nothing was ever heard of what the agent does. */
const unheard: Array<[World, Call[]]> = [
  [board([automation('a')], {}, { session: { activity: 'unknown' } }), [['ended'], ['tick', 120_000], ['runs']]],
];
/** What a pause does to a task: it calls off what its last turn set off, and then the task has no session. */
const pausedWorkflow: Array<[World, Call[]]> = [
  [board([automation('a', { type: 'move_to_column' })]), [['ended'], ['supersede'], ['sql', 'UPDATE tasks SET session_id = NULL'], SETTLED, ...ENDED, ['runs']]],
];
/** A turn that newer work overtook is not kept while its task has a later look waiting, at a held turn. */
const overtakenWhileOneWaits: Array<[World, Call[]]> = [
  [left({ reply: [{}] }), [['ended'], ['ended-held'], BEGINS, SETTLED, SETTLED, IDLE, SETTLED, IDLE, SETTLED, ['runs']]],
];

export default {
  'turn-end-guards': { ...scenarios(app, [...guards, ...switchedOff, ...pausedWorkflow]), platform: 'linux' },
  'turn-end-visits': { ...scenarios(app, visits), platform: 'linux' },
  'turn-end-rows': { ...scenarios(app, [...rows, ...askedAgain]), platform: 'linux' },
  'turn-end-stops': { ...scenarios(app, owners), platform: 'linux' },
  'turn-end-waits': { ...scenarios(app, [...waits, ...unheard]), platform: 'linux' },
  'turn-end-reclaims': { ...scenarios(app, [...reclaims, ...reclaimedElsewhere, ...overtakenWhileOneWaits]), platform: 'linux' },
  'turn-end-recaps': { ...scenarios(app, [...recapTurns, ...heldRecaps]), platform: 'linux' },
};
