// Runs of a column's rows: the runner with made-up adapters and with the real ones, and what a run says afterwards.
import { EventEmitter } from 'node:events';
import Database from 'better-sqlite3';
import { AutomationRegistry, automationRegistry } from '../../../../../src/main/automations/automation-registry';
import { __resetAutomationFailureCooldownsForTest, notifyAutomationFailure } from '../../../../../src/main/automations/automation-run-outcome';
import { automationRunReporter, runAutomations, type RunAutomationsOptions } from '../../../../../src/main/automations/automation-runner';
import { createFirstMessageGate } from '../../../../../src/main/automations/first-message-gate';
import { applyParkedRevision, parkedRevisions, reviseSentRun, revisingSentRun, sentMessageRunReporter, sentRunRevision } from '../../../../../src/main/automations/sent-message-runs';
import * as errors from '../../../../../src/main/automations/shared/automation-errors';
import { refreshStoppedMark } from '../../../../../src/main/automations/stopped-mark';
import { moveMessageOutcomeDetail, moveMessagePendingDetail } from '../../../../../src/main/automations/turn-end/move-message-outcome';
import { projectDbs } from '../../../../../src/main/db/database';
import { runProjectMigrations } from '../../../../../src/main/db/migrations';
import { AutomationRunRepository } from '../../../../../src/main/db/repositories/automation-run-repository';
import { PasteSubmitError } from '../../../../../src/main/pty/paste-engine';
import { setOffMainCliSpawner } from '../../../../../src/main/utility-process/off-main-cli';
import type { UserMessageRead } from '../../../../../src/shared/automations/final-line-match';
import type { AutomationConfig, AutomationTrigger, AutomationType, ColumnAutomation, Swimlane, Task } from '../../../../../src/shared/types';
import { scenarios, type Call, type Log, type Methods } from './steps';
import { column, row, task } from './values';

/** What a part of the app does when it is asked. Without one it answers nothing at once. */
export interface Reply {
  value?: unknown;
  fails?: string;
  as?: 'retry' | 'permanent' | 'timeout' | 'paste';
  retryAfter?: number;
  /** After this many milliseconds. */
  after?: number;
  /** It ends when it is told to stop. */
  heeds?: boolean;
}

interface World {
  /** What each part answers, one after the other. */
  replies?: Record<string, Reply[]>;
  /** The types whose adapter is the original's. */
  real?: AutomationType[];
  /** The types there are, when not all. */
  only?: AutomationType[];
  sql?: string[];
  /** What the recording's platform is, for who replays it. */
  windows?: boolean;
}

interface Group {
  automations: ColumnAutomation[];
  task: Task;
  column: Swimlane;
  trigger: AutomationTrigger;
  /** The parts of the context that not every group has. */
  has: string[];
  variables: Record<string, string>;
  budget?: number;
  delivered?: Record<string, string>;
  suppress?: boolean;
  paused?: boolean;
  ending?: string;
  answers?: Record<string, { met: boolean; reason: string | null; callId?: string }>;
  join?: ColumnAutomation;
  unavailable?: string;
  unavailableCall?: string;
  /** Not there: no turn ended. */
  reply?: string | null;
  user?: UserMessageRead;
  reportsUserMessages?: boolean;
  hold?: string;
  release?: string[];
}

/** The first column of every new project. The runs' own ids start at 8. */
export const RAN = '00000000-0000-4000-8000-000000000001';
const TASK = `INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at) VALUES ('task', 'T', 1, '${RAN}', 0, 't', 't')`;

const failure = ({ fails = '', as, retryAfter }: Reply): Error => {
  if (as === 'retry') return new errors.AutomationRetryableError(fails, retryAfter ?? null);
  if (as === 'permanent') return new errors.AutomationPermanentError(fails);
  if (as === 'timeout') return new errors.AutomationTimeoutError(fails);
  if (as === 'paste') return new PasteSubmitError('no-submission-evidence', fails, { facts: { reason: 'no-signal', firstWindowTakesData: false, retried: true, pasteModeOff: false, settleOutput: true, firstWindowBytes: '0' } });
  return new Error(fails);
};

/** The parts of the app: each is written down when it is asked, and answers what the world says. */
export function parts(world: { replies?: Record<string, Reply[]> }, log: Log) {
  const replies = structuredClone(world.replies ?? {});
  return async (part: string, values: unknown[], signal?: AbortSignal): Promise<unknown> => {
    log([part, ...values]);
    const reply = replies[part]?.shift() ?? {};
    if (reply.after !== undefined || reply.heeds) {
      await new Promise<void>((resolve, reject) => {
        if (reply.after !== undefined) setTimeout(resolve, reply.after);
        if (reply.heeds) signal?.addEventListener('abort', () => reject(new DOMException('This operation was aborted', 'AbortError')), { once: true });
      });
    }
    if (reply.fails !== undefined) throw failure(reply);
    return reply.value;
  };
}

export function database(sql: string[] = [], hasColumns = true) {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  if (!hasColumns) db.pragma('foreign_keys = OFF');
  db.exec(TASK);
  for (const statement of sql) db.exec(statement);
  return db;
}

export const reports = (log: Log, reporter: object, ...said: unknown[]) => {
  Object.assign(reporter, {
    report: (error: Error, details: { tags: unknown; detailTags?: unknown }) => { log(['report', ...said, error.name, error.message, details.tags, details.detailTags ?? {}]); return true; },
  });
};

export const mapOf = <Item>(members: Record<string, Item> | undefined) => (members ? new Map(Object.entries(members)) : undefined);

