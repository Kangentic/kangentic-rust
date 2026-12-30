// The tools for tasks and columns, and which agents, models and efforts a task may start with.
import { columnWithAgentState, type TaskAgentState } from '../../../../../../src/main/agent/commands/task-edit-note';
import { makeTaskCounter } from '../../../../../../src/main/agent/mcp-http/handler-helpers';
import { validateSpawnOverrides, type SpawnOverrideValidationInput } from '../../../../../../src/main/agent/mcp-http/spawn-override-validation';
import { registerTaskTools } from '../../../../../../src/main/agent/mcp-http/task-tools';
import { createToolArgumentNotices, logMcpToolArguments } from '../../../../../../src/main/agent/mcp-http/tool-call-logging';
import { callTool, collect, open, OTHER, OWN, type AgentFacts, type World } from './world';

interface Request { taskId?: string; sessionId?: string; limit?: number; raw?: boolean }

async function called(name: string, args: Record<string, unknown>, world: World, request: Request): Promise<unknown> {
  const { resolver, log } = open(world);
  const notices = request.raw ? createToolArgumentNotices() : undefined;
  if (notices) {
    const real = { log: console.log, warn: console.warn };
    Object.assign(console, { log: () => undefined, warn: () => undefined });
    try { logMcpToolArguments({ method: 'tools/call', params: { name, arguments: args } }, notices); } finally { Object.assign(console, real); }
  }
  const tools = collect((server) => registerTaskTools(server, resolver, makeTaskCounter(request.limit), notices, request.taskId ?? null, request.sessionId ?? null));
  return { result: await callTool(tools, name, args), log };
}

const lane = (name: string): string => `(SELECT id FROM swimlanes WHERE name = '${name}')`;
const task = (id: string, number: number, column = 'To Do', agent: string | null = null): string =>
  `INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, agent_override, created_at, updated_at) VALUES ('${id}', ${number}, 'Task ${number}', '', ${lane(column)}, 0, ${agent ? `'${agent}'` : 'NULL'}, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')`;
const board = (...statements: string[]): World => ({ sql: { [OWN]: statements } });
const REVIEWER = `UPDATE swimlanes SET agent_override = 'codex' WHERE name = 'Code Review'`;
const BROKEN = board('DROP TABLE tasks', 'DROP TABLE swimlanes');
const NAMED = (...names: string[]): World => ({ projects: [{ id: OWN, name: 'orbit]"app"' }, ...names.map((name, index) => ({ id: `${OTHER.slice(0, -1)}${index + 3}`, name }))] });
const ORBIT = NAMED('orbit-api', 'Website', 'design-kit-2');
const LONG = 'd'.repeat(1000);
const answers = (command: string, answer: NonNullable<World['answers']>[string], world: World = {}): World => ({ ...world, answers: { [command]: answer } });

type Input = [string, Record<string, unknown>, World, Request];
const create = (args: Record<string, unknown>, world: World = {}, request: Request = {}): Input => ['kangentic_create_task', { title: 'T', ...args }, world, request];
const update = (args: Record<string, unknown>, world: World = {}, request: Request = {}): Input => ['kangentic_update_task', { taskId: '1', ...args }, world, request];
const FULL = {
  description: 'D', column: 'Executing', priority: 2, labels: ['a', { name: 'b', color: '#a1b2c3' }], branchName: 'b', baseBranch: 'main', useWorktree: false, attachments: [{ filePath: '/a', filename: 'n', more: 1 }],
  autoCommand: '/go', prUrl: 'https://a.example/pull/1', prNumber: 1, artifacts: [{ url: 'https://a.example' }], automationsDisabled: true,
};
const PINS = { agentOverride: 'codex', modelOverride: 'GPT 5.2', effortOverride: ' High ', permissionMode: 'plan' };

