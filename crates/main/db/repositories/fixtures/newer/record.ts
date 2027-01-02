// Records what 0.77.0 added to the repositories: boards, the columns on them, and a planned task's board.
import type Database from 'better-sqlite3';
import { AutomationRepository, renameAutomationColumnReferences } from '../../../../../../src/main/db/repositories/automation-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { BoardRepository } from '../../../../../../src/main/db/repositories/board-repository';
import { SwimlaneRepository, deleteSwimlaneRowWithReferences } from '../../../../../../src/main/db/repositories/swimlane-repository';
import { parseDraft } from '../../../../../../src/main/db/repositories/workflow-repository';
import { automation, automationRow, filter } from '../record/board';
import workflows from '../record/workflows';
import { type Call, DONE, EXECUTING, PLANNING, TESTS, TO_DO, id, projectCalls, row, task, withMethods } from '../record/harness';

/** A new project's home board. It is made after the seven columns. */
const HOME = id(8);

const everySetting = {
  description: 'What it is for', color: '#112233', icon: 'rocket', permission_mode: 'plan', auto_spawn: false, auto_command: '/go', auto_command_mode: 'deferred', first_message_enabled: false,
  first_message: ' Do {{title}} ', first_message_filter: filter([2, 1, 2], { labels: { with: ['a'], without: ['b'] } }), first_message_condition: ' It is ready ', plan_exit_target_id: EXECUTING, plan_approval: 'automatic',
  agent_override: 'codex', model_override: 'gpt', effort_override: 'high', handoff_context: true, session_target: 'isolated', session_spawn_strategy: 'always_new', max_agents: 3, is_archived: true,
};
const everySettingEmpty = {
  description: null, icon: null, permission_mode: null, auto_command: null, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, agent_override: null, model_override: null,
  effort_override: null, max_agents: null,
};
/** Empty text and 0, which the original stores as they are and reads as none. */
const everySettingBlank = { auto_command: '', plan_exit_target_id: '', agent_override: '', model_override: '', effort_override: '', max_agents: 0 };

const swimlanes = (db: Database.Database) => withMethods(new SwimlaneRepository(db), { deleteRow: (_, laneId) => deleteSwimlaneRowWithReferences(db, laneId as string) });


const automations = (db: Database.Database) => withMethods(new AutomationRepository(db), {
  renameColumn: (_, oldName, newName, columnIds) => renameAutomationColumnReferences(db, oldName as string, newName as string, columnIds as string[]),
});

const boardRow = (boardId: string, position: number, values: object = {}) => row('boards', { id: boardId, name: boardId, position, created_at: 't', ...values });
const laneRow = (laneId: string, boardId: string | null, position: number, values: object = {}) => row('swimlanes', { id: laneId, board_id: boardId, name: laneId, position, created_at: 't', ...values });

const plan = (workflowId: string, draft: unknown) => row('workflows', { id: workflowId, title: workflowId, draft_json: typeof draft === 'string' || draft === null ? draft : JSON.stringify(draft), created_at: 't' });

let archivedCount = 0;
const archivedTask = (taskId: string, laneId: string, archivedAt: string, labels: string[]) =>
  task(taskId, { display_id: ++archivedCount, swimlane_id: laneId, archived_at: archivedAt, labels: JSON.stringify(labels) });

/** A second board beside the seven columns of the home board, with names and roles both have. */
const SECOND_BOARD: Call = ['sql',
  boardRow('second', 1),
  laneRow('second-to-do', 'second', 0, { name: 'To Do', role: 'todo' }), laneRow('second-planning', 'second', 1, { name: 'Planning' }),
  laneRow('second-own', 'second', 2, { name: 'Own' }), laneRow('second-done', 'second', 3, { name: 'Done', role: 'done' })];

