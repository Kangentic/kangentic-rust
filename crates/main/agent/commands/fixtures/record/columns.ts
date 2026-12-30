// The columns of a board, their automations and the runs of those.
import { readConditionParam } from '../../../../../../src/main/agent/commands/automation-commands';
import type { AutomationTrigger, BoardProfile } from '../../../../../../src/shared/types';
import { EXECUTING, MERGE, NOW, PLANNING, TESTING, type Step, type Values, type World, automation, row, scenarios, task } from './world';

const SCALE = [{ label: 'None', color: '#1' }, { label: 'Low', color: '#2' }, { label: 'High É', color: '#3' }];
const update = (params: Values, changes?: World): Step => ['update_column', params, changes];
const create = (params: Values, changes?: World): Step => ['create_column', params, changes];
const remove = (params: Values, changes?: World): Step => ['delete_column', params, changes];
const listed = (params: Values = {}): Step => ['list_automations', params];
const executing = (params: Values): Step => update({ column: 'executing', ...params });

const everySetting: Values = {
  description: 'What it is for', color: '#123456', icon: 'rocket', autoSpawn: false, autoCommand: '/go', autoCommandMode: 'deferred', agentOverride: 'codex', modelOverride: 'm', effortOverride: 'high', permissionMode: 'plan',
  handoffContext: true, maxAgents: 3, firstMessageEnabled: false, firstMessage: 'Read this first.', firstMessageFilter: { priorities: ['high é'], labels: { without: ['ui'] } }, firstMessageCondition: ' It is a bug. ',
  sessionTarget: 'isolated', planExitTargetColumn: 'testing', planApproval: 'automatic',
};
const everyNull = Object.fromEntries(Object.keys(everySetting).map((name) => [name, null]));

const updateSteps: Step[] = [
  update({}), update({ column: '' }), update({ column: 'Nowhere', name: 'x' }), executing({}), executing({ name: null, color: null, autoSpawn: null, autoCommandMode: null, handoffContext: null, sessionTarget: null, sessionSpawnStrategy: null, planApproval: null }),
  executing(everySetting), executing(everyNull), executing({ ...everySetting, name: 'Doing' }), update({ column: 'Doing', name: 'Executing' }),
  executing({ name: 'n'.repeat(120), description: 'd'.repeat(1100) }), update({ column: 'n'.repeat(100), name: 'Executing', modelOverride: 'm'.repeat(250), effortOverride: 'e'.repeat(60), agentOverride: 'a'.repeat(300) }),
  executing({ name: 5, description: 6, color: 7, icon: 8, autoSpawn: 0, handoffContext: 'yes', agentOverride: 9, modelOverride: true, effortOverride: ['a', 1] }), update({ column: '5', name: 'Executing', autoSpawn: 'on', handoffContext: '' }),
  executing({ autoCommand: 'c'.repeat(4100) }), executing({ autoCommand: '' }), executing({ autoCommand: null }), executing({ autoCommandMode: 'deferred' }), executing({ autoCommand: 'One' }), executing({ autoCommand: 'Two', autoCommandMode: 'immediate' }), executing({ autoCommandMode: 'deferred' }), executing({ autoCommandMode: 'deferred' }),
  ...[['autoCommandMode', 'soon'], ['permissionMode', 'never'], ['sessionTarget', 'other'], ['sessionSpawnStrategy', 5], ['planApproval', 'x'], ['maxAgents', 0], ['maxAgents', 1.5], ['maxAgents', '2'], ['maxAgents', true],
    ['firstMessageEnabled', 'yes'], ['firstMessageEnabled', null], ['firstMessage', 5], ['firstMessageFilter', { priorities: ['Urgent'] }], ['firstMessageFilter', 'x'], ['firstMessageCondition', 5], ['firstMessageCondition', 'x'.repeat(2001)], ['planExitTargetColumn', 'Nowhere']]
    .map(([name, value]) => executing({ name: 'Lost', [name as string]: value })),
  executing({ firstMessage: '' }), executing({ firstMessage: ' {{task_xml}}{{workflow_xml}}{{attachments}} ' }), executing({ firstMessage: 'f'.repeat(4100) }), executing({ firstMessageFilter: { labels: [] } }), executing({ firstMessageCondition: `  ${'x'.repeat(2000)}  ` }), executing({ firstMessageCondition: '  ' }),
  executing({ sessionTarget: 'isolated' }), executing({ sessionTarget: 'isolated' }), executing({ sessionTarget: 'main' }), executing({ sessionTarget: 'isolated', sessionSpawnStrategy: 'create_or_resume' }), executing({ sessionSpawnStrategy: 'always_spawn_new' }), executing({ sessionTarget: 'main', sessionSpawnStrategy: null }),
  executing({ planExitTargetColumn: '' }), executing({ planExitTargetColumn: 'done' }),
  update({ column: 'To Do', name: 'Inbox' }), update({ column: 'Inbox', firstMessage: 'x' }), update({ column: 'done', firstMessageEnabled: null }), update({ column: 'Done', description: 'The end' }), update({ column: 'Inbox', autoCommand: 'Hello' }),
  executing({ color: '#1' }), update({ column: 'Executing', color: '#2' }, { notSaved: 'The file is newer.' }), executing({ autoCommand: 'Three' }), update({ column: 'Executing', color: '#3' }, { notSaved: '' }),
  executing({ autoCommand: 'Four' }), listed({ column: 'Executing' }),
  executing({ name: 'n'.repeat(99) + '\u{1F600}', description: 'd'.repeat(999) + '\u{1F600}', modelOverride: 'm'.repeat(199) + '\u{1F600}', effortOverride: 'e'.repeat(49) + '\u{1F600}', firstMessage: 'f'.repeat(3999) + '\u{1F600}' }), update({ column: `${'n'.repeat(99)}\ufffd`, name: 'Executing' }),
  executing({ sessionTarget: 'isolated', sessionSpawnStrategy: 'create_or_resume' }), executing({ sessionTarget: 'isolated' }), ['sql', `UPDATE swimlanes SET session_target = 'main', session_spawn_strategy = 'later' WHERE id = '${EXECUTING}'`], executing({ sessionTarget: 'isolated' }),
  // A null alone clears, and a command that cannot be stored is told.
  executing({ firstMessage: null }), executing({ firstMessageCondition: null }), executing({ planExitTargetColumn: null }),
  ['sql', "DELETE FROM column_automations", "CREATE TRIGGER no_rows BEFORE INSERT ON column_automations BEGIN SELECT RAISE(ABORT, 'disk full'); END"], executing({ autoCommand: 'Lost on the way' }),
];

