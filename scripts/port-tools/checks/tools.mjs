/**
 * Every tool for agents: how both programs list it, what it answers to the same calls, what it leaves in the database
 * and in the files, and what it says to wrong input. The tools of the browser panes are listed here, and what they
 * answer is compared by the check of the browser.
 */
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';
import { foldersOf, makeHome, makeProject, openProject, startProgram } from '../program.mjs';
import { until } from '../relay.mjs';
import { calm, plain, readDatabase, report, reportEnds, reportLeft, stored } from '../stored.mjs';
import { ACCEPTS, findToolServer, forgetToolServer, openToolServer, send, textOf } from '../tool-server.mjs';

const NOBODY = '00000000-0000-4000-8000-000000000000';
const PROJECTS = ['Harbor', 'Lantern'];
const NOT_YET_OPENED = 'Wharf';
const AGENT_OF_A_TASK = 'agent of a task';
const ONE_COLUMN = { routeStart: 'Executing', routeLast: 'Executing', wait: ['Executing'] };
const CALLERS = { agent: undefined, 'answer agent': 'answer-chat-1', 'workflow agent': `workflow-${NOBODY}` };

/** What a call may name of what earlier calls made, read from the program's own database. */
function lookup(home, project) {
  const { data } = foldersOf(home);
  const one = (sql, ...values) => readDatabase(path.join(data, 'projects', `${project.id}.db`), (database) => {
    const row = database.prepare(sql).get(...values);
    return row ? Object.values(row)[0] : NOBODY;
  });
  return {
    project,
    folder: project.path,
    home,
    task: (title) => one('SELECT id FROM tasks WHERE title = ?', title),
    backlog: (title) => one('SELECT id FROM backlog_tasks WHERE title = ?', title),
    workflow: (title) => one('SELECT id FROM workflows WHERE title = ?', title),
    artifact: (title) => {
      const own = path.join(project.path, '.kangentic', 'artifacts', one('SELECT id FROM tasks WHERE title = ?', title));
      return fs.existsSync(own) ? fs.readdirSync(own)[0] ?? 'none' : 'none';
    },
    count: (sql) => Number(one(sql)),
    // The search keeps each conversation when its queue comes to it, which can be long after the turn.
    lostConversations: () => Number(one('SELECT count(*) FROM sessions WHERE agent_session_id NOT IN (SELECT agent_session_id FROM transcript_archive_state)')),
    attachment: (name) => one('SELECT id FROM task_attachments WHERE filename = ?', name),
    session: (title) => one('SELECT s.id FROM sessions s JOIN tasks t ON t.id = s.task_id WHERE t.title = ? ORDER BY s.rowid DESC', title),
  };
}

/**
 * A call: the tool, its input or what gives it from what is there by then, and the task whose agent asks when it is not
 * just any agent. `until` waits for a row instead, `rest` lets started work end, and `listAs` lists what the agent of
 * that task is offered.
 */