const CREATES: Input[] = [
  create({}), create(FULL, {}, { taskId: 'task-1', sessionId: 'session-1' }), create({ ...FULL, project: 'website' }), create({ column: ' BackLog ' }), create({}, answers('create_task', { success: false })), create({}, answers('create_task', { throws: 'boom' })),
  create({ profile: 'p' }), create({ profile: 'p', agentOverride: '' }), create({ profile: 'p', runMode: 'agent_override' }), create({ profile: 'p', runMode: 'column_settings' }), create({ profile: 'p', permissionMode: 'auto' }),
  create({ runMode: 'column_settings', modelOverride: 'x' }), create({ runMode: 'column_settings' }), create({ runMode: 'agent_override', effortOverride: '' }),
  create(PINS), create({ ...PINS, runMode: 'agent_override' }), create({ agentOverride: 'nobody' }), create({ agentOverride: 'nobody', column: 'backlog' }), create({ modelOverride: 'Opus 4.8' }), create({ modelOverride: 'Opus 4.7' }), create({ modelOverride: 'opus' }), create({ modelOverride: ' ' }),
  create({ effortOverride: 'HIGH' }), create({ effortOverride: 'max' }), create({ effortOverride: 'ultra', project: 'website' }),
  create({ effortOverride: 'xhigh', column: 'code review' }, board(REVIEWER)), create({ effortOverride: 'xhigh', column: 'Testing' }, board(REVIEWER)), create({ effortOverride: 'xhigh', column: 'nope' }, board(REVIEWER)), create({ effortOverride: 'nope' }, BROKEN),
  create({ modelOverride: 'x' }, { projectsFail: 'disk I/O error' }), create({ modelOverride: 'x-1' }, { config: null }), create({ modelOverride: 'claude-new-9' }, { config: { agent: { cliPaths: { claude: '/opt/claude' } }, discoveredModelsByAgent: { claude: ['claude-new-9[1m]'] } } }),
  create({ column: '', effortOverride: 'xhigh' }, board(`UPDATE swimlanes SET agent_override = 'codex' WHERE role = 'todo'`)), create({ agentOverride: '', modelOverride: '' }),
  create({}, {}, { limit: 0 }), create({ agentOverride: 'nobody' }, {}, { limit: 0 }), create({}, {}, { limit: 1 }),
  create({ description: LONG }, {}, { raw: true }), create({ description: LONG, column: 'backlog' }, {}, { raw: true }), create({ description: LONG, labels: [] }, {}, { raw: true }), create({ description: LONG.slice(1) }, {}, { raw: true }), create({ description: LONG }, answers('create_task', { success: false, error: 'No.' }), { raw: true }),
  create({ title: 'orbit-api: fix' }, ORBIT), create({ title: 'orbit-api: fix', column: 'to do' }, ORBIT), create({ title: 'orbit-api: fix', column: '' }, ORBIT), create({ title: 'orbit-api: fix', column: 'nope' }, ORBIT), create({ title: 'orbit-api: fix', column: 'executing' }, ORBIT),
  create({ title: 'orbit-api: fix', column: 'Backlog' }, ORBIT), create({ title: 'orbit-api: fix', column: 'Executing' }, { ...ORBIT, ...BROKEN }), create({ title: 'orbit-api: fix', project: ' ', column: 'Merge' }, ORBIT), create({ title: 'orbit-api: fix', project: 'orbit]"app"', column: 'Merge' }, ORBIT),
  create({ title: 'orbit-api: fix', project: 'website' }, ORBIT), create({ description: 'It says orbit-api somewhere.' }, ORBIT), create({ description: 'It says orbit-api somewhere.', column: 'Merge' }, ORBIT), create({ description: 'It says orbit-api somewhere.', column: 'backlog' }, ORBIT),
  create({ description: 'Mentions orbit-api. Add it to design-kit-2.' }, ORBIT), create({ title: 'design-kit-2', description: 'orbit-api and in the Website board' }, ORBIT), create({ title: 'design-kit-2', description: 'orbit-api and in the Website board', column: 'Merge' }, ORBIT),
  create({ title: 'orbit-api', description: LONG }, ORBIT, { raw: true }), create({ title: 'orbit-api' }, answers('create_task', { success: false, error: 'No.' }, ORBIT)), create({ title: 'orbit-api' }, { projectsFail: 'disk I/O error' }),
  create({ title: 'orbit-api', column: 'Mer]ge\n2' }, { ...ORBIT, ...board(`UPDATE swimlanes SET name = 'Mer]ge\n2' WHERE name = 'Merge'`) }), create({ title: `in ${'long-name-'.repeat(8)}1` }, NAMED(`${'long-name-'.repeat(8)}1`)),
];

