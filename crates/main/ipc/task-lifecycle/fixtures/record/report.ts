// The report of a finished task, over rows in its project's database. Most lists have rows that chance made.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import * as report from '../../../../../../src/main/ipc/helpers/task-report';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { CODE_REVIEW, DONE, EXECUTING, PLANNING, row, session, task, TESTS, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { closeDatabase, contextOf, Fake, openDatabases, type World } from './world';

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const context = contextOf(fake, {}, {
    configManager: { load: () => { fake.ask('global-config'); return { agent: { cliPaths: {} }, knowledgeGraph: fake.quiet('knowledge-graph') ?? undefined }; } },
  });
  const targets = (name: string) => fake.quiet('known-targets', name) as unknown[] | undefined;
  Object.assign(agentRegistry, {
    list: () => fake.quiet('agent-names') ?? [],
    get: (name: string) => ({ remoteExecution: name === 'local' ? undefined : { knownTargets: () => targets(name) ?? [] } }),
  });
  Object.assign(retrievalClient, {
    call: async (method: string, params: unknown, options?: { timeoutMs?: number }) => {
      const answer = await fake.later('index', method, params, options?.timeoutMs ?? null);
      return method === 'task.knowledge' ? new Map(Object.entries(answer as object)) : answer;
    },
  });
  return {
    end: () => {
      for (const name of ['list', 'get']) Reflect.deleteProperty(agentRegistry, name);
      Reflect.deleteProperty(retrievalClient, 'call');
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    report: (projectId: string, taskId: string, options?: report.TaskReportReadOptions) => report.readTaskReport(context, projectId, taskId, options ?? {}),
    close: closeDatabase,
    route: (projectId: string, taskId: string) => report.readTaskRoute(context, projectId, taskId),
    message: (projectId: string, taskId: string) => report.readTaskLastMessage(projectId, taskId),
  };
}

/** The same numbers in every run. */
function chance(seed: number) {
  let state = seed;
  const next = () => {
    state = (Math.imul(state, 1_103_515_245) + 12_345) & 0x7fffffff;
    return state / 0x80000000;
  };
  const below = (limit: number) => Math.floor(next() * limit);
  const oneOf = <Value>(...values: Value[]): Value => values[below(values.length)];
  const times = <Value>(most: number, make: (index: number) => Value): Value[] => Array.from({ length: below(most + 1) }, (_, index) => make(index));
  return { below, oneOf, times };
}

const START = Date.parse('2026-12-20T08:00:00.000Z');
export const at = (minute: number) => new Date(START + minute * 60_000).toISOString();
export const TOOLS = JSON.stringify([{ toolName: 'Read', callCount: 3, totalDurationMs: 40, interruptedCount: 0 }, { toolName: 'Bash', callCount: 1, totalDurationMs: 900, interruptedCount: 1, waitedCount: 1 }]);
const COLUMNS = [TO_DO, PLANNING, EXECUTING, CODE_REVIEW, TESTS, DONE, 'a column that is gone'];
const MODELS: Array<[string | null, string | null]> = [['claude-opus-5-5', 'Opus 5.5'], ['claude-sonnet-5-5-20260101[1m]', 'Sonnet 5.5 (1M context)'], ['gpt-6', null], [null, 'Named only'], [null, null], ['', '']];

