// The board of a project with several boards, which 0.74.0 does not have. Recorded from a clone of its repo.
import '../record/window';
import { boardActions } from '../record/board';
import { BASES, laneRow, taskRow } from '../record/rows';
import { play, type Actions, type Scenario, type Step } from '../record/scenario';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import {
  openBoardIdOf, selectOpenBoardArchivedCount, selectOpenBoardArchivedTasks, selectOpenBoardLanes, selectOpenBoardTasks, selectOtherBoardTaskIds,
} from '../../../../../../src/renderer/stores/board-store/open-board-slice';

type Row = { id: string };
const ids = (rows: unknown): string[] => (rows as Row[]).map((row) => row.id);
let readLast: unknown[] = [];

const actions: Actions = {
  ...boardActions,
  showBoard: ((boardId: string) => useBoardStore.getState().showBoard(boardId)) as never,
  showBoardOfTask: ((taskId: string) => useBoardStore.getState().showBoardOfTask(taskId)) as never,
  // `same` says which lists are the very ones of the read before, and `whole` which are the store's own.
  readOpenBoard: () => {
    const state = useBoardStore.getState();
    const lists = [selectOpenBoardLanes(state), selectOpenBoardTasks(state), selectOpenBoardArchivedTasks(state), selectOtherBoardTaskIds(state)];
    const same = lists.map((list, index) => list === readLast[index]);
    readLast = lists;
    const [lanes, tasks, archived, others] = lists;
    return {
      board: openBoardIdOf(state), lanes: ids(lanes), tasks: ids(tasks), archived: ids(archived), others: [...(others as Set<string>)].sort(),
      count: selectOpenBoardArchivedCount(state), same, whole: [lanes === state.swimlanes, tasks === state.tasks, archived === state.archivedTasks],
    };
  },
};

// A column names its board right after its id.
const { id: laneId, ...laneFields } = BASES.lane;
BASES.lane = { id: laneId, board_id: undefined, ...laneFields };
const home = (row: Record<string, unknown>) => laneRow({ board_id: 'home', ...row });
const bugs = (row: Record<string, unknown>) => laneRow({ board_id: 'bugs', ...row });
const homeLanes = [
  home({ id: 'todo', name: 'To Do', role: 'todo' }), home({ id: 'build', name: 'Executing', position: 1 }), home({ id: 'done', name: 'Done', position: 2, role: 'done' }),
];
const bugLanes = [
  bugs({ id: 'bug-todo', name: 'To Do', role: 'todo' }), bugs({ id: 'bug-fix', name: 'Fix', position: 1 }), bugs({ id: 'bug-done', name: 'Done', position: 2, role: 'done' }),
];
const lanes = [...homeLanes, ...bugLanes];
const old = '2026-01-02T00:00:00.000Z';
const tasks = [
  taskRow({ id: 't1', title: 'One', swimlane_id: 'todo' }), taskRow({ id: 't2', title: 'Two', swimlane_id: 'build', worktree_path: '/repo/w2', branch_name: 'two' }),
  taskRow({ id: 'b1', title: 'Bug one', swimlane_id: 'bug-todo', worktree_path: '/repo/b1', branch_name: 'bug-one' }), taskRow({ id: 'b2', title: 'Bug two', swimlane_id: 'bug-fix', worktree_path: '/repo/b2' }),
  taskRow({ id: 'lost', title: 'In no column', swimlane_id: 'gone' }),
];
const archived = [
  taskRow({ id: 'a1', title: 'Old', swimlane_id: 'done', archived_at: old }), taskRow({ id: 'x1', title: 'Old bug', swimlane_id: 'bug-done', archived_at: old }), taskRow({ id: 'x2', title: 'Older bug', swimlane_id: 'bug-done', archived_at: old }),
];
const board = { tasks, swimlanes: lanes, archivedTasks: archived, archivedTotalCount: 9, olderCountByBoard: { bugs: 6 }, hydrated: true };
const sessions = { spawnProgress: { b1: 'Starting', t2: 'Starting' }, pendingCommandLabel: { b1: '/go', t2: '/go' } };
const preview = { tasks: archived, totalCount: 9, olderLabelCounts: [['bug', 2]], olderCountByBoard: { bugs: 6 } };
const quietReplies = { 'boardConfig.getBoardProfiles': [], 'automations.list': [], 'boardConfig.getShortcuts': [] };

const read: Step = { do: 'readOpenBoard' };
const show = (boardId: string): Step => ({ do: 'showBoard', with: [boardId] });
const answers = (nextTasks: unknown[], nextLanes: unknown[], nextPreview: unknown = preview): Step[] => [
  { answer: 'tasks.list', value: nextTasks }, { answer: 'swimlanes.list', value: nextLanes }, { answer: 'tasks.listArchivedPreview', value: nextPreview },
];
const moved = (id: string, laneId: string): unknown[] => tasks.map((task) => ((task as Row).id === id ? { ...(task as object), swimlane_id: laneId } : task));
const clean = { hasPendingChanges: false, uncommittedFileCount: 0, unpushedCommitCount: 0, currentBranch: null };
const move = (taskId: string, targetSwimlaneId: string): Step => ({ do: 'moveTask', with: [{ taskId, targetSwimlaneId, targetPosition: 0 }] });