function app(world: World, log: Log): Methods {
  const ask = parts(world, log);
  const db = database(world.sql);
  const runs = new AutomationRunRepository(db);
  parkedRevisions.clear();
  reports(log, automationRunReporter, 'automation_runner');
  reports(log, sentMessageRunReporter, 'sent_message_run');
  const registry = new AutomationRegistry();
  for (const adapter of automationRegistry.list()) {
    if (world.only && !world.only.includes(adapter.id)) continue;
    registry.register(world.real?.includes(adapter.id) ? adapter : {
      ...adapter,
      execute: async (config, context) => ({ detail: String(await ask(`execute ${adapter.id}`, [config, context.runId, context.automationName], context.signal) ?? 'Done') }),
    });
  }
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const request = new Request(url, init);
    const answer = await ask('fetch', [request.method, url, Object.fromEntries(request.headers), init.body === undefined ? null : await request.text()], init.signal ?? undefined) as { status: number; retryAfter?: string } | undefined;
    return new Response(null, { status: answer?.status ?? 200, headers: answer?.retryAfter === undefined ? {} : { 'retry-after': answer.retryAfter } });
  }) as typeof fetch;

  // A script runs in a made-up host.
  let child: EventEmitter & { pid?: number; exitCode: number | null; signalCode: string | null } | null = null;
  setOffMainCliSpawner(((command: string, args: string[], options: { cwd?: string; env: Record<string, string>; stdio?: string; detached?: boolean; outlivesApp?: boolean; userCommand?: boolean; windowsVerbatimArguments?: boolean }) => {
    const env = Object.fromEntries(Object.entries(options.env).filter(([name]) => name.startsWith('KANGENTIC_') && name !== 'KANGENTIC_TASK_ID'));
    log(['script', command, args, { cwd: options.cwd, env, stdio: options.stdio, detached: options.detached, outlivesApp: options.outlivesApp, userCommand: options.userCommand, verbatim: options.windowsVerbatimArguments }]);
    const stream = () => Object.assign(new EventEmitter(), { resume: () => undefined });
    child = Object.assign(new EventEmitter(), {
      pid: 4242, exitCode: null, signalCode: null, stdout: stream(), stderr: stream(), stdin: stream(), kill: () => true, stopTree: (mode: string) => { log(['stop', mode]); },
    });
    return child;
  }) as never);
  process.kill = ((pid: number, signal: string) => { log(['signal', pid, signal]); return true; }) as typeof process.kill;

  const groups: AbortController[] = [];
  const run = (group: Group) => {
    const controller = new AbortController();
    groups.push(controller);
    const has = (part: string) => group.has.includes(part);
    const options: RunAutomationsOptions = {
      automations: group.automations,
      column: group.column,
      runs,
      signal: controller.signal,
      registry,
      startAgent: has('start') ? (prompt) => ask('start', [prompt ?? null]) as Promise<never> : undefined,
      groupBudgetMs: group.budget,
      alreadyDelivered: mapOf(group.delivered),
      suppressAgentMessages: group.suppress,
      agentPaused: group.paused,
      agentEndingReason: group.ending,
      conditionAnswers: mapOf(group.answers),
      checkConditions: has('check') ? async (rows, limits) => {
        const checked = await ask('check', [rows.map((asked) => [asked.id, asked.condition]), limits.timeoutMs], limits.signal) as { ok: true; answers: Record<string, never> } | { ok: false; reason: string };
        return checked.ok ? { ok: true, answers: mapOf(checked.answers)! } : checked;
      } : undefined,
      joinCondition: group.join ? { row: group.join, onAnswer: (answer) => log(['joined', answer]) } : undefined,
      conditionUnavailableReason: group.unavailable,
      conditionUnavailableCallId: group.unavailableCall,
      agentReply: group.reply,
      userMessage: group.user,
      reportsUserMessages: group.reportsUserMessages,
      holdMoves: group.hold,
      releaseHeldMoves: group.release ? new Set(group.release) : undefined,
      context: {
        task: group.task,
        column: group.column,
        fromColumn: has('columns') ? column('from', 1, { name: 'From' }) : null,
        toColumn: has('columns') ? column('to', 2, { name: 'To' }) : null,
        trigger: group.trigger,
        cwd: '/repo',
        runOnHost: has('host') ? ((hostRun: unknown) => ask('host', [hostRun], undefined)) as never : null,
        projectId: 'project',
        projectPath: '/repo',
        projectName: has('columns') ? 'Project' : null,
        templateVars: group.variables,
        sessionHost: { getShell: async () => String(await ask('shell', []) ?? '/bin/bash') },
        deliverToAgent: async (message, mode, signal, runId) => await ask('deliver', [message, mode, runId], signal) as string | undefined,
        showNotification: (input) => { log(['notify', input]); if (world.replies?.notify?.[0]?.fails) throw new Error(world.replies.notify[0].fails); },
        ...(has('legacy') ? { legacySpawnAgent: async (config: AutomationConfig) => { await ask('legacy', [config]); } } : {}),
        ...(has('move') ? { moveTask: async (input: object) => ({ columnName: String(await ask('move', [input])) }) } : {}),
        ...(has('progress') ? { onProgress: (phase: string) => log(['progress', phase]) } : {}),
      },
    };
    return runAutomations(options);
  };
  return {
    run,
    abort: (index: number, reason?: string) => { if (reason === undefined) groups[index].abort(); else groups[index].abort(reason); },
    revise: (runId: string, report: never) => reviseSentRun(runs, runId, report),
    'apply-parked': (runId: string) => applyParkedRevision(runs, runId),
    heard: (runId: string | null, report: never, readFails: boolean) => {
      const read = () => { if (readFails) throw new Error('no database'); return runs; };
      revisingSentRun(read, runId ?? undefined, (said) => log(['heard', said.outcome]))(report);
    },
    sql: (statement: string) => { db.exec(statement); },
    rows: () => db.prepare('SELECT id, automation_id, automation_name, type, trigger, status, detail, attempts, condition_met, condition_reason, final_line_met, final_line_reason, background_call_id FROM automation_runs ORDER BY rowid').all(),
    emit: (event: string, ...values: unknown[]) => {
      if (event === 'error') child!.emit('error', new Error(String(values[0])));
      else if (event === 'gone') child!.pid = undefined;
      else if (event === 'exit') {
        [child!.exitCode, child!.signalCode] = values as [number | null, string | null];
        child!.emit(event, ...values);
      }
      else child!.emit(event, ...values);
    },
    end: () => setOffMainCliSpawner(null),
  };
}

