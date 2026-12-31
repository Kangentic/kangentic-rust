/**
 * A user who moves over from 0.74.0. The original fills a home: tasks in every state, sessions, settings, accounts,
 * artifacts, workflows, prompts and a backlog. Then the original, the port, and the original after the port each open a
 * copy of it. All three have to read the same, and leave the same.
 *
 * The home begins with settings in forms from before 0.74.0. What is still there after the original has used and closed
 * it is what the port needs a reader for.
 */
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { sleep } from '../../port-bench/cdp.mjs';
import { foldersOf, makeHome, makeProject, openOnce, openProject, startProgram } from '../program.mjs';
import { until } from '../relay.mjs';
import { calm, readDatabase, report, reportEnds, reportLeft, rowsOf, stored } from '../stored.mjs';
import { findToolServer, forgetToolServer, openToolServer, textOf } from '../tool-server.mjs';

const PRELOAD = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'original-outside.cjs');

/** Settings of all projects, each in the form of a version before 0.74.0. */
const OLDER_SETTINGS = {
  theme: 'kangentic-dark',
  notifyIdleOnInactiveProject: false,
  git: { worktreesEnabled: true, autoFetch: false, prRefreshIntervalMinutes: null, prEvaluateBranchPolicies: true },
  memory: { indexingEnabled: false, semanticEnabled: false },
  artifacts: { designGuide: 'Buttons are blue.\n\nText is short.' },
  terminal: { scrollbackLines: 5000, backspaceSendsCtrlH: true, fontSize: 15 },
};
/** The same in the settings of one project. */
const OLDER_PROJECT_SETTINGS = {
  claude: { permissionMode: 'plan', maxConcurrentSessions: 3, queueOverflow: 'reject' },
  terminal: { fontSize: 20, shell: 'bash' },
  git: { autoFetchIntervalMinutes: null },
  boardPrompts: { custom: [{ id: 'mine', name: 'Mine', body: 'An older prompt.', icon: 'star' }], builtIn: { name: 'Plan it' } },
};
/** The board's file of format 1, with each key a later format replaced. */
const OLDER_BOARD = {
  version: 1,
  columns: [
    { name: 'To Do', role: 'todo', color: '#6b7280' },
    { name: 'Executing', color: '#3b82f6', autoSpawn: true, permissionStrategy: 'manual', autoCommand: '/begin', autoCommandMode: 'deferred' },
    { name: 'Check', color: '#112233', autoSpawn: true, automations: { turn_end: [{ name: 'On', type: 'send_command', command: '/next', finalLine: 'Ready', textCondition: 'It is done' }] } },
    { name: 'Done', role: 'done', color: '#10b981', archived: true },
  ],
  actions: [{ id: 'start', name: 'Start', type: 'spawn_agent', config: { promptTemplate: 'Do {{title}} now.' } }],
  transitions: [{ from: '*', to: 'Executing', actions: ['start'] }],
  shortcuts: [{ label: 'Open', command: 'echo open', display: 'header' }],
};
/** A task whose worktree had another name when its agent last ran, as before folders were numbers. */
const RENAMED = 'Renamed';
/** What was said in that conversation then. */
const SAID_BEFORE = 'Said before the folder got its name.';

