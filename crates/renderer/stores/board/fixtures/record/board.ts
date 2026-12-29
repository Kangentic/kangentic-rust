/** What can be done with the board, and the scenarios that do it. */
import type { Actions, Scenario, Step } from './scenario';
import { dice, type Dice } from './random';
import { automationRow, grow, laneRow, sessionRow, taskRow } from './rows';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import * as sharing from '../../../../../../src/renderer/stores/board-store/structural-sharing';
import { reconcileLanePins } from '../../../../../../src/renderer/stores/board-store/lane-pins';
import { selectAutomationCounts } from '../../../../../../src/renderer/stores/board-store/automations-slice';

type Store = Record<string, (...args: unknown[]) => unknown>;
const store = (): Store => useBoardStore.getState() as unknown as Store;

const PLAIN = [
  'createTask', 'updateTask', 'deleteTask', 'moveTask', 'updateAttachmentCount', 'setTaskRuntimeOverride',
  'createSwimlane', 'updateSwimlane', 'deleteSwimlane', 'reorderSwimlanes', 'loadBoardProfiles', 'saveBoardProfiles',
  'loadAutomations', 'replaceAutomationsForColumn', 'runAutomationAgain',
  'loadArchivedTasks', 'acquireArchiveView', 'releaseArchiveView', 'archiveTask', 'unarchiveTask', 'deleteArchivedTask',
  'bulkDeleteArchivedTasks', 'bulkUnarchiveTasks',
  'setCompletingTask', 'markCompletionAnimationDone', 'approveCompletion', 'cancelCompletion', 'finalizeCompletion',
  'clearRecentlyArchived', 'addCompletingTaskId', 'removeCompletingTaskId',
  'requestDoneConfirmAnimated', 'requestDoneConfirmDirect', 'confirmPendingDone', 'cancelPendingDone',
  'enqueueMoveConfirm', 'confirmPendingMove', 'cancelPendingMove',
  'setConfigWarnings', 'receiveOpenConfigWarnings', 'fetchOpenConfigWarnings', 'dismissConfigWarnings', 'setPendingConfigChange',
  'applyConfigChange', 'dismissConfigChange', 'loadBoard', 'loadShortcuts',
  'setActiveView', 'openBoardManager', 'closeBoardManager',
  'togglePriorityFilter', 'toggleLabelFilter', 'clearBoardFilters', 'setBoardSearchQuery', 'requestBoardSearchFocus',
  'requestNewTask', 'dismissNewTask', 'pinTaskLane', 'dropTaskLanePin', 'clearLanePins',
];

export const boardActions: Actions = {
  ...Object.fromEntries(PLAIN.map((name) => [name, (...args: unknown[]) => store()[name](...args)])),
  getTasksBySwimlane: ((laneId: string) => (store().getTasksBySwimlane(laneId) as { id: string }[]).map((task) => task.id)) as never,
  // `groups` says which part of the column each card is in; a card it leaves out is parked.
  reorderTaskInColumn: ((taskId: string, laneId: string, activeId: string, overId: string, groups?: Record<string, string>) =>
    store().reorderTaskInColumn(taskId, laneId, activeId, overId, groups && ((id: string) => groups[id] ?? 'parked'))) as never,
};

const lanes = [
  laneRow({ id: 'todo', name: 'To Do', role: 'todo', icon: 'layers' }),
  laneRow({ id: 'plan', name: 'Planning', position: 1, auto_spawn: true, auto_command: '  /plan ', icon: 'map' }),
  laneRow({ id: 'build', name: 'Executing', position: 2, auto_spawn: true, auto_command: ' ', max_agents: 2 }),
  laneRow({ id: 'review', name: '', position: 3 }),
  laneRow({ id: 'done', name: 'Done', position: 4, role: 'done' }),
];
const later = '2026-01-02T00:00:00.000Z';
const tasks = [
  taskRow({ id: 't1', title: 'One' }),
  taskRow({ id: 't2', title: 'Two', position: 1 }),
  taskRow({ id: 't3', title: 'Three', swimlane_id: 'build', session_id: 's3', worktree_path: '/repo/w3' }),
  taskRow({ id: 't4', title: 'Four', swimlane_id: 'build', position: 1, branch_name: 'four' }),
  taskRow({ id: 't5', title: 'Five', swimlane_id: 'build', position: 2 }),
  taskRow({ id: 't6', title: 'Six', swimlane_id: 'review', display_id: 6, workflow_id: 'w1', worktree_path: '/repo/w6' }),
];
const archived = [
  taskRow({ id: 'a1', title: 'Old one', swimlane_id: 'done', archived_at: later }),
  taskRow({ id: 'a2', title: 'Old two', swimlane_id: 'done', archived_at: later, position: 1 }),
  taskRow({ id: 'a3', title: 'Old three', swimlane_id: 'done', archived_at: later, display_id: 6, workflow_id: 'w1' }),
];
const board = { tasks, swimlanes: lanes, archivedTasks: archived, archivedTotalCount: 9, olderLabelCounts: [['bug', 2]], hydrated: true };
const sessions = {
  sessions: [
    sessionRow({ id: 's3', taskId: 't3' }), sessionRow({ id: 's6', taskId: 't6' }), sessionRow({ id: 'sa', taskId: 'a1', status: 'suspended' }),
    sessionRow({ id: 'sb', taskId: 'a2', status: 'suspended' }),
  ],
  activeSessionId: 's3',
  sessionActivity: { s3: 'thinking', s6: 'thinking' },
};
const preview = { tasks: archived, totalCount: 9, olderLabelCounts: [['bug', 2]] };
const other = { id: 'project-2', path: '/other' };
const home = { id: 'project-1', path: '/repo' };

const change = (id: string, fields: Record<string, unknown>, from: unknown[] = tasks): unknown[] =>
  from.map((task) => ((task as { id: string }).id === id ? { ...(task as object), ...fields } : task));
const move = (taskId: string, targetSwimlaneId: string, targetPosition?: number) =>
  ({ taskId, targetSwimlaneId, ...(targetPosition === undefined ? {} : { targetPosition }) });

/** The answers to a board that is read again. */
const boardReplies = {
  'tasks.list': tasks, 'swimlanes.list': lanes, 'tasks.listArchivedPreview': preview,
  'boardConfig.getBoardProfiles': [], 'automations.list': [], 'boardConfig.getShortcuts': [],
};
const answerBoard: Step[] = [
  { answer: 'tasks.list', value: tasks }, { answer: 'swimlanes.list', value: lanes }, { answer: 'tasks.listArchivedPreview', value: preview },
];
const settleMove = (next: unknown[]): Step[] => [
  { answer: 'tasks.move' }, { answer: 'tasks.list', value: next }, { answer: 'tasks.listArchivedPreview', value: preview },
];

const completing = (taskId: string, fields: Record<string, unknown> = {}) => ({
  taskId, targetSwimlaneId: 'done', targetPosition: 0, originSwimlaneId: 'review',
  task: tasks.find((task) => task.id === taskId), startRect: { left: 1, top: 2, width: 200, height: 80.5 }, projectId: 'project-1', ...fields,
});
const unsaved = { hasPendingChanges: true, uncommittedFileCount: 2, unpushedCommitCount: 1, currentBranch: 'five' };
const clean = { ...unsaved, hasPendingChanges: false, uncommittedFileCount: 0, unpushedCommitCount: 0, currentBranch: null };
const confirm = (taskId: string, title: string) =>
  ({ input: move(taskId, 'todo', 0), uncommittedFileCount: 1, unpushedCommitCount: 0, taskTitle: title, hasWorktree: true });
