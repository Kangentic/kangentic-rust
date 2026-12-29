/** Every kind of window, from its start to its end, and what the main window has of them. */
import { record, recordOnMac, type PopOutScenario } from './pop-out';
import { sessionRow, taskRow } from '../../../stores/board/fixtures/record/rows';
import type { PopOutDescriptor } from '../../../../../src/shared/pop-out/pop-out';

const task = { taskId: 't1', projectId: 'project-1' };
const project = { id: 'project-1', path: '/repo', name: 'Repo' };
/** What main answers for a task whose window opens. */
const detailOf = (row: unknown) => ({
  task: row, projectId: 'project-1', projectName: 'Repo', projectPath: '/repo', defaultAgent: null, swimlanes: [], shortcuts: [],
  config: { labelColors: {}, defaultBaseBranch: 'main', worktreesEnabled: true, agentExecution: {}, browserEnabled: true },
});
const session = sessionRow({ id: 's1', taskId: 't1' });
const terminal = sessionRow({
  id: 's2', taskId: 's2', transient: true, commandTerminalSlot: '2', commandTerminalLabel: 'Tests', cwd: '/repo/.kangentic/worktrees/a',
});
const shell = sessionRow({ id: 'shell-1', taskId: 't1', shellFor: { kind: 'task', taskId: 't1' } });
const usage = {
  contextWindow: { usedPercentage: 1, usedTokens: 2, cacheTokens: 3, totalInputTokens: 4, totalOutputTokens: 5, contextWindowSize: 6 },
  cost: { totalCostUsd: 1, totalDurationMs: 2 },
  model: { id: 'model', displayName: 'Model' },
};
const idle = { kind: 'idle', since: 5 };
const snapshot = { rows: [], generatedAt: '2026-05-01T08:00:00.000Z' };
const queue = { columns: [], global: [] };
const trail = [{ uuid: 'u1', ts: 1, text: 'Hello' }];
const surface = (descriptor: PopOutDescriptor, seed?: unknown) => ({ mount: 'surface', with: { descriptor, ...(seed ? { seed } : {}) } });
const artifactChanged = { projectId: 'project-1', taskId: 't1', artifactId: 'a1', version: 2 };
const published = {
  projectId: 'project-1', taskId: 't1', artifactId: 'a1', version: 1, artifactName: 'Page', taskTitle: null, buttonShown: true, outcome: 'published',
};
const built = { projectId: 'project-1', taskId: 't1', artifactId: 'a1', sessionId: 's1' };

/** What a window does with a session push, for one it knows as running, one that is suspended and one it stopped. */
const sessionPushes = [
  { push: 'sessions.onStatus', with: ['s1', session] },
  { push: 'sessions.onExit', with: ['s1', 1, 'project-1', false] },
  { push: 'sessions.onExit', with: ['s1', 0, 'project-1', true] },
  { push: 'sessions.onStatus', with: ['s1', sessionRow({ id: 's1', taskId: 't1', status: 'suspended' })] },
  { push: 'sessions.onExit', with: ['s1', 0, 'project-1', false] },
  { push: 'sessions.onRemoved', with: ['s1', session, 'project-1'] },
];
const panePushes = [
  { push: 'browser.onOffscreenSurfaces', with: [[{ taskId: 't1', driving: true }]] },
  { push: 'browser.onCrashedSurfaces', with: [{ t1: 'crashed' }] },
];

const stats: PopOutScenario[] = [
  {
    about: 'the usage window opens its store once the project and the settings are there',
    steps: [
      surface({ kind: 'stats', params: {} }),
      { answer: 'project.loadCurrent' },
      { set: { configLoaded: true } },
      { push: 'sessions.onUsage', with: ['s1', usage] },
      { push: 'config.onChanged' },
      { unmount: true },
    ],
  },
  {
    about: 'usage comes while the usage window still waits for its project and the settings',
    steps: [
      surface({ kind: 'stats', params: {} }),
      { push: 'sessions.onUsage', with: ['s1', usage] },
      { answer: 'project.loadCurrent' },
      { push: 'sessions.onUsage', with: ['s2', usage] },
      { set: { configLoaded: true } },
    ],
  },
  {
    about: 'the settings do not come, so the usage window waits two seconds',
    steps: [
      surface({ kind: 'stats', params: {} }),
      { fail: 'config.loadConfig', message: 'Error: no file' },
      { fail: 'gpuHealth.readStatus', message: 'Error: no status' },
      { answer: 'project.loadCurrent' },
      { wait: 1_999 },
      { wait: 1 },
    ],
  },
  {
    about: 'the settings were there before',
    start: { configLoaded: true },
    replies: { 'project.loadCurrent': null, 'gpuHealth.readStatus': { softwareRendering: false, webglAvailable: true, webglFeatureStatus: 'enabled', noticePending: false } },
    steps: [surface({ kind: 'stats', params: {} })],
  },
  {
    about: 'the usage window closes before the project is there',
    start: { configLoaded: true },
    steps: [surface({ kind: 'stats', params: {} }), { unmount: true }, { answer: 'project.loadCurrent' }],
  },
  {
    about: 'the usage window closes while it waits for the settings',
    steps: [
      surface({ kind: 'stats', params: {} }), { answer: 'project.loadCurrent' }, { unmount: true },
      { set: { configLoaded: true } }, { wait: 2_000 },
    ],
  },
];