const CALLS = [
  // The board as it is, and tasks.
  ['list_projects', {}],
  ['list_columns', {}],
  ['board_summary', {}],
  ['get_column_detail', { column: 'Planning' }],
  ['get_column_detail', { column: 'Nowhere' }],
  ['create_task', { title: 'First task', description: 'Reads **markdown**.', priority: 2, labels: ['bug', { name: 'ui', color: '#ff0000' }] }],
  ['create_task', { title: 'Second task', labels: [], branchName: 'feature/second', baseBranch: 'main', agentOverride: 'claude', permissionMode: 'plan' }],
  ['create_task', { title: 'Third task', prUrl: 'https://example.invalid/owner/repo/pull/12', prNumber: 12, artifacts: [{ url: 'https://example.invalid/page', name: 'A page' }] }],
  ['create_task', { title: 'Fourth task', runMode: 'agent_override', automationsDisabled: true, autoCommand: '/check' }],
  ['create_task', ({ folder }) => ({ title: 'With a file', attachments: [{ filePath: path.join(folder, 'README.md') }, { filePath: path.join(folder, 'src', 'main.ts'), filename: 'renamed.ts' }] })],
  ['create_task', ({ folder }) => ({ title: 'With no file', attachments: [{ filePath: path.join(folder, 'absent.md') }] })],
  ['create_task', { title: 'A contradiction', runMode: 'column_settings', modelOverride: 'opus' }],
  ['create_task', { title: 'Another one', profile: 'Fast', effortOverride: 'high' }],
  ['create_task', { title: 'No such agent', agentOverride: 'nobody' }],
  ['create_task', { title: 'No such column', column: 'Nowhere' }],
  ['create_task', { title: 'Into the last one', column: 'Done' }],
  ['create_task', { title: 'Branch that is out', branchName: 'main' }],
  ['create_task', { title: 'Fix the lamp in Lantern', description: 'Add it to the Lantern board.' }],
  ['create_task', { title: 'On the other board', project: 'Lantern' }],
  ['create_task', { title: 'On no board', project: 'Nobody' }],
  ['create_task', { title: 'Later', column: 'Backlog', priority: 3, labels: ['later'] }],
  ['create_task', { title: 'Much later', column: 'backlog', description: 'Some day.' }],
  ['list_tasks', {}],
  ['list_tasks', { column: 'To Do' }],
  ['list_tasks', { column: 'Nowhere' }],
  ['find_task', { displayId: 1 }],
  ['find_task', { title: 'task' }],
  ['find_task', { branch: 'feature/second' }],
  ['find_task', { prNumber: 12 }],
  ['find_task', {}],
  ['find_task', { displayId: 999 }],
  ['search_tasks', { query: 'task' }],
  ['search_tasks', { query: 'later', scope: 'backlog' }],
  ['search_tasks', { query: 'nothing has this' }],
  ['update_task', { taskId: '1', title: 'First task, renamed', priority: 4 }],
  ['update_task', { taskId: '1', descriptionEdits: [{ find: '**markdown**', replace: 'text' }] }],
  ['update_task', { taskId: '1', descriptionEdits: [{ find: 'not in it', replace: 'text' }] }],
  ['update_task', { taskId: '1', appendDescription: 'One more line.' }],
  ['update_task', { taskId: '1', description: 'a', appendDescription: 'b' }],
  ['update_task', { taskId: '1' }],
  ['update_task', { taskId: '3', addArtifacts: [{ url: 'https://example.invalid/other' }], renameArtifacts: [{ url: 'https://example.invalid/page', name: 'Renamed' }] }],
  ['update_task', { taskId: '3', removeArtifacts: ['https://example.invalid/other', 'https://example.invalid/never'] }],
  ['update_task', { taskId: '999', title: 'Nobody' }],
  ['update_task', { taskId: '2', permissionMode: '', planApproval: 'manual' }],
  ['remove_task_attachment', ({ attachment }) => ({ attachmentId: attachment('renamed.ts') })],
  ['remove_task_attachment', { attachmentId: NOBODY }],
  ['reorder_tasks', ({ task }) => ({ column: 'To Do', taskIds: [task('Third task'), task('Second task')] })],
  ['reorder_tasks', { column: 'To Do', taskIds: [NOBODY] }],
  ['link_pr', { taskId: '2', prUrl: 'https://example.invalid/owner/repo/pull/7' }],
  ['link_pr', { taskId: '2' }],
  ['link_issue', { taskId: '2', issue: 'https://github.com/owner/repo/issues/5' }],
  ['link_issue', { taskId: '2', issue: 'https://github.com/owner/repo/issues/5', remove: true }],
  ['link_issue', { taskId: '2', issue: 'not an issue' }],
  ['get_task_report', { taskId: '1' }],
  ['get_task_stats', { taskId: '1' }],
  ['get_task_stats', { sortBy: 'cost' }],
  ['get_current_task', {}],
  ['get_current_task', { branch: 'feature/second' }],
  // The backlog.
  ['list_backlog', {}],
  ['list_backlog', { priority: 3 }],
  ['update_backlog_item', ({ backlog }) => ({ itemId: backlog('Later'), title: 'Later, renamed', labels: ['x'] })],
  ['update_backlog_item', { itemId: NOBODY, title: 'Nobody' }],
  ['promote_backlog', ({ backlog }) => ({ itemIds: [backlog('Later, renamed')] })],
  ['promote_backlog', { itemIds: [NOBODY] }],
  ['delete_backlog_item', ({ backlog }) => ({ itemId: backlog('Much later') })],
  ['delete_backlog_item', { itemId: NOBODY }],
  // Columns, their automations, and the profiles of a board.
  ['create_column', { name: 'Check', description: 'Looks again.', color: '#112233', icon: 'eye', autoSpawn: true, autoCommand: '/look', position: 3, maxAgents: 2, sessionTarget: 'isolated' }],
  ['create_column', { name: 'Check' }],
  ['create_column', { name: 'Bad color', color: 'red' }],
  ['update_column', { column: 'Check', name: 'Second look', autoCommand: null, planExitTargetColumn: 'Executing', firstMessageEnabled: true, firstMessage: 'Read {{title}}.' }],
  ['update_column', { column: 'Second look', agentOverride: 'nobody' }],
  ['update_column', { column: 'To Do', autoSpawn: true }],
  ['update_column', { column: 'Nowhere', name: 'Any' }],
  ['get_column_detail', { column: 'Second look' }],
  ['set_automations', { column: 'Second look', automations: [
    { name: 'Say it', type: 'send_message', on: 'enter', message: 'Go on.' },
    { name: 'Run it', type: 'run_script', on: 'exit', script: 'echo done', timeoutMinutes: 2 },
    { name: 'Tell it', type: 'notify', on: 'turn_end', title: 'Ready', enabled: false },
    { name: 'Move it', type: 'move_to_column', on: 'turn_end', targetColumn: 'Done', finalLine: 'Ready' },
  ] }],
  ['set_automations', { column: 'Second look', automations: [{ name: 'No script', type: 'run_script' }] }],
  ['set_automations', { column: 'Second look', automations: [{ name: 'Nowhere', type: 'move_to_column', targetColumn: 'Nowhere' }] }],
  ['list_automations', { column: 'Second look' }],
  ['list_automations', {}],
  ['run_automation', { column: 'Second look', automation: 'Run it', task: '1' }],
  ['run_automation', { column: 'Second look', automation: 'Nobody', task: '1' }],
  ['get_automation_runs', { column: 'Second look' }],
  ['create_board_profile', { name: 'Fast', description: 'Small models.', columns: { Planning: { modelOverride: 'haiku' } } }],
  ['create_board_profile', { name: 'Fast' }],
  ['create_board_profile', { name: 'Wrong', columns: { Nowhere: {} } }],
  ['update_board_profile', { profile: 'Fast', name: 'Faster', columns: { Executing: { effortOverride: 'low' } } }],
  ['update_task', { taskId: '4', runMode: 'column_settings', profile: 'Faster' }],
  ['list_board_profiles', {}],
  ['delete_board_profile', { profile: 'Faster' }],
  ['delete_board_profile', { profile: 'Nobody' }],
  ['delete_column', { column: 'Second look' }],
  ['delete_column', { column: 'To Do' }],
  // Saved prompts.
  ['create_prompt', { name: 'Explain', message: 'Explain {{selection}}.', icon: 'book', scope: 'team' }],
  ['create_prompt', { name: 'Mine', message: 'Only here.', scope: 'personal' }],
  ['update_prompt', { prompt: 'Explain', message: 'Explain it well.', position: 1 }],
  ['update_prompt', { prompt: 'Nobody', message: 'Any' }],
  ['list_prompts', {}],
  ['delete_prompt', { prompt: 'Mine' }],
  ['delete_prompt', { prompt: 'Nobody' }],
  // Workflows.
  ['save_workflow', { title: 'A plan', brief: 'Two steps.', tasks: [{ key: 'a', title: 'Step one' }, { key: 'b', title: 'Step two', labels: ['w'], priority: 1 }], links: [{ blocker: 'a', blocked: 'b' }] }],
  ['save_workflow', { title: 'A circle', tasks: [{ key: 'a', title: 'One' }, { key: 'b', title: 'Two' }], links: [{ blocker: 'a', blocked: 'b' }, { blocker: 'b', blocked: 'a' }] }],
  ['list_workflows', {}],
  ['get_workflow', ({ workflow }) => ({ workflow: workflow('A plan') })],
  ['get_workflow', { workflow: 'Nobody' }],
  ['rename_workflow', ({ workflow }) => ({ workflow: workflow('A plan'), title: 'The plan' })],
  ['link_workflow_tasks', ({ workflow }) => ({ workflow: workflow('The plan'), blocker: 'Step one', blocked: 'Step two' })],
  ['unlink_workflow_tasks', ({ workflow }) => ({ workflow: workflow('The plan'), blocker: 'Step one', blocked: 'Step two' })],
  ['set_task_route', ({ workflow }) => ({ workflow: workflow('The plan'), task: 'Step one', skip: ['Planning'], wait: [] })],
  ['send_workflow_task_to_todo', ({ workflow }) => ({ workflow: workflow('The plan'), task: 'Step one' })],
  ['remove_from_workflow', ({ workflow }) => ({ workflow: workflow('The plan'), task: 'Step one' })],
  ['add_workflow_task', ({ workflow }) => ({ workflow: workflow('The plan'), title: 'Step three', waitsFor: ['Step two'] })],
  ['start_workflow', { workflow: 'Nobody' }],
  ['pause_workflow', ({ workflow }) => ({ workflow: workflow('The plan') })],
  ['resume_workflow', ({ workflow }) => ({ workflow: workflow('The plan') })],
  ['request_project_access', ({ workflow }) => ({ workflow: workflow('The plan'), readProject: 'Nobody' })],
  ['delete_workflow', ({ workflow }) => ({ workflow: workflow('The plan') })],
  ['delete_workflow', ({ workflow }) => ({ workflow: workflow('The plan'), deleteNeverStarted: true })],
  // Artifacts.
  ['artifact_save', ({ folder }) => ({ path: path.join(folder, 'README.md'), name: 'Notes', taskId: '1' })],
  ['artifact_save', ({ folder }) => ({ path: path.join(folder, 'absent.md'), taskId: '1' })],
  ['artifact_list', { taskId: '1' }],
  ['artifact_read', { artifactId: NOBODY, taskId: '1' }],
  ['artifact_read', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), taskId: '1' })],
  ['artifact_rename', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), name: 'Board notes', taskId: '1' })],
  ['artifact_rename', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), name: 'A name that is much too long for the card it has to be shown on', taskId: '1' })],
  ['artifact_save', ({ folder, artifact }) => ({ path: path.join(folder, 'src', 'main.ts'), artifactId: artifact('First task, renamed'), taskId: '1' })],
  ['artifact_notes', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), notes: 'Make it blue.', taskId: '1' })],
  ['artifact_open', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), version: 9, taskId: '1' })],
  ['artifact_picture', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), board: 7, taskId: '1' })],
  ['artifact_original', ({ folder }) => ({ path: path.join(folder, 'absent.png'), taskId: '1' })],
  ['artifact_kit', { taskId: '1' }],
  ['artifact_delete', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), olderThan: 2, taskId: '1' })],
  ['artifact_delete', ({ artifact }) => ({ artifactId: artifact('First task, renamed'), version: 9, taskId: '1' })],
  ['artifact_list', { taskId: '1' }],
  ['design_guide', { action: 'read' }],
  ['design_guide', { action: 'add', rule: 'Buttons are blue.', summary: 'Blue buttons' }],
  // An agent that runs, and what is asked of it.
  ['move_task', { taskId: '2', column: 'Executing', message: 'Begin.' }],
  // The tool answers before the agent has started.
  { until: "SELECT count(*) FROM sessions WHERE status = 'running'" },
  ['wait_for_turn', { taskId: '2', timeoutMs: 20000 }],
  ['send_session_message', { taskId: '2', message: 'And now this.' }],
  // Both messages went in, and the message of the move comes some seconds after it.
  { until: "SELECT count(*) >= 3 FROM session_typed_messages" },
  // Asked by the agent of the task itself, which is offered one tool more.
  { listAs: 'Second task' },
  ['mark_background_service', { shellIds: ['shell-1'] }, 'Second task'],
  ['mark_background_service', { shellIds: ['shell-1', 'shell-1', 'shell-2'] }, 'Second task'],
  ['mark_background_service', { shellIds: ['not an id!', 'shell-3'] }, 'Second task'],
  ['mark_background_service', { shellIds: [] }, 'Second task'],
  ['mark_background_service', {}, 'Second task'],
  ['get_current_task', {}, 'Second task'],
  ['get_shell_output', {}, 'Second task'],
  ['switch_account', { account: 'nobody' }, 'Second task'],
  ['send_session_message', { taskId: '2', message: 'To myself.' }, 'Second task'],
  ['wait_for_turn', { taskId: '2', timeoutMs: 1000 }, 'Second task'],
  ['list_sessions', { taskId: '2' }],
  ['get_session_history', { taskId: '2' }],
  ['get_session_files', { taskId: '2' }],
  ['get_session_messages_sent', { taskId: '2' }],
  ['get_handoff_context', { taskId: '2' }],
  ['send_session_message', { taskId: '3', message: 'Nobody is there.' }],
  ['wait_for_turn', { taskId: '3', timeoutMs: 1000 }],
  ['get_transcript', { taskId: '3' }],
  ['get_session_events', { taskId: '3' }],
  ['get_activity_intervals', { taskId: '3' }],
  ['resume_task', { taskId: '3' }],
  ['move_task', { taskId: '2', column: 'Done' }],
  ['move_task', { taskId: '2', column: 'Nowhere' }],
  ['move_task', { taskId: '3', column: 'To Do', position: 0 }],
  ['move_task_to_project', { taskId: '3', targetProject: 'Lantern' }],
  ['move_task_to_project', { taskId: '4', targetProject: 'Nobody' }],
  ['delete_task', { taskId: '4' }],
  ['delete_task', { taskId: '999' }],
  // A workflow that runs. Its tasks stay in one column, so that no turn that ends early moves one on.
  ['save_workflow', { title: 'A live one', tasks: ['first', 'second', 'third'].map((key) => ({ key, title: `Live ${key}`, ...ONE_COLUMN })), links: [{ blocker: 'first', blocked: 'second' }] }],
  ['start_workflow', { workflow: 'A live one' }],
  { until: "SELECT count(*) >= 2 FROM sessions WHERE status = 'running'" },
  // An agent that is sent away before its first turn has never run, and starts anew later.
  { rest: 6_000 },
  ['get_workflow', { workflow: 'A live one' }],
  ['list_workflows', {}],
  ['start_workflow', { workflow: 'A live one' }],
  ['save_workflow', { workflow: 'A live one', tasks: [{ key: 'other', title: 'Too late' }] }],
  ['add_workflow_task', ({ task }) => ({ workflow: 'A live one', title: 'Live fourth', ...ONE_COLUMN, waitsFor: [task('Live first')] })],
  ['link_workflow_tasks', ({ task }) => ({ workflow: 'A live one', blocker: task('Live third'), blocked: task('Live fourth') })],
  ['link_workflow_tasks', ({ task }) => ({ workflow: 'A live one', blocker: task('Live fourth'), blocked: task('Live first') })],
  ['unlink_workflow_tasks', ({ task }) => ({ workflow: 'A live one', blocker: task('Live third'), blocked: task('Live fourth') })],
  ['set_task_route', ({ task }) => ({ workflow: 'A live one', task: task('Live second'), routeStart: 'Planning', routeLast: 'Executing', skip: [], wait: [] })],
  ['request_project_access', { workflow: 'A live one', readProject: 'Lantern' }],
  ['send_workflow_task_to_todo', ({ task }) => ({ workflow: 'A live one', task: task('Live first') })],
  ['pause_workflow', { workflow: 'A live one' }],
  { rest: 4_000 },
  ['get_workflow', { workflow: 'A live one' }],
  ['send_workflow_task_to_todo', ({ task }) => ({ workflow: 'A live one', task: task('Live first') })],
  ['remove_from_workflow', ({ task }) => ({ workflow: 'A live one', task: task('Live third') })],
  ['resume_task', ({ task }) => ({ taskId: task('Live third'), message: 'Go on.' })],
  ['resume_workflow', { workflow: 'A live one' }],
  { rest: 6_000 },
  ['get_workflow', { workflow: 'A live one' }],
  ['pause_workflow', { workflow: 'A live one' }],
  { rest: 4_000 },
  ['delete_workflow', { workflow: 'A live one', deleteNeverStarted: true }],
  ['list_tasks', {}],
  // The rest.
  ['search', { query: 'renamed', mode: 'keyword' }],
  ['search', {}],
  ['query_db', { sql: 'SELECT display_id, title, priority FROM tasks ORDER BY display_id' }],
  ['query_db', { sql: 'DELETE FROM tasks' }],
  ['query_db', { sql: 'SELECT nothing FROM nowhere' }],
  ['get_usage_stats', { period: 'all' }],
  ['list_worktrees', {}],
  ['reserve_dev_ports', { taskId: '1', count: 2 }],
  ['reserve_dev_ports', { taskId: '1', count: 2 }],
  ['check_dev_ports', { taskId: '1' }],
  ['switch_account', { account: 'nobody' }],
  // Offered to the agent of a task alone.
  ['mark_background_service', { shellIds: ['none'] }],
  ['get_shell_output', {}],
  ['register_project', ({ folder }) => ({ path: path.join(folder, 'absent') })],
  ['register_project', ({ folder }) => ({ path: path.join(folder, '..', NOT_YET_OPENED) })],
  ['list_projects', {}],
  ['get_recent_crashes', { limit: 1 }],
];

