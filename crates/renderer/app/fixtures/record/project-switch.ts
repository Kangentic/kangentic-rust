// What opening another project does to the stores and the windows.
import type { Scene, Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { useProjectSwitchEffect } from '../../../../../src/renderer/hooks/useProjectSwitchEffect';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { cancelSync } from '../../../../../src/renderer/stores/session-store';
import { getRetainedTask } from '../../../../../src/renderer/window-manager/bridge/retained-task-snapshots';
import { WORKSPACE_SCHEMA_VERSION } from '../../../../../src/shared/types';
import { playStores, type Data } from './app-stores';
import { project, session, swimlane, task } from './rows';

export const playSwitch = (steps: Step[]): Promise<unknown[]> => playStores(steps, (scene: Scene) => ({
  mount: () => { mount(() => useProjectSwitchEffect(useProjectStore((state) => state.currentProject)), {}); },
  cancelSync,
  retained: () => { scene.note('retained', ['a1', 'a2', 'a3'].filter((id) => getRetainedTask(id) !== null)); },
}));

export const open = (id: string | null, more: Data = {}): Step => ['lay', 'project', { currentProject: id === null ? null : project(id, more) }];
const lay = (state: Data): Step => ['lay', 'session', state];
export const answer = (name: string, value: unknown): Step => ['answer', name, value];

interface Loaded {
  tasks?: Data[];
  config?: Data;
  sessions?: Data[];
  backlog?: Data[];
}

const backlogItem = (id: string, position = 0): Data => ({
  id, title: `Item ${id}`, description: '', priority: 0, labels: [], position, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
  external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: '2026-10-04T10:00:00.000Z', updated_at: '2026-10-04T10:00:00.000Z',
});
const lanes = [swimlane('todo', { role: 'todo' }), swimlane('doing', { position: 1 })];
const settings = (config: Data = {}): Step[] => [answer('config.get', config), answer('config.getGlobal', {})];
/** The windows are read from the settings of all projects. */
const saved = (config: Data): Step[] => [answer('config.get', config), answer('config.getGlobal', config)];
const board = ({ tasks = [], backlog = [] }: Loaded = {}): Step[] => [
  answer('tasks.list', tasks), answer('swimlanes.list', lanes), answer('tasks.listArchivedPreview', { tasks: [], totalCount: 0, olderLabelCounts: [] }), answer('backlog.list', backlog),
];
export const sync = (sessions: Data[] = []): Step[] => [
  ...['sessions.getUsage', 'sessions.getActivity', 'sessions.getActivityReasons', 'sessions.getEventsCache', 'sessions.getFirstOutput', 'tasks.getSpawnProgress', 'sessions.getMessageTrails'].map((name) => answer(name, {})),
  answer('sessions.list', sessions),
];
/** What the main process answers when a project opens for the first time. */
const loaded = (given: Loaded = {}): Step[] => [...board(given), ...settings(given.config), ...sync(given.sessions)];
/** The window with no project, and its settings. */
const start = (config: Data = {}): Step[] => [['mount'], ...settings(config)];

const floating = { x: 0.1, y: 0.1, w: 0.5, h: 0.5 };
const workspace = (...windows: Data[]): Data => ({
  version: WORKSPACE_SCHEMA_VERSION, windows: windows.map((window) => ({ title: window.taskId, geometry: floating, restoreGeometry: null, state: 'floating', ...window })), tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 }, focusedTaskId: null,
});

const alphaTask = task('a1');
const alpha: Loaded = { tasks: [alphaTask] };
const beta: Loaded = { tasks: [task('b1')] };
const row = session('s1', 'a1', 'alpha');
const chosen = { lastActiveTaskByProject: { alpha: 'a1' } };
/** The settings and sessions come before the board, so the choice is known when the sessions are. */
const choosing = (given: Data): Step[] => [...start(), open('alpha'), ...settings(chosen), ...sync([given]), ...board(alpha)];
const alphaWindow = { workspaceByProject: { alpha: workspace({ taskId: 'a1', kind: 'task-detail' }) } };