const createSteps: Step[] = [
  create({}), create({ name: null }), create({ name: ' ' }), create({ name: ' executing ' }), create({ name: 'First' }), create({ name: 'FIRST' }), create({ name: ' Full ', ...everySetting }), create({ name: 'Nulls', ...everyNull, sessionSpawnStrategy: null, position: null }), create({ name: 7, color: 8, icon: 9, description: 10, autoSpawn: 0, handoffContext: 1 }),
  create({ name: 'n'.repeat(130), description: 'd'.repeat(1100), modelOverride: 'm'.repeat(250), effortOverride: 'e'.repeat(60), autoCommand: 'c'.repeat(4100) }), create({ name: 'n'.repeat(101) }),
  create({ name: 'Empty', autoCommand: '', color: '', icon: '' }), create({ name: 'Mode', autoCommandMode: 'deferred' }), create({ name: 'Own strategy', sessionTarget: 'isolated', sessionSpawnStrategy: 'create_or_resume' }), create({ name: 'Main', sessionTarget: 'main' }),
  ...[['autoCommandMode', 'soon'], ['permissionMode', 5], ['sessionTarget', 'other'], ['sessionSpawnStrategy', 'x'], ['planApproval', 'x'], ['maxAgents', 0], ['firstMessage', 5], ['firstMessageFilter', { x: 1 }], ['planExitTargetColumn', 'Nowhere'], ['position', -1], ['position', 1.5], ['position', 'x'], ['position', 'Infinity']]
    .map(([name, value]) => create({ name: 'Lost', [name as string]: value })),
  create({ name: 'Zero', position: 0 }), create({ name: 'Two', position: 2 }), create({ name: 'Text', position: '3' }), create({ name: 'Blank', position: '' }), create({ name: 'Far', position: 1e30 }),
  create({ name: 'Unsaved', autoCommand: 'Hi' }, { notSaved: 'The file is newer.' }), ['list_columns'],
  create({ name: 'o'.repeat(99) + '\u{1F600}', description: 'd'.repeat(999) + '\u{1F600}', modelOverride: 'm'.repeat(199) + '\u{1F600}', effortOverride: 'e'.repeat(49) + '\u{1F600}', firstMessage: 'f'.repeat(3999) + '\u{1F600}' }),
];
const noRoles: Step[] = [create({ name: 'Zero', position: 0 }), create({ name: 'Far', position: 99 }), create({ name: 'Last' }), ['list_columns']];