/** Tools whose answer is about this very moment of this program: only that both answer is compared. */
const OF_THE_MOMENT = ['get_process_metrics', 'get_ipc_log', 'tail_logs'];

/** A value of another kind than the schema asks for. */
function wrongValue(schema) {
  const kinds = [schema, ...(schema.anyOf ?? [])].flatMap(({ type }) => type ?? []);
  if (!kinds.includes('object')) return { wrong: true };
  return kinds.includes('string') ? 7 : 'wrong';
}

/**
 * For each tool: each member left out that it needs, and each member of a wrong kind. For one that needs any: nothing given,
 * and one it does not know beside them. The others would run for either. The last is a tool that nobody has.
 */
function wrongCalls(tools) {
  return tools.flatMap(({ name, inputSchema: { properties = {}, required = [] } }) => {
    const least = Object.fromEntries(required.map((key) => [key, sample(properties[key])]));
    const without = required.map((key) => [`without ${key}`, Object.fromEntries(Object.entries(least).filter(([other]) => other !== key))]);
    const wrong = Object.entries(properties).map(([key, schema]) => [`wrong ${key}`, { ...least, [key]: wrongValue(schema) }]);
    const more = required.length > 0 ? [['nothing given', {}], ['one it does not know', { ...least, nobodyKnowsThis: 1 }]] : [];
    return [...without, ...wrong, ...more].map(([what, input]) => ({ name, what, input }));
  }).concat({ name: 'kangentic_nothing', what: 'an unknown tool', input: {} });
}

