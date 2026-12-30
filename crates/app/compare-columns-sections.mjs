/**
 * What `compare-columns.mjs` does in both programs. A section's `write` runs in the page and changes things, `between`
 * runs while no program does, `mend` changes things after a restart, and `read` runs after it and in the other program.
 * All but `between` run in the page, so they use only what they are given.
 */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

/** One pixel. */
export const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

const columns = {
  name: 'columns',
  write: async ({ api, ask, pause, places }) => {
    const lanes = Object.fromEntries((await ask('the first columns', () => api.swimlanes.list())).map((lane) => [lane.name, lane.id]));
    // Nothing here moves a card, and with this no column could start an agent either.
    for (const [name, id] of Object.entries(lanes)) await ask(`no agent in ${name}`, () => api.swimlanes.update({ id, auto_spawn: false }));
    const every = await ask('a column with every field', () => api.swimlanes.create({
      name: 'Every field', description: 'Says "what" it is for.\nIn two lines, with an é.', color: '#112233', icon: 'rocket',
      permission_mode: 'plan', auto_spawn: false, auto_command: '/code-review {{title}}', auto_command_mode: 'deferred',
      first_message_enabled: false, first_message: 'Do {{title}}\n{{description}}',
      first_message_filter: { priorities: { with: [3, 4], without: [0] }, labels: { with: ['bug'], without: ['wip', 'later'] } },
      first_message_condition: 'It is a bug', plan_exit_target_id: lanes.Executing, plan_approval: 'automatic',
      agent_override: 'codex', model_override: 'opus', effort_override: 'high', handoff_context: true,
      session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 3,
    }));
    const bare = await ask('a column with a name alone', () => api.swimlanes.create({ name: 'Bare' }));
    await ask('a second column of one name', () => api.swimlanes.create({ name: 'Bare' }));
    await ask('a column with no name', () => api.swimlanes.create({ name: '' }));
    await ask('a column after one to delete', () => api.swimlanes.create({ name: 'Short life', color: '#445566' }));
    await ask('rename the column the plan goes to', () => api.swimlanes.update({ id: lanes.Executing, name: 'Building', description: 'Renamed' }));
    await ask('change some fields', () => api.swimlanes.update({ id: lanes['Code Review'], color: '#abcdef', icon: 'eye', auto_command: '/review', session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 1 }));
    await ask('take fields away', () => api.swimlanes.update({ id: lanes.Merge, description: null, icon: null, auto_command: null, permission_mode: null, agent_override: null }));
    await ask('change a column that is not there', () => api.swimlanes.update({ id: 'none', name: 'x' }));
    const now = await ask('the columns before the order changes', () => api.swimlanes.list());
    const idOf = (name) => now.find((lane) => lane.name === name)?.id;
    await ask('delete a column', () => api.swimlanes.delete(idOf('Short life')));
    await ask('delete To Do', () => api.swimlanes.delete(lanes['To Do']));
    await ask('delete Done', () => api.swimlanes.delete(lanes.Done));
    const order = (await api.swimlanes.list()).map((lane) => lane.id);
    const moved = order.filter((id) => id !== every.id);
    moved.splice(1, 0, every.id);
    await ask('another order', () => api.swimlanes.reorder(moved));
    await ask('Done first', () => api.swimlanes.reorder([lanes.Done, ...moved.filter((id) => id !== lanes.Done)]));

    const always = { enabled: true, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null };
    const rows = [
      { ...always, name: 'Message', type: 'send_message', trigger: 'enter', config: { message: 'Look at {{title}}', mode: 'deferred' } },
      { ...always, name: 'Webhook', type: 'webhook', trigger: 'enter', enabled: false, config: { url: 'http://127.0.0.1:9/hook', method: 'PUT', headers: { 'X-One': '1', Accept: 'text/plain' }, body: '{"task": "{{title}}"}' } },
      { ...always, name: 'Script', type: 'run_script', trigger: 'turn_end', config: { script: 'echo "{{title}}"', timeoutMinutes: 7 }, condition: 'All tests pass' },
      { ...always, name: 'Move', type: 'move_to_column', trigger: 'turn_end', config: { targetColumn: 'Testing' }, final_line: 'Verdict: Ready*', max_runs: 3 },
      { ...always, name: 'Move on my word', type: 'move_to_column', trigger: 'turn_end', config: {}, final_line: 'go on', text_match_source: 'user', filter: { priorities: { with: [4], without: [] }, labels: { with: ['ship', 'it'], without: ['wait'] } } },
      { ...always, name: 'Notice', type: 'notify', trigger: 'exit', config: { title: 'Left', body: '{{title}} has left' } },
      { ...always, name: 'A key that is not its own', type: 'notify', trigger: 'exit', config: { title: 'T', body: 'B', url: 'http://127.0.0.1:9/' } },
    ];
    const saved = await ask('every type of automation', () => api.automations.replaceForColumn(lanes.Executing, rows));
    if (Array.isArray(saved)) {
      const again = saved.map(({ id, name, type, trigger, enabled, config, condition, final_line, text_match_source, filter, max_runs }) => ({ id, name, type, trigger, enabled, config, condition, final_line, text_match_source, filter, max_runs }));
      await ask('the same rows in another order', () => api.automations.replaceForColumn(lanes.Executing, [again[1], again[0], ...again.slice(2).filter((row) => row.name !== 'Notice')]));
    }
    await ask('a script with no text', () => api.automations.replaceForColumn(lanes.Testing, [{ ...always, name: 'Empty', type: 'run_script', trigger: 'enter', config: {} }]));
    await ask('a webhook with a bad address', () => api.automations.replaceForColumn(lanes.Testing, [{ ...always, name: 'Bad', type: 'webhook', trigger: 'enter', config: { url: 'not an address' } }]));
    await ask('a text match on enter', () => api.automations.replaceForColumn(lanes.Testing, [{ ...always, name: 'Early', type: 'notify', trigger: 'enter', config: { title: 'T', body: '' }, final_line: 'x' }]));
    await ask('a move to a column that is not there', () => api.automations.replaceForColumn(lanes.Testing, [{ ...always, name: 'Lost', type: 'move_to_column', trigger: 'enter', config: { targetColumn: 'Nowhere' } }]));
    await ask('rename the column a move goes to', () => api.swimlanes.update({ id: lanes.Testing, name: 'Trying' }));
    // The original gives them in the order of the columns' ids, which are random.
    const inOrder = (await api.swimlanes.list()).map((lane) => lane.id);
    await ask('all automations', () => api.automations.list().then((all) => all.sort((one, other) => inOrder.indexOf(one.swimlane_id) - inOrder.indexOf(other.swimlane_id))));

    // As the page makes one. An agent's tool puts the description before the columns, and never comes this way.
    const profile = (id, name, entries, more = {}) => ({ id, name, columns: entries, ...more });
    await ask('two profiles of one name', () => api.boardConfig.setBoardProfiles([profile('33333333-3333-4333-8333-333333333333', 'Same', {}), profile('44444444-4444-4444-8444-444444444444', 'same', {})]));
    await ask('profiles', () => api.boardConfig.setBoardProfiles([
      profile('11111111-1111-4111-8111-111111111111', 'Strong', {
        [lanes.Executing]: { agentOverride: 'claude', modelOverride: null, effortOverride: 'max', permissionMode: 'auto', autoCommand: null, autoCommandMode: 'deferred', autoSpawn: true, handoffContext: false, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'Merge' },
        [lanes.Planning]: {},
      }, { description: 'For hard tasks' }),
      profile('22222222-2222-4222-8222-222222222222', 'Quick', { [bare.id]: { modelOverride: 'haiku' } }),
    ]));
    await ask('the profiles', () => api.boardConfig.getBoardProfiles());
    await ask('delete a column a profile names', () => api.swimlanes.delete(bare.id));

    await ask('team shortcuts', () => api.boardConfig.setShortcuts([{ label: 'Open', icon: 'code', command: 'code "{{cwd}}"' }, { label: 'Both', command: 'echo team' }], 'team'));
    await ask('personal shortcuts', () => api.boardConfig.setShortcuts([{ label: 'Mine', command: 'echo "é"' }], 'local'));
    await ask('the shortcuts', () => api.boardConfig.getShortcuts());

    const prompt = (id, name, body, icon = 'star') => ({ id, name, body, icon });
    const change = (name, what) => ask(name, () => api.boardConfig.applyPromptChange(places.project, what));
    await change('a team prompt', { kind: 'create', prompt: prompt('mine', 'Mine', 'Do it\nnow'), scope: 'team' });
    await change('a personal prompt in the first place', { kind: 'create', prompt: prompt('own', 'Own', 'Do that'), scope: 'personal', position: 1 });
    await change('a prompt of the same name', { kind: 'create', prompt: prompt('other', ' mine ', 'x'), scope: 'team' });
    await change('a prompt with no text', { kind: 'create', prompt: prompt('none', 'None', ' '), scope: 'team' });
    await change('another text for a starter', { kind: 'update', prompt: prompt('starter-review-board', 'My review', 'Look', 'eye'), scope: 'personal' });
    await change('delete a starter', { kind: 'delete', id: 'starter-right-size-models' });
    await change('delete another starter', { kind: 'delete', id: 'starter-suggest-prompts' });
    await change('put a starter back', { kind: 'add-starter', starterId: 'suggest-prompts' });
    await change('move a prompt to the other file', { kind: 'update', prompt: prompt('mine', 'Mine too', 'Do it'), scope: 'personal' });
    await change('delete a prompt that is not there', { kind: 'delete', id: 'never' });
    await ask('the prompts', () => api.boardConfig.getPrompts(places.project));

    await ask('the base branch', () => api.boardConfig.setDefaultBaseBranch('develop'));
    const project = await api.projects.getCurrent();
    await ask('the stop script', () => api.boardConfig.setStopScript(project.id, 'docker compose down\necho done'));
    await pause(1500);
    await ask('is there a board file', () => api.boardConfig.exists());
    await ask('write the board file', () => api.boardConfig.export());
  },
  /** A person edits both files while no program runs. */
  between: ({ project }) => {
    const file = path.join(project, 'kangentic.json');
    const board = JSON.parse(fs.readFileSync(file, 'utf8'));
    const column = board.columns.find((one) => one.name === 'Every field');
    column.color = '#00ff00';
    column.maxAgents = 5;
    board.columns.splice(2, 0, { name: 'From the file', color: '#0000ff', icon: 'zap', automations: { onEnter: [{ name: 'New', type: 'notify', title: 'T', body: 'B' }], onTurnEnd: [{ name: 'Back', type: 'move_to_column', targetColumn: 'Every field', condition: { text: { from: 'user', patterns: ['back', 'go *back'] }, agent: 'It is done' } }] } });
    fs.writeFileSync(file, `${JSON.stringify(board, null, 2)}\n`);
    const local = path.join(project, 'kangentic.local.json');
    const own = fs.existsSync(local) ? JSON.parse(fs.readFileSync(local, 'utf8')) : { version: board.version };
    own.columns = [{ id: column.id, name: 'Every field', description: 'Only here', modelOverride: 'sonnet' }];
    fs.writeFileSync(local, `${JSON.stringify(own, null, 2)}\n`);
  },
  read: async ({ api, ask, pause, places }) => {
    const project = await api.projects.getCurrent();
    await ask('take over the board file', () => api.boardConfig.apply(project.id));
    await pause(1500);
    await ask('what was wrong in it', () => api.boardConfig.getLastWarnings(project.id));
    const inOrder = (await ask('the columns', () => api.swimlanes.list())).map((lane) => lane.id);
    await ask('the automations', () => api.automations.list().then((all) => all.sort((one, other) => inOrder.indexOf(one.swimlane_id) - inOrder.indexOf(other.swimlane_id))));
    await ask('the profiles', () => api.boardConfig.getBoardProfiles());
    await ask('the shortcuts', () => api.boardConfig.getShortcuts());
    await ask('the prompts', () => api.boardConfig.getPrompts(places.project));
    await ask('the settings of the project', () => api.config.get());
  },
};

