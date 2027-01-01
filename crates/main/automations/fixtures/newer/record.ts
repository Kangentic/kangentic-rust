// Where a "Move task" automation takes a task when its project has two boards, since the desktop app changed after 0.74.0. Recorded from a clone of its repo.
import { move, route } from '../record/rules';
import { board, column } from '../record/values';

const onBoard = (id: string, columns: typeof board) => columns.map((one) => ({ ...one, board_id: id }));
/** The columns of both boards, as a project gives them. Both have a To Do, a Testing and a Done. */
const both = [
  ...onBoard('home', board),
  ...onBoard('bugs', [
    column('bugs-todo', 0, { name: 'To Do', role: 'todo' }), column('bugs-fixing', 1, { name: 'Fixing' }), column('bugs-testing', 2, { name: 'Testing' }), column('bugs-done', 3, { name: 'Done', role: 'done', is_archived: true }),
  ]),
];

export default {
  'move-target-on-boards': {
    call: move,
    inputs: [
      ...['testing', 'bugs-todo', 'bugs-fixing', 'bugs-testing', 'bugs-done'].map((from) => [both, from, null, null]),
      ...['next', 'Testing', 'To Do', 'Done', 'Fixing', 'Planning'].flatMap((name) => [[both, 'planning', name, null], [both, 'bugs-fixing', name, null]]),
      ...[null, 'Testing', 'Done', 'Planning'].flatMap((name) => [[both, 'bugs-fixing', name, route('bugs-fixing', null)], [both, 'bugs-fixing', name, route(null, null, ['bugs-testing'])]]),
      [both, 'gone', null, null], [both, 'gone', 'Testing', null],
    ],
  },
};