function sample(schema) {
  const { type, enum: values, anyOf, minimum } = schema;
  if (values) return values[0];
  if (anyOf) return sample(anyOf[0]);
  const kind = Array.isArray(type) ? type[0] : type;
  return { string: NOBODY, integer: minimum ?? 1, number: minimum ?? 1, boolean: false, array: [], object: {} }[kind] ?? null;
}

/** What the server says before any tool is asked. */
async function atTheDoor({ url, token }) {
  const list = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} });
  const known = { ...ACCEPTS, 'x-kangentic-token': token };
  const asked = {
    'without a token': [url, { headers: ACCEPTS, body: list }],
    'with a wrong token': [url, { headers: { ...ACCEPTS, 'x-kangentic-token': 'wrong' }, body: list }],
    'with a wrong bearer': [url, { headers: { ...ACCEPTS, authorization: 'Bearer wrong' }, body: list }],
    'broken text': [url, { headers: known, body: '{"jsonrpc"' }],
    'an unknown method': [url, { headers: known, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'nothing', params: {} }) }],
    'another path': [new URL('/other', url).href, { headers: known, body: list }],
    'another project': [new URL(`/mcp/${NOBODY}`, url).href, { headers: known, body: list }],
    'another host': [url, { headers: { ...known, host: 'example.invalid:1234' }, body: list }],
    'a page from elsewhere': [url, { headers: { ...known, origin: 'https://example.invalid' }, body: list }],
    'GET': [url, { method: 'GET', headers: known }],
    'DELETE': [url, { method: 'DELETE', headers: known }],
  };
  const answers = {};
  for (const [what, [address, request]] of Object.entries(asked)) {
    answers[what] = await send(address, { timeoutMs: 5_000, ...request }).catch((error) => ({ error: error.message }));
  }
  return answers;
}

