// What a workflow says of its tasks since a project can have several boards, which changed after 0.74.0. Recorded from a clone of its repo.
import '../../../../../../scripts/port-record-page';
import base from '../record';
import { detail, viewTask } from '../record/data';
import { placeName, taskBoardName, taskPlaceName } from '../../../../../../src/renderer/components/workflows/workflow-graph';

const ends = (color: string | null) => ({ todo: null, done: { swimlaneId: 'done', name: 'Done', color, icon: null } });
const boardEnds = { home: ends('#10b981'), bugs: ends('#f59e0b'), plain: ends(null), far: ends('#3b82f6') };
const tasks = [
  viewTask('a', 1, 'done', { boardId: 'home' }), viewTask('b', 2, 'done', { boardId: 'bugs' }), viewTask('c', 3, 'working', { boardId: 'plain' }),
  viewTask('d', 4, 'todo', { projectId: 'q', boardId: 'far' }), viewTask('e', null, 'planned', { projectId: 'q', boardId: null }), viewTask('f', 6, 'todo', { boardId: 'gone' }),
] as never[];

const boardNames = { home: 'Default', bugs: 'Bug > fix', far: '' };
const names: (string | null)[] = [null, '', 'storefront', 'Bugfix'];

export default {
  'place-names': { call: placeName, inputs: names.flatMap((project) => names.map((board) => [project, board])) },
  'task-places': {
    call: (read: Parameters<typeof taskPlaceName>[0] & { tasks: Parameters<typeof taskPlaceName>[1][] }) => read.tasks.map((task) => [taskPlaceName(read, task), taskBoardName(read, task)]),
    inputs: [[detail('running', tasks, [], { boardNames } as never)], [detail('running', tasks, [])], [detail('running', tasks, [], { boardNames, projectNames: {} } as never)]],
  },
  'workflow-graph-on-boards': { call: base['workflow-graph'].call, inputs: ['home', 'bugs', null].map((homeBoardId) => [detail('running', tasks, [['a', 'b']], { homeBoardId, boardEnds } as never)]) },
};