function madeByChance(seed: number): [World, Call[]] {
  const { below, oneOf, times } = chance(seed);
  // Few different minutes, so that times often meet.
  const minute = () => below(60);
  const count = () => oneOf(null, 0, below(5000));
  const cost = () => oneOf(null, 0, below(1000) / 128, below(1000) / 100);
  const conversation = () => oneOf(null, 'main', 'main', 'apart');
  const sql = [task('t', { display_id: 1, created_at: at(0) })];
  const moved = times(8, minute).sort((left, right) => left - right);
  moved.forEach((when, index) => { sql.push(row('task_moves', { id: `m${index}`, task_id: 't', to_swimlane_id: oneOf(...COLUMNS), origin: 'user', at: at(when) })); });
  times(6, (index) => {
    const [model_id, model_display_name] = oneOf(...MODELS);
    const [from, isolated] = [minute(), oneOf(null, null, CODE_REVIEW, 'a column that is gone', '')];
    sql.push(session(`s${index}`, 't', {
      session_type: oneOf('claude_agent', 'codex_agent'), agent_session_id: conversation(), isolated_swimlane_id: isolated, permission_mode: oneOf(null, 'plan'), status: 'exited',
      started_at: new Date(START + from * 60_000 + oneOf(0, 0, 55_000)).toISOString(), suspended_at: oneOf(null, at(from + below(20))), exited_at: oneOf(null, at(from + below(20))), exit_code: oneOf(null, 0, 1),
      total_cost_usd: cost(), total_input_tokens: count(), total_output_tokens: count(), total_duration_ms: count(), model_id, model_display_name, applied_effort: oneOf(null, 'high', 'xhigh', ''),
      tool_call_count: count(), compaction_count: below(3), tool_breakdown: oneOf(null, TOOLS, 'not a list'),
    }));
  });
  times(12, (index) => {
    const from = START + minute() * 60_000 + oneOf(0, below(60_000));
    const lasted = oneOf(null, 0, below(900_000), below(900_000));
    const [disposition, state] = oneOf(['active', 'thinking'], ['idle', 'idle'], ['idle', 'permission'], ['active', 'permission']);
    sql.push(row('session_activity_intervals', {
      session_id: `s${below(4)}`, task_id: 't', disposition, state, previous_state: 'idle', enter_trigger: 'a hook', started_ms: from, started_at: new Date(from).toISOString(),
      ended_ms: lasted === null ? null : from + lasted, duration_ms: lasted, recorded_at: at(index), agent: oneOf('task', 'task', 'design'),
    }));
  });
  sql.push(row('column_automations', { id: 'auto0', swimlane_id: EXECUTING, name: 'Zero', type: 'send_message', position: 50, config_json: '{"message":"x"}', created_at: 't', updated_at: 't', condition: 'All tests pass' }));
  sql.push(row('column_automations', { id: 'auto1', swimlane_id: EXECUTING, name: 'One', type: 'send_message', position: 51, config_json: '{"message":"x"}', created_at: 't', updated_at: 't', condition: oneOf(null, '') }));
  times(6, (index) => {
    sql.push(row('background_calls', {
      id: `c${index}`, job: oneOf('condition_check', 'workflow_step', 'task_summary', 'task_title', 'a job of tomorrow'), task_id: 't', swimlane_id: oneOf(null, ...COLUMNS), agent: 'claude',
      requested_model: oneOf(null, 'haiku'), model: oneOf(null, 'claude-haiku-5-5-20260101'), effort: oneOf(null, 'low'), input_tokens: count(), cache_creation_input_tokens: count(), cache_read_input_tokens: count(),
      output_tokens: count(), cost_usd: cost(), duration_ms: below(9000), outcome: oneOf('succeeded', 'failed'), started_at: at(minute()),
    }));
  });
  times(8, (index) => {
    sql.push(row('automation_runs', {
      id: `r${index}`, automation_id: `auto${below(3)}`, automation_name: `Run ${index}`, type: 'send_message', task_id: 't', swimlane_id: oneOf(...COLUMNS), trigger: oneOf('enter', 'turn_end'),
      status: oneOf('succeeded', 'running', 'skipped', 'failed', 'interrupted'), detail: oneOf(null, 'A detail'), attempts: 1, started_at: at(minute()), condition_met: oneOf(null, 0, 1),
      condition_reason: oneOf(null, 'A reason'), background_call_id: oneOf(null, `c${below(7)}`),
    }));
  });
  times(4, (index) => {
    const [model_id, model_display_name] = oneOf(...MODELS);
    sql.push(row('design_agent_usage', {
      session_id: `d${index}`, task_id: 't', conversation_id: oneOf(null, 'drawing'), agent: 'claude', model_id, model_display_name, effort: oneOf(null, 'high'), session_started_at: at(minute()), recorded_at: at(minute()),
      cumulative_cost_usd: below(1000) / 100, context_input_tokens: 1, context_output_tokens: 1, tool_call_count: below(9), compaction_count: 0,
    }));
  });
  const known = { summary: null, commits: [{ sha: 'abc', subject: 'Fix', committedAt: at(3) }], commitCount: 2, changedFiles: ['a.ts'], changedFileCount: 4 };
  const index = {
    'usage.taskConversations': times(4, () => ({ agentSessionId: conversation(), turns: 1, freshInputTokens: below(900), cacheWriteTokens: below(900), cacheReadTokens: below(9000), outputTokens: below(900) })),
    'task.knowledge': oneOf({}, { t: known }),
    'summary.forTask': oneOf(null, '', 'What was done'),
  };
  return [{ sql: { p: sql }, answers: { index: { $by: index }, 'knowledge-graph': { enabled: oneOf(true, false) } } }, [['report', 'p', 't'], ['route', 'p', 't']]];
}

