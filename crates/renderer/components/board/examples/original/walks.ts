/** What `scripts/port-walk.ts` plays in the original's board and in the port's: what no recording of a drawing shows. */
import {
  ago, base, busy, finished, flow, inWorkflow, linked, project, session, some, task, workflow, PROJECT,
} from '../../fixtures/record/scenarios';
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';

type Given = Parameters<typeof base>[0];

const drawn = (name: string, given: Given, steps: Step[], answers: Answers = {}, more: Partial<Walk> = {}): Walk => {
  const { component, props, ...state } = base(given);
  return { name, draw: component, props, width: 1240, state: { ...state, ...more.state } as State, answers, steps };
};
const board = (name: string, given: Given, steps: Step[], answers?: Answers) => (
  drawn(name, { component: 'KanbanBoard', ...given, board: { tasks: some, ...given?.board } }, steps, answers)
);
const menu = (taskId: string, x = 420, y = 160): Step => ({ set: { contextMenu: [taskId, x, y] } });
const pick = (row: string, taskId?: string): Step[] => [menu(taskId ?? 'task-1'), { click: row }];
/** The box of a question that is not asked again. */
const NOT_AGAIN = 'css:[data-base-dialog] input[type="checkbox"]';
const said = (text: string): Step => ({ click: `text:${text}` });
const refused = { error: 'The database is busy' };
const done = { ok: null };

const worktree = 'C:\\Users\\dev\\sample\\.kangentic\\worktrees\\41';
const asWorktree = [task({ worktree_path: worktree, branch_name: 'fix-it' }), ...some.slice(1)];
const archived = finished(3);
const withDone = { archivedTasks: archived, archivedTotalCount: 3 };
const changed = task({ automations_disabled: true });
const backlogItem = {
  id: 'item-1', title: 'Fix the resize race', description: '', priority: 0, labels: [], position: 0, assignee: null, due_date: null, item_type: null, external_id: null,
  external_source: null, external_url: null, sync_status: null, external_metadata: null, attachment_count: 0,
  created_at: new Date(ago(0)).toISOString(), updated_at: new Date(ago(0)).toISOString(),
};
const inFlow = { board: { tasks: [task(inWorkflow), ...some.slice(1)] }, ...flow('running', { hasLinks: true }) };
const pending = { hasPendingChanges: true, uncommittedFileCount: 2, unpushedCommitCount: 1, currentBranch: 'fix-it' };
const path = project().path;
const many = { team: Array.from({ length: 9 }, (_, index) => ({ id: `own-${index}`, name: `Prompt ${index}`, message: `Do ${index}.` })), local: [] };