const frame: PopOutScenario[] = [
  {
    about: 'the buttons of a window, and Escape',
    steps: [
      surface({ kind: 'knowledge-graph', params: {} }),
      { click: 'Minimize' },
      { click: 'Maximize' },
      { key: 'Enter' },
      { key: 'Escape', owned: true },
      { set: { windowInALayer: true } },
      { key: 'Escape' },
      { set: { windowInALayer: false } },
      { key: 'Escape' },
      { click: 'popout-close' },
      { push: 'agents.onListChanged' },
      { unmount: true },
    ],
  },
  {
    about: 'the buttons of a window whose close asks first',
    steps: [{ mount: 'controls', with: { closes: true } }, { click: 'popout-close' }, { mount: 'controls', with: {} }, { click: 'popout-close' }],
  },
  { about: 'a window that is gone does not close', steps: [surface({ kind: 'knowledge-graph', params: {} }), { unmount: true }, { key: 'Escape' }, { unload: true }] },
  { about: 'the system closes a window', steps: [surface({ kind: 'knowledge-graph', params: {} }), { unload: true }] },
];

const warm: PopOutScenario[] = [
  {
    about: 'a window built ahead becomes the one an open asks for',
    window: { warmKind: 'changes-file' },
    steps: [
      { mount: 'warm', with: { kind: 'changes-file' } },
      { push: 'config.onChanged' },
      { act: 'WarmDiff.onDrawn' },
      { answer: 'popOut.awaitAdoption', value: { descriptor: { kind: 'stats', params: {} } } },
      { unmount: true },
    ],
  },
  {
    about: 'the diff nobody sees is not drawn in time',
    window: { warmKind: 'changes-file' },
    steps: [
      { mount: 'warm', with: { kind: 'changes-file' } },
      { wait: 4_999 },
      { wait: 1 },
      { answer: 'popOut.awaitAdoption', value: null },
    ],
  },
  {
    about: 'the open brings what it showed',
    window: { warmKind: 'changes-file' },
    steps: [
      { mount: 'warm', with: { kind: 'changes-file' } },
      { act: 'WarmDiff.onDrawn' },
      {
        answer: 'popOut.awaitAdoption',
        value: {
          descriptor: {
            kind: 'changes-file',
            params: { ...task, filePath: 'src/a.ts', projectPath: '/repo', baseBranch: 'main', status: 'M', binary: false, taskDisplayId: 7, taskTitle: 'A task' },
          },
          seed: { filePath: 'src/a.ts', content: { text: { original: 'a', modified: 'b', language: 'typescript' }, image: null } },
        },
      },
    ],
  },
  {
    about: 'the open comes before the diff nobody sees is drawn',
    window: { warmKind: 'changes-file' },
    steps: [
      { mount: 'warm', with: { kind: 'changes-file' } },
      { answer: 'popOut.awaitAdoption', value: { descriptor: { kind: 'stats', params: {} } } },
      { act: 'WarmDiff.onDrawn' },
    ],
  },
  {
    about: 'a window built ahead is for another kind than before',
    window: { warmKind: 'changes-file' },
    steps: [
      { mount: 'warm', with: { kind: 'changes-file' } },
      { act: 'WarmDiff.onDrawn' },
      { mount: 'warm', with: { kind: 'stats' } },
      { mount: 'warm', with: { kind: 'changes-file' } },
      { unmount: true },
    ],
  },
  {
    about: 'Escape in a window built ahead',
    window: { warmKind: 'stats' },
    steps: [{ mount: 'warm', with: { kind: 'stats' } }, { key: 'Escape' }],
  },
  {
    about: 'the ask fails',
    window: { warmKind: 'stats' },
    steps: [{ mount: 'warm', with: { kind: 'stats' } }, { fail: 'popOut.awaitAdoption', message: 'Error: gone' }],
  },
  {
    about: 'the window goes away before the answer',
    window: { warmKind: 'stats' },
    steps: [{ mount: 'warm', with: { kind: 'stats' } }, { unmount: true }, { answer: 'popOut.awaitAdoption', value: { descriptor: { kind: 'stats', params: {} } } }],
  },
  {
    about: 'the page was loaded again after the window became one',
    window: { warmKind: 'stats', descriptor: { kind: 'monitor', params: {} } },
    steps: [{ mount: 'warm', with: { kind: 'stats' } }],
  },
];

const monitor: PopOutScenario[] = [{
  about: 'the monitor window',
  steps: [
    surface({ kind: 'monitor', params: {} }),
    { push: 'agents.onListChanged' },
    { push: 'sessions.onActivity', with: ['s1', 'idle', idle, 'project-1', 't1'] },
    { push: 'sessions.onMessageTrail', with: ['s1', trail, 'project-1'] },
    { push: 'sessions.onFirstOutput', with: ['s1'] },
    { push: 'sessions.onQueueChanged', with: [queue] },
    { push: 'monitor.onChanged', with: [snapshot] },
    ...panePushes,
    { answer: 'browser.getOffscreenSurfaces', value: [{ taskId: 't2', driving: false }] },
    { answer: 'browser.getCrashedSurfaces', value: {} },
    { push: 'localArtifacts.onChanged', with: [artifactChanged] },
    { push: 'localArtifacts.onPublishEnded', with: [published] },
    { push: 'localArtifacts.onBuildEnded', with: [built] },
    { push: 'workflows.onChanged', with: [{ projectId: 'project-1', workflowId: 'w1' }] },
    { set: { watchedWorkflows: ['w1'] } },
    { push: 'workflows.onChanged', with: [{ projectId: 'project-1', workflowId: 'w1' }] },
    { set: { config: { diffViewMode: 'inline' } } },
    { set: { config: { monitor: { layout: 'table', groupBy: 'project', sort: 'recently-started', liveOnly: true, projectFilter: [], stateFilter: ['idle'], textFilter: 'a' } } } },
    { unmount: true },
  ],
}];

