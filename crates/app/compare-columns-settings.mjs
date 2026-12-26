/**
 * What `compare-columns.mjs` does and opens for the settings, the workflows, search and usage: sections as in
 * `compare-columns-sections.mjs`, and scenes as in `compare-columns-look.mjs`. No workflow starts, because that starts agents.
 */
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

/** Values that 0.74.0 itself writes, where section `settings` has some that no version does, and the keys it leaves out. */
const settingsMore = {
  name: 'settings-more',
  write: async ({ api, ask }) => {
    const changes = {
      theme: { theme: 'forest', themeFollowsSystem: false, themeLight: 'peach', themeDark: 'ocean' },
      'a theme of the other kind': { themeLight: 'moon', themeDark: 'sky' },
      monitor: { monitor: { layout: 'table', groupBy: 'state', sort: 'recently-started', liveOnly: true, projectFilter: [], stateFilter: ['working'], textFilter: 'x' } },
      changes: { diffFileSort: 'ext', diffDefaultScope: 'staged', gitPushAfterCommit: true },
      sounds: { notifications: { muted: true, sounds: { onAgentIdle: 'chime', onAgentCrash: 'off', onPlanComplete: 'custom' }, customSounds: { onPlanComplete: 'C:\\Users\\dev\\sound.wav' },
        desktop: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false },
        toasts: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false } } },
      terminal: { terminal: { lineHeight: 1.2, colors: { background: '#010203', cursor: '#ffffff' } } },
      artifacts: { artifacts: { onDone: 'delete', drawerHeight: 320, designGuideChanges: [], designAgent: { agent: 'claude', model: 'opus', effort: 'high', permissionMode: 'plan' } } },
      accounts: { agent: { accounts: { orderMode: 'manual', autoSwitchAtLimit: false } } },
      'the graph': { knowledgeGraph: { localModel: 'bge-small', agent: 'claude', model: 'haiku', effort: 'low', taskSummaries: false, sourceCode: false, acceleration: 'cpu' } },
      speech: { dictation: { engineMode: 'hybrid', modelId: null, mode: 'fast', remote: { url: 'http://127.0.0.1:9', model: 'whisper' } } },
      places: { windowBounds: { x: 70, y: 70, width: 1500, height: 900 }, popOutBounds: { stats: { bounds: { x: 1, y: 2, width: 640, height: 480 }, displayId: 1, maximized: false } }, commandTerminalRail: { width: 280, collapsed: true }, statusBarPeriod: 'month', usageStatsPeriod: 'all', usageStatsScope: 'project' },
      seen: { artifactsIntroSeen: true, hasCompletedFirstRun: true, onboardedProjectIds: ['none'], lastActiveTaskByProject: { none: 'task' }, collapsedColumnsByProject: { none: ['lane'] }, autoNameAskedTaskIds: ['task'] },
      'the tool server': { mcpServer: { callbackHost: '127.0.0.1' } },
      models: { discoveredModelsByAgent: { claude: ['one', 'two'] }, discoveredContextWindowsByAgent: { claude: { one: 200000 } } },
      keys: { hotkeyOverrides: { 'search.togglePalette': 'Ctrl+Alt+K', 'settings.toggle': '' } },
    };
    for (const [name, change] of Object.entries(changes)) await ask(`change ${name}`, () => api.config.set(change));
    await ask('give a hotkey back', () => api.config.set({ hotkeyOverrides: {} }));
    await ask('take a sound away', () => api.config.set({ notifications: { sounds: {}, customSounds: {} } }));
    await ask('the settings after it', () => api.config.getGlobal());
    await ask('a language that does not ship', () => api.config.set({ displayLanguage: 'xx' }));
    await ask('the language', () => api.config.getGlobal().then((all) => all.displayLanguage));
    await ask('the language again', () => api.config.set({ displayLanguage: 'en' }));
  },
  read: async ({ api, ask }) => {
    await ask('the settings', () => api.config.getGlobal());
    await ask('with the project', () => api.config.get());
  },
};