export default {
  workflows: workflows.workflows,
  swimlanes: projectCalls(swimlanes, [
    [
      ['listAll'], ['getById', PLANNING], ['getById', 'gone'], ['create', { name: 'New é🚀' }], ['create', { name: 'Full', ...everySetting }],
      ['create', { name: 'Empty', ...everySettingEmpty, color: '', icon: '', description: '' }], ['create', { name: 'Placed', id: 'mine', is_ghost: true, role: 'done', position: 20 }], ['create', { name: 'Again', id: 'mine', position: 21 }],
      ['create', { name: 'Nowhere', plan_exit_target_id: 'gone', position: 22 }], ['create', { name: 'Default message', first_message: 'default' }], ['create', { name: 'Again, last', id: 'mine' }], ['create', { name: 'Blank', ...everySettingBlank }], ['listAll'],
      ['sql', "UPDATE swimlanes SET role = NULL WHERE role = 'done'"], ['create', { name: 'Last' }], ['sql', 'DELETE FROM swimlanes'], ['create', { name: 'Only' }],
    ],
    [
      ['update', { id: PLANNING }], ['update', { id: PLANNING, ...everySetting, position: 1.5, is_ghost: true }], ['update', { id: PLANNING, ...everySettingEmpty }], ['update', { id: 'gone', name: 'x' }],
      ['sql', automationRow('a-1', { type: 'move_to_column', config_json: '{"targetColumn":"planning"}' })], ['update', { id: PLANNING, name: 'Planning', color: '', icon: '' }], ['update', { id: PLANNING, name: 'Plan' }], ['update', { id: PLANNING, ...everySettingBlank }],
    ],
    // What an earlier or a later version stored.
    [
      ['sql', `UPDATE swimlanes SET role = 'later', description = '', icon = '', permission_mode = 'later', auto_command = '', auto_command_mode = 'later', plan_approval = 'later', agent_override = '', model_override = '', effort_override = '', max_agents = 0,
        first_message = ' ', first_message_filter = 'broken', first_message_condition = ' ', plan_exit_target_id = '', session_target = 'later', session_spawn_strategy = 'later', is_archived = 2, is_ghost = 2, auto_spawn = 2, handoff_context = 2, first_message_enabled = 2 WHERE id = '${PLANNING}'`,
      `UPDATE swimlanes SET max_agents = 2.5, role = 'planning' WHERE id = '${EXECUTING}'`], ['getById', PLANNING], ['getById', EXECUTING],
    ],
    [
      ['reorder', [PLANNING, TO_DO]], ['reorder', []], ['reorder', [TO_DO, TESTS, 'gone', PLANNING]], ['delete', TO_DO], ['delete', DONE], ['delete', 'gone'],
      ['sql', task('t', { swimlane_id: PLANNING }), automationRow('a-1', { swimlane_id: EXECUTING }), row('actions', { id: 'act', name: 'A', type: 'webhook', created_at: 't' }), row('swimlane_transitions', { id: 'x', from_swimlane_id: '*', to_swimlane_id: EXECUTING, action_id: 'act', execution_order: 0 }),
        `UPDATE swimlanes SET plan_exit_target_id = '${EXECUTING}' WHERE id = '${PLANNING}'`],
      ['delete', PLANNING], ['delete', EXECUTING], ['deleteRow', PLANNING], ['deleteRow', TESTS],
      ['sql', "UPDATE swimlanes SET role = NULL WHERE role = 'todo'"], ['reorder', [TO_DO]], ['reorder', [DONE]],
    ],
    [
      ['setGhost', PLANNING, true], ['setGhost', TESTS, true], ['setGhost', EXECUTING, true], ['setGhost', EXECUTING, false], ['sql', task('t', { swimlane_id: PLANNING, archived_at: 'x' })], ['deleteEmptyGhosts'], ['deleteEmptyGhosts'],
      ['sql', `UPDATE swimlanes SET first_message_filter = '${JSON.stringify(filter([1, 2]))}' WHERE id = '${PLANNING}'`, `UPDATE swimlanes SET first_message_filter = 'broken' WHERE id = '${EXECUTING}'`],
      ['remapFirstMessageFilterPriorities', { 1: 4 }],
    ],
    // Two boards. A name, a role and a position mean something on one board only.
    [
      SECOND_BOARD, ['listAll'], ['listHome'], ['listForBoard', 'second'], ['listForBoard', 'gone'], ['listForBoardOf', 'second-own'], ['listForBoardOf', PLANNING], ['listForBoardOf', 'gone'], ['getById', 'second-own'],
      ['create', { name: 'New at home' }], ['create', { name: 'New there', board_id: 'second' }], ['create', { name: 'Placed there', board_id: 'second', position: 2 }], ['create', { name: 'Nowhere', board_id: 'gone' }],
      ['openSlot', 'second', 2], ['openSlot', 'gone', 0],
      ['reorder', ['second-to-do', 'second-own', 'second-planning', 'second-done']], ['reorder', ['second-to-do', PLANNING]], ['reorder', ['second-own', 'second-to-do']], ['reorder', [TO_DO, EXECUTING, PLANNING]], ['reorder', ['gone']],
      ['sql', automationRow('a-home', { type: 'move_to_column', config_json: '{"targetColumn":"Planning"}' }), automationRow('a-second', { swimlane_id: 'second-own', type: 'move_to_column', config_json: '{"targetColumn":"Planning"}' })],
      ['update', { id: 'second-planning', name: 'Plan there' }], ['update', { id: PLANNING, name: 'Plan at home' }],
      ['setBoard', 'second-own', HOME], ['setBoard', 'second-own', 'second'],
      ['delete', 'second-own'], ['delete', 'second-done'], ['setGhost', 'second-planning', true], ['deleteEmptyGhosts'],
    ],
    // An order of the boards that is not the one they were made in, and two boards at one place.
    [
      SECOND_BOARD, ['sql', boardRow('third', 1), laneRow('third-only', 'third', 0), `UPDATE boards SET position = 2 WHERE id = '${HOME}'`], ['listAll'], ['listHome'],
      // A board without a Done column, and one with no column at all.
      ['create', { name: 'Last', board_id: 'third' }], ['sql', "DELETE FROM swimlanes WHERE board_id = 'third'"], ['create', { name: 'First', board_id: 'third' }],
    ],
    // What an older version adds while the file is open: no board, or one that is gone. They are the home board's.
    [
      SECOND_BOARD, ['sql', laneRow('of-none', null, 1), laneRow('of-gone', 'gone', 1.5)], ['listAll'], ['listHome'], ['listForBoard', 'second'], ['listForBoardOf', 'of-gone'], ['getById', 'of-none'],
      ['create', { name: 'New' }], ['update', { id: 'of-gone', name: 'Kept' }], ['reorder', [TO_DO, 'of-gone', 'of-none']],
    ],
    // No home board. Opening the file sees to one, so only a broken file has none.
    [['sql', 'DELETE FROM boards'], ['listAll'], ['listHome'], ['getById', PLANNING], ['create', { name: 'New' }]],
  ]),

  boards: projectCalls((db) => withMethods(new BoardRepository(db), {
    create: (boards, name, boardId) => boards.create({ name: name as string, id: (boardId as string | null) ?? undefined }),
    takeFileIdentity: (boards, currentId, boardId, name) => boards.takeFileIdentity(currentId as string, { id: boardId as string, name: name as string }),
  }), [
    [
      ['list'], ['home'], ['getById', HOME], ['getById', 'gone'], ['at', '2026-12-24T00:00:00.000Z'],
      ['create', 'Café 🚀'], ['create', 'Given', 'mine'], ['create', 'Again', 'mine'], ['list'], ['sql', 'UPDATE boards SET needs_write = 0'],
      ['rename', 'mine', 'Other'], ['rename', HOME, 'Default'], ['rename', 'gone', 'x'], ['sql', 'UPDATE boards SET needs_write = 0'],
      ['reorder', [HOME, id(9), 'mine']], ['reorder', [HOME, 'mine']], ['reorder', [HOME, 'mine', 'mine']], ['reorder', [HOME, 'mine', 'gone']], ['reorder', ['mine', HOME, id(9)]], ['list'],
      ['setHome', 'mine'], ['home'], ['setHome', 'mine'], ['setHome', 'gone'], ['home'],
    ],
    // Two boards at one place, and no board at all.
    [['sql', boardRow('b', 0), boardRow('a', 0)], ['list'], ['create', 'Next'], ['sql', 'DELETE FROM boards'], ['list'], ['home'], ['create', 'First'], ['reorder', []]],
    // What the team's file says of a board, and which changes still have to get there.
    [
      SECOND_BOARD,
      ['sql', plan('w-both', { tasks: [{ key: 'a', title: 'Café "🚀"', board_id: 'second', later: [1, null] }, { key: 'b', title: 'At home', board_id: HOME }, { key: 'c', title: 'None' }], links: [{ from: 'a', to: 'b' }], later: true }),
        plan('w-home', { tasks: [{ key: 'a', title: 'A', board_id: HOME }], links: [] }), plan('w-none', null), plan('w-broken', '{"tasks"'), plan('w-list', '{"tasks":5}'), plan('w-no-tasks', '{}')],
      ['takeFileIdentity', 'second', 'from-the-file', 'Renamed'], ['list'], ['takeFileIdentity', 'from-the-file', 'from-the-file', 'Again'], ['takeFileIdentity', 'gone', 'x', 'X'], ['takeFileIdentity', 'from-the-file', HOME, 'Taken'],
      ['idsNeedingWrite'], ['setNeedingWrite', [HOME, 'gone']], ['idsNeedingWrite'], ['setNeedingWrite', ['from-the-file']], ['setNeedingWrite', [HOME, 'from-the-file']], ['idsNotWritten'],
      ['noteWritten', [HOME]], ['idsNotWritten'], ['setUnwrittenTeamColumns', 'from-the-file', [{ name: 'Café', id: 'c', maxAgents: 1.5 }]], ['setUnwrittenTeamColumns', HOME, []], ['setNeedingWrite', []],
      ['unwrittenTeamSections'], ['idsNotWritten'], ['idsNeedingWrite'], ['noteWritten', ['from-the-file', 'gone']], ['unwrittenTeamSections'], ['noteWritten', [HOME]], ['idsNotWritten'],
      ['sql', boardRow('empty', 2)], ['deleteIfEmpty', 'from-the-file'], ['deleteIfEmpty', 'empty'], ['deleteIfEmpty', 'gone'], ['sql', 'DELETE FROM swimlanes'], ['deleteIfEmpty', HOME], ['deleteIfEmpty', 'from-the-file'],
    ],
  ]),

  'automations-of-boards': projectCalls(automations, [[
    SECOND_BOARD,
    ['replaceForColumn', 'second-own', [automation('First')]], ['replaceForColumn', PLANNING, [automation('First')]],
    ['sql', "UPDATE column_automations SET type = 'move_to_column', config_json = '{\"targetColumn\":\"Planning\"}'"],
    ['renameColumn', 'Planning', 'Plan', []], ['renameColumn', 'Planning', 'Plan', ['second-own', 'second-planning']], ['renameColumn', 'Planning', 'Plan', [PLANNING, TO_DO]],
  ]]),

  // Each board gets its own newest cards, so that a busy one does not take the places of a quiet one.
  'archived-of-boards': projectCalls((db) => withMethods(new TaskRepository(db), {}), [
    [
      SECOND_BOARD, ['listArchivedPreview', 2],
      ['sql', archivedTask('home-1', DONE, '1', ['x']), archivedTask('home-2', DONE, '5', ['x', 'y']), archivedTask('home-3', DONE, '6', ['y']), archivedTask('home-4', PLANNING, '7', [])], ['listArchivedPreview', 2], ['listArchivedPreview', 100],
      ['sql', archivedTask('there-1', 'second-done', '2', ['z']), archivedTask('there-2', 'second-own', '3', ['x'])], ['listArchivedPreview', 2], ['listArchivedPreview', 1.9], ['listArchivedPreview', 0], ['listArchivedPreview', 4],
    ],
    // One board, and no column at all.
    [
      ['sql', archivedTask('a', DONE, '1', ['x']), archivedTask('b', DONE, '2', []), archivedTask('c', PLANNING, '3', [])], ['listArchivedPreview', 1], ['listArchivedPreview', 3],
    ],
  ]),

  'draft-board': { call: (stored: unknown) => parseDraft(JSON.stringify({ tasks: [{ key: 'a', title: 'A', board_id: stored }], links: [] }))?.tasks[0].board_id ?? null, inputs: [['second'], [''], [5], [null]] },
};