const workflows: PopOutScenario[] = [
  {
    about: 'the workflows window opens on its list',
    steps: [
      surface({ kind: 'workflows', params: {} }),
      { push: 'workflows.onChanged', with: [{ projectId: 'project-1', workflowId: 'w1' }] },
      { push: 'agents.onListChanged' },
      { push: 'sessions.onStatus', with: ['s1', session] },
      { push: 'sessions.onRemoved', with: ['s1', session, 'project-1'] },
      { push: 'sessions.onActivity', with: ['s1', 'thinking', { kind: 'turn-active' }] },
      { push: 'sessions.onFirstOutput', with: ['s1'] },
      { push: 'sessions.onQueueChanged', with: [queue] },
      { push: 'sessions.onMessageTrail', with: ['s1', trail] },
      ...panePushes,
      { unmount: true },
    ],
  },
  { about: 'the workflows window opens on a workflow', steps: [surface({ kind: 'workflows', params: { homeProjectId: 'project-1', workflowId: 'w1' } })] },
  { about: 'a workflow without its project opens the list', steps: [surface({ kind: 'workflows', params: { workflowId: 'w1' } })] },
  { about: 'a project without a workflow opens the list', steps: [surface({ kind: 'workflows', params: { homeProjectId: 'project-1' } })] },
  { about: 'a workflow whose project has no name opens the list', steps: [surface({ kind: 'workflows', params: { homeProjectId: '', workflowId: 'w1' } })] },
];

const shellWindow = surface({ kind: 'shell', params: task });
const shells: PopOutScenario[] = [
  {
    about: 'the shell of a task',
    start: { board: { tasks: [taskRow({ id: 't1', title: 'Fix the shell' })] } },
    steps: [
      shellWindow,
      { set: { sessions: { sessions: [shell] } } },
      { answer: 'config.loadConfig' },
      { answer: 'config.loadConfig' },
      { answer: 'session.syncSessions', value: true },
      ...sessionPushes,
      { set: { sessions: { sessions: [] } } },
      { unmount: true },
    ],
  },
  {
    about: 'the second read of the sessions is the one that counts',
    start: { sessions: { sessions: [shell] } },
    replies: { 'config.loadConfig': null },
    steps: [shellWindow, { answer: 'session.syncSessions', value: false }, { answer: 'session.syncSessions', value: true }],
  },
  {
    about: 'neither read of the sessions counts',
    start: { sessions: { sessions: [shell] } },
    replies: { 'config.loadConfig': null },
    steps: [shellWindow, { answer: 'session.syncSessions', value: false }, { answer: 'session.syncSessions', value: false }],
  },
  {
    about: 'the sessions cannot be read',
    replies: { 'config.loadConfig': null },
    steps: [shellWindow, { fail: 'session.syncSessions', message: 'Error: no sessions' }],
  },
  {
    about: 'the second read of the sessions fails',
    replies: { 'config.loadConfig': null },
    steps: [shellWindow, { answer: 'session.syncSessions', value: false }, { fail: 'session.syncSessions', message: 'Error: no sessions' }],
  },
  {
    about: 'the settings of the shell cannot be read',
    steps: [
      shellWindow, { answer: 'session.syncSessions', value: true },
      { fail: 'config.loadConfig', message: 'Error: no file' }, { fail: 'config.loadConfig', message: 'Error: no file' },
    ],
  },
  {
    about: 'the shell of a Command Terminal, which closed before its sessions were read',
    replies: { 'config.loadConfig': null },
    steps: [surface({ kind: 'shell', params: { projectId: 'project-1', taskId: 'command-terminal.2' } }), { unmount: true }, { answer: 'session.syncSessions', value: true }],
  },
];

