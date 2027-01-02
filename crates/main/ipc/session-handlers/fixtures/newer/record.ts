// What the desktop app at d1b1d8652 does, which is newer than 0.74.0: with a task that comes back from Done when its project has two boards, and
// with a list that git refuses. Record it with `--original <clone>`.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { A, answering, B, C, finished, on, PLACE, restore, restoreAll, type TaskWorld } from '../record/tasks';
import { failedLists } from '../record/system';
import '../../../../agent/launch/fixtures/record/loading-ends';
import type { Call } from '../../../../automations/fixtures/record/steps';
import { CODE_REVIEW, EXECUTING, PLANNING, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { BUGS, BUGS_DONE, BUGS_EXECUTING, BUGS_TO_DO } from '../../../../db/repositories/fixtures/record/second-board';

const boards = (...statements: string[]): TaskWorld => ({ ...answering([...BUGS, ...statements], {}), hasBoards: true });
const there = (taskId: string, values: object = {}) => finished(taskId, { swimlane_id: BUGS_DONE, ...values });
const withoutTheirDone = `UPDATE swimlanes SET role = NULL WHERE id = '${BUGS_DONE}'`;
/** In a workflow, whose route names columns of the board it is on. */
const ROUTED = { workflow_id: 'w', route_start_swimlane_id: PLANNING, route_last_swimlane_id: EXECUTING, skipped_swimlane_ids: JSON.stringify([CODE_REVIEW]), wait_swimlane_ids: JSON.stringify([EXECUTING, PLANNING]) };
const ROUTES: Call = ['rows', 'SELECT id, swimlane_id, route_start_swimlane_id, route_last_swimlane_id, skipped_swimlane_ids, wait_swimlane_ids FROM tasks ORDER BY id'];

const archive: Array<[TaskWorld, Call[]]> = [
  // The start hears which Done the task left, on its own board and on the other one.
  [boards(there(A)), [restore({ targetSwimlaneId: BUGS_EXECUTING }), PLACE]],
  [boards(there(A)), [restore(), PLACE]],
  [boards(finished(A)), [restore({ targetSwimlaneId: BUGS_EXECUTING }), PLACE]],
  [boards(finished(A), there(B)), [restoreAll([A, B], BUGS_EXECUTING), PLACE]],
  // The row names a column of work, so it is the Done of the board the task goes to.
  [boards(finished(A, { swimlane_id: PLANNING })), [restore({ targetSwimlaneId: BUGS_EXECUTING })]],
  [boards(finished(A, { swimlane_id: BUGS_EXECUTING }), finished(C, { swimlane_id: BUGS_EXECUTING })), [restoreAll([A, C], EXECUTING)]],
  // That board has no Done, so no agent starts.
  [boards(withoutTheirDone, there(A)), [restore({ targetSwimlaneId: BUGS_EXECUTING }), PLACE]],
  [boards(withoutTheirDone, finished(A)), [restore({ targetSwimlaneId: BUGS_EXECUTING })]],
  // Into a To Do.
  [boards(there(A), finished(B)), [restore({ targetSwimlaneId: TO_DO }), restoreAll([B], BUGS_TO_DO), PLACE]],
  // The route goes to the other board with its task, and stays as it is on its own.
  [boards(finished(A, ROUTED)), [restore({ targetSwimlaneId: BUGS_EXECUTING }), ROUTES]],
  [boards(finished(A, ROUTED)), [restore({ targetSwimlaneId: EXECUTING }), ROUTES]],
  [boards(finished(A, ROUTED), finished(B, ROUTED), finished(C, { ...ROUTED, workflow_id: null })), [restoreAll([A, B, C], BUGS_TO_DO), ROUTES]],
];

export default { ...failedLists, 'task-archive-on-boards': on('linux', archive) };