export const walks: Walk[] = [
  // The menu of a card.
  board('the menu opens, moves to where the card is pressed again, and closes', { session: busy }, [
    menu('task-1'), menu('task-1', 700, 300), menu('task-2', 1100, 640), { press: 'page' }, menu('task-1'), { key: 'Escape' },
  ]),
  board('a card is opened, and edited from its menu', {}, [{ click: 'css:[data-task-id="task-2"]' }, ...pick('context-edit-task')]),
  board('a card moves, and its toast opens it', {}, [...pick('context-move-to@1'), { set: { openToast: 0 } }], { 'tasks.move': done }),
  board('a move the app refuses', {}, pick('context-move-to@1'), { 'tasks.move': refused }),
  ...['Keep Working', 'Reset'].map((answer) => (
    board(`a move back to To Do asks about the changes: ${answer}`, { board: { tasks: asWorktree } }, [...pick('context-move-to'), said(answer)], {
      'git.checkPendingChanges': { ok: pending }, 'tasks.move': done,
    })
  )),
  board('a move back to To Do when nobody can say what changed', { board: { tasks: asWorktree } }, pick('context-move-to'), { 'git.checkPendingChanges': refused }),
  board('to the backlog', {}, pick('context-send-to-backlog'), { 'backlog.demote': { ok: backlogItem } }),
  board('to the backlog, with a question', { board: { tasks: asWorktree } }, [
    ...pick('context-send-to-backlog'), { click: 'send-to-backlog-dialog-cancel' }, ...pick('context-send-to-backlog'), { click: NOT_AGAIN },
    { click: 'send-to-backlog-dialog-confirm' },
  ], { 'backlog.demote': { ok: backlogItem }, 'config.set': { ok: { persisted: true } } }),
  board('to the backlog, refused', {}, pick('context-send-to-backlog'), { 'backlog.demote': refused }),
  board('a card is archived', { session: busy }, pick('context-archive-task'), { 'tasks.move': done }),
  board('a card is not archived', {}, pick('context-archive-task'), { 'tasks.move': refused }),
  board('a card is deleted', { session: busy }, [
    ...pick('context-delete-task'), { click: 'delete-task-dialog-cancel' }, ...pick('context-delete-task'), { click: NOT_AGAIN }, { click: 'delete-task-dialog-confirm' },
  ], { 'sessions.kill': done, 'tasks.delete': done, 'config.set': { ok: { persisted: true } } }),
  board('a card is deleted with no question', { config: { config: { skipDeleteConfirm: true } } }, pick('context-delete-task'), { 'tasks.delete': done }),
  board('a card is not deleted', {}, [...pick('context-delete-task'), { click: 'delete-task-dialog-confirm' }], { 'tasks.delete': refused }),
  board('the automations of a card pause', {}, pick('context-toggle-automations'), { 'tasks.update': { ok: changed } }),
  board('the automations of a card do not pause', {}, [...pick('context-toggle-automations'), { set: { openToast: 0 } }], { 'tasks.update': refused }),
  board('a session pauses', { session: busy }, pick('context-toggle-session'), { 'sessions.suspend': done }),
  board('a session does not pause', { session: busy }, [...pick('context-toggle-session'), { set: { openToast: 0 } }], { 'sessions.suspend': refused, 'sessions.reconcile': done }),
  board('a session resumes', { session: busy }, pick('context-toggle-session', 'task-2'), { 'sessions.resume': { ok: session({ id: 'session-3', taskId: 'task-2' }) } }),
  board('a session does not resume', { session: busy }, pick('context-toggle-session', 'task-2'), { 'sessions.resume': refused }),
  board('a card opens its workflow', inFlow, pick('context-open-workflow'), { 'workflows.get': { ok: linked } }),
  board('a card starts a workflow', {}, pick('context-new-workflow', 'task-4'), { 'workflows.create': { ok: workflow({ id: 'workflow-2', state: 'draft', source_task_id: 'task-4' }) }, 'workflows.listAll': { ok: [] }, 'workflows.get': { ok: linked } }),
  board('a card starts no workflow', {}, pick('context-new-workflow', 'task-4'), { 'workflows.create': refused }),
  board('the links of a card show while the pointer rests on it', inFlow, [
    { hover: 'css:[data-task-id="task-1"]' }, { wait: 100 }, { wait: 600 }, { set: { leave: '[data-task-id="task-1"]' } },
  ], { 'workflows.get': { ok: linked } }),
  board('a pointer that passes a card shows no links', inFlow, [
    { hover: 'css:[data-task-id="task-1"]' }, { wait: 100 }, { set: { leave: '[data-task-id="task-1"]' } }, { wait: 500 },
  ], { 'workflows.get': { ok: linked } }),
  board('the links of a card stay while it is pressed, and after', inFlow, [
    { hover: 'css:[data-task-id="task-1"]' }, { wait: 600 }, { down: 'css:[data-task-id="task-1"]' }, { set: { leave: '[data-task-id="task-1"]' } }, { up: true }, { wait: 500 },
    { set: { leave: '[data-task-id="task-1"]' } },
  ], { 'workflows.get': { ok: linked } }),
  board('a press before the links show keeps them away', inFlow, [
    { hover: 'css:[data-task-id="task-1"]' }, { wait: 100 }, { down: 'css:[data-task-id="task-1"]' }, { wait: 600 }, { up: true }, { wait: 500 },
  ], { 'workflows.get': { ok: linked } }),

  // The Done column.
  board('the menu of a finished card stays while others arrive', { board: { ...withDone, recentlyArchivedId: 'done-0' } }, [
    menu('done-0', 1000, 300),
    { set: { board: { archivedTasks: [task({ id: 'done-9', display_id: 19, title: 'Just finished', swimlane_id: 'lane-done', archived_at: new Date(ago(0)).toISOString() }), ...archived], archivedTotalCount: 4, recentlyArchivedId: 'done-9' } } },
    { set: { board: { recentlyArchivedId: null } } },
    { click: 'archived-context-open-task' },
  ]),
  ...['archived-context-view-conversation', 'archived-context-show-changes'].map((row) => (
    board(`a finished card: ${row}`, { board: { tasks: some, ...withDone, archivedTasks: archived.map((each) => ({ ...each, branch_name: 'fix-it', head_sha: 'abc' })) } }, pick(row, 'done-1'))
  )),
  board('a finished card comes back', { board: withDone }, pick('archived-context-restore-to@1', 'done-1'), { 'tasks.unarchive': { ok: task({ id: 'done-1' }) } }),
  board('a finished card does not come back', { board: withDone }, pick('archived-context-restore-to@1', 'done-1'), { 'tasks.unarchive': refused }),
  board('a finished card is deleted', { board: withDone }, [
    ...pick('archived-context-delete-task', 'done-1'), said('Cancel'), ...pick('archived-context-delete-task', 'done-1'), { click: NOT_AGAIN }, said('Delete'),
    ...pick('archived-context-delete-task', 'done-2'),
  ], { 'tasks.delete': done, 'config.set': { ok: { persisted: true } } }),

  board('a finished card is deleted with no question', { board: withDone, config: { config: { skipDeleteConfirm: true } } }, pick('archived-context-delete-task', 'done-1'), { 'tasks.delete': done }),

  // The questions of the board.
  board('the board file changed, and is applied', { board: { pendingConfigChange: PROJECT } }, [{ click: NOT_AGAIN }, { click: 'config-change-dialog-confirm' }], {
    'boardConfig.apply': { ok: [] }, 'config.set': { ok: { persisted: true } },
  }),
  board('the board file changed, and is left', { board: { pendingConfigChange: PROJECT } }, [{ click: 'config-change-dialog-cancel' }]),

  // The menu of a column.
  board('a column is edited', {}, [{ click: 'column-menu-btn@1' }, { key: 'Escape' }, { click: 'column-menu-btn@1' }, { click: 'column-menu-edit' }]),
  board('a column collapses and opens', {}, [{ click: 'column-menu-btn@1' }, { click: 'column-menu-collapse' }, { click: 'css:button[data-swimlane-name="Executing"]' }], { 'config.set': { ok: { persisted: true } } }),

  // The prompts.
  drawn('the prompts under the toolbar, by keys', { component: 'ViewToggle', props: { commandTerminalOpen: false }, board: { tasks: some, activeView: 'board' } }, [
    { focus: 'board-prompts-picker' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'End' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }, { key: 'Home' }, { key: 'Escape' },
    { key: 'ArrowDown' }, { key: 'Tab' }, { click: 'board-prompts-picker' }, { press: 'page' }, { click: 'board-prompts-picker' }, { click: 'css:[data-testid="board-prompts-menu"] [role="menuitem"]' },
  ]),
  drawn('the prompts lead to their settings', { component: 'ViewToggle', props: { commandTerminalOpen: false }, board: { tasks: some, activeView: 'board' } }, [
    { click: 'board-prompts-picker' }, { click: 'css:[data-testid="board-prompts-menu"] [data-testid$="-manage"]' },
  ], { 'config.getProjectOverridesByPath': done }),
  ...[many, { team: many.team.slice(0, 1), local: [] }].map((promptFiles) => (
    drawn(`the prompts beside a low row: ${promptFiles.team.length}`, { component: 'PromptsFlyout', props: { projectPath: path } }, [
      { hover: 'css:div:has(> [data-testid="task-prompts"])' }, { click: 'task-prompts' }, { click: 'task-prompts' }, { click: 'task-prompt-own-0' }, { click: 'task-prompt-manage' },
    ], {}, { state: { promptFiles } })
  )),
];