const PROFILES = [
  { id: 'p1', name: 'One', columns: { [PLANNING]: { autoSpawn: false }, [EXECUTING]: { planExitTarget: ' planning ' }, [MERGE]: { planExitTarget: 'Merge' } } },
  { id: 'p2', name: 'Two', columns: { [PLANNING]: {}, [TESTING]: { planExitTarget: 'Planning', modelOverride: 'm' } } },
] as unknown as BoardProfile[];
const REMOVALS: World = {
  profiles: PROFILES,
  rows: { a: [
    task('t1', 1, { swimlane_id: EXECUTING }), task('t2', 2, { swimlane_id: EXECUTING, archived_at: 't' }), automation('r1', PLANNING), automation('r2', PLANNING, { trigger: 'enter', type: 'notify' }),
    `UPDATE swimlanes SET plan_exit_target_id = '${PLANNING}' WHERE id IN ('${EXECUTING}', '${TESTING}')`,
    'DELETE FROM swimlane_transitions', "INSERT INTO actions (id, name, type, config_json, created_at) VALUES ('x', 'X', 'spawn_agent', '{}', 't')",
    ...[['s1', '*', PLANNING], ['s2', PLANNING, TESTING], ['s3', PLANNING, PLANNING], ['s4', '*', TESTING]].map(([id, from, to]) => row('swimlane_transitions', { id, from_swimlane_id: from, to_swimlane_id: to, action_id: 'x', execution_order: 0 })),
  ] },
};
const removeSteps: Step[] = [
  remove({}), remove({ column: 'Nowhere' }), remove({ column: 'to do' }), remove({ column: 'Done' }), remove({ column: 'executing' }), remove({ column: 'planning' }), remove({ column: 'Merge' }, { notSaved: 'The file is newer.' }), remove({ column: 'testing' }, { notSaved: '' }),
  // Nothing but the column goes.
  create({ name: 'Bare', autoSpawn: false }), remove({ column: 'Bare' }),
];

