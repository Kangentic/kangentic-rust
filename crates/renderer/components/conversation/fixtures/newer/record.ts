// The toasts and a project with several boards, as the desktop app draws them after 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
// The page comes first: some originals read it while they load.
import { NOW } from '../record/page';
import { draw, toastCases } from '../record/layout-markup';
import { LANES, project, task } from '../layout-data';
import type { LayoutState } from '../layout-state';

const asksForPassword: (typeof toastCases)[number] = ['ToastContainer', {
  toasts: [{ title: 'Ready', message: 'Install it', persistent: true, opens: true, action: { label: 'Restart', icon: 'lock', tip: 'Asks for your password' } }],
}];

const lanes = ['home', 'bugs'].flatMap((board) => LANES.map((lane) => ({ ...lane, id: `${board}-${lane.id}`, board_id: board })));
const summary = (id: string, name: string | null) => ({ id, name, isHome: id === 'home', taskCount: 0 });
const boards = (...rows: object[]) => ({ 'project-1': { boards: rows, boardIdByTaskId: {} } });
const both = boards(summary('home', null), summary('bugs', 'Bugs & <more>'));
const open: LayoutState = {
  project: project(), swimlanes: lanes, boardsByProject: both,
  tasks: [task({ swimlane_id: 'home-lane-code' }), task({ id: 'b', swimlane_id: 'bugs-lane-code' }), task({ id: 'c', swimlane_id: 'bugs-lane-todo' }), task({ id: 'd', swimlane_id: 'bugs-lane-done' })],
};
const named: Array<[string, LayoutState, object?]> = (['TitleBar', 'StatusBar'] as const).flatMap((part): Array<[string, LayoutState, object?]> => [
  [part, open], [part, { ...open, openBoardId: 'bugs' }], [part, { ...open, openBoardId: 'gone' }], [part, { ...open, openBoardId: 'bugs', activeView: 'backlog' }],
  [part, { ...open, boardsByProject: boards(summary('home', 'Alone')) }], [part, { ...open, boardsByProject: {} }],
]);
named.push(['TitleBar', { ...open, openBoardId: 'bugs' }, { showProjectContext: false }]);
/** The newer original writes two classes of the project's name the other way round, which changes nothing. */
const drawBoards: typeof draw = (...given) => draw(...given).map((piece) => piece.replace('font-semibold truncate text-fg |', 'font-semibold text-fg truncate |').replace(/font-semibold truncate text-fg$/, 'font-semibold text-fg truncate'));

export default { boards: { call: drawBoards, inputs: named, now: NOW }, toasts: { call: draw, inputs: [...toastCases, asksForPassword], now: NOW } };