const terminalWindow = surface({ kind: 'command-terminal', params: { projectId: 'project-1', projectName: 'Repo' } });
const fullProject = { ...project, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: '2026-01-01T00:00:00.000Z', created_at: '2026-01-01T00:00:00.000Z' };
const terminalReplies = {
  'projects.list': [fullProject], 'sessions.waitForCommandTerminalRestore': true, 'config.loadConfig': null,
  'config.loadAgentList': null, 'session.syncSessions': true,
};
const terminals: PopOutScenario[] = [
  {
    about: 'the Command Terminal in a window of its own',
    start: { commandSlots: ['1', '2'] },
    steps: [
      terminalWindow,
      { answer: 'projects.list', value: [fullProject] },
      { answer: 'sessions.waitForCommandTerminalRestore', value: true },
      { answer: 'config.loadConfig' },
      { answer: 'config.loadConfig' },
      { answer: 'config.loadAgentList' },
      { answer: 'session.syncSessions', value: false },
      { answer: 'session.syncSessions', value: true },
      { set: { sessions: { transientSessions: { 'project-1::2': { projectId: 'project-1', slot: '2', sessionId: 's2', branch: null } } } } },
      { set: { sessions: { mountedShellPanes: { 'shell-1': 1 } } } },
      ...sessionPushes,
      { push: 'sessions.onFirstOutput', with: ['s1'] },
      { push: 'sessions.onUsage', with: ['s1', usage] },
      { push: 'sessions.onActivity', with: ['s1', 'idle', idle] },
      { push: 'agents.onListChanged' },
      ...panePushes,
      { push: 'popOut.onCommandTerminalReveal', with: [sessionRow({ id: 's9', taskId: 's9', projectId: 'project-2' })] },
      { push: 'popOut.onCommandTerminalReveal', with: [terminal] },
      { act: 'CommandTerminalLayer.onHide' },
      { unmount: true },
    ],
  },
  { about: 'the project of the terminals is gone', steps: [terminalWindow, { answer: 'projects.list', value: [] }] },
  { about: 'the projects cannot be read', steps: [terminalWindow, { fail: 'projects.list', message: 'Error: no list' }] },
  {
    about: 'neither read of the sessions counts for the terminals',
    replies: { 'projects.list': [fullProject], 'sessions.waitForCommandTerminalRestore': true, 'config.loadConfig': null, 'config.loadAgentList': null, 'session.syncSessions': false },
    steps: [terminalWindow],
  },
  ...['sessions.waitForCommandTerminalRestore', 'config.loadAgentList', 'session.syncSessions'].map((name): PopOutScenario => ({
    about: `the terminals cannot be loaded: ${name}`,
    replies: Object.fromEntries(Object.entries(terminalReplies).filter(([reply]) => reply !== name)),
    steps: [terminalWindow, { fail: name, message: 'Error: no' }],
  })),
  {
    about: 'the settings of the terminals cannot be read',
    replies: Object.fromEntries(Object.entries(terminalReplies).filter(([reply]) => reply !== 'config.loadConfig')),
    steps: [terminalWindow, { fail: 'config.loadConfig', message: 'Error: no' }, { fail: 'config.loadConfig', message: 'Error: no' }],
  },
  {
    about: 'the second read of the sessions fails for the terminals',
    replies: Object.fromEntries(Object.entries(terminalReplies).filter(([reply]) => reply !== 'session.syncSessions')),
    steps: [terminalWindow, { answer: 'session.syncSessions', value: false }, { fail: 'session.syncSessions', message: 'Error: no' }],
  },
  {
    about: 'the terminals close while their stores load',
    replies: { 'projects.list': [fullProject], 'sessions.waitForCommandTerminalRestore': true, 'config.loadConfig': null, 'config.loadAgentList': null },
    steps: [terminalWindow, { unmount: true }, { answer: 'session.syncSessions', value: false }],
  },
  {
    about: 'the window gets the terminals of another project',
    replies: terminalReplies,
    steps: [terminalWindow, surface({ kind: 'command-terminal', params: { projectId: 'project-2', projectName: 'Other' } })],
  },
  { about: 'the terminals close at once', steps: [terminalWindow, { unmount: true }, { answer: 'projects.list', value: [fullProject] }] },
  {
    about: 'the terminals close while they come back',
    replies: { 'projects.list': [fullProject] },
    steps: [terminalWindow, { unmount: true }, { answer: 'sessions.waitForCommandTerminalRestore', value: true }],
  },
];

const browserWindow = surface({ kind: 'browser', params: task });
const browsers: PopOutScenario[] = [
  {
    about: 'the page of a task',
    start: { project },
    steps: [
      browserWindow,
      { answer: 'project.loadCurrent' },
      { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't1', title: 'Fix it' })) },
      { answer: 'session.syncSessions', value: true },
      { set: { sessions: { sessions: [session] } } },
      { push: 'browser.onNavigateRequest', with: ['t2', 'https://example.com/'] },
      { push: 'browser.onNavigateRequest', with: ['t1', 'https://example.com/'] },
      { unmount: true },
    ],
  },
  {
    about: 'the page of a task in its own folder',
    start: { sessions: { sessions: [session] } },
    steps: [browserWindow, { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't1', worktree_path: '/repo/.kangentic/worktrees/a' })) }],
  },
  {
    about: 'neither the task nor the sessions can be read',
    steps: [
      browserWindow,
      { fail: 'monitor.getTaskDetail', message: 'Error: no task' },
      { fail: 'session.syncSessions', message: 'Error: no sessions' },
    ],
  },
  {
    about: 'the window closes before the task is there',
    steps: [
      browserWindow, { unmount: true }, { answer: 'monitor.getTaskDetail', value: null },
      { answer: 'session.syncSessions', value: true }, { answer: 'project.loadCurrent' },
    ],
  },
  {
    about: 'another task in the same window',
    steps: [
      browserWindow,
      { answer: 'monitor.getTaskDetail', value: null },
      { answer: 'session.syncSessions', value: true },
      surface({ kind: 'browser', params: { taskId: 't2', projectId: 'project-1' } }),
      { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't2' })) },
    ],
  },
  {
    about: 'the page of a Command Terminal',
    start: { sessions: { sessions: [] } },
    steps: [
      surface({ kind: 'browser', params: { projectId: 'project-1', taskId: 'command-terminal::project-1::2' } }),
      { push: 'browser.onNavigateRequest', with: ['command-terminal::project-1::3', 'https://example.com/other'] },
      { push: 'browser.onNavigateRequest', with: ['command-terminal::project-1::2', 'https://example.com/first'] },
      { set: { sessions: { sessions: [terminal] } } },
      { push: 'browser.onNavigateRequest', with: ['command-terminal::project-1::3', 'https://example.com/other'] },
      { push: 'browser.onNavigateRequest', with: ['command-terminal::project-1::2', 'https://example.com/second'] },
      { set: { sessions: { sessions: [{ ...terminal, commandTerminalLabel: null }] } } },
      { answer: 'session.syncSessions', value: true },
      { set: { sessions: { sessions: [] } } },
    ],
  },
];