const automation = { name: 'Ping', type: 'notify', trigger: 'enter', enabled: true, config: {}, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null };
const profile = { id: 'p1', name: 'Fast', columns: {} };
const shortcut = { id: 'c1', label: 'Editor', icon: 'terminal', command: 'code .', source: 'team' };
const PAUSE = 'Pause the workflow to move tasks.';
/** A failure the main process never saw, which is the kind the window reports. */
const unseen = (name: string): Step => ({ fail: name, message: `Error: No handler registered for '${name}'` });

const written: Scenario[] = [
  // First, because the icon catalog stays loaded for every scenario after it.
  {
    about: 'a board with an icon that has to load first',
    pendingIcons: true,
    steps: [
      { do: 'loadBoard' },
      { answer: 'tasks.list', value: tasks },
      { answer: 'swimlanes.list', value: change('plan', { icon: 'rocket' }, lanes) },
      { answer: 'tasks.listArchivedPreview', value: preview },
      { answer: 'boardConfig.getShortcuts', value: [{ ...shortcut, icon: 'rocket' }] },
    ],
  },
  {
    about: 'the board is read, and read again with the same content',
    steps: [
      { do: 'loadBoard' },
      ...answerBoard,
      { answer: 'boardConfig.getBoardProfiles', value: [profile] },
      { answer: 'automations.list', value: [automationRow({ id: 'm1' })] },
      { answer: 'boardConfig.getShortcuts', value: [shortcut] },
      { do: 'loadBoard' },
      { answer: 'tasks.listArchivedPreview', value: preview },
      { answer: 'swimlanes.list', value: lanes },
      { answer: 'tasks.list', value: tasks },
      { answer: 'boardConfig.getBoardProfiles', value: [profile] },
      { answer: 'automations.list', value: [automationRow({ id: 'm1' })] },
      { answer: 'boardConfig.getShortcuts', value: [shortcut] },
      { do: 'loadBoard' },
      { answer: 'tasks.list', value: change('t2', { title: 'Two again' }) },
      { answer: 'swimlanes.list', value: change('review', { name: 'Review' }, lanes) },
      { answer: 'tasks.listArchivedPreview', value: { ...preview, tasks: change('a2', { labels: ['bug'] }, archived), totalCount: 8, olderLabelCounts: [] } },
      { answer: 'boardConfig.getBoardProfiles', value: [] },
      { answer: 'automations.list', value: [automationRow({ id: 'm1', enabled: false })] },
      { answer: 'boardConfig.getShortcuts', value: [{ ...shortcut, icon: 'zap' }] },
    ],
  },
  {
    about: 'parts of the board that cannot be read',
    board,
    steps: [
      { do: 'loadBoard' },
      unseen('swimlanes.list'),
      unseen('boardConfig.getShortcuts'),
      { do: 'loadBoard' },
      { fail: 'swimlanes.list', message: 'The database is locked' },
      { do: 'loadBoardProfiles' },
      { fail: 'boardConfig.getBoardProfiles', message: 'No file' },
      { do: 'loadAutomations' },
      { fail: 'automations.list', message: 'No table' },
      { do: 'loadArchivedTasks' },
      { fail: 'tasks.listArchived', message: 'The database is locked' },
      { do: 'loadShortcuts' },
      { fail: 'boardConfig.getShortcuts', message: 'No file' },
    ],
  },
  {
    about: 'another project opens while everything is read',
    board,
    steps: [
      { do: 'loadBoard' },
      { do: 'loadBoardProfiles' },
      { do: 'loadAutomations' },
      { do: 'loadShortcuts' },
      { do: 'loadArchivedTasks' },
      { project: other },
      ...answerBoard,
      { answer: 'boardConfig.getBoardProfiles', value: [profile] },
      { answer: 'automations.list', value: [] },
      { answer: 'boardConfig.getShortcuts', value: [shortcut] },
      { answer: 'tasks.listArchived', value: archived },
      { do: 'loadBoard' },
      { project: null },
      ...answerBoard,
      { do: 'loadBoard' },
      ...answerBoard,
    ],
  },
  {
    about: 'the whole archive, read once for two screens and kept while one shows it',
    board,
    steps: [
      { do: 'acquireArchiveView' },
      { do: 'loadArchivedTasks' },
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.listArchived', value: archived },
      { do: 'loadBoard' },
      ...answerBoard,
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.listArchived', value: archived.slice(1) },
      { do: 'loadBoard' },
      ...answerBoard,
      unseen('tasks.listArchived'),
      { do: 'releaseArchiveView' },
      { do: 'releaseArchiveView' },
      { do: 'loadBoard' },
      ...answerBoard,
    ],
  },
  {
    about: 'the archive of two projects at once',
    board,
    steps: [
      { do: 'loadArchivedTasks' },
      { project: other },
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.listArchived', value: [archived[0]] },
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.listArchived', value: [archived[1]] },
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.listArchived', value: archived },
    ],
  },
  {
    about: 'the whole archive arrives while a move reads the newest of it',
    board,
    steps: [
      { do: 'moveTask', with: [move('t1', 'review')] },
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.move' },
      { answer: 'tasks.listArchived', value: archived },
      { answer: 'tasks.list', value: change('t1', { swimlane_id: 'review', position: 1, updated_at: later }) },
      { answer: 'tasks.listArchivedPreview', value: preview },
      { answer: 'tasks.listArchived', value: archived.slice(0, 2) },
      { do: 'moveTask', with: [move('t2', 'review')] },
      { answer: 'tasks.move' },
      { answer: 'tasks.list', value: tasks },
      { answer: 'tasks.listArchived', value: archived },
    ],
  },
  {
    about: 'moves that start an agent, resume one, and start none',
    board, sessions,
    steps: [
      { do: 'moveTask', with: [move('t1', 'plan', 0)] },
      ...settleMove(change('t1', { swimlane_id: 'plan', session_id: 's1', updated_at: later })),
      { do: 'moveTask', with: [move('t3', 'plan')] },
      ...settleMove(change('t3', { swimlane_id: 'plan', session_id: 's9', updated_at: later })),
      { do: 'moveTask', with: [move('t2', 'plan')] },
      ...settleMove(change('t2', { swimlane_id: 'plan', updated_at: later })),
      { do: 'moveTask', with: [move('t2', 'review')] },
      ...settleMove(tasks),
      { project: null },
      { do: 'moveTask', with: [move('t5', 'plan')] },
      ...settleMove(change('t5', { swimlane_id: 'plan', session_id: 's5', updated_at: later })),
      { do: 'moveTask', with: [move('gone', 'plan')] },
      ...settleMove(change('t5', { swimlane_id: 'plan', session_id: 's5', updated_at: later })),
      { do: 'moveTask', with: [move('t4', 'no such column')] },
      ...settleMove(tasks),
    ],
  },
  {
    about: 'a second move of a card overtakes the first, at each place the first waits',
    board, sessions,
    steps: [
      { do: 'moveTask', with: [move('t1', 'plan')] },
      { do: 'moveTask', with: [move('t1', 'review')] },
      { answer: 'tasks.move' },
      { answer: 'tasks.move' },
      { do: 'moveTask', with: [move('t1', 'build', 0)] },
      { answer: 'tasks.list', value: tasks },
      { answer: 'tasks.listArchivedPreview', value: preview },
      { fail: 'tasks.move', message: 'The task is gone' },
      ...answerBoard,
    ],
  },
  {
    about: 'a move that fails after a newer one started',
    board,
    steps: [
      { do: 'moveTask', with: [move('t1', 'plan')] },
      { do: 'moveTask', with: [move('t1', 'review')] },
      { fail: 'tasks.move', message: 'Too late' },
      ...settleMove(change('t1', { swimlane_id: 'review', updated_at: later })),
    ],
  },
  {
    about: 'moves that fail, each step of them',
    board, sessions, replies: boardReplies,
    steps: [
      { do: 'moveTask', with: [move('t1', 'plan', 0)] },
      unseen('tasks.move'),
      { do: 'moveTask', with: [move('t3', 'done')] },
      { fail: 'tasks.move', message: '' },
      { do: 'moveTask', with: [move('t2', 'plan')] },
      { fail: 'tasks.move', message: 'worktree add failed' },
      { do: 'moveTask', with: [move('t1', 'plan', 0), false, null] },
      { fail: 'tasks.move', message: 'No project' },
    ],
  },
  {
    about: 'the board cannot be read after a move',
    board, sessions,
    steps: [
      { do: 'moveTask', with: [move('t1', 'plan', 0)] },
      { answer: 'tasks.move' },
      { fail: 'tasks.listArchivedPreview', message: 'The database is locked' },
      { answer: 'tasks.list', value: tasks },
      { answer: 'tasks.list', value: tasks },
      { answer: 'swimlanes.list', value: lanes },
      { answer: 'tasks.listArchivedPreview', value: preview },
    ],
  },
  {
    about: 'another project opens during a move',
    board, sessions,
    steps: [
      { do: 'moveTask', with: [move('t1', 'review')] },
      { do: 'moveTask', with: [move('t2', 'review')] },
      { do: 'moveTask', with: [move('t5', 'review')] },
      { answer: 'tasks.move' },
      { project: other },
      { answer: 'tasks.list', value: tasks },
      { answer: 'tasks.listArchivedPreview', value: preview },
      { answer: 'tasks.move' },
      { fail: 'tasks.move', message: 'Gone' },
      { do: 'moveTask', with: [move('t4', 'review'), true, 'project-1'] },
      { answer: 'tasks.move' },
    ],
  },
  {
    about: 'a move to To Do that has to ask',
    board, sessions,
    steps: [
      { do: 'moveTask', with: [move('t3', 'todo', 0)] },
      { answer: 'git.checkPendingChanges', value: unsaved },
      { do: 'moveTask', with: [move('t4', 'todo')] },
      { fail: 'git.checkPendingChanges', message: 'No git' },
      { do: 'moveTask', with: [move('t3', 'todo', 1)] },
      ...settleMove(tasks),
      { do: 'confirmPendingMove' },
      ...settleMove(change('t3', { swimlane_id: 'todo', session_id: null, updated_at: later })),
      { do: 'cancelPendingMove' },
      ...answerBoard,
      { do: 'cancelPendingMove' },
      { do: 'confirmPendingMove' },
    ],
  },
  {
    about: 'a move to To Do with nothing to lose',
    board, sessions: { ...sessions, spawnProgress: { t3: 'Starting', t9: 'Starting' }, pendingCommandLabel: { t3: '/plan' } },
    steps: [
      { do: 'moveTask', with: [move('t3', 'todo', 0)] },
      { answer: 'git.checkPendingChanges', value: clean },
      ...settleMove(change('t3', { swimlane_id: 'todo', session_id: null, updated_at: later })),
      { do: 'moveTask', with: [move('t5', 'todo')] },
      ...settleMove(tasks),
      { do: 'moveTask', with: [move('t1', 'todo', 1)] },
      ...settleMove(tasks),
      { project: null },
      { do: 'moveTask', with: [move('t4', 'todo')] },
      ...settleMove(tasks),
    ],
  },
  {
    about: 'a question about a card that is somewhere else by now',
    board,
    steps: [
      { do: 'enqueueMoveConfirm', with: [confirm('t3', 'Three')] },
      { do: 'enqueueMoveConfirm', with: [confirm('t4', 'Four')] },
      { do: 'enqueueMoveConfirm', with: [confirm('gone', 'Gone')] },
      { do: 'enqueueMoveConfirm', with: [confirm('t4', 'Four again')] },
      { do: 'enqueueMoveConfirm', with: [confirm('t1', 'One')] },
      { do: 'pinTaskLane', with: ['t4', { laneId: 'todo', fromLaneId: 'build', fromUpdatedAt: later }] },
      { do: 'confirmPendingMove' },
      ...answerBoard,
      { do: 'confirmPendingMove' },
      { do: 'confirmPendingMove' },
      { do: 'confirmPendingMove' },
    ],
  },
  {
    about: 'a workflow that runs holds its tasks',
    board, sessions, workflow: 'running', replies: boardReplies,
    steps: [
      { do: 'moveTask', with: [move('t6', 'build')] },
      { do: 'moveTask', with: [move('t6', 'todo'), true, 'project-2'] },
      { do: 'moveTask', with: [move('t6', 'review', 0)] },
      { fail: 'tasks.move', message: PAUSE },
      { do: 'moveTask', with: [move('t1', 'review', 0)] },
      { fail: 'tasks.move', message: PAUSE },
      { do: 'unarchiveTask', with: [{ id: 'a3', targetSwimlaneId: 'todo' }] },
      { do: 'unarchiveTask', with: [{ id: 'a3', targetSwimlaneId: 'review' }] },
      { fail: 'tasks.unarchive', message: PAUSE },
      { do: 'bulkUnarchiveTasks', with: [['a1', 'a3'], 'todo'] },
      { do: 'bulkUnarchiveTasks', with: [['a1'], 'todo'] },
      { fail: 'tasks.bulkUnarchive', message: 'No column' },
    ],
  },
  {
    about: 'a paused workflow lets a person move its tasks',
    board, sessions, workflow: 'paused',
    steps: [
      { do: 'moveTask', with: [move('t6', 'build')] },
      { answer: 'tasks.move' },
      { do: 'unarchiveTask', with: [{ id: 'a3', targetSwimlaneId: 'todo' }] },
    ],
  },
  {
    about: 'cards within their column',
    board,
    steps: [
      { do: 'reorderTaskInColumn', with: ['t3', 'build', 't3', 't3'] },
      { do: 'reorderTaskInColumn', with: ['t3', 'build', 't3', 't5'] },
      { answer: 'tasks.move' },
      { answer: 'tasks.list', value: tasks },
      { do: 'reorderTaskInColumn', with: ['t5', 'build', 't5', 't3'] },
      { do: 'reorderTaskInColumn', with: ['t5', 'build', 't5', 't4'] },
      { answer: 'tasks.move' },
      { answer: 'tasks.move' },
      { do: 'reorderTaskInColumn', with: ['t5', 'build', 't5', 't3'] },
      { answer: 'tasks.list', value: tasks },
      unseen('tasks.move'),
      ...answerBoard,
      { do: 'reorderTaskInColumn', with: ['t1', 'build', 't1', 't3'] },
      ...answerBoard,
      { do: 'reorderTaskInColumn', with: ['t1', 'todo', 't1', 't2'] },
      { do: 'moveTask', with: [move('t1', 'review')] },
      { fail: 'tasks.move', message: 'Too late' },
    ],
  },
  {
    about: 'cards within a column with an agent limit',
    board: { ...board, tasks: [...tasks, taskRow({ id: 't7', swimlane_id: 'build', position: 3 }), taskRow({ id: 't8', swimlane_id: 'build', position: 4 })] },
    replies: { 'tasks.move': null },
    steps: [
      { do: 'reorderTaskInColumn', with: ['t7', 'build', 't7', 't3', { t3: 'holding', t5: 'inLine', t7: 'inLine' }] },
      { do: 'reorderTaskInColumn', with: ['t8', 'build', 't8', 't4', { t3: 'holding', t5: 'inLine', t7: 'inLine' }] },
      { do: 'reorderTaskInColumn', with: ['t8', 'build', 't8', 't3', { t3: 'holding', t8: 'holding' }] },
      { do: 'reorderTaskInColumn', with: ['t3', 'build', 't3', 't8', { t3: 'holding', t8: 'holding', t4: 'inLine' }] },
      { do: 'reorderTaskInColumn', with: ['t4', 'build', 't4', 't5', { t3: 'holding' }] },
      { do: 'reorderTaskInColumn', with: ['t1', 'build', 't1', 't5', {}] },
    ],
  },
  {
    about: 'a waiting card dropped on one that runs stays first in line',
    board, replies: { 'tasks.move': null },
    steps: [
      { do: 'reorderTaskInColumn', with: ['t4', 'build', 't4', 't3', { t3: 'holding', t4: 'inLine', t5: 'inLine' }] },
      { do: 'reorderTaskInColumn', with: ['t5', 'build', 't5', 't3', { t3: 'holding', t4: 'inLine', t5: 'inLine' }] },
    ],
  },
  {
    about: 'a task made, changed and deleted',
    board, sessions, firstRunDone: false,
    steps: [
      { do: 'createTask', with: [{ title: 'New', description: '', swimlane_id: 'todo' }] },
      { answer: 'tasks.create', value: taskRow({ id: 't9', title: 'New', position: 2 }) },
      { do: 'createTask', with: [{ title: '', description: '', swimlane_id: 'todo' }] },
      { fail: 'tasks.create', message: 'A title is needed' },
      { do: 'updateTask', with: [{ id: 't1', title: 'Uno' }] },
      { answer: 'tasks.update', value: taskRow({ id: 't1', title: 'Uno' }) },
      { do: 'updateTask', with: [{ id: 'a1', title: 'Older' }] },
      { answer: 'tasks.update', value: taskRow({ id: 'a1', title: 'Older', swimlane_id: 'done' }) },
      { do: 'updateTask', with: [{ id: 'a1', title: '' }] },
      { fail: 'tasks.update', message: 'A title is needed' },
      { do: 'deleteTask', with: ['t3'] },
      { answer: 'tasks.delete' },
      { do: 'deleteTask', with: ['a1'] },
      { fail: 'tasks.delete', message: 'EBUSY: resource busy' },
      { do: 'updateAttachmentCount', with: ['t1', 2] },
      { do: 'updateAttachmentCount', with: ['t1', -3] },
      { do: 'updateAttachmentCount', with: ['gone', 1] },
      { do: 'getTasksBySwimlane', with: ['build'] },
      { do: 'archiveTask', with: ['t1'] },
      { do: 'archiveTask', with: ['t1'] },
    ],
  },
  {
    about: 'another project opens while a task is made, and while one is deleted',
    board, sessions,
    steps: [
      { do: 'createTask', with: [{ title: 'New', description: '', swimlane_id: 'todo' }] },
      { project: other },
      { answer: 'tasks.create', value: taskRow({ id: 't9', title: 'New', position: 2 }) },
      { project: home },
      { do: 'deleteTask', with: ['t3'] },
      { project: other },
      { fail: 'tasks.delete', message: 'EBUSY: resource busy' },
    ],
  },
  {
    about: 'one task deleted from two places at once',
    board, sessions,
    steps: [
      { do: 'deleteTask', with: ['t3'] },
      { do: 'deleteTask', with: ['t3'] },
      { answer: 'tasks.delete' },
      { fail: 'tasks.delete', message: 'Task t3 not found' },
    ],
  },
  {
    about: 'another project opens before the question about To Do is answered',
    board, sessions,
    steps: [
      { do: 'moveTask', with: [move('t3', 'todo', 0)] },
      { answer: 'git.checkPendingChanges', value: unsaved },
      { do: 'moveTask', with: [move('t4', 'todo')] },
      { project: other },
      { fail: 'git.checkPendingChanges', message: 'No git' },
      { do: 'confirmPendingMove' },
      { do: 'confirmPendingMove' },
    ],
  },
  {
    about: 'a first task when the first run is over',
    steps: [
      { do: 'createTask', with: [{ title: 'New', description: '', swimlane_id: 'todo' }] },
      { answer: 'tasks.create', value: taskRow({ id: 't9', title: 'New', position: 2 }) },
    ],
  },
  {
    about: 'a model for one task',
    board,
    steps: [
      { do: 'setTaskRuntimeOverride', with: ['t1', { model: 'large', effort: 'high' }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: true, mode: 'persisted' } },
      { do: 'setTaskRuntimeOverride', with: ['t1', { model: null }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: true, mode: 'restart' } },
      ...answerBoard,
      { do: 'setTaskRuntimeOverride', with: ['t1', { effort: null }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: false, reason: 'no such model' } },
      { do: 'setTaskRuntimeOverride', with: ['t1', { effort: 'low' }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: false, reason: 'suspend failed: busy' } },
      { do: 'setTaskRuntimeOverride', with: ['t1', { effort: 'max' }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: false, reason: 'respawn failed: busy' } },
      { do: 'setTaskRuntimeOverride', with: ['t1', { effort: 'high' }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: false, reason: 'respawn aborted' } },
      { do: 'setTaskRuntimeOverride', with: ['t1', { model: 'small' }] },
      { fail: 'tasks.setRuntimeOverride', message: 'No task' },
      { do: 'setTaskRuntimeOverride', with: ['gone', { model: 'small' }] },
      { fail: 'tasks.setRuntimeOverride', message: 'No task' },
    ],
  },
  {
    about: 'tasks that come back from Done',
    board, sessions,
    steps: [
      { do: 'unarchiveTask', with: [{ id: 'gone', targetSwimlaneId: 'build' }] },
      { do: 'unarchiveTask', with: [{ id: 'a1', targetSwimlaneId: 'build', position: 1 }] },
      { answer: 'tasks.unarchive', value: taskRow({ id: 'a1' }) },
      { answer: 'tasks.list', value: [...tasks, taskRow({ id: 'a1', title: 'Old one', swimlane_id: 'build', session_id: 's7', position: 1 })] },
      { answer: 'tasks.listArchivedPreview', value: { ...preview, tasks: archived.slice(1), totalCount: 8 } },
      { do: 'unarchiveTask', with: [{ id: 'a2', targetSwimlaneId: 'todo' }] },
      { fail: 'tasks.unarchive', message: 'git worktree add failed' },
      ...answerBoard,
      { do: 'unarchiveTask', with: [{ id: 'a2', targetSwimlaneId: 'review', position: 40 }] },
      { answer: 'tasks.unarchive', value: taskRow({ id: 'a2' }) },
      { answer: 'tasks.list', value: tasks },
      { answer: 'tasks.listArchivedPreview', value: preview },
      { project: null },
      { do: 'unarchiveTask', with: [{ id: 'a1', targetSwimlaneId: 'plan' }] },
      { answer: 'tasks.unarchive', value: taskRow({ id: 'a1' }) },
      { answer: 'tasks.list', value: [...tasks, taskRow({ id: 'a1', title: 'Old one', swimlane_id: 'build', session_id: 's7', position: 1 })] },
      { answer: 'tasks.listArchivedPreview', value: preview },
    ],
  },
  {
    about: 'a restore that is asked for twice',
    board, sessions,
    steps: [
      { do: 'unarchiveTask', with: [{ id: 'a1', targetSwimlaneId: 'build', position: 1 }] },
      { do: 'unarchiveTask', with: [{ id: 'a1', targetSwimlaneId: 'build', position: 1 }] },
      { answer: 'tasks.unarchive', value: taskRow({ id: 'a1' }) },
      { answer: 'tasks.list', value: [...tasks, taskRow({ id: 'a1', title: 'Old one', swimlane_id: 'build', session_id: 's7', position: 1 })] },
      { answer: 'tasks.listArchivedPreview', value: { ...preview, tasks: archived.slice(1), totalCount: 8 } },
    ],
  },
  {
    about: 'a restore that fails after the whole archive arrived',
    board, sessions,
    steps: [
      { do: 'unarchiveTask', with: [{ id: 'a1', targetSwimlaneId: 'review' }] },
      { do: 'loadArchivedTasks' },
      { answer: 'tasks.listArchived', value: archived },
      unseen('tasks.unarchive'),
      ...answerBoard,
    ],
  },
  {
    about: 'tasks deleted from Done',
    board, sessions,
    steps: [
      { do: 'deleteArchivedTask', with: ['a1'] },
      { answer: 'tasks.delete' },
      { do: 'deleteArchivedTask', with: ['gone'] },
      unseen('tasks.delete'),
      { do: 'bulkDeleteArchivedTasks', with: [['a1', 'a2']] },
      { answer: 'bulk progress', value: { completed: 1, total: 2, failures: [] } },
      { answer: 'tasks.bulkDelete', value: { deleted: 2, failures: [{ id: 'a2', error: 'EBUSY' }] } },
      { do: 'bulkDeleteArchivedTasks', with: [['a3']] },
      { answer: 'tasks.bulkDelete', value: { deleted: 1, failures: [{ id: 'a3', error: 'EBUSY' }] } },
      { do: 'bulkDeleteArchivedTasks', with: [['a3']] },
      { answer: 'tasks.bulkDelete', value: { deleted: 1, failures: [] } },
    ],
  },
  {
    about: 'many tasks at once from Done',
    board, sessions,
    steps: [
      { do: 'bulkDeleteArchivedTasks', with: [['a1', 'a2']] },
      unseen('tasks.bulkDelete'),
      { do: 'bulkUnarchiveTasks', with: [['a1', 'a2'], 'build'] },
      { answer: 'tasks.bulkUnarchive' },
      { answer: 'tasks.list', value: tasks },
      { do: 'bulkUnarchiveTasks', with: [['a3'], 'review'] },
      { answer: 'tasks.bulkUnarchive' },
      unseen('tasks.list'),
      ...answerBoard,
      { do: 'bulkUnarchiveTasks', with: [['a3'], 'review'] },
      { answer: 'tasks.bulkUnarchive' },
      { answer: 'tasks.list', value: tasks },
      { do: 'bulkUnarchiveTasks', with: [['a1', 'a2'], 'gone'] },
      { answer: 'tasks.bulkUnarchive' },
      { answer: 'tasks.list', value: tasks },
    ],
  },
  {
    about: 'a card flies to Done and is saved',
    board, sessions,
    steps: [
      { do: 'setCompletingTask', with: [completing('t6')] },
      { do: 'finalizeCompletion' },
      { do: 'finalizeCompletion' },
      { do: 'markCompletionAnimationDone', with: ['t6'] },
      ...settleMove(tasks.slice(0, 5)),
      { do: 'clearRecentlyArchived' },
      { do: 'finalizeCompletion' },
    ],
  },
  {
    about: 'a card is saved while a newer one flies, and is let go while it is saved',
    board,
    steps: [
      { do: 'setCompletingTask', with: [completing('t5'), { gated: true }] },
      { do: 'setCompletingTask', with: [completing('t4')] },
      { do: 'approveCompletion', with: ['t5'] },
      { do: 'approveCompletion', with: ['t5'] },
      { do: 'cancelCompletion', with: ['t5'] },
      ...answerBoard,
      ...settleMove(tasks),
    ],
  },
  {
    about: 'work on tasks with no project open',
    board, project: null,
    steps: [
      { do: 'createTask', with: [{ title: 'New', description: '', swimlane_id: 'todo' }] },
      { answer: 'tasks.create', value: taskRow({ id: 't9', title: 'New', position: 2 }) },
      { do: 'updateTask', with: [{ id: 't1', title: 'Uno' }] },
      { answer: 'tasks.update', value: taskRow({ id: 't1', title: 'Uno' }) },
      { do: 'setTaskRuntimeOverride', with: ['t1', { model: 'large' }] },
      { answer: 'tasks.setRuntimeOverride', value: { ok: true, mode: 'persisted' } },
      { do: 'enqueueMoveConfirm', with: [confirm('t1', 'One')] },
      { do: 'confirmPendingMove' },
      { do: 'requestDoneConfirmDirect', with: [tasks[3], move('t4', 'done'), unsaved] },
      { do: 'confirmPendingDone' },
    ],
  },
  {
    about: 'a yes before the flight ends, and after it',
    board,
    steps: [
      { do: 'setCompletingTask', with: [completing('t5'), { gated: true }] },
      { do: 'requestDoneConfirmAnimated', with: [completing('t5'), unsaved] },
      { do: 'confirmPendingDone' },
      { do: 'approveCompletion', with: ['t5'] },
      { do: 'markCompletionAnimationDone', with: ['t5'] },
      { do: 'setCompletingTask', with: [completing('t4', { targetPosition: undefined }), { gated: true }] },
      { do: 'markCompletionAnimationDone', with: ['t4'] },
      { do: 'markCompletionAnimationDone', with: ['t4'] },
      { do: 'requestDoneConfirmAnimated', with: [completing('t4'), unsaved] },
      { do: 'confirmPendingDone' },
      { fail: 'tasks.move', message: 'git failed' },
      ...answerBoard,
      { answer: 'tasks.move' },
      { answer: 'tasks.list', value: tasks },
      { answer: 'tasks.listArchivedPreview', value: preview },
    ],
  },
  {
    about: 'a card held back from Done',
    board,
    steps: [
      { do: 'setCompletingTask', with: [completing('t5'), { gated: true }] },
      { do: 'requestDoneConfirmAnimated', with: [completing('t5'), unsaved] },
      { do: 'cancelPendingDone' },
      ...answerBoard,
      { do: 'cancelPendingDone' },
      { do: 'confirmPendingDone' },
      { do: 'cancelCompletion', with: ['t1'] },
      { do: 'setCompletingTask', with: [completing('t4'), { gated: true }] },
      { do: 'markCompletionAnimationDone', with: ['t4'] },
      { do: 'setCompletingTask', with: [null] },
      { do: 'cancelCompletion', with: ['t4'] },
    ],
  },
  {
    about: 'a second card lands on Done while the first flies',
    board,
    steps: [
      { do: 'setCompletingTask', with: [completing('t5')] },
      { do: 'setCompletingTask', with: [completing('t4')] },
      { do: 'setCompletingTask', with: [completing('t4')] },
      { do: 'setCompletingTask', with: [null] },
      ...settleMove(tasks),
      ...settleMove(tasks),
    ],
  },
  {
    about: 'another project opens while a card flies to Done',
    board,
    steps: [
      { do: 'setCompletingTask', with: [completing('t5')] },
      { project: other },
      { do: 'finalizeCompletion' },
      { answer: 'tasks.move' },
      { do: 'setCompletingTask', with: [completing('t4', { projectId: null })] },
      { project: null },
      { do: 'finalizeCompletion' },
      ...settleMove(tasks),
    ],
  },
  {
    about: 'a card that flies to Done is not saved, and another project is open by then',
    board,
    steps: [
      { do: 'setCompletingTask', with: [completing('t5')] },
      { project: other },
      { do: 'finalizeCompletion' },
      { fail: 'tasks.move', message: 'git failed' },
    ],
  },
  {
    about: 'questions about Done that wait for each other',
    board,
    steps: [
      { do: 'addCompletingTaskId', with: ['t1'] },
      { do: 'addCompletingTaskId', with: ['t1'] },
      { do: 'requestDoneConfirmDirect', with: [tasks[0], move('t1', 'done'), unsaved] },
      { do: 'requestDoneConfirmDirect', with: [tasks[1], move('t2', 'done', 0), clean] },
      { do: 'requestDoneConfirmAnimated', with: [completing('t4'), unsaved] },
      { do: 'cancelPendingDone' },
      { do: 'confirmPendingDone' },
      { do: 'confirmPendingDone' },
      { do: 'removeCompletingTaskId', with: ['gone'] },
      ...settleMove(tasks),
    ],
  },
  {
    about: 'columns made, changed, deleted and put in order',
    board,
    steps: [
      { do: 'createSwimlane', with: [{ name: 'Extra' }] },
      { answer: 'swimlanes.create', value: laneRow({ id: 'extra', name: 'Extra', position: 5 }) },
      { do: 'updateSwimlane', with: [{ id: 'extra', name: 'More' }] },
      { answer: 'swimlanes.update', value: laneRow({ id: 'extra', name: 'More', position: 5 }) },
      { do: 'reorderSwimlanes', with: [['todo', 'build', 'plan', 'review', 'extra', 'done']] },
      { answer: 'swimlanes.reorder' },
      { do: 'reorderSwimlanes', with: [['todo', 'plan', 'build', 'review', 'extra', 'done']] },
      { fail: 'swimlanes.reorder', message: 'Done stays last' },
      ...answerBoard,
      { do: 'deleteSwimlane', with: ['review'] },
      { answer: 'swimlanes.delete' },
      { answer: 'boardConfig.getBoardProfiles', value: [profile] },
      { do: 'createSwimlane', with: [{ name: '' }] },
      { fail: 'swimlanes.create', message: 'A name is needed' },
      { do: 'updateSwimlane', with: [{ id: 'extra', name: '' }] },
      { fail: 'swimlanes.update', message: 'A name is needed' },
      { do: 'deleteSwimlane', with: ['todo'] },
      { fail: 'swimlanes.delete', message: 'It has tasks' },
    ],
  },
  {
    about: 'columns of a project that is not open',
    board,
    steps: [
      { do: 'createSwimlane', with: [{ name: 'Extra' }, 'project-2'] },
      { answer: 'swimlanes.create', value: laneRow({ id: 'extra' }) },
      { do: 'updateSwimlane', with: [{ id: 'todo', name: 'More' }, 'project-2'] },
      { answer: 'swimlanes.update', value: laneRow({ id: 'todo' }) },
      { do: 'deleteSwimlane', with: ['todo', null] },
      { answer: 'swimlanes.delete' },
      { do: 'reorderSwimlanes', with: [['done', 'todo'], 'project-2'] },
      { answer: 'swimlanes.reorder' },
      { do: 'reorderSwimlanes', with: [['done', 'todo'], 'project-2'] },
      { fail: 'swimlanes.reorder', message: 'Another board is open' },
      { do: 'replaceAutomationsForColumn', with: ['plan', [automation], 'project-2'] },
      { answer: 'automations.replaceForColumn' },
      { do: 'saveBoardProfiles', with: [[profile], 'project-2'] },
      { answer: 'boardConfig.setBoardProfiles' },
      { do: 'saveBoardProfiles', with: [[profile], 'project-2'] },
      { fail: 'boardConfig.setBoardProfiles', message: 'Read only' },
    ],
  },
  {
    about: 'profiles and automations that are saved',
    board,
    steps: [
      { do: 'saveBoardProfiles', with: [[profile]] },
      { answer: 'boardConfig.setBoardProfiles' },
      { do: 'saveBoardProfiles', with: [[]] },
      { fail: 'boardConfig.setBoardProfiles', message: 'Read only' },
      { project: other },
      { answer: 'boardConfig.getBoardProfiles', value: [profile] },
      { do: 'saveBoardProfiles', with: [[]] },
      { project: home },
      { answer: 'boardConfig.setBoardProfiles' },
      { do: 'replaceAutomationsForColumn', with: ['plan', [automation]] },
      { answer: 'automations.replaceForColumn' },
      { answer: 'automations.list', value: [automationRow({ id: 'm1', swimlane_id: 'plan' })] },
      { do: 'replaceAutomationsForColumn', with: ['plan', [], null] },
      { answer: 'automations.replaceForColumn' },
      { do: 'replaceAutomationsForColumn', with: ['plan', []] },
      { fail: 'automations.replaceForColumn', message: 'No column' },
      { do: 'runAutomationAgain', with: ['m1', 't1', 'project-1'] },
      { answer: 'automations.runAgain', value: { ok: false, error: 'It is gone' } },
      { do: 'runAutomationAgain', with: ['m1', 't1', null] },
      { fail: 'automations.runAgain', message: 'No project' },
    ],
  },
  {
    about: 'what the board says about kangentic.json',
    board,
    steps: [
      { do: 'applyConfigChange' },
      { do: 'setPendingConfigChange', with: ['project-1'] },
      { do: 'dismissConfigChange' },
      { do: 'setPendingConfigChange', with: ['project-1'] },
      { do: 'applyConfigChange' },
      { answer: 'boardConfig.apply', value: ['No column "x"', 'Two columns "y"'] },
      ...answerBoard,
      { do: 'setPendingConfigChange', with: ['project-1'] },
      { do: 'applyConfigChange' },
      { answer: 'boardConfig.apply', value: [] },
      { do: 'setPendingConfigChange', with: ['project-1'] },
      { do: 'applyConfigChange' },
      { fail: 'boardConfig.apply', message: 'not JSON' },
      { do: 'setPendingConfigChange', with: ['project-2'] },
      { do: 'applyConfigChange' },
      { answer: 'projects.open', value: 'missing-path' },
      { do: 'setPendingConfigChange', with: ['project-2'] },
      { do: 'applyConfigChange' },
      { project: other },
      { answer: 'projects.open', value: 'opened' },
      { answer: 'boardConfig.apply', value: [] },
      { do: 'setConfigWarnings', with: [['One']] },
      { do: 'dismissConfigWarnings' },
      { do: 'receiveOpenConfigWarnings', with: ['project-1', ['One']] },
      { do: 'receiveOpenConfigWarnings', with: ['project-2', ['One']] },
      { do: 'fetchOpenConfigWarnings', with: ['project-2'] },
      { answer: 'boardConfig.getLastWarnings', value: ['Two'] },
      { do: 'fetchOpenConfigWarnings', with: ['project-1'] },
      { answer: 'boardConfig.getLastWarnings', value: ['Three'] },
      { do: 'fetchOpenConfigWarnings', with: ['project-2'] },
      { fail: 'boardConfig.getLastWarnings', message: 'No project' },
    ],
  },
  {
    about: 'the filters, the search and the windows over the board',
    steps: [
      { do: 'togglePriorityFilter', with: [2] },
      { do: 'togglePriorityFilter', with: [1] },
      { do: 'togglePriorityFilter', with: [2] },
      { do: 'toggleLabelFilter', with: ['bug'] },
      { do: 'toggleLabelFilter', with: ['ui'] },
      { do: 'toggleLabelFilter', with: ['bug'] },
      { do: 'clearBoardFilters' },
      { do: 'setBoardSearchQuery', with: ['one'] },
      { do: 'setBoardSearchQuery', with: ['one'] },
      { do: 'requestBoardSearchFocus' },
      { do: 'requestNewTask' },
      { do: 'dismissNewTask' },
      { do: 'dismissNewTask' },
      { do: 'requestNewTask' },
      { do: 'setActiveView', with: ['backlog'] },
      { do: 'setActiveView', with: ['backlog'] },
      { do: 'setActiveView', with: ['board'] },
      { do: 'openBoardManager' },
      { do: 'openBoardManager', with: ['plan'] },
      { do: 'closeBoardManager' },
      { do: 'dropTaskLanePin', with: ['t1', 'plan'] },
      { do: 'clearLanePins' },
      { do: 'pinTaskLane', with: ['t1', { laneId: 'plan', fromLaneId: 'todo', fromUpdatedAt: later }] },
      { do: 'dropTaskLanePin', with: ['t1', 'todo'] },
      { do: 'dropTaskLanePin', with: ['t1', 'plan'] },
      { do: 'pinTaskLane', with: ['t1', { laneId: 'plan', fromLaneId: 'todo', fromUpdatedAt: later }] },
      { do: 'clearLanePins' },
    ],
  },
];