const rowOf = (values: Values): Values => ({ name: 'Row', type: 'notify', title: 'T', body: 'B', ...values });
const set = (automations: unknown, column = 'Executing', changes?: World): Step => ['set_automations', { column, automations }, changes];
const refused: Array<[unknown, string?]> = [
  ...[null, 'text', 5, [], {}, { name: ' ' }, { name: 5 }, { name: 'a' }, { name: 'a', type: 5 }, { name: 'a', type: 'dance' }, { name: 'a', type: 'kill_session' }, { name: 'a', type: 'spawn_agent' }].map((entry) => [[rowOf({ name: 'Good' }), entry]] as [unknown]),
  [[rowOf({}), rowOf({ name: ' ROW ' })]], ...['sometimes', 5, ['enter'], { b: 1, 2: 'é' }].map((on) => [[rowOf({ on })]] as [unknown]), [[rowOf({ on: null, trigger: 'x' })]],
  [[{ name: 'a', type: 'move_to_column' }]], [[{ name: 'a', type: 'move_to_column', on: 'exit' }]],
  ...[0, 1.5, '2', true].map((maxRuns) => [[rowOf({ maxRuns })]] as [unknown]), [[rowOf({ condition: 5 })]], [[rowOf({ filter: { priorities: ['Urgent', 'x'] } })]], [[rowOf({ filter: 'x' })]],
  [[{ name: 'a', type: 'send_message', message: 'x' }], 'Done'], [[{ name: 'a', type: 'send_message', message: 'x' }], 'To Do'], [[{ name: 'a', type: 'run_script', script: 'x' }], 'To Do'], [[rowOf({ on: 'turn_end' })], 'To Do'], [[rowOf({ on: 'turn_end' })], 'Done'],
];
const everyRow: Values[] = [
  { name: ' Hello ', type: 'send_message', message: 'Hi', mode: 'deferred', url: 'dropped' }, { name: 'Old', type: 'send_command', command: '/old' }, { name: 'Both', type: 'send_message', command: 'no', message: 'yes', enabled: false },
  { name: 'Script', type: 'run_script', on: 'exit', script: 'echo é', timeoutMinutes: 5, enabled: 0 }, { name: 'Hook', type: 'webhook', trigger: 'exit', headers: { b: '1', a: '2' }, body: '{}', method: 'POST', url: 'https://example.com/{{title}}' },
  { name: 'Tell', type: 'notify', on: 'turn_end', body: 'Body', title: 'Title', maxRuns: 1, condition: 'It is done.', filter: { priorities: ['Low', 'high é'], labels: { with: ['ui'], without: ['x'] } } },
  { name: 'Next', type: 'move_to_column', on: 'turn_end', maxRuns: 3, condition: { text: ['Ready*', '!Blocked'], agent: 'No question is open.' } }, { name: 'Named', type: 'move_to_column', on: 'turn_end', targetColumn: 'Merge', message: 'Go', finalLine: '!Done' },
  { name: 'Mine', type: 'notify', on: 'turn_end', title: 'x', condition: { text: { from: 'user', patterns: 'ship it' } }, maxRuns: null, filter: null },
];
const setSteps: Step[] = [
  ['set_automations', {}], ['set_automations', { column: 'Executing' }], set({}), set(null), set([], 'Nowhere'), ...refused.map(([rows, column]) => set(rows, column)), listed({ column: 'executing' }),
  set(everyRow), listed({ column: 'Executing' }), set([{ ...rowOf({}), id: 'r1' }, { ...rowOf({ name: 'Copy' }), id: 'r1' }, { ...rowOf({ name: 'Foreign' }), id: 'elsewhere' }, rowOf({ name: 'Empty id', id: '' })]), set([rowOf({ name: 'ROW' }), rowOf({ name: 'copy', on: 'exit' })]), set([rowOf({ name: 'row' })], 'Executing', { notSaved: 'The file is newer.' }), set([]), listed(),
  ['sql', `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${EXECUTING}'`], set([{ name: 'a', type: 'send_message', message: 'x' }, rowOf({ on: 'turn_end' }), rowOf({ name: 'fine' })], 'Executing', { notSaved: '' }), listed({ column: 'Executing' }),
  set([{ name: 'Clean', type: 'run_script', script: 'x' }], 'Done'), set([rowOf({})], 'to do'), listed(), listed({ column: 'Nowhere' }), listed({ column: null }), listed({ column: '' }), listed({ column: 5 }),
];

const run = (runId: string, automationId: string, startedAt: string, values: Values = {}) =>
  row('automation_runs', { id: runId, automation_id: automationId, automation_name: `Row ${automationId}`, type: 'move_to_column', task_id: 't1', swimlane_id: EXECUTING, trigger: 'turn_end', status: 'succeeded', attempts: 1, started_at: startedAt, finished_at: startedAt, ...values });
const call = (callId: string, values: Values = {}) =>
  row('background_calls', { id: callId, job: 'condition_check', task_id: 't1', swimlane_id: EXECUTING, agent: 'claude', model: 'sonnet', effort: 'low', input_tokens: 1234, cache_creation_input_tokens: 0, cache_read_input_tokens: 9876543, output_tokens: 12, cost_usd: 0.0123, duration_ms: 4321, outcome: 'succeeded', started_at: 't', ...values });