/** A board file with faults, one that is newer than the program, and one from before automations. */
const boardFiles = {
  name: 'board-files',
  write: async ({ api, ask }) => {
    await ask('write the board file', () => api.boardConfig.export());
  },
  between: ({ project }) => {
    const file = path.join(project, 'kangentic.json');
    const board = JSON.parse(fs.readFileSync(file, 'utf8'));
    board.version = 1;
    board.columns.push(
      { name: 'Unknown type', automations: { onEnter: [{ name: 'What', type: 'fly' }], onTurnEnd: [{ name: 'Known', type: 'notify', title: 'T', body: '', condition: 7 }] } },
      { name: 'Unknown words', permissionMode: 'anything', sessionTarget: 'moon', agentOverride: 'nobody', planExitTarget: 'Nowhere', color: 'not a color' },
      { name: 'Unknown words' },
    );
    board.actions = [{ name: 'Tell', type: 'webhook', config: { url: 'http://127.0.0.1:9/', method: 'POST' } }, { name: 'Run', type: 'run_script', config: { script: 'echo old' } }];
    board.transitions = [{ from: '*', to: 'Testing', actions: ['Tell', 'Run'] }, { from: 'Testing', to: 'Merge', actions: ['Gone'] }];
    board.shortcuts = [{ label: 'Old', command: 'echo old', display: 'both' }];
    fs.writeFileSync(file, JSON.stringify(board, null, 4));
  },
  read: async ({ api, ask, pause }) => {
    const project = await api.projects.getCurrent();
    await ask('take over the board file', () => api.boardConfig.apply(project.id));
    await pause(1500);
    await ask('what was wrong in it', () => api.boardConfig.getLastWarnings(project.id));
    const inOrder = (await ask('the columns', () => api.swimlanes.list())).map((lane) => lane.id);
    await ask('the automations', () => api.automations.list().then((all) => all.sort((one, other) => inOrder.indexOf(one.swimlane_id) - inOrder.indexOf(other.swimlane_id))));
    await ask('the shortcuts', () => api.boardConfig.getShortcuts());
  },
};