// Long lists of steps at random. An answer or a failure whose call does not wait does nothing.

const LANES = ['todo', 'plan', 'build', 'review', 'done'];
const TASKS = ['t1', 't2', 't3', 't4', 't5', 't6'];
const DONE = ['a1', 'a2', 'a3'];

function randomTasks(random: Dice): unknown[] {
  return TASKS.filter(() => random.chance(0.9)).map((id) => {
    const known = tasks.find((task) => task.id === id) as object;
    if (random.chance(0.6)) return known;
    return {
      ...known, swimlane_id: random.one(LANES.slice(0, 4)), position: random.number(4),
      updated_at: random.one([later, '2026-01-01T00:00:00.000Z']), session_id: random.one([null, 's3', 's8']),
    };
  });
}

const makers: Record<string, (random: Dice) => unknown[]> = {
  moveTask: (random) => [
    move(random.one(TASKS), random.one(LANES), random.one([undefined, 0, 1, 2])),
    ...random.one([[], [], [true], [false, 'project-1'], [false, 'project-2']]),
  ],
  reorderTaskInColumn: (random) => {
    const taskId = random.one(TASKS);
    const groups = Object.fromEntries(TASKS.map((id) => [id, random.one(['holding', 'inLine', 'parked'])]));
    return [taskId, random.one(LANES), taskId, random.one(TASKS), ...(random.chance(0.5) ? [groups] : [])];
  },
  loadBoard: () => [],
  loadArchivedTasks: () => [],
  acquireArchiveView: () => [],
  releaseArchiveView: () => [],
  deleteTask: (random) => [random.one([...TASKS, ...DONE])],
  archiveTask: (random) => [random.one(TASKS)],
  unarchiveTask: (random) => [{ id: random.one(DONE), targetSwimlaneId: random.one(LANES.slice(0, 4)), ...random.one([{}, { position: random.number(4) }]) }],
  deleteArchivedTask: (random) => [random.one(DONE)],
  bulkUnarchiveTasks: (random) => [DONE.filter(() => random.chance(0.5)), random.one(LANES.slice(0, 4))],
  bulkDeleteArchivedTasks: (random) => [DONE.filter(() => random.chance(0.5))],
  setCompletingTask: (random) => (random.chance(0.2) ? [null] : [completing(random.one(TASKS)), { gated: random.chance(0.5) }]),
  requestDoneConfirmAnimated: (random) => [completing(random.one(TASKS)), unsaved],
  requestDoneConfirmDirect: (random) => {
    const task = random.one(tasks);
    return [task, move(task.id, 'done'), unsaved];
  },
  markCompletionAnimationDone: (random) => [random.one(TASKS)],
  approveCompletion: (random) => [random.one(TASKS)],
  cancelCompletion: (random) => [random.one(TASKS)],
  finalizeCompletion: () => [],
  confirmPendingDone: () => [],
  cancelPendingDone: () => [],
  confirmPendingMove: () => [],
  cancelPendingMove: () => [],
  reorderSwimlanes: (random) => [random.one([LANES, ['todo', 'build', 'plan', 'review', 'done']])],
};