/** Where an older form would still be seen, by the name of what reads it. */
const OLDER_FORMS = {
  'legacy-git-keys': /prRefreshIntervalMinutes|autoFetchIntervalMinutes|prEvaluateBranchPolicies/,
  'legacy-idle-timeout': /"idleTimeoutMinutes": 0\b/,
  'legacy-memory-keys': /"memory": \{/,
  'legacy-design-guide': /"designGuide":/,
  'retired theme': /kangentic-(light|dark)/,
  'notifyIdleOnInactiveProject': /notifyIdleOnInactiveProject/,
  'claude settings of a project': /"claude": \{\s*"permissionMode"/,
  'removed terminal keys': /scrollbackLines|backspaceSendsCtrlH/,
  'board-prompts-legacy': /"boardPrompts":/,
  'older board file': /permissionStrategy|"finalLine"|textCondition|send_command|"actions": \[|"transitions": \[|"display":/,
};

/** Reads all the page can show, project by project. */
const readAll = async (projects) => {
  const api = window.electronAPI;
  const settle = async (work) => {
    try {
      return await work();
    } catch (error) {
      return { refused: error.message };
    }
  };
  const seen = {};
  const read = async (what, work) => { seen[what] = await settle(work); };
  await read('settings', () => api.config.getGlobal());
  await read('groups', () => api.projectGroups.list());
  await read('accounts', () => api.accounts.list());
  await read('hosts', () => api.ssh.listHosts());
  await read('phones', () => api.mobile.listDevices());
  await read('all workflows', () => api.workflows.listAll());
  await read('usage', () => api.usage.getDashboardStats({ kind: 'all' }, 'all'));
  for (const { id, name, path: folder } of projects) {
    await api.projects.open(id);
    await read(`${name}: settings`, () => api.config.get(id));
    await read(`${name}: own settings`, () => api.config.getProjectOverridesByPath(folder));
    await read(`${name}: columns`, () => api.swimlanes.list(id));
    await read(`${name}: automations`, () => api.automations.list(id));
    await read(`${name}: tasks`, () => api.tasks.list());
    await read(`${name}: finished tasks`, () => api.tasks.listArchived());
    await read(`${name}: backlog`, () => api.backlog.list());
    await read(`${name}: prompts`, () => api.boardConfig.getPrompts(folder));
    await read(`${name}: profiles`, () => api.boardConfig.getBoardProfiles(id));
    await read(`${name}: shortcuts`, () => api.boardConfig.getShortcuts());
    await read(`${name}: warnings`, () => api.boardConfig.getLastWarnings(id));
    await read(`${name}: workflows`, () => api.workflows.list(id));
    await read(`${name}: earlier terminals`, () => api.sessions.listCommandTerminalHistory(id));
    await read(`${name}: summaries`, () => api.sessions.listSummaries());
    const tasks = [seen[`${name}: tasks`], seen[`${name}: finished tasks`]].flatMap((list) => (Array.isArray(list) ? list : []));
    for (const task of tasks) {
      const own = `${name}, ${task.title}`;
      await read(`${own}: files`, () => api.attachments.list(task.id));
      await read(`${own}: artifacts`, () => api.localArtifacts.list(task.id, id));
      await read(`${own}: route`, () => api.sessions.getTaskRoute(id, task.id));
      await read(`${own}: report`, () => api.sessions.getTaskReport(id, task.id));
      await read(`${own}: conversations`, () => api.transcripts.listSessions(task.id, id));
      await read(`${own}: handoffs`, () => api.handoffs.list(task.id));
    }
  }
  return seen;
};

/** Waits until the agent of each of these tasks has that status. */
const agentsAre = (program, titles, wanted) => until(`the agents of ${titles.join(' and ')}: ${wanted}`, () => program.page.evaluate(async ([names, status]) => {
  const [tasks, sessions] = await Promise.all([window.electronAPI.tasks.list(), window.electronAPI.sessions.list()]);
  return names.every((name) => sessions.some((session) => session.status === status && session.taskId === tasks.find(({ title }) => title === name)?.id));
}, [titles, wanted]), 40_000);

/** What a user of the original did before. */
async function fill(home, folders) {
  const program = await startProgram('original', home, { preload: PRELOAD });
  try {
    for (const folder of folders) await openProject(program, folder);
    const [harbor] = folders;
    await openProject(program, harbor);
    const server = openToolServer(await findToolServer(harbor));
    const call = async (name, input) => {
      const answer = await server.call(`kangentic_${name}`, input);
      if (answer.isError || answer.error) throw new Error(`the original refused ${name}: ${textOf(answer) || JSON.stringify(answer)}`);
      return answer;
    };
    await call('create_task', { title: 'Waits', description: 'With a **file**.', labels: ['bug'], priority: 3, attachments: [{ filePath: path.join(harbor, 'README.md') }], artifacts: [{ url: 'https://example.invalid/a' }] });
    for (const title of ['Works', 'Paused', 'Finished', 'Its own folder']) await call('create_task', { title, labels: [], useWorktree: title === 'Its own folder' });
    await call('create_task', { title: 'Given up', labels: [] });
    await call('delete_task', { taskId: '6' });
    for (let at = 1; at <= 30; at += 1) await call('create_task', { title: `Later ${at}`, column: 'Backlog', priority: at % 5, labels: [`group ${at % 3}`] });
    await call('create_board_profile', { name: 'Fast', columns: { Executing: { effortOverride: 'low' } } });
    await call('create_prompt', { name: 'Explain', message: 'Explain this.', scope: 'team' });
    await call('save_workflow', { title: 'A plan', brief: 'Two steps.', tasks: [{ key: 'a', title: 'Step one' }, { key: 'b', title: 'Step two' }], links: [{ blocker: 'a', blocked: 'b' }] });
    await call('artifact_save', { path: path.join(harbor, 'README.md'), name: 'Notes', taskId: '1' });
    for (const task of ['2', '3', '4', '5']) {
      await call('move_task', { taskId: task, column: 'Executing' });
      await call('wait_for_turn', { taskId: task, timeoutMs: 30_000 });
    }
    await call('move_task', { taskId: '4', column: 'Done' });
    await call('create_task', { title: RENAMED, labels: [], useWorktree: true });
    const renamed = await program.page.evaluate((title) => window.electronAPI.tasks.list().then((all) => all.find((task) => task.title === title)), RENAMED);
    await call('move_task', { taskId: renamed.id, column: 'Executing' });
    // A pause of an agent that does not run yet does nothing and says nothing. The quit would pause it then, and the next
    // start would bring it back.
    const paused = ['Paused', RENAMED];
    await agentsAre(program, paused, 'running');
    await call('wait_for_turn', { taskId: renamed.id, timeoutMs: 30_000 });
    await program.page.evaluate(async (titles) => {
      const api = window.electronAPI;
      const project = await api.projects.getCurrent();
      for (const task of await api.tasks.list()) if (titles.includes(task.title)) await api.sessions.suspend(task.id, project.id);
      const group = await api.projectGroups.create({ name: 'A group' });
      await api.projects.setGroup(project.id, group.id);
    }, paused);
    await agentsAre(program, paused, 'suspended');
    await sleep(2_000);
  } finally {
    await program.close();
  }
  // An account is a login, which no test makes. Its row is enough for a list.
  const index = new DatabaseSync(path.join(foldersOf(home).data, 'index.db'));
  index.exec(`INSERT INTO agent_accounts (id, agent, kind, folder_path, email, plan, status, position, created_at)
    VALUES ('00000000-0000-4000-8000-0000000000aa', 'claude', 'folder', '${path.join(home, 'user', 'second')}', 'second@example.invalid', 'max', 'signed-out', 1, '2026-01-02T03:04:05.000Z')`);
  index.close();
}

/** Where the conversations of Claude are. Its folder is the path of the agent's own, with a dash for all but letters and digits. */
const conversationsOf = (home) => path.join(home, 'user', '.claude', 'projects');
const slugOf = (folder) => folder.replace(/[^a-zA-Z0-9]/g, '-');

/** The database of the project in `folder`. */
function databaseOf(home, folder) {
  const { data } = foldersOf(home);
  const { projects } = rowsOf(path.join(data, 'index.db'));
  return path.join(data, 'projects', `${projects.find(({ path: own }) => own === folder).id}.db`);
}

/** The agents that task has had, for a reader who asks why one did not come back. */
const agentsOfRenamed = (home, folder) => readDatabase(databaseOf(home, folder), (database) => database.prepare(`SELECT s.status, s.suspended_by, s.exit_code, s.cwd,
  s.started_at, s.agent_session_id FROM sessions s JOIN tasks t ON t.id = s.task_id WHERE t.title = ? ORDER BY s.started_at`).all(RENAMED));

/** The paused agent of `RENAMED` as an older version left it: it ran in a folder of another name, and spoke there. */
function renameFolder(home, folder) {
  const database = new DatabaseSync(databaseOf(home, folder));
  const { id, worktree_path: now } = database.prepare('SELECT id, worktree_path FROM tasks WHERE title = ?').get(RENAMED);
  const before = path.join(path.dirname(now), 'an-older-name');
  database.prepare('UPDATE sessions SET cwd = ? WHERE task_id = ?').run(before, id);
  const { agent_session_id: conversation } = database.prepare('SELECT agent_session_id FROM sessions WHERE task_id = ? ORDER BY started_at DESC').get(id);
  database.close();
  const place = path.join(conversationsOf(home), slugOf(before));
  fs.mkdirSync(place, { recursive: true });
  // The mock agent has written it under the name of now, and there it would need no move.
  fs.rmSync(path.join(conversationsOf(home), slugOf(now)), { recursive: true, force: true });
  const line = { type: 'user', uuid: '00000000-0000-4000-8000-0000000000bb', parentUuid: null, sessionId: conversation, cwd: before, timestamp: '2026-01-02T03:04:05.000Z', message: { role: 'user', content: SAID_BEFORE } };
  fs.writeFileSync(path.join(place, `${conversation}.jsonl`), `${JSON.stringify(line)}\n`);
}

/**
 * Resumes that agent as a person does, and tells in which folder what was said then is before and after. The mock agent
 * writes a file of its own wherever it starts, so a new file alone says nothing.
 */
async function resumeRenamed(program, home) {
  const all = conversationsOf(home);
  const whereItIs = () => fs.readdirSync(all, { recursive: true })
    .filter((name) => name.endsWith('.jsonl') && fs.readFileSync(path.join(all, name), 'utf8').includes(SAID_BEFORE)).map((name) => path.dirname(name)).sort();
  const before = whereItIs();
  const answer = await program.page.evaluate(async (title) => {
    const api = window.electronAPI;
    const project = await api.projects.getCurrent();
    const task = (await api.tasks.list()).find((one) => one.title === title);
    const running = (await api.sessions.list()).some(({ taskId, status }) => taskId === task.id && status === 'running');
    if (running) return 'runs already';
    return api.sessions.resume(task.id, undefined, project.id).then(({ status }) => status, (error) => error.message);
  }, RENAMED);
  await sleep(3_000);
  return { before, answer, after: whereItIs() };
}

/** A window saves its layout as it closes, and a box has only the page of the port. `crates/app/drive/compare-columns.mjs` closes real ones and compares it. */
const withoutLayout = (what, value) => (what.endsWith('settings') && value ? { ...value, workspaceByProject: undefined } : value);

/** A layout for each project, as a window that closed on it has saved. */
function saveLayouts(home, index) {
  const { config } = foldersOf(home);
  const settings = JSON.parse(fs.readFileSync(config, 'utf8'));
  const empty = { version: 1, windows: [], tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 }, focusedTaskId: null };
  settings.workspaceByProject = { ...Object.fromEntries(index.projects.map(({ id }) => [id, empty])), ...settings.workspaceByProject };
  fs.writeFileSync(config, JSON.stringify(settings, null, 2));
  return settings;
}

/**
 * Two agents come back at the same moment, and either may be the first. So what they left goes by their tasks, and so does
 * what was kept of conversations, one after the other as each was found. The window
 * shows the first one and gives it its height, so the heights are compared without their agents.
 */
function byTask(left) {
  const { Harbor } = left.projects;
  const taskAt = (id) => Harbor.tasks.findIndex((task) => task.id === id);
  const heights = Harbor.sessions.map(({ last_pty_rows: rows }) => rows).sort();
  const sessions = Harbor.sessions.toSorted((one, other) => taskAt(one.task_id) - taskAt(other.task_id)).map(({ last_pty_rows: _, ...session }) => session);
  const sessionAt = (id) => sessions.findIndex(({ agent_session_id: own }) => own === id);
  const usage = Harbor.usage_history.toSorted((one, other) => sessionAt(one.conversation_id) - sessionAt(other.conversation_id));
  const kept = Harbor.transcript_archive_state.toSorted((one, other) => sessionAt(one.agent_session_id) - sessionAt(other.agent_session_id));
  const placeOf = (id) => sessions.findIndex((session) => session.id === id);
  const pieces = Harbor.session_transcript_chunks.toSorted((one, other) => placeOf(one.session_id) - placeOf(other.session_id));
  const starts = left.files['starts.jsonl'];
  const resumed = (words) => (words.includes('--resume') ? 1 + sessionAt(words[words.indexOf('--resume') + 1]) : 0);
  const agents = starts.agents.toSorted((one, other) => resumed(one) - resumed(other));
  return {
    ...left,
    projects: { ...left.projects, Harbor: { ...Harbor, sessions, heights, usage_history: usage, transcript_archive_state: kept, session_transcript_chunks: pieces } },
    files: { ...left.files, 'starts.jsonl': { ...starts, agents } },
  };
}

/** Every setting of `before` that is another one or gone in `after`, with its value there. */
function changedSettings(before, after, place = '') {
  if (before === null || typeof before !== 'object' || after === null || typeof after !== 'object') {
    return JSON.stringify(before) === JSON.stringify(after) ? {} : { [place]: after ?? 'gone' };
  }
  return Object.assign({}, ...Object.keys(before).map((key) => changedSettings(before[key], after[key], `${place}/${key}`)));
}

async function look(kind, home, folders) {
  for (const folder of folders) forgetToolServer(folder);
  const program = await startProgram(kind, home, { preload: PRELOAD });
  let ended;
  let renamed;
  let seen;
  try {
    const projects = await program.page.evaluate(() => window.electronAPI.projects.list());
    // The page has its list of agents by then. An agent that comes back beside that list asks for its version once more, in
    // either program, and the port sends the page's questions only after its board is there.
    await sleep(8_000);
    // What was running comes back by itself.
    await openProject(program, folders[0]);
    const running = await until('the agents of the last time', () => program.page.evaluate(() => window.electronAPI.sessions.list()
      .then((all) => all.filter(({ status }) => status === 'running').length >= 2 && all.map(({ status }) => status).sort())), 40_000).catch((error) => error.message);
    await sleep(3_000);
    seen = { projects, running, ...await program.page.evaluate(readAll, projects) };
    await openProject(program, folders[0]);
    renamed = agentsOfRenamed(home, folders[0]);
    seen['a conversation from before its folder was renamed'] = await resumeRenamed(program, home);
  } finally {
    ended = await program.close();
  }
  return { seen, ended, agentsOfRenamed: renamed, left: stored(home), settings: JSON.parse(fs.readFileSync(foldersOf(home).config, 'utf8')) };
}

export async function checkMovedOver({ work, say, count }) {
  const base = path.join(work, 'moved-base');
  const home = path.join(work, 'moved-home');
  const { config } = makeHome(home);
  const folders = ['Harbor', 'Lantern'].map((name) => makeProject(home, name));
  const settings = JSON.parse(fs.readFileSync(config, 'utf8'));
  settings.agent = { ...settings.agent, idleTimeoutMinutes: 0 };
  fs.writeFileSync(config, JSON.stringify({ ...settings, ...OLDER_SETTINGS }, null, 2));
  // A new project gets the settings of the last one written over its own file, so the older forms go into one that is
  // known. Only the second project has them, so the first one has the usual columns.
  await openOnce(home, ...folders);
  fs.writeFileSync(path.join(folders[1], '.kangentic', 'config.json'), JSON.stringify(OLDER_PROJECT_SETTINGS, null, 2));
  fs.writeFileSync(path.join(folders[1], 'kangentic.json'), JSON.stringify(OLDER_BOARD, null, 2));
  await fill(home, folders);
  say(`NOTE    the agents of the renamed folder, as the original left them: ${JSON.stringify(agentsOfRenamed(home, folders[0]))}`);
  renameFolder(home, folders[0]);

  const after = stored(home);
  const texts = Object.entries(after.files).filter(([name]) => /(^data\/config|\.kangentic\/config|kangentic(\.local)?)\.json$/.test(name))
    .map(([name, content]) => [name, typeof content === 'string' ? content : JSON.stringify(content, null, 2)]);
  for (const [form, pattern] of Object.entries(OLDER_FORMS)) {
    const where = texts.filter(([, text]) => pattern.test(text)).map(([name]) => name);
    say(`OLDER   ${form}: ${where.length > 0 ? `still in ${where.join(', ')}` : 'gone after 0.74.0 used it'}`);
  }

  for (const [name, text] of texts.filter(([name]) => name.includes('Lantern'))) say(`FILE    ${name} ${JSON.stringify(JSON.parse(text))}`);

  const settingsBefore = saveLayouts(home, after.index);
  fs.cpSync(home, base, { recursive: true, verbatimSymlinks: true });
  const results = {};
  for (const kind of ['original', 'port']) {
    fs.rmSync(home, { recursive: true, force: true });
    fs.cpSync(base, home, { recursive: true, verbatimSymlinks: true });
    results[kind] = await look(kind, home, folders);
    // The home as that program left it, and not a new copy: the original twice, and the original after the port.
    results[`${kind}, then the original`] = await look('original', home, folders);
  }
  fs.writeFileSync(path.join(work, 'moved-over.json'), JSON.stringify(results, null, 1));

  const { original, port } = results;
  say(`NOTE    what each play had asked the agent about itself: ${JSON.stringify(Object.fromEntries(Object.entries(results).map(([name, { left }]) => [name, left.files['starts.jsonl'].questions])))}`);
  const twice = results['original, then the original'];
  // Two programs that both refuse, or both leave the conversation where it was, would be equal too.
  const renamed = original.seen['a conversation from before its folder was renamed'];
  say(`NOTE    the renamed folder in the original: ${JSON.stringify(renamed)}`);
  say(`NOTE    its agents before that: ${JSON.stringify(original.agentsOfRenamed)}`);
  const [older, newer] = [renamed.before, renamed.after].map((where) => where.map((folder) => folder.endsWith('an-older-name')));
  count(report('moved over: the original resumed it and took its conversation along', { answer: 'running', older: [true], newer: [false] },
    { answer: renamed.answer, older, newer }));
  const back = results['port, then the original'];
  count(reportEnds('moved over', Object.fromEntries(Object.entries(results).map(([name, { seen }]) => [name, seen]))));
  for (const what of Object.keys(original.seen)) count(report(`moved over: ${what}`, calm(original.seen[what]), calm(port.seen[what])));
  for (const what of Object.keys(twice.seen)) count(report(`back in the original: ${what}`, calm(withoutLayout(what, twice.seen[what])), calm(withoutLayout(what, back.seen[what]))));
  reportLeft('left behind', byTask(original.left), byTask(port.left)).forEach(count);
  count(report('ended by itself', original.ended, port.ended));
  const changed = (one) => calm(changedSettings(settingsBefore, one.settings));
  say(`NOTE    settings that the original changed: ${JSON.stringify(changed(original))}`);
  count(report('settings that were there, changed or gone', changed(original), changed(port)));

  // Nothing lost: each row of a user's own that was there before is there after.
  const { index } = after;
  for (const { id, name } of index.projects) {
    const now = rowsOf(path.join(foldersOf(home).data, 'projects', `${id}.db`));
    const lost = ['tasks', 'backlog_tasks', 'sessions', 'task_attachments', 'workflows', 'swimlanes', 'column_automations', 'task_links']
      .flatMap((table) => after.projects[name][table].filter((row) => !now[table].some((other) => other.id === row.id)).map((row) => `${table} ${row.title ?? row.name ?? row.id}`));
    count(report(`nothing lost: ${name}`, [], lost));
  }
  // A program clears away some of its own, so of every other row with an id and of the files, only what the original keeps.
  const goneFrom = ({ left }) => {
    const rows = (before, now) => Object.entries(before).flatMap(([table, all]) => all.filter((row) => row.id && !now[table]?.some((other) => other.id === row.id)).map((row) => `${table} ${row.id}`));
    return [
      ...rows(after.index, left.index),
      ...index.projects.flatMap(({ name }) => rows(after.projects[name], left.projects[name])),
      ...Object.keys(after.files).filter((name) => !(name in left.files)),
    ];
  };
  const goneTwice = new Set(goneFrom(twice));
  count(report('nothing lost: every row with an id and every file that the original keeps', [], goneFrom(back).filter((one) => !goneTwice.has(one))));
}