const at = (minute: number) => `2026-12-24T08:${String(minute).padStart(2, '0')}:00.000Z`;
const calls: Array<[string, Values]> = [
  ['c1', {}], ['c2', { agent: 'codex', model: null, effort: null, input_tokens: null }], ['c3', { agent: 'unheard-of', model: '', effort: '', cost_usd: 0.00005, duration_ms: 50, outcome: 'timed_out' }], ['c4', { cost_usd: null, output_tokens: null, outcome: 'failed', duration_ms: 125_450 }],
  ['c5', { cost_usd: 0.01, duration_ms: 1250, cache_read_input_tokens: null }], ['c6', { cost_usd: 1.005, duration_ms: 1350, input_tokens: 0 }], ['c7', { cost_usd: 0.00995, outcome: 'odd' }],
];
const RUNS: World = { rows: { a: [
  task('t1', 1, { swimlane_id: EXECUTING }), task('t2', 2), task('t3', 3), automation('r1', EXECUTING), automation('r2', EXECUTING, { position: 1 }), automation('r3', TESTING),
  ...calls.map(([callId, values]) => call(callId, values)),
  ...calls.map(([callId], index) => run(`u${index}`, index % 2 ? 'r1' : 'r2', at(index), { background_call_id: callId, condition_met: index % 2, condition_reason: index % 3 ? `Because ${index}` : null })),
  run('v1', 'r1', at(20), { attempts: 3, status: 'failed', detail: 'It broke.', final_line_met: 0, final_line_reason: 'The last line was "x"' }), run('v2', 'r2', at(20), { final_line_met: 1, final_line_reason: '', detail: '' }), run('v3', 'r2', at(20), { status: 'running', finished_at: null, trigger: 'enter' }),
  run('v4', 'gone', at(30), { trigger: 'later' }), run('v5', 'gone', at(31), { type: 'spawn_agent', status: 'odd' }), ...calls.slice(0, 2).map(([callId], index) => run(`w${index}`, 'r1', at(40 + index), { background_call_id: callId, condition_met: 1 })),
  ...Array.from({ length: 60 }, (_, index) => run(`x${index}`, index % 3 ? 'r1' : 'r2', at(50 + (index % 7)), { task_id: 't2', detail: `Number ${index}` })),
] } };
const runs = (params: Values): Step => ['get_automation_runs', params];
const runSteps: Step[] = [
  runs({}), runs({ task: null, column: null }), runs({ task: 'nope' }), runs({ task: '#9' }), runs({ task: 1 }), runs({ task: '#1' }), runs({ task: 't3' }), ...[3, '2', 0, -1, 0.5, 2.9, 'x', null, 1000, true].map((limit) => runs({ task: 't2', limit })),
  runs({ column: 'Nowhere' }), runs({ column: 'executing' }), runs({ column: 'executing', limit: 5 }), runs({ column: 'Testing' }), runs({ column: 'Merge' }), runs({ column: '', limit: 1 }),
];

const start = (params: Values, changes?: World): Step => ['run_automation', params, changes];
const ran = (values: Values = {}) => ({ ok: true, runId: 'u', automationName: 'Row', columnName: 'Executing', status: 'succeeded', detail: null, ...values }) as World['run'];
const STARTS: World = {
  run: ran(), work: { t1: { liveAgent: true, worktree: null }, t2: { liveAgent: false, worktree: null } },
  rows: { a: [
    task('t1', 1, { swimlane_id: EXECUTING }), task('t2', 2, { swimlane_id: EXECUTING }), task('t3', 3),
    automation('r1', EXECUTING, { name: ' Finish ', config_json: '{"targetColumn":" done "}' }), automation('r2', EXECUTING, { name: 'Next', position: 1, config_json: '{}' }), automation('r3', EXECUTING, { name: 'Reset', position: 2, config_json: '{"targetColumn":"To Do"}' }),
    automation('r4', EXECUTING, { name: 'Lost', position: 3, config_json: '{"targetColumn":"Nowhere"}' }), automation('r5', EXECUTING, { name: 'Tell', type: 'notify', trigger: 'enter', config_json: '{}' }), automation('r6', EXECUTING, { name: 'Later', type: 'later', trigger: 'exit', config_json: '{}' }),
  ] },
};
const on = (automationName: string, taskName: unknown, changes?: World) => start({ column: 'Executing', automation: automationName, task: taskName }, changes);
const startSteps: Step[] = [
  start({}), start({ column: 'Executing' }), start({ automation: 'x' }), start({ column: 'Nowhere', automation: 'x' }), on('x', 't1'), start({ column: 'Merge', automation: 'x' }), on('finish', undefined), on('finish', null), on('finish', '#9'),
  on(' FINISH ', '#1'), on('tell', 1, { run: ran({ detail: 'Shown.', status: 'skipped' }) }), on('tell', 't1', { run: ran({ detail: '' }) }), on('tell', 't1', { run: { ok: false, error: 'The task has left.' } }), on('later', 't1', { run: ran() }),
  on('finish', 't1', { caller: { callerTaskId: 't9', callerKind: 'agent' } }), on('reset', 't1'), on('next', 't1'), on('lost', 't1'), on('tell', 't1'), on('later', 't1'), on('finish', 't2'), on('finish', 't3'), on('tell', 't3'),
  on('finish', 't1', { caller: { callerTaskId: 't1', callerKind: 'agent' } }), on('finish', 't3'),
  ['sql', "DELETE FROM column_automations WHERE id <> 'r1'", "UPDATE column_automations SET name = ''"], on('x', 't1'),
];