const changesWindow = surface({ kind: 'changes', params: task });
const onBoard = { tasks: [taskRow({ id: 't1', title: 'On the board', worktree_path: '/repo/.kangentic/worktrees/a' })], hydrated: true };
const archived = detailOf(taskRow({ id: 't1', archived_at: '2026-01-02T00:00:00.000Z' }));
const completed = {
  range: { base: 'a', head: 'b' }, commits: [], truncated: false, files: [], totals: null, emptyReason: null,
  branchName: null, baseBranch: 'develop', projectPath: '/repo', webProviderName: null,
};
const changes: PopOutScenario[] = [
  {
    about: 'the changes of a task on the board',
    start: { board: onBoard },
    steps: [
      changesWindow,
      { answer: 'project.loadCurrent' },
      { set: { project } },
      { set: { board: { tasks: [taskRow({ id: 't1', title: 'Renamed', base_branch: 'release' })] } } },
      { set: { config: { git: { defaultBaseBranch: '' } }, board: { tasks: [taskRow({ id: 't1' })] } } },
      { set: { board: { tasks: [taskRow({ id: 't1', base_branch: '' })] } } },
      { set: { board: { tasks: [] } } },
      { unmount: true },
    ],
  },
  {
    about: 'a task that is not on the board and not done',
    steps: [changesWindow, { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't1' })) }, { set: { board: { hydrated: true } } }],
  },
  {
    about: 'the changes of a finished task',
    replies: { 'monitor.getTaskDetail': archived },
    steps: [
      changesWindow,
      { set: { taskChanges: { loading: false } } },
      { set: { taskChanges: { error: 'No repository' } } },
      { set: { taskChanges: { error: '' } } },
      { set: { taskChanges: { error: null, changes: { ...completed, emptyReason: 'no-commits' } } } },
      { set: { taskChanges: { changes: completed } } },
      { set: { taskChanges: { error: 'No repository' } } },
      { set: { taskChanges: { error: '' } } },
    ],
  },
];

