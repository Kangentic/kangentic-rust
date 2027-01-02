// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../record/no-builtin-modules';
import { takeAwayDisk } from '../record/empty-disk';
import artifacts from '../record/artifacts';
import { buildServerInstructions } from '../../../../../../src/main/agent/mcp-http/server-instructions';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import type { DesignRole } from '../../../../../../src/main/artifacts/design-roles';
import { registerTaskTools } from '../../../../../../src/main/agent/mcp-http/task-tools';
import { makeTaskCounter } from '../../../../../../src/main/agent/mcp-http/handler-helpers';
import { board, BROKEN, called, create, ORBIT, task, type Input, type Request } from '../record/tasks';
import { resolve } from '../record/basics';
import { registerProjectTools } from '../../../../../../src/main/agent/mcp-http/project-tools';
import { registerBoardTools } from '../../../../../../src/main/agent/mcp-http/board-tools';
import { registerGroupTools } from '../../../../../../src/main/agent/mcp-http/group-tools';
import { PLACE_TOOLS, READ_TOOLS, WORKFLOW_TOOLS, WRITE_TOOLS } from '../record/newer-tools';
import { argumentsOf, called as calledWith, LISTED, marked, NOBODY, nothing, PLANNING_CALLS, type Input as ToolInput, type Marks } from '../record/tools';
import { callTool, collect, listTools, open, OTHER, OWN, type Answer, type World } from '../record/world';

takeAwayDisk();

// What the server tells an agent when it connects.

interface Panes { taskId: string; projectId: string | null; url: string | null; alive: boolean }
function instructions(world: World, browser: { owner?: string; panes?: Panes[] } | null, role: DesignRole, canStartWorkflows: boolean): string {
  browserPaneRegistry.list = () => (browser?.panes ?? []) as unknown as ReturnType<typeof browserPaneRegistry.list>;
  return buildServerInstructions(open(world).resolver, { browserAutomationEnabled: browser !== null, designRole: role, browserOwner: browser?.owner, canStartWorkflows });
}
const pane = (taskId: string, url: string | null, projectId: string | null = OWN, alive = true): Panes => ({ taskId, url, projectId, alive });
const many = (count: number, name: (index: number) => string): World => ({
  projects: Array.from({ length: count }, (_, index) => ({ id: index === 1 ? OWN : `id-${index}`, name: name(index) })),
});

/** One tool as an agent reads it. */
async function moveTool(): Promise<unknown> {
  const tools = await listTools((server) => registerTaskTools(server, {} as never, makeTaskCounter(), undefined, null, null)) as { name: string }[];
  return tools.find(({ name }) => name === 'kangentic_move_task_to_project');
}