const answers: Record<string, (random: Dice) => unknown> = {
  'tasks.move': () => undefined,
  'tasks.list': randomTasks,
  'tasks.listArchivedPreview': (random) => ({ tasks: archived.filter(() => random.chance(0.8)), totalCount: 3 + random.number(3), olderLabelCounts: random.one([[], [['bug', 2]]]) }),
  'tasks.listArchived': (random) => archived.filter(() => random.chance(0.8)),
  'tasks.unarchive': () => archived[0],
  'tasks.delete': () => undefined,
  'tasks.bulkDelete': (random) => ({ deleted: 1, failures: random.one([[], [{ id: 'a1', error: 'EBUSY' }]]) }),
  'tasks.bulkUnarchive': () => undefined,
  'swimlanes.list': () => lanes,
  'swimlanes.reorder': () => undefined,
  'git.checkPendingChanges': (random) => random.one([clean, unsaved]),
};

/** The steps a board mostly sees come up more often. */
const MAKER_NAMES = [
  ...Object.keys(makers), ...Object.keys(makers),
  ...['moveTask', 'moveTask', 'moveTask', 'moveTask', 'setCompletingTask', 'markCompletionAnimationDone', 'reorderTaskInColumn'].flatMap((name) => Array(4).fill(name) as string[]),
];
const ANSWER_NAMES = [
  ...Object.keys(answers),
  ...['tasks.move', 'tasks.list', 'tasks.listArchivedPreview', 'swimlanes.list'].flatMap((name) => Array(4).fill(name) as string[]),
];