const file = { ...task, filePath: 'src/a.ts', projectPath: '/repo', baseBranch: 'main', status: 'M' as const, binary: false, taskDisplayId: 7, taskTitle: 'Fix the parser' };
const fileWindow = (more: object = {}, seed?: unknown) => surface({ kind: 'changes-file', params: { ...file, ...more } }, seed);
const entry = (path: string, more: object = {}) => ({ path, status: 'M', insertions: 1, deletions: 2, binary: false, ...more });
const listed = (...files: object[]) => ({ files, totalInsertions: 1, totalDeletions: 2 });
const content = (modified: string) => ({ text: { original: 'a', modified, language: 'typescript' }, image: null });
const files: PopOutScenario[] = [
  {
    about: 'one file, which changes while it shows',
    steps: [
      fileWindow({ worktreePath: '/repo/.kangentic/worktrees/a', scope: 'working' }),
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts'), entry('src/b.ts', { status: 'R', oldPath: 'src/c.ts' })) },
      { act: 'DiffViewer.open', with: ['src/b.ts'] },
      { act: 'DiffViewer.open', with: ['src/gone.ts'] },
      { act: 'DiffViewer.onViewModeChange', with: ['inline'] },
      { set: { config: { diffViewMode: 'inline' } } },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'diff.fetch', value: content('b') },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts', { status: 'A' })) },
      { answer: 'diff.fetch', value: content('c') },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { fail: 'git.diffFiles', message: 'Error: no repository' },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'git.diffFiles', value: listed() },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'diff.fetch', value: content('d') },
      { unmount: true },
    ],
  },
  {
    about: 'a newer read makes the older one say nothing',
    steps: [
      fileWindow(),
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'diff.fetch', value: content('old') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'diff.fetch', value: content('new') },
    ],
  },
  {
    about: 'a newer read makes the failure of the older one say nothing',
    steps: [fileWindow(), { push: 'git.onDiffChanged', with: ['/repo'] }, { fail: 'git.diffFiles', message: 'Error: too slow' }],
  },
  {
    about: 'the file is another kind of change than the opener knew',
    steps: [
      fileWindow({ status: 'A' }),
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts', { status: 'R', oldPath: 'src/old.ts', binary: true })) },
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'diff.fetch', value: content('c') },
    ],
  },
  {
    about: 'the first content cannot be read, and the second can',
    steps: [
      fileWindow(),
      { fail: 'diff.fetch', message: 'Error: locked' },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'diff.fetch', value: content('b') },
    ],
  },
  {
    about: 'nothing can be read',
    steps: [
      fileWindow({}, { filePath: 'src/a.ts', content: content('seed') }),
      { fail: 'diff.fetch', message: 'Error: locked' },
      { fail: 'git.diffFiles', message: 'Error: no repository' },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'diff.fetch', value: content('b') },
    ],
  },
  {
    about: 'the list of files cannot be read, and the content comes later',
    steps: [fileWindow(), { fail: 'git.diffFiles', message: 'Error: no repository' }, { answer: 'diff.fetch', value: content('b') }],
  },
  {
    about: 'neither content can be read, of the file as it was known and as it is',
    steps: [
      fileWindow({ status: 'A' }),
      { fail: 'diff.fetch', message: 'Error: locked' },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { fail: 'diff.fetch', message: 'Error: still locked' },
    ],
  },
  {
    about: 'the content cannot be read again after it showed',
    steps: [
      fileWindow(),
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts', { status: 'A' })) },
      { fail: 'diff.fetch', message: 'Error: locked' },
    ],
  },
  {
    about: 'the file had another name than the opener knew',
    steps: [
      fileWindow({ status: 'R', oldPath: 'src/x.ts' }),
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts', { status: 'R', oldPath: 'src/old.ts' })) },
      { answer: 'diff.fetch', value: content('c') },
    ],
  },
  {
    about: 'the opener showed the same content',
    steps: [
      fileWindow({ scope: 'staged' }, { filePath: 'src/a.ts', content: content('b') }),
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { answer: 'diff.fetch', value: content('b') },
    ],
  },
  {
    about: 'the opener showed another file',
    steps: [fileWindow({}, { filePath: 'src/b.ts', content: content('b') }), { answer: 'git.diffFiles', value: listed() }],
  },
  {
    about: 'a file of one commit',
    steps: [
      fileWindow({ commitOid: 'abc', scope: 'branch' }),
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { push: 'git.onDiffChanged', with: ['/repo'] },
      { unmount: true },
    ],
  },
  {
    about: 'a file between two commits is not watched',
    steps: [
      fileWindow({ range: { base: 'a', head: 'b' } }),
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
      { unmount: true },
    ],
  },
  {
    about: 'half a range is none',
    steps: [fileWindow({ range: { base: 'a', head: '' } }), { answer: 'diff.fetch', value: content('b') }],
  },
  {
    about: 'the window gets another file',
    steps: [
      fileWindow(),
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts'), entry('src/b.ts')) },
      fileWindow({ filePath: 'src/b.ts', worktreePath: '/elsewhere' }),
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts'), entry('src/b.ts')) },
      { answer: 'diff.fetch', value: content('of b') },
    ],
  },
  {
    about: 'the window gets another commit, and another project of the same folder',
    steps: [
      fileWindow({ commitOid: 'abc', worktreePath: '/a' }),
      fileWindow({ commitOid: 'def', worktreePath: '/a' }),
      fileWindow({ commitOid: 'def', worktreePath: '/a', projectPath: '/other' }),
      fileWindow({ commitOid: 'def', projectPath: '/a' }),
      fileWindow({ projectPath: '/a' }),
      { push: 'git.onDiffChanged', with: ['/a'] },
    ],
  },
  {
    about: 'the window gets another half of a range',
    steps: [
      fileWindow({ range: { base: 'a', head: '' } }),
      fileWindow({ range: { base: 'b', head: '' } }),
      fileWindow({ range: { base: 'b', head: 'c' } }),
      fileWindow({ range: { base: 'b', head: 'c' }, scope: 'staged' }),
    ],
  },
  { about: 'a file of a task with no title, in a folder with no name', steps: [fileWindow({ taskTitle: '', worktreePath: '' })] },
  {
    about: 'the window closes before anything is read',
    steps: [
      fileWindow(), { unmount: true },
      { answer: 'diff.fetch', value: content('b') },
      { answer: 'git.diffFiles', value: listed(entry('src/a.ts')) },
    ],
  },
];