const newerFile = {
  name: 'newer-file',
  write: boardFiles.write,
  between: ({ project }) => {
    const file = path.join(project, 'kangentic.json');
    const board = JSON.parse(fs.readFileSync(file, 'utf8'));
    board.version = 99;
    board.columns[1].name = 'Thinking';
    board.columns[1].fromTheFuture = { is: 'kept' };
    board.newPart = [1, 2];
    fs.writeFileSync(file, JSON.stringify(board, null, 2));
  },
  read: async ({ api, ask, pause }) => {
    const project = await api.projects.getCurrent();
    await ask('take over the board file', () => api.boardConfig.apply(project.id));
    await pause(1500);
    await ask('what was wrong in it', () => api.boardConfig.getLastWarnings(project.id));
    const [, second] = await ask('the columns', () => api.swimlanes.list());
    await ask('change a column', () => api.swimlanes.update({ id: second.id, color: '#123123' }));
    await ask('save profiles', () => api.boardConfig.setBoardProfiles([]));
    await ask('save shortcuts', () => api.boardConfig.setShortcuts([], 'team'));
    // Tells the window what is wrong once more, after it began to listen.
    await ask('open the project again', () => api.projects.open(project.id));
    await pause(1500);
  },
};

const settings = {
  name: 'settings',
  write: async ({ api, ask, places }) => {
    await ask('the settings at first', () => api.config.getGlobal());
    // Left alone: what listens on another address, asks a server, downloads a model, or starts with another language.
    const changes = {
      theme: { theme: 'light', themeFollowsSystem: true, themeLight: 'sand', themeDark: 'night' },
      layout: { sidebarVisible: false, boardLayout: 'vertical', cardDensity: 'compact', cardPreview: 'description', columnWidth: 'wide', shrinkEmptyColumns: true, terminalPanelVisible: false, animationsEnabled: false, statusBarVisible: false },
      cards: { showTaskNumbers: false, showTaskPriority: false, showTaskLabels: false, showTaskArtifacts: false, showTaskIssues: false, showTaskPullRequests: false },
      changes: { diffViewMode: 'inline', diffDefaultScope: 'branch', diffIgnoreWhitespace: true, diffCollapseUnchanged: true, diffWrapLines: true, diffUseInlineWhenNarrow: false, diffFileSort: 'status', diffFlatList: true, changesChecksOpen: true, changesHistoryOpen: true },
      folded: { workflowsRunningFolded: true, workflowsPausedFolded: true, workflowsDraftFolded: true, workflowsFinishedFolded: true, gitPushAfterCommit: true, gitCreatePrAsDraft: true },
      monitor: { monitor: { layout: 'table', groupBy: 'status', sort: 'name', liveOnly: true, projectFilter: ['none'], stateFilter: ['idle'], textFilter: 'é' } },
      terminal: { terminal: { shell: 'cmd.exe', fontFamily: 'Consolas', fontSize: 17, showPreview: true, panelHeight: 333, panelCollapsed: true, cursorStyle: 'underline', colors: { background: '#010203' } } },
      agent: { agent: { permissionMode: 'plan', maxConcurrentSessionsEnabled: false, maxConcurrentSessions: 3, idleTimeoutEnabled: false, idleTimeoutMinutes: 45, autoResumeSessionsOnRestart: false, launchOptions: { claude: { chrome: true } } } },
      git: { git: { worktreesEnabled: true, autoCleanup: false, defaultBaseBranch: 'develop', copyFiles: ['.env', 'a b.txt'], initScript: 'npm install', linkNodeModules: false, linkFolders: ['big'], holdPromptForInitScript: false, prAutoRefresh: false, autoFetch: true, prBypassCountsAsReady: false } },
      bar: { contextBar: { showShell: false, showVersion: false, showElapsed: false, showCost: false, showToolCalls: false, showAgentActive: true, showTokens: false, showContextFraction: false, showProgressBar: false, showRateLimits: false } },
      notifications: { notifications: { muted: false, appBadge: false, sounds: { onAgentIdle: 'chime' }, desktop: { onAgentIdle: false }, toasts: { onAgentIdle: false, durationSeconds: 9, maxCount: 2 }, cooldownSeconds: 77 } },
      backlog: { backlog: { priorities: [{ label: 'None', color: '#111111' }, { label: 'Now', color: '#ff0000' }], labelColors: { bug: '#aa0000', 'a b': '#00aa00' } } },
      behavior: { skipDeleteConfirm: true, skipBoardConfigConfirm: false, autoFocusIdleSession: true, stopLeftoverProcesses: false, closeIdleBrowsers: false, windowLightDismiss: 'all', linkClickTarget: 'kangentic', artifacts: { onDone: 'delete' }, restoreWindowPosition: false, autoNameRateLimitPerHour: 5 },
      usage: { statusBarPeriod: 'today', usageStatsPeriod: 'week', usageStatsScope: 'all' },
      browser: { browser: { enabled: false, defaultUrl: 'http://localhost:3000' }, browserAutomation: { enabled: false, allowInteraction: false, allowNavigation: false, allowEval: true, restrictNavigationToLocalhost: true }, devServer: { portRangeStart: 8000, portRangeEnd: 8010 } },
      keys: { hotkeyOverrides: { 'search.togglePalette': 'Ctrl+Alt+K' } },
      knowledge: { knowledgeGraph: { indexingEnabled: false } },
      dictation: { dictation: { language: 'de', autoSubmit: false, releaseBufferMs: 500, experience: 'inline' } },
      phone: { mobileBridge: { relayUrl: 'ws://127.0.0.1:9/' } },
      developer: { developer: { activityDebugOverlay: true, persistConsoleLogs: false, recordIpcTraffic: false, previewInspectionServer: false, previewEvalEnabled: false, stallProfiler: false } },
      agents: { automation: { agent: 'claude', model: 'haiku', effort: 'low' }, workflows: { agent: 'codex', model: 'm', effort: 'high', agentPrompt: 'Plan {{brief_xml}}', agentPaneWidth: 612 } },
      window: { sidebar: { width: 313 }, graphicsAccelerationEnabled: false, graphicsAccelerationOffBy: 'user', autoUpdate: false, stayAwake: true },
      servers: { agent: { executionServers: { opencode: { url: null, auth: { kind: 'basic', username: 'dev', password: 'a "b"' } } } } },
    };
    for (const [name, change] of Object.entries(changes)) await ask(`change ${name}`, () => api.config.set(change));
    await ask('take label colors away', () => api.config.set({ backlog: { labelColors: { bug: '#bb0000' } } }));
    await ask('the settings after it', () => api.config.getGlobal());
    await ask('settings of the project', () => api.config.setProjectOverrides({ theme: 'dark', git: { defaultBaseBranch: 'release', copyFiles: ['only-here'] }, browser: { defaultUrl: 'http://localhost:4000' }, contextBar: { showCost: true }, agent: { execution: { opencode: { mode: 'remote', workingDirectory: null } } } }));
    await ask('what the project holds', () => api.config.getProjectOverrides());
    await ask('both together', () => api.config.get());
    await ask('hand a default on to the projects', () => api.config.syncDefaultToProjects({ git: { autoCleanup: true }, theme: 'light' }));
    await ask('what the project holds after it', () => api.config.getProjectOverrides());
    await ask('save by its folder', () => api.config.setProjectOverridesByPath(places.project, { theme: 'dark', contextBar: { showCost: false } }));
    await ask('what the project holds then', () => api.config.getProjectOverrides());
    await ask('save by a folder that is no project', () => api.config.setProjectOverridesByPath(places.second, { theme: 'dark' }));
    // What a page saves while its window closes, as it does with the places of its windows.
    window.addEventListener('beforeunload', () => api.config.setSync({ sidebar: { width: 299 } }));
  },
  // As an editor leaves it. A save after it has to keep both.
  between: (places) => {
    const file = path.join(places.home, 'data', 'config.json');
    const settings = JSON.parse(fs.readFileSync(file, 'utf8'));
    fs.writeFileSync(file, JSON.stringify({ ...settings, cardDensity: 7, notASetting: { is: 1 } }, null, 2));
  },
  mend: async ({ api, ask }) => {
    // Two programs that both lost it would be equal.
    if ((await api.config.getGlobal()).sidebar.width !== 299) throw new Error('what the page saved while its window closed is lost');
    await ask('a save over what a hand wrote', () => api.config.set({ statusBarVisible: true }));
  },
  read: async ({ api, ask, places }) => {
    await ask('the settings', () => api.config.getGlobal());
    await ask('with the project', () => api.config.get());
    await ask('the project alone', () => api.config.getProjectOverrides());
    await ask('by its folder', () => api.config.getProjectOverridesByPath(places.project));
    await ask('of a folder with none', () => api.config.getProjectOverridesByPath(places.second));
  },
};

