// What the app's hooks do and answer where the desktop app changed after 0.74.0. Recorded from a clone of its repo at 62d359c82 or later, with
// `node scripts/port-record.mjs crates/renderer/app/fixtures/newer/record.ts --original <the clone>`.
// First, so that the page of the scenes takes the place of the one it makes.
import '../../../../../scripts/port-record-page';
import type { Step } from '../../../hooks/fixtures/record/page';
import { go, playHook, ready, result, wait } from '../record/hooks';
import { answer, open, playSwitch, sync } from '../record/project-switch';
import { project, session, swimlane, task } from '../record/rows';
import { card, playApp, push } from '../record/app';
import { fixedFlyouts, placed, places, type Options, type Place } from '../record/popover';

const loaded: Step = ['lay', 'config', { loading: false }];
const restarts = (answer: string): Step[] => [['clickToast', 'toast-1'], ['answer', 'updater.installUpdate', answer], result, ['toasts'], ['page']];

const ofBoards = ['home', 'bugs'].map((board, index) => swimlane(`${board}-todo`, { role: 'todo', position: index, board_id: board }));
const inputs: Array<[string, Record<string, unknown>, Step[]]> = [
  ['updateToasts', {}, [go, result, ['lay', 'updater', ready('1.0.0')], result, ['lay', 'config', { loading: false }], result, ['toasts'],
    ['answer', 'test.updateConfig', { persisted: true }], ['lay', 'config', { config: { lastSeenReleaseNotesVersion: '1.0.0' } }], ['lay', 'updater', ready('1.0.0', 'waiting')],
    ['lay', 'updater', ready('1.1.0')], ['toasts'], ['fail', 'test.updateConfig', 'disk full'], ['dismissToast', 'toast-1'], result,
    ['lay', 'updater', ready('1.2.0')], result, ['openToast', 'toast-2'], result, ['toasts'],
    ['lay', 'updater', ready('1.3.0')], ['toasts'], ['lay', 'updater', { pageOpen: false }], result,
  ]],
  ['updateToasts', {}, [['lay', 'config', { loading: false, appVersion: '2.0.0' }], ['lay', 'updater', { landing: true, pageOpen: true, ...ready('2.1.0') }], go,
    ['landing'], ['lay', 'updater', { pageOpen: false }], wait(16), ['landing'], ['fail', 'test.updateConfig', 'disk full'], ['toasts'],
  ]],
  ['updateToasts', {}, [['lay', 'config', { loading: false }], ['lay', 'updater', { landing: true, pageOpen: false, ...ready('3.1.0', 'downloading') }], go, wait(16), ['landing'], ['lay', 'updater', ready('')], ['toasts']]],
  ['updateToasts', {}, [['lay', 'config', { loading: false }], ['lay', 'updater', { landing: true, pageOpen: false, ...ready('3.1.0', 'waiting') }], go, wait(16), ['landing'], ['answer', 'test.updateConfig', { persisted: true }], ['toasts']]],
  // The button restarts from there. Each scene has a version of its own, because the original keeps the last it told of.
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('4.0.0')], go, ['buttons'], ...restarts('restarting')]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('5.0.0')], go, ...restarts('waiting')]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('6.0.0')], go, ...restarts('unavailable')]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('7.0.0')], go, ['clickToast', 'toast-1'], ['fail', 'updater.installUpdate', 'no handler'], result, ['toasts'], ['page'], ...restarts('restarting')]],
  // One that asks for a password stays, and a newer version can need none.
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('8.0.0', 'ready', true)], go, ['buttons'], ...restarts('restarting'), ['lay', 'updater', ready('8.1.0')], ['buttons'], ['toasts']]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('9.0.0', 'ready', true)], go, ...restarts('waiting')]],
  // A blocked one has nothing to press.
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('10.0.0')], go, ['toasts'], ['lay', 'updater', ready('10.0.0', 'blocked')], result, ['toasts'], ['page'], ['lay', 'updater', ready('10.0.0')], ['toasts']]],
  // A board of the open project, and one of another.
  ['taskBoardFacts', { project: 'p', board: 'bugs' }, [go, result,
    ['lay', 'projects', { currentProject: project('p'), projects: [project('p'), project('q')] }],
    ['lay', 'board', { openBoardId: 'home', swimlanes: ofBoards }], result, ['props', { project: 'p', board: null }], result, ['props', { project: null, board: 'bugs' }], result,
    ['props', { project: 'p', board: 'gone' }], result,
    ['props', { project: 'q', board: 'bugs' }], answer('boardConfig.getBoardProfiles', []), answer('config.get', { git: { defaultBaseBranch: 'trunk', worktreesEnabled: true }, agent: { permissionMode: 'auto', execution: {} } }),
    answer('swimlanes.list', ofBoards), result, ['props', { project: 'q', board: null }], result, ['props', { project: 'q', board: 'gone' }], result,
  ]],
];

