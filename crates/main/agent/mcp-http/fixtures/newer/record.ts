// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../record/no-builtin-modules';
import artifacts from '../record/artifacts';
import { buildServerInstructions } from '../../../../../../src/main/agent/mcp-http/server-instructions';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import type { DesignRole } from '../../../../../../src/main/artifacts/design-roles';
import { registerTaskTools } from '../../../../../../src/main/agent/mcp-http/task-tools';
import { makeTaskCounter } from '../../../../../../src/main/agent/mcp-http/handler-helpers';
import { takeAwayDisk } from '../record/empty-disk';
import { board, BROKEN, called, create, ORBIT, task, type Input, type Request } from '../record/tasks';
import { marked, type Marks } from '../record/tools';
import { listTools, open, OTHER, OWN, type World } from '../record/world';
import { withoutBoards } from './without-boards';

takeAwayDisk();

// What the server tells an agent when it connects.

interface Panes { taskId: string; projectId: string | null; url: string | null; alive: boolean }
function instructions(world: World, browser: { owner?: string; panes?: Panes[] } | null, role: DesignRole, canStartWorkflows: boolean): string {
  browserPaneRegistry.list = () => (browser?.panes ?? []) as unknown as ReturnType<typeof browserPaneRegistry.list>;
  return withoutBoards(buildServerInstructions(open(world).resolver, { browserAutomationEnabled: browser !== null, designRole: role, browserOwner: browser?.owner, canStartWorkflows }));
}
const pane = (taskId: string, url: string | null, projectId: string | null = OWN, alive = true): Panes => ({ taskId, url, projectId, alive });
const many = (count: number, name: (index: number) => string): World => ({
  projects: Array.from({ length: count }, (_, index) => ({ id: index === 1 ? OWN : `id-${index}`, name: name(index) })),
});

/** One tool as an agent reads it. What it says about several boards of a project comes with a change of its own. */
async function moveTool(): Promise<unknown> {
  const tools = await listTools((server) => registerTaskTools(server, {} as never, makeTaskCounter(), undefined, null, null)) as { name: string; description: string; inputSchema: { properties: Record<string, unknown> } }[];
  const tool = tools.find(({ name }) => name === 'kangentic_move_task_to_project');
  if (!tool?.inputSchema.properties.board) throw new Error('no board');
  delete tool.inputSchema.properties.board;
  for (const [from, to] of [['between boards or columns of one project', 'between columns of one project'], [' Pass `board` when the target project has several.', '']]) {
    if (tool.description.split(from).length !== 2) throw new Error(`not there once: ${from}`);
    tool.description = tool.description.replace(from, to);
  }
  return tool;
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

/** A new task's id is another one each time. The boards of one project come with a change of their own. */
async function moved(...input: Input): Promise<unknown> {
  const text = JSON.stringify(await called(...input));
  return JSON.parse(text.replace(/(now #\d+, id: )[0-9a-f-]{36}/, '$1ID').replace('between columns or boards within', 'between columns within'));
}

export default {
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