export const [quick, none] = [{ $by: { 'usage.taskConversations': [], 'task.knowledge': {}, 'summary.forTask': null } }, { p: [task('t', { display_id: 1 })] }];
const settings = (knowledgeGraph: unknown): Call => ['now', 'knowledge-graph', knowledgeGraph];
const after = (milliseconds: number, value: unknown) => ({ $after: milliseconds, $value: value });
/** One run from the first of these milliseconds to the last. The task went to the next column at each of them. */
const through = (...moments: number[]): Record<string, string[]> => ({ p: [
  task('t', { display_id: 1, created_at: at(0) }),
  ...moments.slice(0, -1).map((when, index) => row('task_moves', { id: `m${index}`, task_id: 't', to_swimlane_id: [PLANNING, EXECUTING, CODE_REVIEW, TESTS][index], origin: 'user', at: new Date(START + when).toISOString() })),
  session('s', 't', { status: 'exited', total_cost_usd: 1, tool_breakdown: TOOLS, started_at: at(0), exited_at: new Date(START + moments.at(-1)!).toISOString() }),
] });
const READS: Array<[World, Call[]]> = [
  // A run was in a column when it spent 10 seconds there. Without such a column, in the one where it was longest.
  ...[through(0, 20_000, 29_999, 39_999), through(0, 3_000, 11_000), through(0, 8_000, 16_000)].map((sql): [World, Call[]] => [{ sql, answers: { index: quick } }, [['report', 'p', 't']]]),
  // The project is removed while the index answers.
  [{ sql: none, answers: { index: { $by: { 'usage.taskConversations': after(100, []), 'task.knowledge': {}, 'summary.forTask': null } } } }, [['report', 'p', 't'], ['close', 'p'], ['tick', 100]]],
  // The run ended at a time that is no date.
  [{ sql: { p: [
    task('t', { display_id: 1 }), row('task_moves', { id: 'm0', task_id: 't', to_swimlane_id: PLANNING, origin: 'user', at: at(0) }), row('task_moves', { id: 'm1', task_id: 't', to_swimlane_id: TO_DO, origin: 'user', at: at(1) }),
    session('s', 't', { status: 'exited', total_cost_usd: 1, started_at: at(0), exited_at: 'soon' }),
    row('session_activity_intervals', { session_id: 's', task_id: 't', disposition: 'active', state: 'thinking', previous_state: 'idle', enter_trigger: 'x', started_ms: START, started_at: at(0), ended_ms: START + 1000, duration_ms: 1000, recorded_at: at(0) }),
  ] }, answers: { index: quick } }, [['report', 'p', 't'], ['route', 'p', 't']]],
  // Whether the index is asked, and why there is no summary.
  [{ sql: none, answers: { index: quick } }, [
    ['report', 'p', 't'], settings({}), ['report', 'p', 't'], settings({ enabled: true }), ['report', 'p', 't'], settings({ enabled: true, taskSummaries: false }), ['report', 'p', 't'],
    settings({ enabled: true, taskSummaries: true, indexingEnabled: true }), ['report', 'p', 't', { includeIndex: false }], ['report', 'p', 't', { includeLedger: false }], ['report', 'p', 't', { commitLimit: 3, includeLedger: true, includeIndex: true }],
    settings({ enabled: true, indexingEnabled: false }), ['report', 'p', 't'], ['report', 'p', 'nobody'], ['route', 'p', 'nobody'], ['route', 'nowhere', 't'], ['report', 'nowhere', 't'],
  ]],
  // The index is slow, or fails, even after nobody waits any more.
  [{ sql: none, answers: { index: { $by: { 'usage.taskConversations': after(7999, []), 'task.knowledge': after(8000, {}), 'summary.forTask': after(9000, { $throws: 'The index is gone' }) } } } }, [
    ['report', 'p', 't'], ['tick', 7999], ['tick', 1], ['tick', 1000],
  ]],
  [{ sql: none, answers: { index: { $by: { 'usage.taskConversations': { $throws: 'No ledger' }, 'task.knowledge': { $throws: 'No commits' }, 'summary.forTask': after(100, 'Written') } } } }, [['report', 'p', 't'], ['tick', 100]]],
  // Texts that are no dates.
  [{ sql: { p: [task('t', { display_id: 1 }), row('task_moves', { id: 'm', task_id: 't', to_swimlane_id: PLANNING, origin: 'user', at: 'soon' }), session('s', 't', { started_at: 'later', total_cost_usd: 1 })] }, answers: { index: quick } }, [['report', 'p', 't'], ['route', 'p', 't']]],
  [{ sql: { p: [
    task('t', { display_id: 1 }), session('s', 't', { started_at: 'later', total_cost_usd: 1 }),
    row('session_activity_intervals', { session_id: 's', task_id: 't', disposition: 'active', state: 'thinking', previous_state: 'idle', enter_trigger: 'x', started_ms: 1000, started_at: 't', ended_ms: 2000, duration_ms: 1000, recorded_at: 't' }),
  ] }, answers: { index: quick } }, [['report', 'p', 't']]],
];