const agentless = task('task', { swimlane_id: RAN });
const working = task('task', { swimlane_id: RAN, session_id: 'session' });
const review = column(RAN, 5, { name: 'Code Review' });
const VARIABLES = { title: 'Fix "it" & \'that\' $(x)', toColumn: 'Executing', agentReply: 'All *good*', prNumber: '', 'odd name-9X': 'v' };

/** A group of these rows on a task whose agent runs. */
const group = (automations: ColumnAutomation[], changes: Partial<Group> = {}): Group =>
  ({ automations, task: working, column: review, trigger: 'enter', has: ['progress'], variables: VARIABLES, ...changes });
const one = (type: AutomationType, config: AutomationConfig = {}, changes: Partial<ColumnAutomation> = {}) => row({ id: type, name: `Row ${type}`, type, config, swimlane_id: RAN, ...changes });
const message = (id: string, changes: Partial<ColumnAutomation> = {}) => one('send_message', { message: `Say ${id} on {{title}}` }, { id, name: `Row ${id}`, ...changes });
const hook = (id: string, changes: Partial<ColumnAutomation> = {}) => one('webhook', { url: 'https://example.com/{{title}}' }, { id, name: `Row ${id}`, ...changes });
const notice = (id: string, changes: Partial<ColumnAutomation> = {}) => one('notify', { title: '{{title}}' }, { id, name: `Row ${id}`, ...changes });
const mover = (changes: Partial<ColumnAutomation> = {}) => one('move_to_column', { targetColumn: 'Testing' }, { trigger: 'turn_end', ...changes });
const turn = { trigger: 'turn_end' as const };
const met = { met: true, reason: 'It holds', callId: 'call' };
const missed = { met: false, reason: 'It does not', callId: 'call' };

const ran = (world: World, given: Group, ...calls: Call[]): [World, Call[]] => [world, [['run', given], ...calls, ['rows']]];