const moving = (args: Record<string, unknown>, world: World = {}, request: Request = {}): Input => ['kangentic_move_task_to_project', { taskId: '1', targetProject: 'website', ...args }, world, request];
// The other project has a database of its own here, because a move writes to it.
const ROWS = [task('t1', 1), task('t2', 2, 'Merge'), task('t3', 3, 'Done'), task('t4', 4, 'Merge'), `INSERT INTO sessions (id, task_id, session_type, command, cwd, status, started_at) VALUES ('s1', 't4', 'claude_agent', 'claude', '/repos/kangentic', 'suspended', '2026-01-01T00:00:00.000Z')`];
const HERE: World = { sql: { [OWN]: ROWS, [OTHER]: [] } };
const landed = (title: string, number: number, column: string): World => ({ ...HERE, moved: { message: `Moved "${title}" (was #${number}) to the ${column} column (now #1, id: ID).` } });
const found = (...described: NonNullable<World['described']>): World => ({ ...HERE, described });
const MOVES: Input[] = [
  moving({ targetProject: 'nope', project: 'gone' }), moving({ project: 'nope' }), moving({ targetProject: ' ' }), moving({ project: 'Website' }), moving({}, { projectsFail: 'disk I/O error' }), moving({}, { gone: [OTHER] }),
  moving({ column: 'nope' }, found({ error: 'Column "nope" not found. Available columns: To Do, Planning, Executing, Code Review, Testing, Merge, Done. (Backlog is not a board column - pass column: "Backlog" to create_task to create a backlog item.)' })),
  moving({ taskId: '9' }, found({ error: 'Task "9" not found' })), moving({ taskId: '3' }, found({ error: 'Task #3 is Done and cannot be moved to another project. Move it to To Do first if it has more work.' })),
  moving({ taskId: '#2' }, landed('Task 2', 2, 'To Do')), moving({ column: 'merge' }, landed('Task 1', 1, 'Merge')), moving({ taskId: 't1' }, landed('Task 1', 1, 'To Do')),
  moving({}, { ...found({ error: 'Task #1 has local artifacts, which cannot move to another project. Keep the task here, or ask the owner to delete its artifacts first.' }), artifacts: 1 }),
  moving({}, { ...found({ error: "Task #1's local artifacts could not be checked, so it was not moved: The host is away." }), artifacts: { refused: 'The host is away.' } }),
  moving({}, { ...found({ throws: 'EIO: i/o error' }), artifacts: { throws: 'EIO: i/o error' } }), moving({}, { ...BROKEN, described: [{ throws: 'no such table: tasks' }] }),
  // Started, and its agent is the caller, or nobody can be asked.
  moving({ taskId: '4' }, found({ error: 'You are working on task #4, and the move would end your session. Ask the user to have a Command Terminal move it.' }), { taskId: 't4', sessionId: 'session-1' }),
  moving({ taskId: '4' }, found({ deed: 'one' })), moving({ taskId: '4' }, found({ deed: 'one' }), { taskId: 'task-1', sessionId: '' }),
];

/** A text that names another project, for a column that may start an agent. */
const ROUTED: Input[] = [
  create({ title: 'orbit-api: fix', column: 'executing' }, ORBIT), create({ title: 'orbit-api: fix', project: ' ', column: 'Merge' }, ORBIT), create({ description: 'It says orbit-api somewhere.', column: 'Merge' }, ORBIT),
  create({ title: 'design-kit-2', description: 'orbit-api and in the Website board', column: 'Merge' }, ORBIT), create({ title: 'orbit-api', column: 'Mer]ge\n2' }, { ...ORBIT, ...board(`UPDATE swimlanes SET name = 'Mer]ge\n2' WHERE name = 'Merge'`) }),
];