/** Two tasks of a workflow run side by side, and either may be the first at each step. So their rows go by their tasks. */
function byTask(left) {
  const { Harbor } = left.projects;
  const numberOf = new Map(Harbor.tasks.map(({ id, display_id: number }) => [id, number]));
  const taskOf = new Map(Harbor.sessions.map(({ id, task_id: task }) => [id, task]));
  const place = (row) => numberOf.get(row.task_id ?? taskOf.get(row.session_id)) ?? 0;
  const sorted = ['automation_runs', 'session_activity_intervals', 'session_messages_sent', 'session_transcript_chunks', 'sessions', 'task_moves', 'transcript_archive_state']
    .map((table) => [table, Harbor[table].toSorted((one, other) => place(one) - place(other))
      // A number that only says which row came first.
      .map((row, index) => (typeof row.id === 'number' ? { ...row, id: index + 1 } : row))]);
  return { ...left, projects: { ...left.projects, Harbor: { ...Harbor, ...Object.fromEntries(sorted) } } };
}

async function play(kind, home, folders, say) {
  for (const folder of folders) forgetToolServer(folder);
  const program = await startProgram(kind, home);
  const result = { door: {}, lists: {}, answers: [], wrong: [], moment: {}, waits: [] };
  try {
    const project = await openProject(program, folders[0]);
    const address = await findToolServer(folders[0]);
    result.door = await atTheDoor(address);
    for (const [who, caller] of Object.entries(CALLERS)) {
      const server = openToolServer(address, caller);
      const { tools = [], ...rest } = await server.list();
      result.lists[who] = { hello: await server.hello(), rest, order: tools.map(({ name }) => name), tools: Object.fromEntries(tools.map((tool) => [tool.name, tool])) };
    }
    const server = openToolServer(address);
    const there = lookup(home, project);
    const agentOf = (title) => (title ? openToolServer(address, there.session(title)) : server);
    for (const call of CALLS) {
      if (call.until) {
        await until(call.until, () => there.count(call.until) > 0, 30_000).catch((error) => result.waits.push(error.message));
        continue;
      }
      if (call.rest) {
        await sleep(call.rest);
        continue;
      }
      if (call.listAs) {
        const { tools = [], ...rest } = await agentOf(call.listAs).list();
        result.lists[AGENT_OF_A_TASK] = { hello: await agentOf(call.listAs).hello(), rest, order: tools.map(({ name }) => name), tools: Object.fromEntries(tools.map((tool) => [tool.name, tool])) };
        continue;
      }
      const [name, given, by] = call;
      const input = typeof given === 'function' ? given(there) : given;
      const answer = await agentOf(by).call(`kangentic_${name}`, input).catch((error) => ({ failed: error.message }));
      result.answers.push({ name, by, input: typeof given === 'function' ? 'made from ids' : given, answer });
    }
    await until('the last kept conversation', () => there.lostConversations() === 0, 120_000).catch((error) => result.waits.push(error.message));
    for (const name of OF_THE_MOMENT) {
      const answer = await server.call(`kangentic_${name}`).catch((error) => ({ failed: error.message }));
      result.moment[name] = { isError: answer.isError ?? false, hasText: textOf(answer) !== '' };
    }
    const listed = Object.values(result.lists.agent.tools).filter(({ name }) => !name.startsWith('kangentic_browser_'));
    for (const { name, what, input } of wrongCalls(listed)) {
      result.wrong.push({ name, what, answer: await server.call(name, input).catch((error) => ({ failed: error.message })) });
    }
  } finally {
    const { endedByForce } = await program.close();
    if (endedByForce) say(`NOTE    the ${kind} had to be ended by force`);
  }
  result.stored = byTask(stored(home));
  return result;
}