const detail = { ...task, taskDisplayId: 7, taskTitle: 'Fix the parser' };
const taskWindow = (more: object = {}) => surface({ kind: 'task-detail', params: { ...detail, ...more } });
const read = { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't1' })) };
const taskWindows: PopOutScenario[] = [
  {
    about: 'a whole task in a window of its own',
    steps: [
      taskWindow(),
      { key: 'Escape' },
      read,
      { push: 'taskDetailOwnership.onOpenHere', with: ['project-1', 't1', 'monitor'] },
      { push: 'taskDetailOwnership.onOpenHere', with: ['project-1', 't2', 'task-pop-out'] },
      { push: 'taskDetailOwnership.onOpenHere', with: ['project-1', 't1', 'task-pop-out'] },
      { push: 'taskDetailOwnership.onOpenHere', with: ['project-1', 't1', 'task-pop-out'] },
      { key: 'Escape' },
      { set: { sessions: { sessions: [session] } } },
      { set: { sessions: { mountedShellPanes: { 'shell-1': 1, s1: 1 } } } },
      { act: 'MonitorDetailContent.requestClose' },
      { push: 'taskDetailOwnership.onCloseHere', with: ['project-1', 't1', 'board'] },
      { push: 'taskDetailOwnership.onCloseHere', with: ['project-1', 't1', 'task-pop-out'] },
      { unload: true },
      { unmount: true },
    ],
  },
  {
    about: 'what a task window hears',
    steps: [
      taskWindow(),
      ...sessionPushes,
      { push: 'agents.onListChanged' },
      { push: 'monitor.onChanged', with: [snapshot] },
      { push: 'workflows.onChanged', with: [{ projectId: 'project-1', workflowId: 'w1' }] },
      { set: { watchedWorkflows: ['w1'] } },
      { push: 'workflows.onChanged', with: [{ projectId: 'project-1', workflowId: 'w1' }] },
      { push: 'localArtifacts.onChanged', with: [{ ...artifactChanged, taskId: 't2' }] },
      { push: 'localArtifacts.onChanged', with: [artifactChanged] },
      { push: 'localArtifacts.onPublishEnded', with: [published] },
      { push: 'localArtifacts.onBuildEnded', with: [built] },
      { push: 'sessions.onFirstOutput', with: ['s1'] },
      { push: 'sessions.onActivity', with: ['s1', 'idle', idle] },
      { push: 'sessions.onUsage', with: ['s1', usage] },
      { push: 'sessions.onEvent', with: ['s1', { ts: 1, type: 'tool_start', tool: 'Bash' }] },
      { push: 'sessions.onMessageTrail', with: ['s1', trail] },
      { push: 'sessions.onQueueChanged', with: [queue] },
      { push: 'tasks.onSpawnProgress', with: ['t1', 'Starting'] },
      { push: 'tasks.onSpawnProgress', with: ['t1', null] },
      ...panePushes,
      { push: 'browser.onPaneOpenRequest', with: ['project-2', 't1', 'for-user'] },
      { push: 'browser.onPaneOpenRequest', with: ['project-1', 't2', 'for-user'] },
      { push: 'browser.onPaneOpenRequest', with: ['project-1', 't1', 'own-work'] },
      { push: 'browser.onPaneOpenRequest', with: ['project-1', 't1', 'for-user'] },
      { push: 'browser.onPaneOpenRequest', with: ['project-1', 't1', 'own-work'] },
      { push: 'browser.onPaneCloseRequest', with: ['project-2', ['t1']] },
      { push: 'browser.onPaneCloseRequest', with: ['project-1', ['t2']] },
      { push: 'browser.onPaneCloseRequest', with: ['project-1', ['t2', 't1']] },
      { wait: 1_000 },
      { unload: true },
      { unmount: true },
    ],
  },
  {
    about: 'a task window closes before the change of a panel is saved',
    steps: [taskWindow(), read, { push: 'browser.onPaneOpenRequest', with: ['project-1', 't1', 'for-user'] }, { unload: true }],
  },
  {
    about: 'another task and another project are not of this window',
    steps: [
      taskWindow(),
      { push: 'taskDetailOwnership.onOpenHere', with: ['project-2', 't1', 'task-pop-out'] },
      { push: 'taskDetailOwnership.onCloseHere', with: ['project-2', 't1', 'task-pop-out'] },
      { push: 'taskDetailOwnership.onCloseHere', with: ['project-1', 't2', 'task-pop-out'] },
    ],
  },
  {
    about: 'workflows are already watched as the task window starts',
    start: { watchedWorkflows: ['w1'] },
    steps: [taskWindow()],
  },
  {
    about: 'the artifact the opener showed',
    steps: [
      taskWindow({ artifactsView: true, artifactId: 'a1', version: 3, place: { artifactId: 'a1', x: 1, y: 2, zoom: 0.5 } }),
      read,
      { fail: 'taskDetailOwnership.requestOpen', message: 'Error: no window' },
    ],
  },
  { about: 'the overview of the artifacts', steps: [taskWindow({ artifactsView: true }), read] },
  { about: 'an artifact with no id', steps: [taskWindow({ artifactsView: true, artifactId: '', version: 3 }), read] },
  { about: 'an artifact with no version or place, not on show', steps: [taskWindow({ artifactId: 'a1' }), read] },
  {
    about: 'the artifacts were left open',
    steps: [
      taskWindow({ artifactsView: true, artifactId: 'a1', version: 'original' }),
      { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't1', detail_view_state: JSON.stringify({ artifactsOpen: true, changesOpen: true }) })) },
    ],
  },
  {
    about: 'the panels of the task were loaded before',
    start: { sessions: { hydratedDetailViewTasks: { $set: ['t1'] } } },
    steps: [taskWindow({ artifactsView: true }), read],
  },
  { about: 'the task is gone', steps: [taskWindow(), { answer: 'monitor.getTaskDetail', value: null }] },
  { about: 'the task window closes before its task is there', steps: [taskWindow(), { unmount: true }, read] },
];