const PINNED = board(REVIEWER, task('t1', 1, 'Code Review'), task('t2', 2, 'Code Review', 'claude'), task('t3', 3));
const UPDATES: Input[] = [
  update({}), update({ project: 'website' }), update({ title: 'N' }, {}, { taskId: 'task-1', sessionId: 'session-1' }), update({ title: 'N', project: 'website' }), update({ title: 'N', project: 'nope' }),
  update({ ...FULL, title: 'N', addArtifacts: [{ url: 'u', name: 'n' }], removeArtifacts: ['u'], renameArtifacts: [{ url: 'u', name: null }], planApproval: 'manual' }), update({ planApproval: null }), update({ permissionMode: '', profile: '', model: '', effort: '', agent: '' }),
  update({ permissionMode: 'auto' }), update({ profile: 'p' }), update({ runMode: 'column_settings' }), update({ runMode: 'column_settings', model: '' }), update({ runMode: 'column_settings', effort: 'high' }), update({ profile: 'p', model: 'x' }), update({ profile: 'p', runMode: 'agent_override' }), update({ profile: '', model: 'opus' }),
  update({ profile: 'p', permissionMode: 'auto' }), update({ runMode: 'column_settings', permissionMode: 'auto' }), update({ profile: 'p', effort: 'high' }), update({ profile: 'p', agent: 'codex' }),
  update({ description: 'D', descriptionEdits: [{ find: 'a', replace: '' }] }), update({ description: 'D', appendDescription: '' }), update({ descriptionEdits: [{ find: 'a', replace: '' }], appendDescription: 'x' }),
  update({ agent: 'nobody' }), update({ agent: 'codex', effort: 'XHigh' }), update({ model: 'Opus 4.8' }), update({ model: 'Opus 4.7' }), update({ model: ' ' }),
  update({ effort: 'nope' }, PINNED), update({ effort: 'nope', taskId: '#2' }, PINNED), update({ effort: 'nope', taskId: 't3' }, PINNED), update({ effort: 'nope', taskId: '2', agent: '' }, PINNED), update({ effort: 'nope', taskId: '9' }, PINNED), update({ effort: 'nope', taskId: '2', project: 'website' }, PINNED), update({ effort: 'nope' }, BROKEN),
  // The task can be read and its column cannot, so neither names an agent.
  update({ effort: 'nope' }, board(task('t1', 1, 'Code Review', 'codex'), 'ALTER TABLE swimlanes RENAME TO gone')),
  update({ description: LONG }, {}, { raw: true }), update({ description: LONG, labels: [] }, {}, { raw: true }), update({ title: 'N' }, answers('update_task', { success: false })),
];

const LISTED = { id: 'i', displayId: 7, title: 'T', description: '', column: 'Merge', position: 0, labels: [] };
const COLUMNS = [
  { name: 'To Do', role: 'todo', taskCount: 3 }, { name: 'Plan', role: null, taskCount: 0, sessionTarget: 'isolated', description: 'Plans it.', planApproval: 'manual', personGate: true },
  { name: 'Auto', role: null, taskCount: 1, description: '', planApproval: 'automatic' }, { name: 'Done', role: 'done', taskCount: 0, completedCount: 12 },
];
const TASKS = [
  LISTED, { ...LISTED, agentState: 'running', labels: ['a', 'b'], description: 'Short.', position: 1 }, { ...LISTED, agentState: 'none', description: 'x'.repeat(100) }, { ...LISTED, agentState: 'suspended', description: `${'x'.repeat(99)}\u{1F600}` },
];
const HITS = [{ ...LISTED, status: 'active', labels: ['a'], description: 'y'.repeat(101) }, { ...LISTED, status: 'completed' }];
const ITEMS = [{ id: 'b', title: 'B', description: 'Text', priority: 1, priorityLabel: 'Low', labels: ['c'] }, { id: 'c', title: 'C', description: '', priority: 0, priorityLabel: 'None', labels: [] }];
const found = (tasks: unknown[], backlog: unknown[], scope: string): World => answers('search_tasks', { data: { tasks, backlog, totalActive: 1, totalCompleted: 4, totalBacklog: 2, scope } });
const READS: Input[] = [
  ...[{ data: COLUMNS }, { data: [] }, { success: false, error: 'No.' }, { success: false }, { throws: 'boom' }].map((answer): Input => ['kangentic_list_columns', {}, answers('list_columns', answer), {}]),
  ['kangentic_list_columns', { project: 'website' }, answers('list_columns', { data: COLUMNS }), {}],
  ...[{ data: TASKS }, { data: [] }, { success: false, error: 'No.' }].flatMap((answer) => [{}, { column: 'Merge', project: 'website' }, { column: '' }].map((args): Input => ['kangentic_list_tasks', args, answers('list_tasks', answer), {}])),
  ...[undefined, 'both', 'board', 'backlog'].flatMap((scope): Input[] => [[HITS, ITEMS], [HITS, []], [[], ITEMS], [[], []]].map(([tasks, backlog]) => ['kangentic_search_tasks', { query: 'q"', scope, status: scope && 'active' }, found(tasks, backlog, scope ?? 'both'), {}])),
  ['kangentic_search_tasks', { query: '' }, answers('search_tasks', { success: false, error: 'No.' }), {}],
  ...[{}, { id: '', branch: '', title: '' }, { project: 'nope' }, { displayId: 1 }, { prNumber: 0 }, { id: 'x' }, { branch: 'b', project: 'website' }, { title: 't', project: 'nope' }].map((args): Input => ['kangentic_find_task', args, {}, {}]),
  ['kangentic_get_current_task', {}, {}, { taskId: 'task-1', sessionId: 'session-1' }], ['kangentic_get_current_task', { cwd: '/x', branch: 'b' }, answers('get_current_task', { success: false }), {}],
];