const backlog = {
  name: 'backlog',
  write: async ({ api, ask, places }) => {
    const make = (name, input) => ask(name, () => api.backlog.create(input));
    const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
    await ask('no agent in Planning', () => api.swimlanes.update({ id: lanes.Planning, auto_spawn: false }));
    const first = await make('an item with a title alone', { title: 'Only a title' });
    const whole = await make('an item with every field', {
      title: 'Every "field", é', description: 'Two\nlines with `code`', priority: 3, labels: ['bug', 'a b', 'bug'], assignee: 'dev', dueDate: '2027-01-31', itemType: 'Story',
      externalId: '42', externalSource: 'jira', externalUrl: 'https://jira.example.com/browse/ENG-42', externalRepository: 'https://jira.example.com::project::ENG', syncStatus: 'synced', externalMetadata: { a: [1, { b: null }] },
      pendingAttachments: [{ filename: 'dot.png', data: places.picture, media_type: 'image/png' }, { filename: 'a note.txt', data: btoa('hello'), media_type: 'text/plain' }],
    });
    const items = [];
    for (const title of ['Third', 'Fourth', 'Fifth', 'Sixth', 'Seventh']) items.push(await make(`the item ${title}`, { title, labels: ['many', title.toLowerCase()], priority: 1 }));
    await make('an item with no title', { title: '' });
    await ask('change an item', () => api.backlog.update({ id: first.id, title: 'Another title', description: 'New', priority: 4, labels: ['late'] }));
    await ask('change one that is not there', () => api.backlog.update({ id: 'none', title: 'x' }));
    const files = await ask('the files of an item', () => api.backlogAttachments.list(whole.id));
    await ask('a file as an address', () => api.backlogAttachments.getDataUrl(files[0].id));
    await ask('one more file', () => api.backlogAttachments.add({ backlog_task_id: first.id, filename: 'more.txt', data: btoa('more'), media_type: 'text/plain' }));
    await ask('take a file away', () => api.backlogAttachments.remove(files[1].id));
    const order = (await api.backlog.list()).map((item) => item.id);
    await ask('another order', () => api.backlog.reorder([...order.slice(2), ...order.slice(0, 2)], order[0]));
    await ask('another name for a label', () => api.backlog.renameLabel('many', 'some'));
    await ask('a name another label has', () => api.backlog.renameLabel('third', 'some'));
    await ask('delete a label', () => api.backlog.deleteLabel('fourth'));
    await ask('other priorities', () => api.backlog.remapPriorities({ 1: 2, 4: 0 }));
    await ask('delete one', () => api.backlog.delete(items[2].id));
    await ask('delete several', () => api.backlog.bulkDelete([items[3].id, 'none']));
    const promoted = await ask('move two to the board', () => api.backlog.promote({ backlogTaskIds: [whole.id, items[0].id], targetSwimlaneId: lanes['To Do'] }));
    await ask('move one that is gone', () => api.backlog.promote({ backlogTaskIds: ['none'], targetSwimlaneId: lanes['To Do'] }));
    await ask('the board', () => api.tasks.list());
    if (Array.isArray(promoted)) await ask('and one back', () => api.backlog.demote({ taskId: promoted[1].id, priority: 2, labels: ['back'] }));
    const task = await ask('a task of the board', () => api.tasks.create({ title: 'From the board', description: 'It goes back', swimlane_id: lanes['To Do'], labels: ['x'], priority: 3 }));
    await ask('send it to the backlog', () => api.backlog.demote({ taskId: task.id }));
    const paused = await ask('one more for the board', () => api.tasks.create({ title: 'Its automations wait', description: '', swimlane_id: lanes['To Do'] }));
    await ask('pause its automations', () => api.tasks.update({ id: paused.id, automations_disabled: true }));
  },
  read: async ({ api, ask }) => {
    const items = await ask('the backlog', () => api.backlog.list());
    for (const [place, item] of items.entries()) await ask(`the files of item ${place}`, () => api.backlogAttachments.list(item.id));
    await ask('the board', () => api.tasks.list());
  },
};