export async function checkTools({ work, say, count }) {
  const base = path.join(work, 'tools-base');
  const home = path.join(work, 'tools-home');
  makeHome(home, { mcpServer: { enabled: true } });
  const folders = PROJECTS.map((name) => makeProject(home, name));
  makeProject(home, NOT_YET_OPENED);
  // Both programs begin with what the original made of an empty home.
  const maker = await startProgram('original', home);
  for (const folder of [...folders].reverse()) await openProject(maker, folder);
  await maker.close();
  fs.cpSync(home, base, { recursive: true, verbatimSymlinks: true });
  const results = {};
  for (const kind of ['original', 'port']) {
    fs.rmSync(home, { recursive: true, force: true });
    fs.cpSync(base, home, { recursive: true, verbatimSymlinks: true });
    results[kind] = await play(kind, home, folders, say);
    fs.writeFileSync(path.join(work, `tools-${kind}.json`), JSON.stringify(results[kind], null, 1));
  }
  const { original, port } = results;
  const compare = (what, one, other) => count(report(what, calm(one), calm(other)));
  // No answer here measures anything, so a length of time in one is a part of its text.
  const compareText = (what, one, other) => count(report(what, plain(one), plain(other)));
  count(reportEnds('tools', Object.fromEntries(Object.entries(results).map(([kind, { answers, wrong, waits }]) => [kind, { answers, wrong, waits }]))));

  for (const what of Object.keys(original.door)) compare(`door: ${what}`, original.door[what], port.door[what]);
  for (const who of [...Object.keys(CALLERS), AGENT_OF_A_TASK]) {
    const [one, other] = [original.lists[who], port.lists[who]];
    compare(`list for the ${who}: hello, order`, { ...one, tools: null }, { ...other, tools: null });
    for (const name of Object.keys(one.tools)) compareText(`list for the ${who}: ${name}`, JSON.stringify(one.tools[name]), JSON.stringify(other.tools[name] ?? null));
  }
  original.answers.forEach(({ name, by, input, answer }, at) => compare(`call ${at + 1} ${name} ${JSON.stringify(input).slice(0, 100)}${by ? ', by the agent of a task' : ''}`, answer, port.answers[at].answer));
  compare('tools of the moment', original.moment, port.moment);
  const byTool = Map.groupBy(original.wrong, ({ name }) => name);
  for (const [name, cases] of byTool) {
    const of = (list) => Object.fromEntries(list.filter((one) => one.name === name).map(({ what, answer }) => [what, answer]));
    compareText(`wrong input: ${name} (${cases.length})`, of(original.wrong), of(port.wrong));
  }
  reportLeft('stored', original.stored, port.stored).forEach(count);
  const called = new Set(CALLS.filter(Array.isArray).map(([name]) => name).concat(OF_THE_MOMENT));
  const never = original.lists.agent.order.map((name) => name.slice('kangentic_'.length)).filter((name) => !name.startsWith('browser_') && !called.has(name));
  say(`NOTE    only listed and given wrong input: ${never.join(', ') || 'none'}`);
}