/** Plans a workflow by hand, as the canvas and the inspector do. */
const workflows = {
  name: 'workflows',
  write: async ({ api, ask, pause, places }) => {
    const home = await api.projects.getCurrent();
    const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
    for (const id of Object.values(lanes)) await api.swimlanes.update({ id, auto_spawn: false });
    // The file of the board is written half a second later. A project that is opened before then cancels that, in both programs, and
    // the columns are as before when this one comes back.
    await pause(1500);
    const card = (title, lane = 'To Do') => api.tasks.create({ title, description: `About ${title}`, swimlane_id: lanes[lane], labels: ['card'], priority: 2 });
    const [source, outside, second] = [await card('Make the page faster'), await card('A card that waits'), await card('Another card')];
    const { workflows: calls } = api;
    await ask('no workflow yet', () => calls.list(home.id));
    const flow = await ask('a workflow from nothing', () => calls.create(home.id, null));
    const made = await ask('a workflow from a card', () => calls.create(home.id, source.id));
    await ask('a second one from the same card', () => calls.create(home.id, source.id));
    await ask('one from a card that is not there', () => calls.create(home.id, 'none'));
    await ask('another name', () => calls.rename(home.id, flow.id, '  Faster "page", é  '));
    await ask('no name', () => calls.rename(home.id, flow.id, ' '));
    await ask('a name with 300 letters', () => calls.rename(home.id, made.id, 'n'.repeat(300)));
    const add = (name, input) => ask(name, () => calls.addTask(home.id, flow.id, input));
    const first = await add('a task with a title alone', { title: 'Measure' });
    const whole = await add('a task with every field', { title: 'Change it', description: 'Two\nlines', labels: ['bug', 'a b'], priority: 3, base_branch: 'develop', use_worktree: 0, run_mode: 'agent_override', agent_override: 'claude', model_override: 'opus', effort_override: 'high', permission_mode: 'plan' });
    const third = await add('a third task', { title: 'Compare' });
    const last = await add('one to take away', { title: 'Short life' });
    await add('a task with no title', { title: '' });
    await ask('change a task', () => calls.updateTask(home.id, flow.id, first, { title: 'Measure first', description: 'With numbers', priority: 1, labels: ['now'] }));
    await ask('change one that is not there', () => calls.updateTask(home.id, flow.id, 'none', { title: 'x' }));
    const link = (name, from, to, linked = true) => ask(name, () => calls.setLink(home.id, flow.id, from, to, linked));
    await link('link two tasks', first, whole);
    await link('and the third', whole, third);
    await link('a link that is there', whole, third);
    await link('a ring', third, first);
    await link('a task with itself', first, first);
    await link('one more link', first, last);
    await link('take a link away', first, last, false);
    await link('a link to nothing', first, 'none');
    await ask('take a task away', () => calls.removeTask(home.id, flow.id, last));
    await ask('a route', () => calls.setRoute(home.id, flow.id, whole, [lanes.Executing, lanes.Testing]));
    await ask('a route with a column that is not there', () => calls.setRoute(home.id, flow.id, whole, ['none']));
    await ask('a route with no column', () => calls.setRoute(home.id, flow.id, third, []));
    await ask('wait in a column', () => calls.setWait(home.id, flow.id, whole, [lanes.Testing]));
    await ask('wait off the route', () => calls.setWait(home.id, flow.id, whole, [lanes.Merge]));
    await ask('wait in To Do', () => calls.setWait(home.id, flow.id, whole, [lanes['To Do']]));
    await ask('approve the plan by itself', () => calls.setTaskPlanApproval(home.id, flow.id, first, 'automatic'));
    await ask('approve it by hand', () => calls.setTaskPlanApproval(home.id, flow.id, first, 'manual'));
    await ask('as the column says', () => calls.setTaskPlanApproval(home.id, flow.id, first, null));
    await ask('places on the canvas', () => calls.setPositions(home.id, flow.id, [{ key: first, x: 10, y: -20.5 }, { key: whole, x: 400, y: 80 }]));
    await ask('what can join', () => calls.listJoinCandidates(home.id, flow.id, home.id));
    await ask('wait for a card of the board', () => calls.addCardBlocker(home.id, flow.id, first, home.id, outside.id));
    await ask('wait for it once more', () => calls.addCardBlocker(home.id, flow.id, third, home.id, outside.id));
    await ask('what can join then', () => calls.listJoinCandidates(home.id, flow.id, home.id));
    const other = await api.projects.openByPath(places.second, { name: 'The second' });
    await api.projects.openByPath(places.project);
    await ask('a task on another board', () => calls.addTask(home.id, flow.id, { title: 'Over there', projectId: other.id }));
    await ask('the workflow', () => calls.get(home.id, flow.id));
    await ask('its list', () => calls.list(home.id));
    await ask('the list of all', () => calls.listAll());
    await ask('one that is not there', () => calls.get(home.id, 'none'));
    await ask('what was replaced', () => calls.listSupersessions(home.id));
    await ask('start one with no task', () => calls.start(home.id, made.id, []));
    await ask('pause one that does not run', () => calls.pause(home.id, flow.id));
    await ask('delete the source card', () => api.tasks.delete(second.id));
    await ask('delete a workflow', () => calls.delete(home.id, made.id));
    await pause(500);
    await ask('the board', () => api.tasks.list());
  },
  mend: async ({ api, ask }) => {
    const home = await api.projects.getCurrent();
    const [{ workflow: flow }] = await api.workflows.list(home.id);
    await ask('every card back in its place', () => api.workflows.setPositions(home.id, flow.id, null));
  },
  read: async ({ api, ask }) => {
    const home = await api.projects.getCurrent();
    const list = await ask('the workflows', () => api.workflows.list(home.id));
    for (const [place, { workflow: flow }] of list.entries()) await ask(`workflow ${place}`, () => api.workflows.get(home.id, flow.id));
    await ask('the list of all', () => api.workflows.listAll());
  },
};