const projects = {
  name: 'projects',
  write: async ({ api, ask, places }) => {
    const first = await api.projects.getCurrent();
    await ask('look at a folder with Git', () => api.projects.probePath(places.second));
    await ask('look at a folder with none', () => api.projects.probePath(places.plain));
    await ask('look at a folder that is not there', () => api.projects.probePath(`${places.home}\\data\\test-projects\\nowhere`));
    const second = await ask('open a second project', () => api.projects.openByPath(places.second, { name: 'The second', defaultAgent: 'codex' }));
    const third = await ask('open a third project', () => api.projects.openByPath(places.third));
    await ask('start Git in a folder', () => api.projects.ensureGit(places.plain));
    const fourth = await ask('open that one', () => api.projects.openByPath(places.plain));
    await ask('open one that is there already', () => api.projects.openByPath(places.second));
    await ask('another name', () => api.projects.rename(third.id, 'Third, with é'));
    await ask('no name', () => api.projects.rename(third.id, '  '));
    await ask('its agent', () => api.projects.setDefaultAgent(third.id, 'gemini'));
    await ask('its model', () => api.projects.setDefaultModel(third.id, 'opus'));
    await ask('its effort', () => api.projects.setDefaultEffort(third.id, 'high'));
    const work = await ask('a group', () => api.projectGroups.create({ name: 'Work' }));
    const home = await ask('another group', () => api.projectGroups.create({ name: 'Home' }));
    const gone = await ask('a group to delete', () => api.projectGroups.create({ name: 'Gone' }));
    await ask('rename a group', () => api.projectGroups.update(home.id, 'At home'));
    await ask('into a group', () => api.projects.setGroup(second.id, work.id));
    await ask('into the group to delete', () => api.projects.setGroup(third.id, gone.id));
    await ask('delete a group with a project in it', () => api.projectGroups.delete(gone.id));
    await ask('fold a group', () => api.projectGroups.setCollapsed(work.id, true));
    await ask('the groups in another order', () => api.projectGroups.reorder([home.id, work.id]));
    await ask('the projects in another order', () => api.projects.reorder([third.id, fourth.id, first.id, second.id]));
    await ask('files of a project', () => api.projects.searchEntries({ cwd: places.third, query: 'ma', limit: 10 }));
    await ask('take a project out', () => api.projects.delete(fourth.id));
    await ask('go back to the first', () => api.projects.open(first.id));
    await ask('open one that is not there', () => api.projects.open('none'));
    await ask('the projects', () => api.projects.list());
  },
  /** A project's folder is moved by hand. */
  between: ({ second, moved }) => fs.renameSync(second, moved),
  mend: async ({ api, ask, places }) => {
    const all = await ask('the projects', () => api.projects.list());
    await ask('the open one', () => api.projects.getCurrent());
    const second = all.find((project) => project.name === 'The second');
    await ask('open the one whose folder is gone', () => api.projects.open(second.id));
    await ask('tell where it is now', () => api.projects.relocate(second.id, places.moved));
    await ask('open it there', () => api.projects.open(second.id));
    await ask('its columns', () => api.swimlanes.list());
    const folderOf = (place) => place.split(/[\\/]/).at(-1);
    await ask('and the first again', () => api.projects.open(all.find((project) => folderOf(project.path) === folderOf(places.project)).id));
  },
  read: async ({ api, ask }) => {
    for (const project of await ask('the projects', () => api.projects.list())) {
      await ask(`open ${project.name}`, () => api.projects.open(project.id));
      await ask(`the columns of ${project.name}`, () => api.swimlanes.list());
    }
    await ask('the groups', () => api.projectGroups.list());
  },
};