written.push(
  {
    about: 'another project opens while the icons of the columns load',
    pendingIcons: true,
    opensAtIcons: other,
    steps: [
      { do: 'loadBoard' }, { answer: 'tasks.list', value: tasks }, { answer: 'swimlanes.list', value: change('plan', { icon: 'rocket' }, lanes) },
      { answer: 'tasks.listArchivedPreview', value: preview },
    ],
  },
  {
    about: 'another project opens while the icons of the shortcuts load',
    pendingIcons: true,
    opensAtIcons: other,
    steps: [{ do: 'loadShortcuts' }, { answer: 'boardConfig.getShortcuts', value: [{ ...shortcut, icon: 'rocket' }] }],
  },
);

function randomScenario(seed: number): Scenario {
  const random = dice(seed);
  const steps: Step[] = [];
  while (steps.length < 45) {
    if (random.chance(0.6)) {
      const name = random.one(ANSWER_NAMES);
      steps.push(random.chance(0.85)
        ? { answer: name, value: answers[name](random), maybe: true }
        : { fail: name, message: random.one(['It failed', PAUSE, `Error: No handler registered for '${name}'`]), maybe: true });
    } else if (random.chance(0.05)) {
      steps.push({ project: random.one([home, home, other, null]) });
    } else {
      const name = random.one(MAKER_NAMES);
      steps.push({ do: name, with: makers[name](random) });
    }
  }
  return {
    about: `the board at random, ${seed}`, board, sessions, steps,
    ...random.one([{}, { workflow: 'running' as const }, { workflow: 'paused' as const }]),
    replies: { 'boardConfig.getBoardProfiles': [], 'automations.list': [], 'boardConfig.getShortcuts': [] },
  };
}