const conditions: unknown[] = [
  undefined, null, '', ' ', ' It is done. ', 'x'.repeat(2000), 'x'.repeat(2001), 5, true, [], ['a'], {}, { other: 1 }, { text: 'a', other: 1 }, { agent: 5 }, { agent: null }, { agent: '' }, { agent: ' yes ' }, { agent: 'x'.repeat(2001) },
  { text: 'Ready' }, { text: '' }, { text: [] }, { text: [' a ', '', 'b\nc'] }, { text: null }, { text: 5 }, { text: ['a', 5] }, { text: '!' }, { text: ['ok', '...'] }, { text: '!!é' }, { text: '*' }, { text: Array.from({ length: 21 }, (_, index) => `p${index}`) }, { text: Array.from({ length: 20 }, (_, index) => `p${index}`) },
  { text: 'y'.repeat(501) }, { text: 'y'.repeat(500) }, { text: '"é"'.repeat(200) }, { text: 'a', agent: 'b' }, { text: {} }, { text: { from: 'agent' } }, { text: { from: 'user', patterns: ['a', 'b'] } }, { text: { from: 'agent', patterns: 'a' } }, { text: { from: 'me', patterns: 'a' } }, { text: { from: 'user', patterns: 5 } },
  { text: { from: 'user', patterns: '' } }, { text: { from: 'user', patterns: 'a', more: 1 } }, { text: { from: 'user', patterns: '--' } }, { agent: 'a', text: 5 },
  { text: `${'y'.repeat(39)}${'\u{1F600}'.repeat(300)}` }, { text: { from: 'user', patterns: 'a', more: 1, 7: 1 } },
];
const finalLines: unknown[] = [null, '', ' Ready ', '!Ready', '!', 5, ['a'], { text: 'a' }, 'a\nb', 'z'.repeat(501)];

export const columns = {
  'columns-update': scenarios([[{ priorities: SCALE }, updateSteps], [{}, [executing({ firstMessageFilter: { priorities: ['Urgent', 'High'] } })]],
    // A key that is spelled wrong.
    [{}, [executing({ name: 'Lost', firstMessageFilter: { priorites: ['High'] } })]]]),
  'columns-create': scenarios([[{ priorities: SCALE }, createSteps], [{ rows: { a: ['UPDATE swimlanes SET role = NULL'] } }, noRoles], [{ rows: { a: ['DELETE FROM swimlane_transitions', 'DELETE FROM swimlanes'] } }, [create({ name: 'Only', position: 4 }), create({ name: 'Next' })]]]),
  'columns-delete': scenarios([[REMOVALS, removeSteps], [{ ...REMOVALS, fileRefusal: 'The file is broken.' }, [remove({ column: 'Planning' })]]]),
  automations: scenarios([[{ priorities: SCALE, rows: { a: [automation('r1', EXECUTING, { name: 'row', type: 'notify', trigger: 'enter', config_json: '{"title":"T"}' }), automation('r2', EXECUTING, { position: 0, enabled: 0 }), automation('r3', TESTING, { type: 'spawn_agent', trigger: 'enter', config_json: '{"promptTemplate":"Go"}' })] } }, setSteps],
    [{ rows: { a: ['UPDATE swimlanes SET is_archived = 1'] } }, [listed(), listed({ column: 'Done' })]]]),
  'automation-runs': scenarios([[RUNS, runSteps]]),
  'run-automation': scenarios([[STARTS, startSteps]]),
  'condition-param': {
    call: readConditionParam,
    inputs: [
      ...conditions.map((condition) => [condition, undefined, 'turn_end']), ...['a', { text: 'a' }, { text: '' }, { text: { from: 'user', patterns: 'a' } }].map((condition) => [condition, undefined, 'enter']),
      ...finalLines.map((finalLine) => [undefined, finalLine, 'turn_end']), ...[['a', 'b'], [{ text: 'a' }, 'b'], [{ text: 'a' }, ''], [{ agent: 'a' }, '!'], ['', 'b']].map(([condition, finalLine]) => [condition, finalLine, 'turn_end']), [undefined, 'a', 'exit'], [undefined, ' ', 'exit'],
    ] as Array<[unknown, unknown, AutomationTrigger]>,
    now: NOW,
  },
};