const trackers = {
  name: 'imports',
  write: async ({ api, ask, places }) => {
    const { server, vault } = places;
    const shared = async (source, url, name = source) => {
      const saved = await ask(`${name}: add`, () => api.backlog.importSourcesAdd({ source, url, taskLabel: `from ${name}` }));
      // Two programs that both refuse would be equal, and nothing after it would be compared.
      if (!saved?.id) throw new Error(`${name} was not added`);
      const { repository } = saved;
      await ask(`${name}: may it be read`, () => api.backlog.importCheckCli(source, repository));
      await ask(`${name}: nothing is kept yet`, () => api.backlog.importGetCached({ source, repository }));
      const all = await ask(`${name}: read all`, () => api.backlog.importReconcile({ source, repository, mode: 'full' }));
      await ask(`${name}: read the new ones`, () => api.backlog.importReconcile({ source, repository }));
      const issues = (all?.issues ?? []).slice(0, 2);
      await ask(`${name}: import two`, () => api.backlog.importExecute({ source, repository, sourceId: saved.id, issues }));
      await ask(`${name}: import them again`, () => api.backlog.importExecute({ source, repository, sourceId: saved.id, issues }));
      await ask(`${name}: what is kept`, () => api.backlog.importGetCached({ source, repository }));
      await ask(`${name}: another label`, () => api.backlog.importSourcesUpdate({ id: saved.id, taskLabel: 'changed' }));
    };

    const project = `${server}/acme/web/-/issues`;
    await ask('gitlab: before a sign-in', () => api.backlog.gitlab.authStatus(project));
    await ask('gitlab: add before a sign-in', () => api.backlog.importSourcesAdd({ source: 'gitlab', url: project }));
    await ask('gitlab: which server', () => api.backlog.gitlab.detectServer(server));
    await ask('gitlab: a wrong token', () => api.backlog.gitlab.connectToken({ site: server, token: 'wrong' }));
    await ask('gitlab: no token', () => api.backlog.gitlab.connectToken({ site: server, token: ' ' }));
    await ask('gitlab: the token', () => api.backlog.gitlab.connectToken({ site: server, token: 'made-up-token' }));
    await ask('gitlab: after it', () => api.backlog.gitlab.authStatus(project));
    await shared('gitlab', project);
    await ask('gitlab: a project that is not there', () => api.backlog.importSourcesAdd({ source: 'gitlab', url: `${server}/acme/none` }));

    const board = `${server}/jira/browse/ENG-1`;
    await ask('jira: before a sign-in', () => api.backlog.jira.authStatus(board));
    await ask('jira: which kind', () => api.backlog.jira.detectSite(board));
    await ask('jira: a wrong token', () => api.backlog.jira.connect({ site: board, method: 'pat', secret: 'wrong' }));
    await ask('jira: a password that is wanted with a picture', () => api.backlog.jira.connect({ site: board, method: 'password', username: 'captcha', secret: 'x' }));
    await ask('jira: the token', () => api.backlog.jira.connect({ site: board, method: 'pat', secret: 'made-up-token' }));
    await ask('jira: after it', () => api.backlog.jira.authStatus(board));
    await shared('jira', board);
    await shared('jira', 'project = ENG AND status = "To Do"', 'jql');

    const repository = `${server}/projects/web/repos/app/browse`;
    await ask('bitbucket: before a sign-in', () => api.backlog.bitbucket.authStatus(repository));
    await ask('bitbucket: which server', () => api.backlog.bitbucket.detectServer(server));
    await ask('bitbucket: a wrong token', () => api.backlog.bitbucket.connectToken({ site: server, token: 'wrong' }));
    await ask('bitbucket: the token', () => api.backlog.bitbucket.connectToken({ site: server, token: 'made-up-token' }));
    await ask('bitbucket: after it', () => api.backlog.bitbucket.authStatus(repository));
    await shared('bitbucket', repository);

    await shared('obsidian_notes', vault);
    await shared('obsidian_checklist', vault);
    await ask('obsidian: a folder in no vault', () => api.backlog.importSourcesAdd({ source: 'obsidian_notes', url: places.second }));
    for (const source of ['asana', 'linear', 'trello']) await ask(`${source}: before a sign-in`, () => api.backlog[source].authStatus());
    const sources = await ask('the sources', () => api.backlog.importSourcesList());
    await ask('take one away', () => api.backlog.importSourcesRemove(sources.find((one) => one.source === 'bitbucket').id));
  },
  read: async ({ api, ask, places }) => {
    const sources = await ask('the sources', () => api.backlog.importSourcesList());
    await ask('the backlog', () => api.backlog.list());
    for (const [place, { source, repository }] of sources.entries()) await ask(`kept for source ${place}`, () => api.backlog.importGetCached({ source, repository }));
    // Reads the saved sign-in, which the other program has to be able to open too.
    await ask('is GitLab still signed in', () => api.backlog.gitlab.authStatus(`${places.server}/acme/web`));
    await ask('is Jira still signed in', () => api.backlog.jira.authStatus(`${places.server}/jira/browse/ENG-1`));
    await ask('is Bitbucket still signed in', () => api.backlog.bitbucket.authStatus(`${places.server}/projects/web/repos/app`));
  },
};