export const boardScenarios: Scenario[] = [
  ...written,
  ...Array.from({ length: 100 }, (_unused, seed) => randomScenario(seed + 1)),
];

// Functions that only read.

type Row = Record<string, unknown>;
const otherArtifact = { url: 'https://example.com/b', name: 'B', source: 'agent', added_at: later, account_id: null };
const artifact = { url: 'https://example.com/a', name: 'A', source: 'agent', added_at: later, account_id: null };
const localArtifact = { id: 'l1', name: 'L', kind: 'page', latestVersion: 1, originalKind: null, updatedAt: later, originalUrl: null, createdAt: later, published: null };
const issue = { url: 'https://example.com/i/1', tracker: 'github', issue_id: '1', title: 'One', display_id: '#1', repository: null };

const taskFilter = (priorities: number[] = [], labels: string[] = []) => ({ priorities: { with: priorities, without: [] }, labels: { with: [], without: labels } });

/** For each field of a task, another value than the plain row has. */
const taskChanges: Row = {
  display_id: 2, title: 'x', description: 'x', swimlane_id: 'plan', position: 3, agent: 'x', session_id: 'x', worktree_path: 'x', worktree_folder: 'x',
  worktree_skip_reason: 'x', branch_name: 'x', base_branch: 'x', resolved_base_branch: 'x', use_worktree: 1, pr_number: 4, pr_url: 'x', pr_state: 'open',
  pr_merge_readiness: 'ready', pr_head_sha: 'x', pr_head_branch: 'x', pr_head_repository: 'x', pr_maintainer_can_push: true, pr_head_local_sha: 'x', head_sha: 'x',
  pushed_branch: 'x', external_id: 'x', external_source: 'x', external_url: 'x', external_repository: 'x', priority: 2, model_override: 'x', effort_override: 'x',
  agent_override: 'x', permission_mode: 'plan', auto_command: 'x', profile_id: 'x', attachment_count: 1, run_mode: 'manual', automations_disabled: true,
  auto_command_state: 'failed', auto_command_text: 'x', auto_command_error: 'x', auto_command_at: later, detail_view_state: 'x', archived_at: later, created_at: later,
  updated_at: later, workflow_id: 'x', workflow_project_id: 'x', route_start_swimlane_id: 'x', route_last_swimlane_id: 'x', canvas_x: 1.5, canvas_y: 1.5,
  plan_approval: 'person', labels: ['x'], skipped_swimlane_ids: ['x'], wait_swimlane_ids: ['x'],
  artifacts: [artifact], local_artifacts: [localArtifact], issue_links: [issue],
};
const laneChanges: Row = {
  name: 'x', description: 'x', role: 'done', position: 3, color: 'x', icon: 'x', is_archived: true, is_ghost: true, permission_mode: 'plan', auto_spawn: true,
  auto_command: 'x', auto_command_mode: 'on_resume', first_message_enabled: true, first_message: 'x', first_message_condition: 'x', plan_exit_target_id: 'x',
  plan_approval: 'automatic', agent_override: 'x', model_override: 'x', effort_override: 'x', handoff_context: true, max_agents: 1, session_target: 'isolated',
  session_spawn_strategy: 'fresh', created_at: later, first_message_filter: taskFilter([1], ['x']),
};
const listPairs: [string, unknown[], unknown[]][] = [
  ['artifacts', [artifact], [artifact]],
  ['artifacts', [artifact], [otherArtifact]],
  ...Object.entries({ url: 'x', name: 'x', source: 'user', added_at: 'x', account_id: 'x' }).map(([key, value]): [string, unknown[], unknown[]] => ['artifacts', [artifact], [{ ...artifact, [key]: value }]]),
  ['local_artifacts', [localArtifact], [localArtifact]],
  ...Object.entries({
    id: 'x', name: 'x', latestVersion: 2, updatedAt: 'x', originalUrl: 'x', createdAt: 'x', published: { url: 'x', version: 1, accountId: null, publishedAt: later },
  }).map(([key, value]): [string, unknown[], unknown[]] => ['local_artifacts', [localArtifact], [{ ...localArtifact, [key]: value }]]),
  ...Object.entries({ url: 'y', version: 2, accountId: 'x', publishedAt: 'x' }).map(([key, value]): [string, unknown[], unknown[]] => {
    const published = { url: 'x', version: 1, accountId: null, publishedAt: later };
    return ['local_artifacts', [{ ...localArtifact, published }], [{ ...localArtifact, published: { ...published, [key]: value } }]];
  }),
  ['issue_links', [issue], [issue]],
  ...Object.entries({ url: 'x', title: 'x', display_id: 'x', tracker: 'jira', issue_id: '2', repository: 'x' }).map(([key, value]): [string, unknown[], unknown[]] => ['issue_links', [issue], [{ ...issue, [key]: value }]]),
  ['labels', ['a', 'b'], ['b', 'a']],
  ['labels', ['a', 'b'], ['a', 'b']],
  ...Object.entries({ kind: 'x', originalKind: 'web' }).map(([key, value]): [string, unknown[], unknown[]] => ['local_artifacts', [localArtifact], [{ ...localArtifact, [key]: value }]]),
];