const SERVER = { url: 'http://box.example.com:4096', auth: { kind: 'basic', username: 'dev', password: 'secret' }, workingDirectory: null };
const reply = (text: string, ts: number) => ({ text, uuid: 'u', ts });
const stored = (id: string, changes: object = {}) => session(id, 't', { agent_session_id: id, ...changes });
const MESSAGES: Array<[World, Call[]]> = [
  [{ sql: { p: [task('t', { display_id: 1 }), stored('one', { transcript_path: '/logs/one.jsonl', cli_target: '{"kind":"wsl","distro":"Ubuntu"}' })] }, answers: { index: reply('Done', 1_766_000_000_000.5) } }, [
    ['message', 'p', 't'], ['now', 'index', null], ['message', 'p', 't'], ['now', 'index', { $throws: 'The index is gone' }], ['message', 'p', 't'], ['now', 'index', reply('When', 9e15)], ['message', 'p', 't'],
    ['message', '', 't'], ['message', 'p', 'nobody'], ['message', 'nowhere', 't'],
  ]],
  [{ sql: { p: [task('t', { display_id: 1 }), stored('one'), stored('two', { started_at: '2026-12-02T00:00:00.000Z', agent_session_id: '' })] } }, [['message', 'p', 't']]],
  [{ sql: { p: [task('t', { display_id: 1 }), stored('one'), session('two', 't', { started_at: '2026-12-02T00:00:00.000Z' })] }, answers: { index: reply('', 0), 'agent-names': ['claude', 'local', 'codex'], 'known-targets': { $by: { codex: [['the server', SERVER]] } } } }, [['message', 'p', 't']]],
];

export const reportScenarios = (inputs: Array<[World, Call[]]>) => scenarios(app, inputs);

export default {
  'task-reports': scenarios(app, [...READS, ...Array.from({ length: 60 }, (_, index) => madeByChance(index + 1))]),
  'last-messages': scenarios(app, MESSAGES),
};