const moving = (args: Record<string, unknown>, world: World = {}): Input => ['kangentic_move_task_to_project', { taskId: '1', targetProject: 'website', ...args }, world, {}];
// The other project has a database of its own here, because a move writes to it.
const HERE: World = { sql: { [OWN]: [task('t1', 1), task('t2', 2, 'Merge')], [OTHER]: [] } };
const MOVES: Input[] = [
  moving({ targetProject: 'nope', project: 'gone' }), moving({ project: 'nope' }), moving({ targetProject: ' ' }), moving({ project: 'Website' }), moving({}, { projectsFail: 'disk I/O error' }), moving({}, { gone: [OTHER] }),
  moving({}, { ...HERE, moved: { success: false, error: 'Column "nope" not found. Available columns: To Do, Planning, Executing, Code Review, Testing, Merge, Done. (Backlog is not a board column - pass column: "Backlog" to create_task to create a backlog item.)' } }),
].map((input): Input => (input[2].moved ? [input[0], { ...input[1], column: 'nope' }, input[2], input[3]] : input));
MOVES.push(
  moving({ taskId: '9' }, { ...HERE, moved: { success: false, error: 'Task "9" not found' } }), moving({ taskId: '#2' }, { ...HERE, moved: { success: false, error: 'Only tasks in a To Do column can be moved to another project. Task #2 is in "Merge". Move it to To Do first.' } }),
  moving({ column: 'merge' }, { ...HERE, moved: { message: 'Moved "Task 1" (was #1) to the Merge column (now #1, id: ID).' } }), moving({ taskId: 't1' }, { ...HERE, moved: { message: 'Moved "Task 1" (was #1) to the To Do column (now #1, id: ID).' } }),
  moving({}, { ...HERE, artifacts: 1, kept: 'Task #1 has local artifacts, which cannot move to another project. Keep the task here, or ask the owner to delete its artifacts first.' }), moving({}, { ...HERE, artifacts: { refused: 'The host is away.' }, kept: "Task #1's local artifacts could not be checked, so it was not moved: The host is away." }),
  moving({}, { ...HERE, artifacts: { throws: 'EIO: i/o error' }, kept: { throws: 'EIO: i/o error' } }), moving({}, { ...BROKEN, kept: { throws: 'no such table: tasks' } }),
);