/** Which rows of `next` stay the row `previous` had. */
const kept = (previous: unknown[], result: unknown[]): boolean[] => result.map((row) => previous.includes(row));
const grown = (rows: unknown[]) => rows.map((row) => grow(row as Row)) as never[];
export const sharedTasks = {
  inputs: [
    [[], [taskRow({ id: 't1' })]],
    [[taskRow({ id: 't1' }), taskRow({ id: 't2' })], [taskRow({ id: 't2' }), taskRow({ id: 't3' }), taskRow({ id: 't1' })]],
    ...Object.entries(taskChanges).map(([key, value]) => [[taskRow({ id: 't1' })], [{ ...taskRow({ id: 't1' }), [key]: value }]]),
    ...listPairs.map(([key, before, after]) => [[{ ...taskRow({ id: 't1' }), [key]: before }], [{ ...taskRow({ id: 't1' }), [key]: after }]]),
  ],
  call: (previousRows: unknown[], nextRows: unknown[]) => {
    const previous = grown(previousRows);
    return kept(previous, sharing.applyStructuralSharing(previous, grown(nextRows)));
  },
};
const filters = [null, taskFilter(), taskFilter([], ['x']), taskFilter([], ['x', 'x']), taskFilter([1]), taskFilter([1, 2]), taskFilter([2, 1])];
export const sharedSwimlanes = {
  inputs: [
    [[laneRow({ id: 'a' }), laneRow({ id: 'b' })], [laneRow({ id: 'a' }), laneRow({ id: 'b' })]],
    [[laneRow({ id: 'a' }), laneRow({ id: 'b' })], [laneRow({ id: 'b' }), laneRow({ id: 'a' })]],
    [[laneRow({ id: 'a' }), laneRow({ id: 'b' })], [laneRow({ id: 'a' })]],
    [[], []],
    ...Object.entries(laneChanges).map(([key, value]) => [[laneRow({ id: 'a' })], [{ ...laneRow({ id: 'a' }), [key]: value }]]),
    ...filters.flatMap((before) => filters.map((after) => [[laneRow({ id: 'a', first_message_filter: before })], [laneRow({ id: 'a', first_message_filter: after })]])),
  ],
  call: (previousRows: unknown[], nextRows: unknown[]) => {
    const previous = grown(previousRows);
    const result = sharing.applySwimlaneStructuralSharing(previous, grown(nextRows));
    return { kept: kept(previous, result), whole: result === previous };
  },
};