const idOf = (number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;
const HOUR = 3_600_000;
/** One moment for both programs, or the same usage would stand at two times. */
const now = Date.now();

/** The databases of a home's projects, with the folder of each. */
function projectsOf(home) {
  const data = path.join(home, 'data');
  const index = new DatabaseSync(path.join(data, 'index.db'));
  const projects = index.prepare('SELECT id, path FROM projects ORDER BY rowid').all();
  index.close();
  return projects.map((project) => ({ ...project, file: path.join(data, 'projects', `${project.id}.db`) })).filter(({ file }) => fs.existsSync(file));
}

/** Writes what agents spent and said, as the program leaves it, because no agent runs here. No program runs meanwhile. */
export function writeUsage(home) {
  const models = [['claude', 'claude-opus-4-8', 'Opus 4.8'], ['claude', 'claude-haiku-4-5', 'Haiku 4.5'], ['codex', 'gpt-5.5', 'GPT-5.5']];
  for (const [place, project] of projectsOf(home).entries()) {
    const board = new DatabaseSync(project.file);
    const spend = board.prepare(`INSERT INTO usage_history (id, session_record_id, recorded_at, session_started_at, session_type, total_cost_usd, total_input_tokens,
      total_output_tokens, total_duration_ms, tool_call_count, model_id, model_display_name, lines_added, lines_removed, files_changed, compaction_count, agent, effort)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
    const turn = board.prepare(`INSERT INTO conversation_turn_usage (turn_uuid, agent_session_id, session_id, model, ts, input_tokens, output_tokens,
      cache_creation_input_tokens, cache_read_input_tokens, recorded_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
    // From this hour back over 200 days, so that each period of the page has some, and none stands on a border.
    for (let number = 0; number < 40; number += 1) {
      const [agent, model, shown] = models[number % models.length];
      const at = now - (number < 8 ? number * 2 * HOUR : (number - 7) * 6 * 24 * HOUR) - HOUR / 2;
      const id = idOf(1000 * (place + 1) + number);
      const time = new Date(at).toISOString();
      spend.run(id, id, time, new Date(at - HOUR / 4).toISOString(), `${agent}_agent`, agent === 'codex' ? 0 : 0.37 * (number + 1), 12_345 + number * 100, 2_345 + number * 10, 900_000 + number, number * 3, model, shown,
        number * 7, number * 2, number % 5, number % 2, agent, number % 4 === 0 ? null : 'high');
      turn.run(`turn-${place}-${number}`, id, id, model, at, 100 + number, 50 + number, 1000 * number, 20_000 + number, time);
    }
    board.close();
  }
}

/** Search over tasks, the backlog and a conversation, and the figures of the usage page. */
const searchUsage = {
  name: 'search-usage',
  write: async ({ api, ask, pause, places }) => {
    const home = await api.projects.getCurrent();
    const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
    for (const id of Object.values(lanes)) await api.swimlanes.update({ id, auto_spawn: false });
    // Five seconds after its start each program looks at every project but the open one. That is over before another is opened.
    await pause(4000);
    const texts = [['Café with "quotes"', 'The menu'], ['100% of the work', 'under_score and per%cent'], ['Fix the login', 'The form forgets the password'], ['Login page', 'fix fix fix'], ['日本語の題', '検索できる']];
    for (const [title, description] of texts) await api.tasks.create({ title, description, swimlane_id: lanes['To Do'], labels: [title.slice(0, 5)], priority: 1 });
    await api.backlog.create({ title: 'Login later', description: 'An item of the backlog', labels: ['login'] });
    const other = await api.projects.openByPath(places.second, { name: 'The second' });
    // An opened project claims its folder only with a task in it, so both programs have looked before there is one.
    await pause(2500);
    const there = (await api.swimlanes.list()).find((lane) => lane.name === 'To Do');
    await api.tasks.create({ title: 'Login over there', description: '', swimlane_id: there.id });
    await api.projects.openByPath(places.project);
    await pause(1500);
    const find = (query, scope, mode) => ask(`find ${JSON.stringify(query)}, ${scope}${mode ? `, ${mode}` : ''}`, () => api.search.everything({ query, scope, currentProjectId: home.id, ...(mode ? { mode } : {}) }));
    for (const query of ['login', 'LOGIN fix', 'cafe', 'café', '"quotes"', '100%', '_', '%', '日本', 'no such thing', '', ' ', '#1', '2', "it's", '-login', 'log*', 'AND', 'login (']) await find(query, 'current');
    for (const query of ['login', 'over there', 'later']) await find(query, 'all');
    await find('login', 'all', 'smart');
    await ask('find in a project that is not there', () => api.search.everything({ query: 'login', scope: 'current', currentProjectId: 'none' }));
    for (const period of ['live', 'today', 'week', 'month', 'all']) await ask(`no usage yet, ${period}`, () => api.usage.getDashboardStats({ kind: 'project', projectId: other.id }, period).then(({ generatedAt, ...figures }) => figures));
  },
  between: ({ home }) => writeUsage(home),
  read: async ({ api, ask }) => {
    const [first, second] = await api.projects.list();
    // The start and the end of a bucket follow the clock, so a run that crosses an hour differs.
    const figures = (name, ...words) => ask(name, () => api.usage.getDashboardStats(...words).then(({ generatedAt, ...rest }) => rest));
    for (const period of ['live', 'today', 'week', 'month', 'all']) {
      await figures(`all projects, ${period}`, { kind: 'all' }, period);
      await figures(`one project, ${period}`, { kind: 'project', projectId: first.id }, period);
    }
    const midnight = new Date(new Date().setHours(0, 0, 0, 0));
    await figures('one day', { kind: 'all' }, 'month', { dayStartMs: midnight.getTime() - 6 * 24 * 3_600_000 });
    const month = (away) => new Date(midnight.getFullYear(), midnight.getMonth() + away, 1).getTime();
    await figures('three months', { kind: 'project', projectId: second.id }, 'all', null, { sinceMs: month(-3), untilMs: month(0) });
    await ask('find once more', () => api.search.everything({ query: 'login', scope: 'all', currentProjectId: first.id }));
    await ask('what a rebuild costs', () => api.knowledgeGraph.rebuildPlan());
  },
};

export const SETTINGS_SECTIONS = [settingsMore, workflows, searchUsage];

/** Runs in the original once, after `seed`: a workflow that is planned and what search finds. */
export const seedSettings = async ({ api }) => {
  const home = await api.projects.getCurrent();
  const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  const flow = await api.workflows.create(home.id, null);
  await api.workflows.rename(home.id, flow.id, 'Make the page faster');
  const keys = [];
  for (const title of ['Measure it', 'Change the query', 'Compare both', 'Write it down']) keys.push(await api.workflows.addTask(home.id, flow.id, { title, description: `How to: ${title}`, labels: ['speed'], priority: 2 }));
  for (const [from, to] of [[0, 1], [1, 2], [0, 3]]) await api.workflows.setLink(home.id, flow.id, keys[from], keys[to], true);
  await api.workflows.setRoute(home.id, flow.id, keys[1], [lanes.Executing, lanes.Testing]);
  await api.workflows.setWait(home.id, flow.id, keys[1], [lanes.Testing]);
  const empty = await api.workflows.create(home.id, null);
  await api.workflows.rename(home.id, empty.id, 'Nothing planned yet');
};

const id = (name) => `[data-testid="${name}"]`;
const TABS = ['general', 'theme', 'agent', 'git', 'browser', 'shortcuts', 'accounts', 'board', 'task', 'changes', 'terminal', 'behavior', 'performance', 'hotkeys', 'notifications', 'language',
  'workflows', 'dictation', 'knowledgeGraph', 'mcpServer', 'browserAutomation', 'artifacts', 'mobile', 'ssh', 'privacy', 'developer'];
/** The tabs in which every stop of the Tab key is read. The others have the same tiles. */
const BY_KEYBOARD = { theme: 25, agent: 20, git: 25, board: 25, notifications: 30, workflows: 20, knowledgeGraph: 15, language: 10 };
/** Between them these have each kind of tile, and each longer text. */
const IN_EVERY_LOOK = new Set(['theme', 'agent', 'git', 'notifications', 'performance', 'privacy', 'language']);

const openSettings = async (hand, tab) => {
  await hand.press(id('settings-button'));
  // On a busy computer a click can come while the panel still loads, and both programs lose it then.
  for (let turn = 0; tab && turn < 3; turn += 1) {
    await hand.press(id(`settings-tab-${tab}`));
    if (await hand.there(`${id(`settings-tab-${tab}`)}.font-medium`).then(() => true, () => false)) return;
  }
  if (tab) throw new Error(`the tab ${tab} did not open`);
};
const openWorkflow = async (hand) => {
  await hand.press(id('app-rail-workflows'));
  // The newest is first, and nothing is planned in it.
  await hand.press(`${id('workflows-row')}:last-child ${id('workflows-row-name')}`);
  await hand.there(id('workflow-canvas-card'));
};
const find = (words) => async (hand) => {
  await hand.press(id('open-search-button'));
  await hand.there(id('search-palette-input'));
  if (words) await hand.write(words);
};

export const SETTINGS_SCENES = [
  ...TABS.map((tab) => ({ name: `settings: tab ${tab}`, open: (hand) => openSettings(hand, tab), keyboard: BY_KEYBOARD[tab], everyLook: IN_EVERY_LOOK.has(tab) })),
  { name: 'settings: nothing found', open: async (hand) => { await openSettings(hand); await hand.press(id('settings-search')); await hand.write('no such setting'); } },
  { name: 'settings: found', open: async (hand) => { await openSettings(hand); await hand.press(id('settings-search')); await hand.write('color'); } },
  { name: 'settings: projects', open: async (hand) => { await openSettings(hand); await hand.press(id('settings-project-switcher')); } },
  { name: 'settings: fonts', open: async (hand) => { await openSettings(hand, 'terminal'); await hand.press(id('terminal-font-family')); await hand.there('[data-testid^="terminal-font-family-option-"]'); } },
  { name: 'search: empty', open: find(''), keyboard: 5 },
  { name: 'search: found', open: find('card'), everyLook: true },
  { name: 'search: nothing found', open: find('no such thing') },
  { name: 'workflows', open: async (hand) => { await hand.press(id('app-rail-workflows')); await hand.there(id('workflows-list')); }, keyboard: 20 },
  { name: 'workflows: nothing found', open: async (hand) => { await hand.press(id('app-rail-workflows')); await hand.press(id('workflows-search')); await hand.write('no such workflow'); } },
  { name: 'workflows: one', open: openWorkflow, keyboard: 20, everyLook: true },
  { name: 'workflows: a task', open: async (hand) => { await openWorkflow(hand); await hand.press(id('workflow-canvas-card')); await hand.there(id('workflow-inspector')); }, keyboard: 25 },
  { name: 'workflows: its name', open: async (hand) => { await openWorkflow(hand); await hand.press(id('workflow-name')); await hand.there(id('workflow-name-menu')); } },
  { name: 'workflows: a new task', open: async (hand) => { await openWorkflow(hand); await hand.press(id('workflow-add-task')); } },
  { name: 'usage', open: async (hand) => { await hand.press(id('usage-stats-button')); await hand.there(id('kpi-tiles')); }, keyboard: 25, everyLook: true },
  { name: 'usage: a range', open: async (hand) => { await hand.press(id('usage-stats-button')); await hand.press(id('stats-custom-trigger')); } },
  { name: 'usage: all projects', open: async (hand) => { await hand.press(id('usage-stats-button')); await hand.press(id('stats-scope-trigger')); await hand.press(id('stats-scope-option-all')); await hand.there(id('per-project-table')); } },
  { name: 'graph: off', open: (hand) => hand.press(id('knowledge-graph-button')), everyLook: true },
  { name: 'updates', open: (hand) => hand.press(id('update-available-button')) },
  { name: 'news', open: (hand) => hand.press(id('announcements-button')) },
];