const button = (more: object = {}) => ({ mount: 'button', with: { descriptor: { kind: 'changes', params: task }, ...more } });
const mainWindow: PopOutScenario[] = [
  {
    about: 'the button that opens a window, and then brings it to the front',
    steps: [button(), { click: 'pop-out-button-changes' }, { set: { openPopOuts: ['changes:project-1:t1'] } }, { click: 'pop-out-button-changes' }, button({ subtle: true })],
  },
  {
    about: 'the button with its name beside it',
    steps: [button({ labeled: true }), { click: 'pop-out-button-changes' }, { set: { openPopOuts: ['changes:project-1:t1'] } }, { click: 'pop-out-button-changes' }],
  },
  {
    about: 'the button with an open and a name of its own',
    steps: [button({ label: 'Move out', opens: true }), { click: 'pop-out-button-changes' }, { set: { openPopOuts: ['changes:project-1:t1'] } }, { click: 'pop-out-button-changes' }],
  },
  {
    about: 'the header of something that can move out',
    steps: [
      { mount: 'header', with: { descriptor: { kind: 'monitor', params: {} } } },
      { mount: 'header', with: { descriptor: { kind: 'browser', params: task }, className: 'h-10 px-4', popOutLabeled: true, actions: 'Refresh' } },
    ],
  },
  {
    about: 'closing a window from the main one',
    start: { openPopOuts: ['command-terminal:project-1'] },
    steps: [
      { mount: 'window', with: { descriptor: { kind: 'command-terminal', params: { projectId: 'project-1', projectName: 'Repo' } } } },
      { click: 'close' },
      { set: { openPopOuts: [] } },
    ],
  },
  {
    about: 'a window is kept ready while it is wanted',
    steps: [
      { mount: 'prewarm', with: { kind: 'changes-file', wanted: false } },
      { mount: 'prewarm', with: { kind: 'changes-file', wanted: true } },
      { mount: 'prewarm', with: { kind: 'changes-file', wanted: true } },
      { fail: 'popOut.setPrewarmDemand', message: 'Error: no' },
      { mount: 'prewarm', with: { kind: 'stats', wanted: true } },
      { unmount: true },
    ],
  },
  {
    about: 'whether a task has a window of its own',
    steps: [
      { mount: 'poppedOut', with: { projectId: 'project-1', taskId: 't1' } },
      { set: { openPopOuts: ['task-detail:project-1:t1'] } },
      { mount: 'poppedOut', with: { projectId: null, taskId: 't1' } },
    ],
  },
  {
    about: 'windows open and close',
    start: {
      project,
      openPopOuts: ['changes:project-1:t1', 'browser:project-1:t1'],
      sessions: { commandBarVisible: true, sessions: [terminal], changesOpenTasks: { $set: ['t1'] }, shellOpenEntities: { $set: ['t1', 'command-terminal::project-1::2'] } },
    },
    steps: [
      { openSet: ['changes:project-1:t1', 'command-terminal:project-2'] },
      { openSet: ['changes:project-1:t1', 'command-terminal:project-1'] },
      { set: { sessions: { commandBarVisible: true } } },
      { openSet: ['changes:project-1:t1', 'command-terminal:project-1', 'shell:project-1:t1', 'shell:project-1:command-terminal.2', 'task-detail:project-1:t1'] },
      { openSet: ['command-terminal:project-1', 'shell:project-1:t1', 'shell:project-1:command-terminal.2', 'task-detail:project-1:t1'] },
      { openSet: ['shell:project-1:command-terminal.2', 'task-detail:project-1:t1'] },
      { openSet: ['task-detail:project-1:t1', 'stats', 'nonsense', 'command-terminal:project-1'] },
      { set: { sessions: { sessions: [], _pendingOpenCommandTerminal: false } } },
      { openSet: ['task-detail:project-1:t1', 'task-detail:project-1:t2'] },
      { openSet: [] },
      { answer: 'monitor.getTaskDetail', value: detailOf(taskRow({ id: 't1', detail_view_state: JSON.stringify({ browserOpen: true }) })) },
      { fail: 'monitor.getTaskDetail', message: 'Error: gone' },
      { wait: 1_000 },
    ],
  },
  {
    about: 'windows close while the board shows another project',
    start: {
      project: { id: 'project-2', path: '/other', name: 'Other' },
      openPopOuts: ['changes:project-1:t1', 'changes:project-1:t2', 'changes-file:project-1:t2:src/a b/c.ts', 'command-terminal:project-1'],
      sessions: { sessions: [terminal], changesOpenTasks: { $set: ['t1', 't2'] }, changesViewMode: { t1: 'expanded' } },
    },
    steps: [
      { openSet: ['changes:project-1:t1', 'changes:project-1:t2'] },
      { openSet: ['changes:project-1:t2'] },
      { wait: 1_000 },
    ],
  },
  {
    about: 'windows open and close with no project open',
    start: { openPopOuts: ['command-terminal:project-1'], sessions: { sessions: [terminal] } },
    steps: [
      { openSet: ['command-terminal:project-2', 'task-detail:project-1:t1'] },
      { openSet: [] },
      { answer: 'monitor.getTaskDetail', value: null },
    ],
  },
];

/** Where the system draws the buttons of a window itself. */
const onMac: PopOutScenario[] = [
  { about: 'a window on macOS', steps: [surface({ kind: 'knowledge-graph', params: {} }), { key: 'Escape' }] },
  { about: 'the window of a task on macOS, before its task is there', steps: [taskWindow()] },
];

const everything = [
  ...frame, ...stats, ...warm, ...monitor, ...workflows, ...shells, ...terminals, ...browsers, ...changes, ...files, ...taskWindows, ...mainWindow,
];
export const mac = () => recordOnMac(onMac);
export default () => record(everything, [
  [null, null, ''],
  [null, null, '#stats'],
  [null, null, '#monitor'],
  [null, 'browser', '#stats'],
  [null, 'nonsense', '#stats'],
  [{ kind: 'browser', params: task }, 'browser', ''],
  [{ kind: 'stats', params: {} }, null, '#stats'],
]);