const runs: Array<[World, Call[]]> = [
  // Nothing to run, and rows for another task.
  [{}, [['run', group([])], ['run', group([hook('a', { filter: { priorities: { with: [2], without: [] }, labels: { with: [], without: [] } } })], { join: row({ id: 'j', condition: 'x' }) })], ['rows']]],
  // One row that fails does not stop the next.
  ran({ replies: { 'execute webhook': [{ fails: 'It broke' }], 'execute notify': [{ value: 'Shown' }] } }, group([hook('a'), notice('b'), one('run_script', { script: 'x {{title}}' })])),
  // The time a row may take, whether or not it stops when it is told to.
  ran({ replies: { 'execute webhook': [{ heeds: true }], 'execute run_script': [{ after: 700_000, value: 'late' }] } }, group([hook('a'), one('run_script')]), ['tick', 29_999], ['tick', 1], ['tick', 600_000], ['tick', 100_000]),
  // A failure is shown in plain words, and reported as it is.
  ran({ replies: { 'execute send_message': [{ fails: 'paste-engine: no signal', as: 'paste' }] } }, group([message('a')])),
  // An exit has a limit for all of its rows.
  ran({ replies: { 'execute run_script': [{ heeds: true }] } }, group([one('run_script', {}, { trigger: 'exit' }), hook('b', { trigger: 'exit' })], { trigger: 'exit' }), ['tick', 60_000]),
  ran({ replies: { 'execute run_script': [{ after: 61_000 }] } }, group([one('run_script', {}, { trigger: 'exit' }), hook('b', { trigger: 'exit' })], { trigger: 'exit' }), ['tick', 61_000]),
  ran({ replies: { 'execute notify': [{ after: 5_000 }] } }, group([notice('a'), hook('b')], { budget: 1_500 }), ['tick', 1_500], ['tick', 5_000]),
  ran({}, group([hook('b')], { budget: 0 })),
  // Another try, and how long until then.
  ran({ replies: { 'execute webhook': [{ fails: 'busy', as: 'retry' }, { fails: 'busy', as: 'retry', retryAfter: 2 }, { value: 'HTTP 200' }] } }, group([hook('a')]), ['tick', 499], ['tick', 1], ['tick', 1_999], ['tick', 1]),
  ran({ replies: { 'execute webhook': [{ fails: 'busy', as: 'retry' }, { fails: 'busy', as: 'retry' }, { fails: 'still busy', as: 'retry' }, { value: 'never' }] } }, group([hook('a')]), ['tick', 500], ['tick', 999], ['tick', 1]),
  ran({ replies: { 'execute webhook': [{ fails: 'busy', as: 'retry', retryAfter: 90 }] } }, group([hook('a')]), ['tick', 29_999], ['tick', 1]),
  ran({ replies: { 'execute webhook': [{ fails: 'busy', as: 'retry', retryAfter: 0 }] } }, group([hook('a')]), ['tick', 1]),
  ran({ replies: { 'execute webhook': [{ fails: 'No', as: 'permanent' }] } }, group([hook('a')])),
  ran({ replies: { 'execute webhook': [{ fails: 'Slow', as: 'timeout' }] } }, group([hook('a')])),
  ran({ replies: { 'execute notify': [{ fails: 'busy', as: 'retry' }] } }, group([notice('a')])),
  ran({ replies: { 'execute webhook': [{ after: 900, fails: 'busy', as: 'retry' }] } }, group([hook('a')], { budget: 1_000 }), ['tick', 900], ['tick', 500]),
  // The start of the agent.
  ran({ replies: { start: [{ after: 100 }] } }, group([hook('a'), message('b'), message('c')], { task: agentless, has: ['start'] }), ['tick', 100]),
  ran({}, group([message('a')], { has: ['start'] })),
  ran({}, group([message('a'), hook('b')], { task: agentless })),
  ran({ replies: { start: [{ fails: 'No CLI' }] } }, group([message('a'), message('b'), hook('c')], { task: agentless, has: ['start'] })),
  ran({ replies: { start: [{ value: { withholdMessages: 'It waits for you.' } }] } }, group([message('a'), message('b'), hook('c')], { task: agentless, has: ['start'] })),
  ran({ replies: { start: [{ value: { withholdMessages: '' } }] } }, group([message('a')], { task: agentless, has: ['start'] })),
  ran({}, group([one('send_message', { message: 'Later', mode: 'deferred' })], { task: agentless, has: ['start'] })),
  ran({}, group([one('send_message', { message: '  ', mode: 'deferred' })], { task: agentless, has: ['start'] })),
  // What a column cannot run, and a type that is not there.
  ran({}, group([message('a'), mover({ trigger: 'enter' }), hook('c')], { column: column(RAN, 0, { name: 'To Do', role: 'todo', auto_spawn: false }) })),
  ran({ only: ['webhook'] }, group([notice('a', { condition: 'x' }), hook('b')], { has: ['check'] })),
  ran({}, group([message('a', { type: 'later' as AutomationType, condition: 'x' })], { has: ['check'] })),
  // Rows that may not message the agent.
  ran({}, group([message('a'), hook('b')], { suppress: true, paused: true, ending: 'It ends.' })),
  ran({}, group([message('a', { condition: 'x' }), hook('b')], { paused: true, ending: 'It ends.', has: ['check'], join: row({ id: 'j', condition: 'y' }) })),
  ran({}, group([message('a', { condition: 'x' }), hook('b')], { ending: 'It ends.', has: ['check'], join: row({ id: 'j', condition: 'y' }) })),
  // Rows whose message went along with the move.
  ran({}, group([message('a'), message('b'), hook('c')], { task: agentless, delivered: { b: 'run-b', a: 'run-a' }, paused: true })),
  // Conditions, asked about with one call.
  ran({ replies: { check: [{ value: { ok: true, answers: { a: met, b: missed, c: { met: false, reason: null }, j: met } } }] } }, group([hook('a', { condition: 'x' }), hook('b', { condition: 'y' }), notice('c', { condition: 'z' }), notice('d', { condition: 'w' }), hook('e')], { has: ['check'], join: row({ id: 'j', condition: 'y' }) })),
  ran({ replies: { check: [{ value: { ok: false, reason: 'Nobody answered.', callId: 'call-9' } }] } }, group([hook('a', { condition: 'x' }), hook('b', { condition: 'y' }), hook('c')], { has: ['check'], answers: { b: met }, join: row({ id: 'j', condition: 'y' }) })),
  ran({ replies: { check: [{ value: { ok: false, reason: 'Nobody answered.' } }] } }, group([hook('a', { condition: 'x' })], { has: ['check'], unavailable: 'Old', unavailableCall: 'old-call' })),
  ran({}, group([hook('a', { condition: 'x' }), hook('b')], { unavailable: 'Not now.', unavailableCall: 'call-3', join: row({ id: 'j', condition: 'y' }) })),
  ran({}, group([hook('a', { condition: 'x' })], { answers: {} })),
  ran({ replies: { check: [{ value: { ok: true, answers: {} } }] } }, group([hook('a')], { has: ['check'], join: row({ id: 'j', condition: 'y' }) })),
  ran({ replies: { check: [{ value: { ok: true, answers: { a: met } } }] } }, group([hook('a', { condition: 'x' })], { has: ['check'], budget: 900 })),
  ran({ replies: { check: [{ value: { ok: true, answers: { a: met } } }] } }, group([hook('a', { condition: 'x' })], { has: ['check'], budget: 90_000 })),
  ran({ replies: { check: [{ fails: 'It fell over' }] } }, group([hook('a', { condition: 'x' })], { has: ['check'] })),
  ran({ replies: { check: [{ after: 50, value: { ok: true, answers: { a: met } } }] } }, group([hook('a', { condition: 'x' })], { has: ['check'] }), ['abort', 0, 'moved'], ['tick', 50]),
  // How often a row runs.
  [{}, [['run', group([hook('a', { max_runs: 1, condition: 'x' })], { answers: { a: met } })], ['run', group([hook('a', { max_runs: 1, condition: 'x' })], { has: ['check'] })], ['run', group([message('a', { max_runs: 1 })], { task: agentless, has: ['start'] })], ['rows']]],
  // A text match.
  ran({}, group([hook('a', { ...turn, final_line: 'Verdict: Ready' })], turn)),
  ran({}, group([hook('a', { ...turn, final_line: 'Verdict: Ready' }), hook('b', { ...turn, final_line: '{{agentReply}}\n{{title}}' })], { ...turn, reply: 'Done.\nVerdict: Ready' })),
  ran({}, group([hook('a', { ...turn, final_line: 'Verdict: Ready' })], { ...turn, reply: null })),
  ran({}, group([hook('a', { ...turn, final_line: 'ship it', text_match_source: 'user' }), hook('b', { ...turn, final_line: 'no', text_match_source: 'user', condition: 'x' })], { ...turn, reply: null, user: { readable: true, messages: ['Please ship it'], carriedAcrossRestart: false, interruptedAfter: null } as UserMessageRead, answers: { b: met } })),
  ran({}, group([hook('a', { ...turn, final_line: 'ship it', text_match_source: 'user' })], { ...turn, reply: 'x', reportsUserMessages: false })),
  ran({}, group([hook('a', { ...turn, final_line: 'ship it', text_match_source: 'user' })], { ...turn, reply: 'x' })),
  // A move ends the group, and can be held back and let go.
  ran({}, group([mover({ condition: 'x' }), hook('b', turn)], { ...turn, answers: { move_to_column: met } })),
  ran({}, group([hook('b', turn), mover({ condition: 'x', final_line: 'ok' }), hook('c', turn)], { ...turn, reply: 'ok', answers: { move_to_column: met }, hold: 'It is held.' })),
  ran({ replies: { check: [{ value: { ok: true, answers: { move_to_column: missed } } }] } }, group([mover({ condition: 'x', final_line: 'ok' })], { ...turn, release: ['move_to_column'], has: ['check'] })),
  ran({ replies: { 'execute move_to_column': [{ fails: 'No column' }] } }, group([mover(), hook('b', turn)], { ...turn, hold: '' })),
  // A move that is superseded.
  ran({ replies: { 'execute webhook': [{ heeds: true }] } }, group([hook('a'), hook('b')]), ['abort', 0]),
  ran({ replies: { 'execute webhook': [{ after: 10, value: 'late' }] } }, group([hook('a'), hook('b')]), ['abort', 0, 'superseded by a newer move'], ['tick', 10]),
  ran({ replies: { 'execute webhook': [{ after: 10, fails: 'It broke' }] } }, group([hook('a')]), ['abort', 0], ['tick', 10]),
  ran({ replies: { 'execute webhook': [{ fails: 'busy', as: 'retry' }] } }, group([hook('a')]), ['tick', 100], ['abort', 0]),
  ran({ replies: { 'execute webhook': [{ fails: 'busy', as: 'retry' }] } }, group([hook('a')]), ['tick', 100], ['abort', 0, 'superseded by a newer move']),
  // A move that was let go counts no more runs of its row.
  [{}, [['run', group([mover({ max_runs: 1 })], turn)], ['run', group([mover({ max_runs: 1 })], turn)], ['run', group([mover({ max_runs: 1 })], { ...turn, release: ['move_to_column'] })], ['rows']]],
  // Whole seconds of what was left.
  ran({ replies: { 'execute run_script': [{ after: 1_500 }, { heeds: true }] } }, group([one('run_script', {}, { trigger: 'exit' }), one('run_script', {}, { id: 'second', trigger: 'exit' })], { trigger: 'exit' }), ['tick', 1_500], ['tick', 58_500]),
  // A reason that is empty.
  ran({}, group([hook('a', { condition: 'x' }), message('b')], { answers: { a: { met: false, reason: '', callId: 'call' } }, ending: '' })),
  ran({}, group([hook('a', { condition: 'x' })], { unavailable: '' })),
  // The database refuses to write down that a run failed, or was cut off.
  ran({ replies: { 'execute webhook': [{ fails: 'It broke' }] }, sql: ["CREATE TRIGGER no BEFORE UPDATE ON automation_runs WHEN NEW.status = 'failed' BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, group([hook('a'), hook('b')])),
  ran({ replies: { 'execute webhook': [{ heeds: true }] }, sql: ["CREATE TRIGGER no BEFORE UPDATE ON automation_runs WHEN NEW.status = 'interrupted' BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, group([hook('a'), hook('b')]), ['abort', 0]),
  // The database refuses: a run that cannot be written down as a success has failed.
  ran({ sql: ["CREATE TRIGGER no BEFORE UPDATE ON automation_runs WHEN NEW.status = 'succeeded' BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, group([hook('a')])),
  ran({ sql: ["CREATE TRIGGER no BEFORE INSERT ON automation_runs BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, group([hook('a')])),
];

const report = (outcome: string, changes: object = {}) => ({ sessionId: 'session', outcome, ...changes });
const FIRST = '00000000-0000-4000-8000-0000000000';
const revisions: Array<[World, Call[]]> = [
  [{}, [
    ['run', group([message('a')])], ['revise', `${FIRST}08`, report('confirmed')], ['revise', `${FIRST}08`, report('failed', { reason: 'It hung' })], ['revise', `${FIRST}08`, report('aborted')], ['rows'],
    ['heard', 'later', report('cancelled', { textReachedAgent: false }), false], ['run', group([message('b')], { delivered: { b: 'later' } })], ['rows'],
    ['heard', null, report('failed'), false], ['heard', 'x', report('failed'), true], ['heard', 'x', report('unconfirmed'), true], ['apply-parked', 'x'], ['apply-parked', 'later'],
  ]],
  // The outcome comes back while the row still runs.
  [{ replies: { 'execute send_message': [{ after: 10 }] } }, [['run', group([message('a')])], ['revise', `${FIRST}08`, report('failed')], ['tick', 10], ['rows']]],
  [{ sql: ["CREATE TRIGGER no BEFORE UPDATE ON automation_runs WHEN NEW.status = 'interrupted' BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, [
    ['run', group([message('a')])], ['revise', `${FIRST}08`, report('aborted')], ['revise', 'later', report('aborted')], ['run', group([message('b')], { delivered: { b: 'later' } })], ['rows'],
  ]],
  // Only the last fifty are kept.
  [{}, [
    ...Array.from({ length: 51 }, (_, index): Call => ['revise', `run-${index}`, report('failed', { reason: `Reason ${index}` })]), ['revise', 'run-1', report('failed', { reason: 'Again' })], ['revise', 'run-51', report('failed')],
    ['run', group(['run-0', 'run-1', 'run-2', 'run-3', 'run-51'].map((id) => message(id)), { delivered: Object.fromEntries([0, 1, 2, 3, 51].map((index) => [`run-${index}`, `run-${index}`])) })], ['rows'],
  ]],
];

const single = (real: AutomationType, config: AutomationConfig, given: Partial<Group> = {}, replies: World['replies'] = {}, ...calls: Call[]) => ran({ real: [real], replies }, group([one(real, config)], given), ...calls);
const turnEnd = (config: AutomationConfig, given: Partial<Group> = {}, replies: World['replies'] = {}) => ran({ real: ['move_to_column'], replies }, group([mover({ config })], { ...turn, ...given }));
const url = 'https://example.com/hook?q={{title}}';
const answers = (...replies: Array<{ status: number; retryAfter?: string }>) => ({ fetch: replies.map((value) => ({ value })) });
const adapters: Array<[World, Call[]]> = [
  single('send_message', {}),
  single('send_message', { message: ' Go {{title}} ' }),
  single('send_message', { message: 'Go', mode: 'deferred', command: 'Old' }, {}, { deliver: [{ value: 'Held for later.' }] }),
  single('send_message', { command: 'Old {{title}}' }, {}, { deliver: [{ value: '' }] }),
  single('send_message', { message: '', command: 'Old' }),
  single('send_message', { message: 'Go' }, {}, { deliver: [{ fails: 'It is gone' }] }),
  ran({ real: ['send_message'] }, group([message('a', turn)], turn)),
  ran({ real: ['send_message'] }, group([message('a')], { task: agentless, has: ['start'] })),
  single('notify', {}), single('notify', { title: ' {{title}} ', body: ' {{prNumber}} ' }), single('notify', { title: '', body: 'Look' }), single('notify', { title: 'T' }, {}, { notify: [{ fails: 'No desktop' }] }),
  turnEnd({ targetColumn: 'Testing', message: 'Look at {{title}}' }, { has: ['move'] }, { move: [{ value: 'Testing' }] }),
  turnEnd({ targetColumn: '  ', message: ' ' }, { has: ['move'] }, { move: [{ value: 'Next' }] }),
  turnEnd({}, { has: ['move'] }, { move: [{ fails: 'There is no next column.' }] }),
  turnEnd({ targetColumn: 'Testing' }),
  single('spawn_agent', { promptTemplate: 'Do {{title}}', agent: 'claude', nonInteractive: true }, { has: ['legacy'] }), single('spawn_agent', {}), single('spawn_agent', {}, { has: ['legacy'] }, { legacy: [{ fails: 'No CLI' }] }),
  single('webhook', {}), single('webhook', { url: '  ' }),
  single('webhook', { url }, { has: ['columns'] }), single('webhook', { url, method: 'GET', body: 'left out' }), single('webhook', { url, method: 'PUT', body: ' {"t": "{{title}}"} ' }),
  single('webhook', { url, headers: { 'Content-Type': 'text/plain', 'content-type': 'text/html', 'X-Own': ' {{title}} ', 'idempotency-key': 'mine' } }),
  single('webhook', { url, headers: { 'bad name': 'x' } }, {}, {}, ['tick', 500], ['tick', 1_000]), single('webhook', { url, headers: { ok: 'a\u{1f680}' } }, {}, {}, ['tick', 500], ['tick', 1_000]),
  single('webhook', { url, headers: { ok: 'a\nb' } }, {}, {}, ['tick', 500], ['tick', 1_000]),
  single('webhook', { url: 'not a url' }, {}, {}, ['tick', 500], ['tick', 1_000]), single('webhook', { url: 'https://me:secret@example.com/' }, {}, {}, ['tick', 500], ['tick', 1_000]),
  single('webhook', { url, method: 'HEAD' as 'GET' }, {}, {}, ['tick', 500], ['tick', 1_000]), single('webhook', { url, method: 'patch' as 'GET' }), single('webhook', { url, method: 'delete' as 'GET' }),
  single('webhook', { url, method: 'a b' as 'GET' }, {}, {}, ['tick', 500], ['tick', 1_000]), single('webhook', { url, method: 'trace' as 'GET' }, {}, {}, ['tick', 500], ['tick', 1_000]),
  single('webhook', { url }, {}, answers({ status: 503, retryAfter: '3' }, { status: 429, retryAfter: 'Wed, 23 Dec 2026 10:00:00 GMT' }, { status: 408 }), ['tick', 3_000], ['tick', 1_000]),
  single('webhook', { url }, {}, answers({ status: 500, retryAfter: '-1' }, { status: 599, retryAfter: ' 1.5e0 ' }, { status: 204 }), ['tick', 500], ['tick', 1_500]),
  single('webhook', { url }, {}, answers({ status: 404 })), single('webhook', { url }, {}, answers({ status: 302 })),
  single('webhook', { url }, {}, { fetch: [{ fails: 'fetch failed' }] }, ['tick', 500]),
  single('webhook', { url }, {}, { fetch: [{ heeds: true }] }, ['tick', 30_000]), single('webhook', { url }, {}, { fetch: [{ heeds: true }] }, ['abort', 0]),
  single('webhook', { url }, { task: { ...working, labels: ['ui', 'a "b"'], branch_name: 'fix/it', pr_url: 'https://example.com/pull/7', pr_number: 7, pr_state: 'open', external_url: 'https://example.com/issues/3' } }),
  single('webhook', { url }, {}, answers({ status: 299 })), single('webhook', { url }, {}, answers({ status: 300 })),
  single('webhook', { url: 'https://me@example.com/' }, {}, {}, ['tick', 500], ['tick', 1_000]), single('webhook', { url, method: 'get' as 'GET' }, {}, {}, ['tick', 500], ['tick', 1_000]),
  single('webhook', { url, headers: { 'X-\u0100': 'x' } }, {}, {}, ['tick', 500], ['tick', 1_000]), single('webhook', { url, method: 'P\u0100' as 'GET' }, {}, {}, ['tick', 500], ['tick', 1_000]),
  single('webhook', { url, headers: { ok: 'caf\u00e9' } }),
];

const script = (config: AutomationConfig, given: Partial<Group> = {}, replies: World['replies'] = {}, ...calls: Call[]) => ran({ real: ['run_script'], replies }, group([one('run_script', config)], given), ...calls);
const HOST: Partial<Group> = { has: ['host'] };
const onHost = (value: object): World['replies'] => ({ host: [{ value: { code: 0, timedOut: false, omittedVariables: [], ...value } }] });
const scripts: Array<[World, Call[]]> = [
  script({}), script({ script: ' \n' }),
  script({ script: ' npm test {{title}} ' }, {}, {}, ['emit', 'exit', 0, null], ['emit', 'close', 0, null]),
  script({ script: 'x' }, {}, {}, ['emit', 'close', 3, null]), script({ script: 'x' }, {}, {}, ['emit', 'close', null, 'SIGKILL']), script({ script: 'x' }, {}, {}, ['emit', 'close', null, null]),
  script({ script: 'x' }, {}, {}, ['emit', 'error', 'The host stopped'], ['emit', 'close', null, 'SIGKILL']),
  script({ script: 'x' }, {}, {}, ['emit', 'gone'], ['emit', 'error', 'spawn no-such-shell ENOENT'], ['emit', 'close', null, null]),
  script({ script: 'x', timeoutMinutes: 1 }, {}, {}, ['tick', 59_999], ['tick', 1], ['emit', 'close', null, 'SIGKILL']),
  script({ script: 'x', timeoutMinutes: 0.4 }, {}, {}, ['tick', 24_000]), script({ script: 'x', timeoutMinutes: -1 }, {}, {}, ['tick', 600_000]), script({ script: 'x', timeoutMinutes: 500 }, {}, {}, ['tick', 600_000]),
  script({ script: 'x' }, {}, {}, ['abort', 0, 'moved'], ['emit', 'close', null, 'SIGKILL']), script({ script: 'x' }, {}, {}, ['emit', 'close', 0, null], ['abort', 0]),
  script({ script: 'x' }, {}, { shell: [{ after: 10 }] }, ['abort', 0], ['tick', 10]), script({ script: 'x' }, {}, { shell: [{ fails: 'No shell' }] }),
  script({ script: ' x {{title}}', timeoutMinutes: 2 }, HOST, onHost({})), script({ script: 'x' }, HOST, onHost({ omittedVariables: ['KANGENTIC_A', 'KANGENTIC_B'] })),
  script({ script: 'x' }, HOST, onHost({ code: 7 })), script({ script: 'x' }, HOST, onHost({ code: null })), script({ script: 'x', timeoutMinutes: 2 }, HOST, onHost({ code: null, timedOut: true })),
  script({ script: 'x' }, HOST, onHost({ error: 'No connection' })), script({ script: 'x' }, HOST, { host: [{ fails: 'The link broke' }] }),
  script({ script: 'x' }, HOST, { host: [{ after: 100, value: { code: 0, timedOut: false, omittedVariables: [] } }] }, ['tick', 50], ['abort', 0], ['tick', 50]),
  // The host fails once the script was told to stop, or has ended.
  script({ script: 'x', timeoutMinutes: 1 }, {}, {}, ['tick', 60_000], ['emit', 'error', 'The host stopped']), script({ script: 'x' }, {}, {}, ['abort', 0], ['emit', 'error', 'The host stopped']),
  script({ script: 'x' }, {}, {}, ['abort', 0], ['emit', 'exit', null, 'SIGKILL'], ['emit', 'error', 'The host stopped']), script({ script: 'x' }, {}, {}, ['emit', 'exit', 0, null], ['emit', 'error', 'The host stopped']),
  // Two hours at the most.
  script({ script: 'x', timeoutMinutes: 500 }, {}, {}, ['tick', 7_199_999], ['tick', 1]),
];
const inShell = (shell: string) => script({ script: ' echo "%PATH%" & npm test {{title}} ' }, {}, { shell: [{ value: shell }] }, ['emit', 'close', 0, null]);
const onWindows = ['C:\\Windows\\System32\\cmd.exe', 'powershell.exe', 'C:\\Program Files\\PowerShell\\7\\pwsh.exe', 'C:\\Program Files\\Git\\bin\\bash.exe', 'wsl.exe -d Ubuntu'].map(inShell);

/** The gate of a column's first message, and the group's check that may carry its Condition. */
function gateApp(world: { column: Swimlane; skip?: boolean; replies?: World['replies'] }, log: Log): Methods {
  const ask = parts(world, log);
  const controller = new AbortController();
  const gate = createFirstMessageGate({
    lane: world.column,
    task: { id: 'task-0123', priority: 2, labels: ['ui'] },
    skip: world.skip ?? false,
    signal: controller.signal,
    checkAlone: async (rows, limits) => {
      const checked = await ask('check', [rows, limits.timeoutMs], limits.signal) as { ok: boolean; answers: Record<string, never> };
      return checked.ok ? { ok: true, answers: mapOf(checked.answers)! } : checked as never;
    },
  });
  return { join: () => gate.joinCondition?.row, answer: (answer: never) => gate.joinCondition?.onAnswer(answer), resolve: () => gate.resolve(), abort: () => controller.abort() };
}
const lines = (priority: number) => ({ priorities: { with: [priority], without: [] }, labels: { with: [], without: [] } });
const greeting = (changes: Partial<Swimlane> = {}) => column('lane', 1, { first_message: 'Begin {{title}}', ...changes });
const alone = (value: unknown): World['replies'] => ({ check: [{ value }] });
const asksFirst = greeting({ first_message_condition: 'It is small' });
const own = 'first-message:lane';
const gates: Array<[Parameters<typeof gateApp>[0], Call[]]> = [
  [{ column: greeting() }, [['join'], ['resolve']]],
  [{ column: column('lane', 1) }, [['resolve']]],
  [{ column: greeting(), skip: true }, [['resolve']]],
  [{ column: greeting({ first_message_enabled: false, first_message_condition: 'x' }) }, [['join'], ['resolve']]],
  [{ column: greeting({ first_message_filter: lines(1), first_message_condition: 'x' }) }, [['join'], ['resolve']]],
  [{ column: greeting({ first_message_filter: lines(2) }) }, [['join'], ['resolve']]],
  [{ column: asksFirst }, [['join'], ['answer', { met: true, reason: null }], ['resolve'], ['resolve']]],
  [{ column: asksFirst }, [['answer', { met: false, reason: null }], ['resolve']]],
  [{ column: asksFirst }, [['answer', null], ['resolve']]],
  [{ column: asksFirst, replies: { check: [{ after: 10, value: { ok: true, answers: { [own]: { met: true, reason: 'yes' } } } }] } }, [['resolve'], ['resolve'], ['tick', 10], ['answer', null], ['resolve']]],
  [{ column: asksFirst, replies: alone({ ok: true, answers: { [own]: { met: false, reason: 'no' } } }) }, [['resolve']]],
  [{ column: asksFirst, replies: alone({ ok: true, answers: {} }) }, [['resolve']]],
  [{ column: asksFirst, replies: alone({ ok: false, reason: 'No agent' }) }, [['resolve']]],
  [{ column: asksFirst, replies: { check: [{ fails: 'It fell over' }] } }, [['resolve'], ['resolve']]],
  // The move is superseded while the check runs, and before it.
  [{ column: asksFirst, replies: { check: [{ heeds: true }] } }, [['resolve'], ['abort'], ['resolve']]],
  [{ column: asksFirst, replies: { check: [{ after: 10, value: { ok: true, answers: { [own]: { met: true, reason: 'yes' } } } }] } }, [['resolve'], ['abort'], ['tick', 10]]],
];

/** What the board marks a task with. */
const mark = (sql: string[], projectId: string) => {
  const db = database(sql);
  projectDbs.clear();
  projectDbs.set('project', db);
  const marks: unknown[] = [];
  refreshStoppedMark({ sessionManager: { setTaskStopped: (...values: unknown[]) => marks.push(values) } } as never, projectId, 'task');
  projectDbs.clear();
  return marks;
};
const at = (minute: number) => `2026-12-23T09:0${minute}:00.000Z`;
const entered = (minute: number) => `INSERT INTO task_moves (id, task_id, from_swimlane_id, to_swimlane_id, origin, at) VALUES ('m${minute}', 'task', NULL, '${RAN}', 'user', '${at(minute)}')`;
const recorded = (write: (runs: AutomationRunRepository) => void) => {
  // This runs before ids count from 1, so the columns of this database have other ids.
  const db = database([], false);
  write(new AutomationRunRepository(db));
  return (db.prepare('SELECT * FROM automation_runs').all() as Array<Record<string, string | number | null>>).map((run) => {
    const values = Object.values({ ...run, id: 'run', started_at: at(5), finished_at: at(5) }).map((value) => (typeof value === 'string' ? `'${value.replaceAll("'", "''")}'` : String(value)));
    return `INSERT INTO automation_runs (${Object.keys(run).join(', ')}) VALUES (${values.join(', ')})`;
  });
};
const stop = (cause: 'spent-row' | 'reply') => recorded((runs) => runs.recordColumnStop({ taskId: 'task', swimlaneId: RAN, cause, reason: 'It stops' } as never));
const inWorkflow = "UPDATE tasks SET workflow_id = 'flow'";
const waits = recorded((runs) => runs.recordWorkflowWaiting({ taskId: 'task', swimlaneId: RAN, workflowId: 'flow', reason: 'It asks' } as never));
const stalls = recorded((runs) => runs.recordWorkflowStall({ taskId: 'task', swimlaneId: RAN, workflowId: 'flow', reason: 'It hangs', countedNudges: 3 } as never));

const notices = (steps: Array<[window: 'open' | 'closed' | 'gone', projectId: string | null, automationId: string, at: string]>) => {
  __resetAutomationFailureCooldownsForTest();
  const realNow = Date.now;
  let sent = 0;
  const answered = steps.map(([state, projectId, automationId, moment]) => {
    Date.now = () => Date.parse(moment);
    const window = state === 'gone' ? null : { isDestroyed: () => state === 'closed', webContents: { send: () => { sent += 1; } } };
    return notifyAutomationFailure({ window: window as never, projectId, failure: { automationId } as never });
  });
  Date.now = realNow;
  return [answered, sent];
};

const outcomes = [
  { kind: 'delivered' }, { kind: 'held' }, { kind: 'not-held', reason: 'It is full' }, { kind: 'superseded' }, { kind: 'sent-by-recovery' }, { kind: 'failed', reason: 'It broke' }, { kind: 'paste-failed', detail: 'It was pasted.' },
];

export default {
  runs: scenarios(app, runs),
  'run-revisions': scenarios(app, revisions),
  adapters: scenarios(app, adapters),
  scripts: { ...scenarios(app, scripts), platform: 'linux' as const },
  'scripts-on-windows': { ...scenarios(app, onWindows.map(([world, calls]): [World, Call[]] => [{ ...world, windows: true }, calls])), platform: 'win32' as const },
  'first-message-gate': scenarios(gateApp, gates),
  'sent-run-revision': {
    call: sentRunRevision,
    inputs: ['confirmed', 'unconfirmed', 'failed', 'aborted', 'cancelled'].flatMap((outcome) => [[report(outcome)], [report(outcome, { reason: 'Why', textReachedAgent: false })], [report(outcome, { reason: '' })]]) as never[],
  },
  'stopped-mark': {
    call: mark,
    inputs: [
      [[], 'project'], [[entered(1), ...stop('spent-row')], 'project'], [[entered(1), ...stop('reply')], 'project'], [stop('reply'), 'project'], [[...stop('reply'), entered(6)], 'project'],
      [[entered(1), ...stop('reply'), "UPDATE tasks SET archived_at = 't'"], 'project'], [['DELETE FROM tasks'], 'project'],
      [[entered(1), inWorkflow, ...waits], 'project'], [[entered(1), ...waits], 'project'], [[entered(1), inWorkflow, ...stalls], 'project'], [[entered(1), ...stalls], 'project'], [[entered(1), inWorkflow], 'project'],
      [[...waits, inWorkflow, entered(6)], 'project'], [['DROP TABLE automation_runs'], 'project'],
    ],
    now: '2026-12-23T09:08:07.654Z',
  },
  'failure-notices': {
    call: notices,
    inputs: [[[
      ['gone', 'a', 'x', at(0)], ['closed', 'a', 'x', at(0)], ['open', 'a', 'x', at(0)], ['open', 'a', 'x', '2026-12-23T09:00:59.999Z'], ['open', 'a', 'y', at(0)], ['open', 'b', 'x', at(0)], ['open', null, 'x', at(0)], ['open', 'a', 'x', at(1)], ['open', 'a', 'x', at(1)],
    ]]],
  },
  'move-message': { call: (name: string, outcome: never) => [moveMessagePendingDetail(name), moveMessageOutcomeDetail(name, outcome)], inputs: outcomes.map((outcome) => ['Testing', outcome]) as never[] },
  'automation-descriptions': {
    call: (type: AutomationType, config: AutomationConfig) => automationRegistry.getOrThrow(type).describe(config),
    inputs: automationRegistry.list().flatMap(({ id }) => [[id, {}], [id, { message: '{{title}}', url: '{{url}}', script: '{{x}}', title: '{{title}}', targetColumn: 'Testing', promptTemplate: 'Go' }]]) as never[],
  },
};
