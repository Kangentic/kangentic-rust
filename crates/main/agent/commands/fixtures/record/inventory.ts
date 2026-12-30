// The columns and the tasks of a board.
import { CODE_REVIEW, DONE, EXECUTING, MERGE, PLANNING, TESTING, automation, scenarios, task } from './world';

export const inventory = {
  inventory: scenarios([
    [{
      rows: {
        a: [
          task('t1', 1), task('t2', 2, { swimlane_id: EXECUTING, labels: '["ui","é"]', description: 'Do it.' }), task('t3', 3, { swimlane_id: EXECUTING }), task('t4', 4, { swimlane_id: DONE, archived_at: 't' }), task('t5', 5, { swimlane_id: DONE }),
          `UPDATE swimlanes SET description = '  Runs
             the   work. ' WHERE id = '${EXECUTING}'`, `UPDATE swimlanes SET description = ' ', session_target = 'isolated' WHERE id = '${TESTING}'`,
          automation('back', TESTING, { config_json: '{"targetColumn":"Executing"}' }), automation('on', EXECUTING),
          automation('blocked', CODE_REVIEW, { config_json: '{"targetColumn":"Executing"}', final_line: 'Blocked' }), automation('land', MERGE, { config_json: '{"targetColumn":"Done"}', final_line: 'land it', text_match_source: 'user' }),
        ],
      },
      states: { t2: 'running', t3: 'queued' }, groups: { t3: 'holding', t2: 'inLine' },
    }, [
      ['list_columns'], ['list_tasks', { column: null }], ['list_tasks'], ['list_tasks', { column: 'EXECUTING' }], ['list_tasks', { column: 'done' }], ['list_tasks', { column: '' }], ['list_tasks', { column: 'Nowhere' }], ['list_tasks', { column: 'Merge' }],
      ['sql', `UPDATE swimlanes SET max_agents = 1 WHERE id = '${EXECUTING}'`], ['list_tasks', { column: 'Executing' }],
      ['sql', `UPDATE swimlanes SET is_archived = 1 WHERE id IN ('${DONE}', '${PLANNING}')`], ['list_columns'], ['list_tasks', { column: 'Planning' }],
      ['sql', "UPDATE swimlanes SET role = NULL WHERE role = 'done'", "UPDATE swimlanes SET plan_approval = 'automatic', permission_mode = 'plan'"], ['list_columns'],
    ]],
    // A session that cannot be read fails the whole answer.
    [{ rows: { a: [task('t1', 1, { swimlane_id: EXECUTING })] }, states: { t1: 'unreadable' } }, [['list_tasks'], ['search_tasks', { query: 'Task' }], ['find_task', { displayId: 1 }]]],
    [{ rows: { a: Array.from({ length: 300 }, (_, index) => task(`t${index + 1}`, index + 1)) } }, [['list_tasks'], ['search_tasks', { query: 'Task' }]]],
  ]),
};