/** A new task's id is another one each time. */
async function moved(...input: Input): Promise<unknown> {
  const text = JSON.stringify(await called(...input));
  return JSON.parse(text.replace(/(now #\d+, id: )[0-9a-f-]{36}/, '$1ID'));
}

// A project with several boards: what the tools that read say of them, and what names a board or a group and no project.

async function readTools(): Promise<unknown> {
  const sets = await Promise.all(['task', 'automation', 'profile', 'project'].map((set) => listTools((server) => LISTED[set](server, nothing(), NOBODY)) as Promise<{ name: string }[]>));
  return sets.flat().filter(({ name }) => name === 'kangentic_list_projects' || READ_TOOLS.includes(name));
}
/** The tools that change projects, groups and boards, in the order the app registers them. */
async function placeTools(): Promise<unknown> {
  const tools = await listTools((server) => {
    LISTED.project(server, nothing(), NOBODY);
    registerBoardTools(server, nothing(), null);
    registerGroupTools(server, nothing(), null);
  }) as { name: string }[];
  return tools.filter(({ name }) => name === 'kangentic_register_project' || PLACE_TOOLS.includes(name));
}
type Called = [string, string, Record<string, unknown>, World];
const answering = (command: string, answer: Answer): World => ({ answers: { [command]: answer } });
const LISTED_TASK = { id: 'i', displayId: 7, title: 'T', description: '', column: 'Merge', position: 0, labels: [] };
const COLUMN = { role: null, taskCount: 0 };
const TWO_BOARDS = [{ ...COLUMN, name: 'To Do', role: 'todo', board: 'Default' }, { ...COLUMN, name: 'Merge', board: 'Default' }, { ...COLUMN, name: 'To Do', role: 'todo', board: 'Bugfix' }];
const HITS = [{ ...LISTED_TASK, board: 'Bugfix', status: 'active' }, { ...LISTED_TASK, board: 'Default', status: 'completed' }, { ...LISTED_TASK, status: 'completed' }];
const BOARD_READS: Called[] = [
  ['task', 'kangentic_list_columns', { board: 'Bugfix' }, answering('list_columns', { data: [] })], ['task', 'kangentic_list_columns', { board: '' }, answering('list_columns', { success: false, error: 'No.' })], ['task', 'kangentic_list_columns', {}, answering('list_columns', { data: TWO_BOARDS })],
  ['task', 'kangentic_list_tasks', { board: 'Bugfix', column: 'Merge' }, answering('list_tasks', { data: [] })], ['task', 'kangentic_list_tasks', { board: 'Bugfix' }, answering('list_tasks', { data: [] })],
  ['task', 'kangentic_list_tasks', {}, answering('list_tasks', { data: [{ ...LISTED_TASK, board: 'Bugfix', agentState: 'running' }, { ...LISTED_TASK, board: 'Default' }, LISTED_TASK] })],
  ['task', 'kangentic_search_tasks', { query: 'q', board: 'Bugfix' }, answering('search_tasks', { success: false, error: 'No.' })], ['task', 'kangentic_search_tasks', { query: 'q' }, answering('search_tasks', { data: { tasks: HITS, backlog: [], totalActive: 1, totalCompleted: 2, totalBacklog: 0, scope: 'both' } })],
  ['task', 'kangentic_board_summary', { board: 'Bugfix' }, {}], ['task', 'kangentic_get_column_detail', { column: 'Merge', board: 'Bugfix' }, {}],
  ['automation', 'kangentic_list_automations', { board: 'Bugfix' }, {}], ['automation', 'kangentic_list_automations', { board: 'Bugfix', column: 'Merge' }, {}],
  ['automation', 'kangentic_get_automation_runs', { board: 'Bugfix', limit: 3 }, {}], ['automation', 'kangentic_get_automation_runs', { board: 'Bugfix', task: '1', column: 'Merge' }, {}],
  ['profile', 'kangentic_list_board_profiles', { board: 'Bugfix' }, answering('list_board_profiles', { data: [] })],
];

const AGENT = { taskId: 'task-1', sessionId: 'session-1' };
const PLANNED: ToolInput[] = [
  ...PLANNING_CALLS,
  ...[{}, { project: '' }, { project: ' ' }, { project: 'Kangentic' }, { project: 'website' }].flatMap((on): ToolInput[] => [
    ['workflow', 'kangentic_save_workflow', { tasks: [{ key: 'k', title: 'T', board: 'Bugfix' }], ...on }, {}, AGENT], ['workflow', 'kangentic_add_workflow_task', { workflow: 'w', title: 'T', board: 'Bugfix', ...on }, {}, AGENT],
  ]),
];

const SECOND = (id: string, name: string): string => `INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('${id}', '${name}', 1, 0, 't')`;
const group = (id: string, name: string, position: number): NonNullable<World['groups']>[number] => ({ id, name, position, is_collapsed: false });
// The tools that write say which board they mean. Without a board and a project it is the one of the caller's task.

async function writeTools(): Promise<unknown> {
  const sets = await Promise.all(['task', 'automation', 'profile', 'session'].map((set) => listTools((server) => LISTED[set](server, nothing(), NOBODY)) as Promise<{ name: string }[]>));
  return sets.flat().filter(({ name }) => WRITE_TOOLS.includes(name));
}
const setOf = (name: string): string => (/automation/.test(name) ? 'automation' : /profile/.test(name) ? 'profile' : /backlog/.test(name) ? 'session' : 'task');
const WRITES: ToolInput[] = WRITE_TOOLS.filter((name) => name !== 'kangentic_create_task').flatMap((name) => {
  const set = setOf(name);
  // A profile's update needs something to change.
  const least = { ...argumentsOf(set, name, 'least'), ...(name === 'kangentic_update_board_profile' ? { name: 'n' } : {}) };
  return [
    { ...argumentsOf(set, name, 'all'), project: '' }, least, { ...least, board: 'Bugfix' }, { ...least, board: '', project: ' ' }, { ...least, project: 'Kangentic' }, { ...least, board: 'Bugfix', project: 'website' },
  ].map((args): ToolInput => [set, name, args, {}, AGENT]);
});

const SEVERAL = [
  SECOND('bug', 'Bugfix'),
  ...([['bug-z', 'To Do', "'todo'", 'NULL'], ['bug-t', 'Triage', 'NULL', "'codex'"]]).map(([id, name, role, agent], position) => `INSERT INTO swimlanes (id, board_id, name, role, position, color, icon, agent_override, created_at) VALUES ('${id}', 'bug', '${name}', ${role}, ${position}, '#123456', 'circle', ${agent}, 't')`),
];
const TWO = board(...SEVERAL);
const BY_TASK: Request = { taskId: 'task-1', sessionId: 'session-1' };
const refusing = (boardRefusal: string, world: World = TWO): World => ({ ...world, boardRefusal });
const WHICH = 'This project has several boards: "Default", "Bugfix". Pass `board` with the one the user means, or ask them which. No task was created.';
const NO_SUCH = 'No board named "nope". This project\'s boards: "Default", "Bugfix". No task was created.';
/** Which board a new task goes to is asked before its column and its agent are looked up, because both are of that board. */
const CREATED: Input[] = [
  create({}, {}, BY_TASK), create({ board: 'Default', description: 'D', column: 'Merge', priority: 1 }, {}, BY_TASK), create({ board: 'bugfix', column: 'Triage' }, TWO), create({ board: 'bug', project: 'Kangentic' }, TWO, BY_TASK),
  create({}, refusing(WHICH)), create({ project: 'Kangentic' }, refusing(WHICH), BY_TASK), create({ board: 'nope' }, refusing(NO_SUCH)), create({ board: 'nope', column: 'Triage', effortOverride: 'nope' }, refusing(NO_SUCH)),
  create({ column: 'backlog' }, TWO), create({ column: 'Backlog', board: 'nope' }, TWO), create({ column: 'backlog', agentOverride: 'nobody', board: 'Bugfix' }, TWO),
  create({ agentOverride: 'nobody', board: 'nope' }, refusing(NO_SUCH)), create({ runMode: 'agent_override', profile: 'p', board: 'nope' }, refusing(NO_SUCH)),
  // A column that starts an agent, on this board and not on the other.
  create({ title: 'orbit-api: fix', column: 'Triage', board: 'Bugfix' }, { ...ORBIT, ...TWO }), create({ title: 'orbit-api: fix', column: 'Triage', board: 'Default' }, { ...ORBIT, ...TWO }), create({ title: 'orbit-api: fix', column: 'Merge', board: 'Bugfix' }, { ...ORBIT, ...TWO }),
  create({ effortOverride: 'xhigh', column: 'Triage', board: 'Bugfix' }, TWO), create({ effortOverride: 'xhigh', column: 'Triage', board: 'Default' }, TWO),
  create({}, board('DROP TABLE boards')),
];

const PLACES: World = {
  projects: [{ id: OWN, name: 'Kangentic' }, { id: 'b1', name: 'billing', group_id: 'g1' }, { id: 'b2', name: 'Billing', group_id: 'g1' }, { id: 's', name: 'storefront', group_id: 'g2' }, { id: 'x', name: 'lost', group_id: 'gone' }],
  groups: [group('g2', ' Client work ', 0), group('g1', 'Money', 1), group('g3', 'Empty', 2)],
  sql: {
    [OWN]: [SECOND('bug', 'Bugfix')], b1: [SECOND('r1', 'Refunds')], b2: [SECOND('r2', 'Refunds'), "UPDATE boards SET name = 'Work' WHERE is_home = 1"],
    s: [SECOND('c', 'Client work'), SECOND('m', 'Empty')], x: ["UPDATE boards SET name = 'Only one' WHERE is_home = 1"],
  },
};
const SELECTORS = ['bugfix', 'BUG', 'bug', 'Refunds', 'r1', 'Work', 'default', 'Only one', 'client WORK', 'g2', 'Money', 'Empty', 'nope'];

async function listedPlaces(world: World): Promise<unknown> {
  const { resolver, log } = open(world);
  return { result: await callTool(collect((server) => registerProjectTools(server, resolver)), 'kangentic_list_projects', {}), log };
}
const UNREADABLE: World = { ...PLACES, sql: { ...PLACES.sql, [OWN]: ['ALTER TABLE boards RENAME COLUMN name TO gone'] } };

export default {
  'read-tools': { call: readTools, inputs: [[]] },
  'read-calls': { call: (set: string, name: string, args: Record<string, unknown>, world: World) => calledWith(set, name, args, world, NOBODY), inputs: BOARD_READS },
  'place-tools': { call: placeTools, inputs: [[]] },
  'write-tools': { call: writeTools, inputs: [[]] },
  'write-calls': { call: calledWith, inputs: WRITES },
  'creates-on-boards': { call: called, inputs: CREATED },
  'workflow-tools': { call: async () => (await listTools((server) => LISTED.workflow(server, nothing(), NOBODY)) as { name: string }[]).filter(({ name }) => WORKFLOW_TOOLS.includes(name)), inputs: [[]] },
  'workflow-calls': { call: calledWith, inputs: PLANNED },
  'places-named': { call: resolve, inputs: [...SELECTORS.map((selector) => [PLACES, selector]), [UNREADABLE, 'Refunds'], [UNREADABLE, 'Money']] },
  'places-listed': { call: listedPlaces, inputs: [[PLACES], [{ groups: [group('g1', 'Alone', 0)] }], [UNREADABLE]] },
  ...artifacts,
  'move-tool': { call: moveTool, inputs: [[]] },
  'task-relocations': { call: moved, inputs: MOVES },
  'task-routing': { call: called, inputs: ROUTED },
  'server-instructions': {
    call: instructions,
    inputs: [
      // The agent that plans one workflow.
      [{}, null, 'unset', false],
      [{}, null, 'unset', true], [{ projects: [] }, null, 'unset', true], [{ projects: [] }, { panes: [pane('t', 'http://a', 'x')] }, 'outside', true],
      [{}, {}, 'drawer', true], [{}, {}, 'task_agent', true],
      [{}, { owner: 't1', panes: [pane('t1', 'http://localhost:1'), pane('t2', null, OTHER), pane('t3', 'x', OWN, false)] }, 'unset', true],
      [{}, { panes: [pane('t1', null)] }, 'unset', true], [{}, { panes: [pane('t1', `http://a/${'b'.repeat(80)}`), pane('t2', '')] }, 'unset', true],
      [{}, { panes: Array.from({ length: 7 }, (_, index) => pane(`t${index}`, `http://a/${index}`)) }, 'unset', true],
      [{}, { panes: [pane('t1', `${'a'.repeat(76)}\u{1F600}${'b'.repeat(9)}`)] }, 'unset', true],
      [{}, { owner: 't1', panes: [pane('design-agent::t1', 'http://hidden'), pane('t1', 'http://shown')] }, 'unset', true],
      [{}, { owner: 'design-agent::t1', panes: [pane('design-agent::t1', 'http://hidden')] }, 'drawer', true],
      [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: '/srv/r' } }] }, {}, 'unset', true],
      [many(20, (index) => `Project ${index}`), null, 'unset', true], [many(21, (index) => `Project ${index}`), null, 'unset', true], [many(25, (index) => `${index} ${'long name '.repeat(8)}`), {}, 'unset', true],
      [many(2, () => 'Bad]\r\nname'), null, 'unset', true], [{}, { panes: [pane('t1', `http://a/${'b'.repeat(71)}`)] }, 'unset', true],
      [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: `/srv/${'r'.repeat(4000)}` } }, { id: OTHER, name: 'Website', path: '/repos/website' }] }, {}, 'unset', true],
    ],
  },
  'background-marks': {
    call: marked,
    inputs: [
      ['s', [{ shellId: 'a1', outcome: 'marked' }, { shellId: 'b2', outcome: 'already-marked' }, { shellId: 'c3', outcome: 'pending' }], ['a1', 'b2', 'a1', 'c3']],
    ] as [string | undefined, Marks, string[]][],
  },
};