const scenarios: Scenario[] = [
  { about: 'before the columns load', board: {}, steps: [read, { do: 'showBoardOfTask', with: ['t1'] }, read] },
  { about: 'one board shows the lists of the store', board: { ...board, swimlanes: homeLanes, tasks: tasks.slice(0, 2), archivedTasks: archived.slice(0, 1) }, steps: [read, show('home'), read] },
  {
    about: 'another board, and back from the backlog',
    board,
    steps: [read, show('bugs'), read, read, show('bugs'), { do: 'setActiveView', with: ['backlog'] }, show('bugs'), show('gone'), read, show('home'), read],
  },
  { about: 'no project is open', project: null, board, steps: [show('bugs'), read] },
  {
    about: 'the board of a task that somebody opens',
    board,
    steps: [
      { do: 'setActiveView', with: ['backlog'] }, { do: 'showBoardOfTask', with: ['t2'] }, { do: 'showBoardOfTask', with: ['b2'] }, { do: 'showBoardOfTask', with: ['a1'] },
      { do: 'showBoardOfTask', with: ['x1'] }, { do: 'showBoardOfTask', with: ['lost'] }, { do: 'showBoardOfTask', with: ['nobody'] }, read,
    ],
  },
  {
    about: 'the lists stay the same until their own part changes',
    board,
    steps: [read, { do: 'updateAttachmentCount', with: ['b2', 1] }, read, { do: 'setBoardSearchQuery', with: ['x'] }, read, { do: 'updateAttachmentCount', with: ['t2', 1] }, read],
  },
  {
    about: 'a task moves to another board',
    board: { ...board, openBoardId: 'home' },
    sessions,
    replies: { 'git.checkPendingChanges': clean },
    steps: [
      read, move('t2', 'bug-fix'), read,
      { answer: 'tasks.move' }, { answer: 'tasks.list', value: tasks }, { answer: 'tasks.listArchivedPreview', value: preview }, read,
    ],
  },
  { about: 'from To Do to the To Do of another board, which resets nothing', board, sessions, steps: [move('b1', 'todo'), { answer: 'tasks.move' }, { answer: 'tasks.list', value: moved('b1', 'todo') }, { answer: 'tasks.listArchivedPreview', value: preview }, read] },
  { about: 'from a column to the To Do of another board, which resets the task', board, sessions, replies: { 'git.checkPendingChanges': clean }, steps: [move('t2', 'bug-todo'), { answer: 'tasks.move' }, { answer: 'tasks.list', value: moved('t2', 'bug-todo') }, { answer: 'tasks.listArchivedPreview', value: preview }, read] },
  {
    about: 'the columns of one board get another order',
    board,
    steps: [
      { do: 'reorderSwimlanes', with: [['bug-fix', 'bug-todo', 'bug-done']] }, { answer: 'swimlanes.reorder' },
      { do: 'reorderSwimlanes', with: [['build', 'nobody', 'todo']] }, { fail: 'swimlanes.reorder', message: 'Error: No' }, { answer: 'swimlanes.list', value: lanes, maybe: true },
    ],
  },
  { about: 'a load opens the saved board', savedBoards: { 'project-1': 'bugs' }, replies: quietReplies, steps: [{ do: 'loadBoard' }, ...answers(tasks, lanes), read, { do: 'loadBoard' }, ...answers(tasks, lanes), read] },
  { about: 'a load with a saved board that is gone', savedBoards: { 'project-1': 'gone', 'project-2': 'bugs' }, replies: quietReplies, steps: [{ do: 'loadBoard' }, ...answers(tasks, lanes), read] },
  {
    about: 'the board on the screen stays when another one becomes the first',
    board,
    replies: quietReplies,
    steps: [read, { do: 'loadBoard' }, ...answers(tasks, [...bugLanes, ...homeLanes]), read, { do: 'loadBoard' }, ...answers(tasks, bugLanes, { ...preview, olderCountByBoard: {} }), read],
  },
  {
    about: 'a column moves to another board',
    board,
    replies: quietReplies,
    steps: [{ do: 'loadBoard' }, ...answers(tasks, lanes.map((lane) => ((lane as Row).id === 'build' ? { ...(lane as object), board_id: 'bugs' } : lane))), read],
  },
  {
    about: 'the whole archive is loaded, and a change of it fails',
    board: { ...board, openBoardId: 'bugs' },
    steps: [
      read, { do: 'loadArchivedTasks' }, { answer: 'tasks.listArchived', value: archived }, read,
      { do: 'deleteArchivedTask', with: ['x1'] }, read, { fail: 'tasks.delete', message: 'Error: No' }, read,
    ],
  },
  {
    about: 'the board is read again while the whole archive is on the screen, which leaves no older ones to count',
    board: { ...board, openBoardId: 'bugs' },
    replies: quietReplies,
    steps: [
      { do: 'acquireArchiveView' }, { do: 'loadArchivedTasks' }, { answer: 'tasks.listArchived', value: archived }, { do: 'loadBoard' }, ...answers(tasks, lanes), read,
      { do: 'releaseArchiveView' }, { do: 'loadBoard' }, ...answers(tasks, lanes), read,
    ],
  },
  { about: 'a deletion out of a part of the archive fails', board: { ...board, openBoardId: 'bugs' }, steps: [{ do: 'deleteArchivedTask', with: ['x1'] }, read, { fail: 'tasks.delete', message: 'Error: No' }, read] },
];

export default {
  'open-board': {
    call: (scenario: Scenario) => {
      readLast = [];
      return play(actions, scenario);
    },
    inputs: scenarios.map((scenario) => [scenario]),
  },
};