export const SECTIONS = [columns, boardFiles, newerFile, settings, backlog, projects, trackers];

const issue = (iid, more = {}) => ({
  id: 1000 + iid, iid, project_id: 7, title: `GitLab issue ${iid}`, description: `Body ${iid}`, state: 'opened', labels: ['bug'], assignees: [{ username: 'dev' }],
  milestone: null, weight: null, due_date: null, web_url: `SERVER/acme/web/-/issues/${iid}`, created_at: '2026-11-01T10:00:00.000Z', updated_at: `2026-11-0${iid}T10:00:00.000Z`, type: 'ISSUE', issue_type: 'issue', references: { short: `#${iid}`, relative: `#${iid}`, full: `acme/web#${iid}` }, ...more,
});

const ticket = (number, more = {}) => ({
  id: `${2000 + number}`, key: `ENG-${number}`,
  fields: { summary: `Jira issue ${number}`, status: { name: 'To Do', statusCategory: { key: 'new' } }, issuetype: { name: 'Bug' }, priority: { name: 'High' }, labels: ['api'], assignee: { displayName: 'Dev', name: 'dev' }, duedate: '2027-02-01', created: '2026-11-01T10:00:00.000+0000', updated: `2026-11-0${number}T10:00:00.000+0000`, attachment: [], description: `*Body* ${number}`, ...more },
  renderedFields: { description: `<p><b>Body</b> ${number}</p><ul><li>one</li><li>two</li></ul>` },
});

const pull = (id) => ({
  id, title: `Pull request ${id}`, description: `Changes ${id}`, state: 'OPEN', open: true, closed: false, createdDate: 1793000000000, updatedDate: 1793000000000 + id,
  fromRef: { displayId: `feature-${id}`, id: `refs/heads/feature-${id}`, latestCommit: 'a'.repeat(40) }, toRef: { displayId: 'main', id: 'refs/heads/main', latestCommit: 'b'.repeat(40) },
  author: { user: { name: 'dev', displayName: 'Dev', slug: 'dev' } }, reviewers: [], links: { self: [{ href: `SERVER/projects/WEB/repos/app/pull-requests/${id}` }] },
});