const cases: Record<string, Step[]> = {
  'the first project of a start': [...start(), open('alpha'), ...loaded(alpha)],
  'what loads behind the board': [
    ...start(), open('alpha'), ...loaded(alpha), answer('boardConfig.getBoardProfiles', []), answer('automations.list', []), answer('boardConfig.getShortcuts', []),
    answer('boardConfig.getLastWarnings', ['A column is gone']), answer('tasks.takeConversationExpired', []), answer('agents.list', []), answer('agents.list', []),
  ],
  'the same project again': [...start(), open('alpha'), ...loaded(alpha), lay({ dialogSessionIds: ['s1'] }), open('alpha', { name: 'Renamed' })],
  'a cold switch and a warm one back': [...start(), open('alpha'), ...loaded({ ...alpha, sessions: [row] }), lay({ detailTaskId: 'a1' }), open('beta'), ...loaded(beta), open('alpha')],
  'each project has its own backlog': [
    ...start(), open('alpha'), ...loaded({ ...alpha, backlog: [backlogItem('i1'), backlogItem('i2', 1)] }), open('beta'), ...loaded({ ...beta, backlog: [backlogItem('i3')] }), open('alpha'),
    open('gamma'), ...loaded(),
  ],
  'a switch before the board was there': [...start(), open('alpha'), open('beta'), ...loaded(alpha), ...loaded(beta), open('alpha')],
  'a switch back before the board was there': [...start(), open('alpha'), open('beta'), open('alpha'), ...loaded(alpha), ...loaded(beta), ...loaded(alpha)],
  'no project after one': [...start(), open('alpha'), ...loaded(alpha), lay({ detailTaskId: 'a1', activeSessionId: 's1' }), open(null), ...settings(), open('alpha')],
  'a sync that was ended': [...start(), open('alpha'), lay({ _pendingOpenTaskId: 'a1' }), ['cancelSync'], ...loaded(alpha)],
  'settings that cannot be read': [...start(), open('alpha'), ...board(alpha), ...sync(), ['fail', 'config.get', 'Error: locked'], answer('config.getGlobal', {})],
  'settings that cannot be read, after another switch': [...start(alphaWindow), open('alpha'), ...sync(), open('beta'), ['fail', 'config.get', 'Error: locked']],
  'settings that cannot be read, before the sessions are': [...start(), open('alpha'), ['fail', 'config.get', 'Error: locked'], ...sync()],
  'a board that cannot be read': [...start(), open('alpha'), ['fail', 'tasks.list', 'Error: gone'], ['fail', 'backlog.list', 'Error: gone'], ...settings(), ...sync()],
  'the task that was chosen last': choosing(row),
  'the task that was chosen last, on a warm switch': [...choosing(row), open('beta'), ...settings(chosen), ...sync([row]), ...board(beta), open('alpha')],
  'the task that was chosen last is paused': choosing(session('s1', 'a1', 'alpha', { status: 'suspended' })),
  'the session of the last task is a Command Terminal': choosing(session('s1', 'a1', 'alpha', { transient: true })),
  'the session of the last task is of another project': choosing(session('s1', 'a1', 'beta')),
  'a click waited for a cold project': [
    ...start(), lay({ _pendingOpenTaskId: 'a1', _pendingOpenConversation: 's1', _pendingScrollToTurnUuid: 'turn' }), open('alpha'), ...loaded(alpha),
  ],
  'a click waited for a warm project': [
    ...start(), open('alpha'), ...loaded(alpha), open('beta'), ...loaded(beta), lay({ _pendingOpenTaskId: 'a1', _pendingOpenConversation: 's1', _pendingScrollToTurnUuid: 'turn' }), open('alpha'),
  ],
  'a conversation waited with no turn': [
    ...start(), lay({ _pendingOpenConversation: 's1', scrollToTurnUuid: 'old', pendingTuiAnchor: { sessionId: 's1', visibleLines: ['one'], atBottom: false } }), open('alpha'), ...loaded(alpha),
  ],
  'empty ids wait for nothing': [
    ...start(), lay({ _pendingOpenTaskId: '', _pendingOpenConversation: '', _pendingScrollToTurnUuid: '' }), open('alpha'), ...settings({ lastActiveTaskByProject: { alpha: '' } }), ...sync([row]),
  ],
  'windows come back': [...start(alphaWindow), open('alpha'), ...loaded({ ...alpha, sessions: [row], config: alphaWindow }), open('beta'), ...loaded(beta), open('alpha')],
  // The windows a start brings back ask for no resume, and the ones of a switch do.
  'a start brings a window back and resumes nothing': [
    ['mount'], ...saved(alphaWindow), open('alpha'), ...board(alpha), ...saved(alphaWindow), ...sync(), open('beta'), ...loaded(beta), open('alpha'),
  ],
  'a window with no kind is one of a task': [...start({ workspaceByProject: { alpha: workspace({ taskId: 'a1' }) } }), open('alpha')],
  'a conversation does not hold the panel': [...start({ workspaceByProject: { alpha: workspace({ taskId: 's1', kind: 'conversation' }) } }), open('alpha'), ...loaded(alpha)],
  'conversations close at a switch': [
    ...start(), open('alpha'), ...loaded(alpha), ['window', 'conversation', 's1'], ['window', 'task-detail', 'a1'], open('beta'), ...loaded(beta), open('alpha'),
  ],
  'a window with a page stays': [
    ...start(), open('alpha'), ...loaded({ tasks: [alphaTask, task('a2'), task('a3')] }), ['window', 'task-detail', 'a1'], ['window', 'task-detail', 'a2'], ['window', 'task-detail', 'a3'],
    lay({ browserOpenTasks: ['a1'], browserHeldTasks: ['a2'] }), open('beta'), ['retained'], ...loaded(beta), open('gamma'), ['retained'], open('alpha'), ['retained'],
  ],
  'the board manager closes': [...start(), open('alpha'), ...loaded(alpha), ['lay', 'board', { boardManagerOpen: true }], open('beta')],
  'what a Command Terminal did stays': [
    ...start(), open('alpha'), ...loaded(alpha),
    lay({
      sessionEvents: { c1: [{ ts: 1, type: 'tool_start', tool: 'Bash' }], s1: [{ ts: 2, type: 'tool_start', tool: 'Bash' }] },
      transientSessions: { 'alpha::one': { projectId: 'alpha', slot: 'one', sessionId: 'c1', branch: null } },
    }),
    open('beta'),
  ],
};

export default {
  'project-switch': {
    call: playSwitch,
    now: '2026-10-04T12:00:00.000Z',
    inputs: Object.entries(cases).map(([about, steps]) => [steps, about]),
  },
};