// Which board a project shows when it opens. `picked` is what the settings know of each project.
const lanes = ['home', 'other'].flatMap((board, index) => [swimlane(`${board}-todo`, { role: 'todo', position: index * 2, board_id: board }), swimlane(`${board}-done`, { role: 'done', position: index * 2 + 1, board_id: board })]);
const settings = (picked: Record<string, string>): Step[] => ['config.get', 'config.getGlobal'].map((name) => answer(name, { openBoardByProject: picked }));
const loads = (picked: Record<string, string>): Step[] => [
  answer('tasks.list', [task('a1', { swimlane_id: 'home-todo' }), task('a2', { swimlane_id: 'other-todo' })]), answer('swimlanes.list', lanes),
  answer('tasks.listArchivedPreview', { tasks: [], totalCount: 5, olderLabelCounts: [], olderCountByBoard: { home: 2, other: 3 } }), answer('backlog.list', []), ...settings(picked), ...sync(),
];
const opens = (picked: Record<string, string>): Step[] => [['mount'], ...settings(picked), open('alpha'), ...loads(picked)];
const switches: Record<string, Step[]> = {
  'the board it was left on': opens({ alpha: 'other' }),
  'no board was ever picked': opens({}),
  'the board it was left on is gone': opens({ alpha: 'gone' }),
  'a cold switch, and a warm one back': [...opens({ alpha: 'other', beta: 'home' }), open('beta'), ...loads({ alpha: 'other', beta: 'home' }), open('alpha'), open('beta')],
  'a warm switch to a project with no pick': [...opens({ beta: 'other' }), open('beta'), ...loads({ beta: 'other' }), open('alpha')],
  'no project': [...opens({ alpha: 'other' }), open(null)],
};

// The boards of every project, and what an agent did to projects, groups and boards.
const boardsOf = (...ids: string[]): Record<string, unknown> => ({
  boards: ids.map((id, index) => ({ id, name: index === 0 ? null : id, isHome: index === 0, taskCount: index })), boardIdByTaskId: {},
});
/** The panel stays with the agent it shows when the one that went idle has no tab on this board. */
const goesIdle = (openBoardId: string): Step[] => [
  ['lay', 'project', { currentProject: project('alpha'), projects: [project('alpha')] }], ['mount'], ['lay', 'config', { config: { autoFocusIdleSession: true } }],
  ['lay', 'board', { openBoardId, swimlanes: lanes, tasks: [task('a1', { swimlane_id: 'other-todo' }), task('a2', { swimlane_id: 'home-todo' })] }],
  ['lay', 'session', { sessions: [session('s1', 'a1', 'alpha'), session('s2', 'a2', 'alpha')], activeSessionId: 's2', sessionActivity: { s1: 'thinking', s2: 'thinking' } }],
  push('sessions.onActivity', 's1', 'idle', { kind: 'idle', since: 1 }, 'alpha'),
];
const launches: Record<string, Step[]> = {
  'an agent of the open board goes idle': goesIdle('other'),
  'an agent of another board goes idle': goesIdle('home'),
  'the list of projects changed': [
    ['mount'], answer('projects.list', []), answer('projectGroups.list', []), answer('projects.getCurrent', null), push('projects.onListChanged'), answer('projects.list', [project('alpha')]),
    answer('projectGroups.list', [{ id: 'g1', name: 'Work', position: 0, is_collapsed: false }]), answer('projects.getCurrent', project('alpha')),
  ],
  'a worktree stayed on this computer': [
    ['mount'], push('projects.onWorktreeFolderLeft', { path: '/work/app/.kangentic/removed-worktrees/42-a', reported: false, blockedPath: '/work/app/.kangentic/removed-worktrees/42-a/out/locked' }), card,
    push('projects.onWorktreeFolderLeft', { path: '/work/app/.kangentic/removed-worktrees/43-a', reported: true }), card,
  ],
  'the boards of the projects': [
    ['mount'], answer('projectBoards.list', { alpha: boardsOf('home', 'bugs'), beta: boardsOf('other') }), push('projectBoards.onChanged', { alpha: boardsOf('home') }),
  ],
};

export default {
  'app-launch': { call: playApp, now: '2026-10-04T12:00:00.000Z', inputs: Object.entries(launches).map(([about, steps]) => [steps, about]) },
  'project-switch': { call: playSwitch, now: '2026-10-04T12:00:00.000Z', inputs: Object.entries(switches).map(([about, steps]) => [steps, about]) },
  hooks: { call: playHook, inputs },
  'fixed-flyout-position': { call: placed, inputs: fixedFlyouts.flatMap((option) => places.map((place): [Options, Place] => [option, place])) },
};