/** A new task's id is another one each time. */
async function moved(...input: Input): Promise<unknown> {
  const text = JSON.stringify(await called(...input));
  return JSON.parse(text.replace(/(now #\d+, id: )[0-9a-f-]{36}/, '$1ID'));
}

type Given = Omit<SpawnOverrideValidationInput, 'cliPathOverrides'>;
/** Whether the call may start a task, and how long it waited when nobody answered. */
async function validated(given: Given, agents: AgentFacts[], discoveredModelsByAgent: Record<string, string[]>, listing: 'answers' | 'fails' | 'hangs'): Promise<unknown> {
  open({ agents, listing });
  const real = globalThis.setTimeout;
  let waited: number | null = null;
  if (listing === 'hangs') globalThis.setTimeout = ((run: () => void, delay: number) => { waited = delay; void real(run, 0); return {}; }) as typeof setTimeout;
  try { return { rejection: await validateSpawnOverrides({ ...given, cliPathOverrides: {}, discoveredModelsByAgent }), waited }; } finally { globalThis.setTimeout = real; }
}
const CAPABLE: AgentFacts[] = [
  { name: 'claude', capabilities: { models: ['claude-opus-4-8[1m]', 'claude-opus-4-8', 'b-1-20251001', '\u{1F600}-1', '\uFF5E-1'], effortLevels: ['low', 'High'] } },
  { name: 'codex', capabilities: { supportsModelOverride: false, effortLevels: ['low'] } }, { name: 'droid', capabilities: { effortLevels: ['off'], effortLevelsByModel: { 'glm-5': ['on'] }, sessionEffortFollowsModel: true } }, { name: 'warp' },
];
const spawn = (given: Given, discovered: Record<string, string[]> = {}, listing: 'answers' | 'fails' | 'hangs' = 'answers'): [Given, AgentFacts[], Record<string, string[]>, typeof listing] => [given, CAPABLE, discovered, listing];

/** A key that is spelled wrong has to reach the command, which refuses it. An account id never does. */
const ODD_KEYS: Input[] = [
  ['kangentic_update_column', { column: 'Executing', firstMessageFilter: { priorites: ['High'] } }, {}, {}],
  create({ artifacts: [{ url: 'https://a.example', accountId: 'acc', account_id: 'acc' }] }),
];

export default {
  'task-calls': { call: called, inputs: [...CREATES, ...UPDATES, ...READS, ...ODD_KEYS] },
  'task-relocations': { call: moved, inputs: MOVES },
  'agent-state-columns': { call: (state?: TaskAgentState) => columnWithAgentState('Column', state), inputs: [['running'], ['starting'], ['queued'], ['suspended'], ['none']] },
  'spawn-overrides': {
    call: validated,
    inputs: [
      spawn({}), spawn({ agentOverride: 'x', modelOverride: 'y' }), spawn({ agentOverride: 'claude' }), spawn({ agentOverride: '', modelOverride: '  ', effortOverride: null }),
      spawn({ modelOverride: 'c-1' }), spawn({ modelOverride: ' CLAUDE-OPUS-4-8 ' }), spawn({ modelOverride: 'claude-opus-4-8-20260101' }), spawn({ modelOverride: 'b-1' }), spawn({ modelOverride: 'fable' }), spawn({ modelOverride: 'c-1' }, { claude: ['c-1[1m]'], codex: ['z-1'] }), spawn({ modelOverride: 'd-1' }, { claude: ['c-1', 'b-1-20251001'] }),
      spawn({ modelOverride: 'x-1', agentOverride: 'codex' }), spawn({ modelOverride: 'x-1', taskAgentOverride: 'codex', laneAgentOverride: 'claude' }), spawn({ modelOverride: 'x-1', laneAgentOverride: 'codex', projectDefaultAgent: 'claude' }), spawn({ modelOverride: 'x-1', projectDefaultAgent: 'codex' }), spawn({ modelOverride: 'x-1', projectDefaultAgent: '' }),
      spawn({ modelOverride: 'x-1', agentOverride: 'droid' }), spawn({ modelOverride: 'x-1', agentOverride: 'warp', effortOverride: 'y' }), spawn({ modelOverride: 'x-1', projectDefaultAgent: 'gone' }),
      spawn({ effortOverride: 'HIGH' }), spawn({ effortOverride: ' max ' }), spawn({ effortOverride: 'high', projectDefaultAgent: 'codex' }), spawn({ effortOverride: 'x', agentOverride: 'droid' }), spawn({ effortOverride: 'x', modelOverride: 'glm-5', agentOverride: 'droid' }), spawn({ effortOverride: 'x', modelOverride: 'glm-6', agentOverride: 'droid' }), spawn({ effortOverride: 'x', modelOverride: 'c-1' }),
      spawn({ modelOverride: 'c-1' }, {}, 'fails'), spawn({ modelOverride: 'c-1' }, {}, 'hangs'), spawn({ agentOverride: 'x' }, {}, 'hangs'),
      spawn({ modelOverride: 'b-1[1m]' }), spawn({ modelOverride: 'claude-opus-4-8[1M]' }),
    ],
  },
};