const pin = (fromLaneId: string, fromUpdatedAt = later) => ({ laneId: 'plan', fromLaneId, fromUpdatedAt });
export const settledPins = {
  inputs: [
    [{}, [taskRow({ id: 't1' })]],
    [{ t1: pin('todo', '2026-01-01T00:00:00.000Z') }, [taskRow({ id: 't1' })]],
    [{ t1: pin('todo', '2026-01-01T00:00:00.000Z'), t2: pin('todo'), t3: pin('review'), t4: pin('todo') }, [taskRow({ id: 't1' }), taskRow({ id: 't2' }), taskRow({ id: 't3', updated_at: later })]],
  ],
  call: (pins: Row, payload: unknown[]) => {
    const before = new Map(Object.entries(pins)) as never;
    const after = reconcileLanePins(before, grown(payload));
    return { pins: Object.fromEntries(after), whole: after === before };
  },
};

const rowsOf = (random: Dice): unknown[] => Array.from({ length: random.number(8) }, (_unused, position) => automationRow({
  id: `m${position}`, swimlane_id: random.one(['plan', 'plan', 'review', 'done']), type: random.one(['send_message', 'run_script', 'webhook', 'notify', 'move_to_column']),
  trigger: random.one(['enter', 'turn_end', 'exit']), enabled: random.chance(0.8), final_line: random.one([null, null, 'Ready', ' ']), text_match_source: random.one(['agent', 'user']),
}));
export const automationCounts = {
  inputs: Array.from({ length: 80 }, (_unused, seed) => {
    const random = dice(seed + 500);
    return [rowsOf(random), random.one(['plan', 'review', 'done', 'gone']), random.one([null, true, false]), random.one([null, true, false])];
  }),
  call: (rows: unknown[], laneId: string, reportsTurnEnd: boolean | null, reportsUserMessages: boolean | null) =>
    selectAutomationCounts({ automations: grown(rows), swimlanes: grown(lanes) }, laneId, reportsTurnEnd ?? undefined, reportsUserMessages ?? undefined),
};