/** What each tracker answers, by the path. Null is a refusal for the sign-in. */
const ANSWERS = {
  '/api/v4/user': { id: 1, username: 'dev', name: 'Dev' },
  '/api/v4/personal_access_tokens/self': { id: 1, scopes: ['read_api'] },
  '/api/v4/projects/acme%2Fweb': { id: 7, path_with_namespace: 'acme/web' },
  '/api/v4/projects/7/issues': [
    issue(3, { description: 'With a picture\n\n![shot](/uploads/0123456789abcdef0123456789abcdef/shot.png)', due_date: '2027-03-01', labels: ['bug', 'priority::high'], weight: 2, milestone: { title: 'First' } }),
    issue(2, { state: 'closed', assignees: [] }), issue(1, { type: 'INCIDENT', issue_type: 'incident', description: null }),
  ],
  '/api/v4/projects/7/boards': [],
  '/jira/rest/api/2/myself': { name: 'dev', displayName: 'Dev', emailAddress: 'dev@example.com', timeZone: 'UTC' },
  '/jira/rest/api/2/project/ENG': { key: 'ENG', name: 'Engine' },
  '/jira/rest/api/2/search': { startAt: 0, maxResults: 100, total: 2, issues: [ticket(2), ticket(1, { status: { name: 'Done', statusCategory: { key: 'done' } }, assignee: null, duedate: null, priority: null })] },
  '/rest/api/1.0/inbox/pull-requests/count': { count: 0 },
  '/rest/api/1.0/projects/WEB/repos/app': { slug: 'app', name: 'app', project: { key: 'WEB' } },
  '/rest/api/1.0/projects/WEB/repos/app/pull-requests': { values: [pull(2), pull(1)], isLastPage: true, size: 2, limit: 100, start: 0 },
};
const FOR_ANYBODY = {
  '/jira/rest/api/2/serverInfo': { deploymentType: 'Server', version: '9.12.0' },
  '/rest/api/1.0/application-properties': { version: '8.19.0', buildNumber: '1', displayName: 'Bitbucket' },
};

/** GitLab, Jira and Bitbucket on one address of this computer. `asked` keeps every question in its order. */
export function startTrackers() {
  const asked = [];
  const server = http.createServer((request, response) => {
    const { port } = server.address();
    const url = new URL(request.url, 'http://tracker.invalid');
    const { authorization = null, accept = null } = request.headers;
    // The port says for a picture that it takes every kind, which is what no word means.
    const isPicture = /\/uploads\//.test(url.pathname);
    asked.push({ method: request.method, address: request.url, authorization, accept: isPicture && accept === '*/*' ? null : accept });
    const send = (status, body, headers = {}) => {
      const text = JSON.stringify(body).replaceAll('SERVER', `http://127.0.0.1:${port}`);
      response.writeHead(status, { 'content-type': 'application/json', ...headers });
      response.end(text);
    };
    if (url.pathname.endsWith('.png') || /\/uploads\//.test(url.pathname)) {
      response.writeHead(200, { 'content-type': 'image/png' });
      response.end(Buffer.from(PNG, 'base64'));
    } else if (FOR_ANYBODY[url.pathname]) {
      send(200, FOR_ANYBODY[url.pathname]);
    } else if (/^Basic /.test(authorization ?? '') && atob(authorization.slice(6)).startsWith('captcha:')) {
      send(403, {}, { 'x-seraph-loginreason': 'AUTHENTICATION_DENIED' });
    } else if (authorization !== 'Bearer made-up-token') {
      send(401, { message: '401 Unauthorized' });
    } else if (/\/comment$/.test(url.pathname)) {
      send(200, { startAt: 0, maxResults: 100, total: 1, comments: [{ author: { displayName: 'Dev' }, created: '2026-11-02T10:00:00.000+0000', renderedBody: '<p>A remark</p>' }] });
    } else if (ANSWERS[url.pathname]) {
      send(200, ANSWERS[url.pathname], { 'x-next-page': '', 'x-ausername': 'dev' });
    } else {
      send(404, { message: '404 Not Found' });
    }
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve({
      port: server.address().port,
      asked,
      close: () => { server.closeAllConnections(); server.close(); },
    }));
  });
}

/** The notes that both programs read. */
export function makeVault(folder) {
  fs.mkdirSync(path.join(folder, '.obsidian'), { recursive: true });
  fs.mkdirSync(path.join(folder, 'Projects'), { recursive: true });
  fs.writeFileSync(path.join(folder, 'One note.md'), '---\ntags: [bug, "a b"]\npriority: High\ndue: 2027-04-01\n---\n# One\n\nText with [[Two]] and ![[dot.png]].\n\n- [ ] do this #later\n- [x] that is done\n');
  fs.writeFileSync(path.join(folder, 'Projects', 'Two.md'), 'No properties here, é.\n\n- [ ] a second one\n  - [ ] below it\n');
  fs.writeFileSync(path.join(folder, 'dot.png'), Buffer.from(PNG, 'base64'));
  const old = new Date('2026-11-05T10:00:00.000Z');
  for (const file of ['One note.md', path.join('Projects', 'Two.md'), 'dot.png']) fs.utimesSync(path.join(folder, file), old, old);
}
