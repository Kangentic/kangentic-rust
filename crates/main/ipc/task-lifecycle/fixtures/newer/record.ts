// What the desktop app at d1b1d8652 does, which is newer than 0.74.0: with the folder of a deleted project, with a branch that git cannot
// switch to, and with tasks of a project with two boards. Record it with `--original <clone>`.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { columnScenarios, profile } from '../record/columns';
import { given, now, own, projectScenarios, type ProjectWorld } from '../record/projects';
import { at, quick, reportScenarios, TOOLS } from '../record/report';
import { board, given as cleanupOf, look, onSystem, retry, TASK } from '../record/task_cleanup';
import { refusedCheckouts } from '../record/task_git';
import '../../../../agent/launch/fixtures/record/loading-ends';
import type { Call } from '../../../../automations/fixtures/record/steps';
import { DONE, EXECUTING, PLANNING, row, session, task as taskRow, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { BUGS, BUGS_DONE, BUGS_EXECUTING, BUGS_TO_DO } from '../../../../db/repositories/fixtures/record/second-board';
import { task } from '../../../../transition-engine/engine/fixtures/recordings/rows';
import type { World } from '../record/world';

const failing = { 'remove-folder': { $throws: 'EBUSY: the folder is held' }, holders: 'own_tree' };
const REMOVALS: Array<[ProjectWorld, Call[]]> = [
  // A link may be left, and the rest goes.
  [{ files: own, answers: { 'delete-removed': true } }, [['remove', given()]]],
  [{ files: own, answers: { 'clear-links': { $by: { '/app/.kangentic/worktrees/one': false } } } }, [['remove', given()]]],
  [{ files: own }, [['remove', given({ worktreePathsListed: false })]]],
  [{ files: own, answers: failing }, [['remove', given()], now('was-sent', true), ['remove', given({ reapLeftRunning: true })], now('shutting-down', true), ['remove', given()]]],
  ...[999, 5000, 30_000, 120_000].map((after): [ProjectWorld, Call[]] => [
    { files: own, answers: { ...failing, 'remove-folder': { $after: after, $value: failing['remove-folder'] } } }, [['remove', given()], ['tick', after]],
  ]),
  [{ files: own, answers: { ...failing, 'remove-folder': { $after: 1000, $value: failing['remove-folder'] } } }, [
    ['delete', '/app', given()], ['tick', 10], ['delete', '/app/', given()], ['tick', 10], ['delete', '/other', given()], ['settle', '/none'], ['settle', '/app'], ['settle', '/app'], ['tick', 980], ['tick', 10], ['tick', 10], ['settle', '/app'],
  ]],
  // A link may be left, and the folder stays too.
  [{ files: own, answers: { ...failing, 'delete-removed': true } }, [['remove', given()]]],
  [{ files: own, answers: { ...failing, 'clear-links': { $by: { '/app/.kangentic/worktrees/one': false } } } }, [['remove', given()]]],
  [{ files: own, answers: failing }, [['remove', given({ worktreePathsListed: false })]]],
];

const plan = (from: string, fields: object = {}): Call => ['plan-exit-id', task({ swimlane_id: from, ...fields }), from];
const route = { workflow_id: 'w' };
/** Where an approved plan takes a task. Both boards have an Executing and a Done. */
const PLANS: Array<[World, Call[]]> = [[
  { hasBoards: true, sql: { p: BUGS }, answers: { profiles: [profile('fast', { [PLANNING]: { planExitTarget: 'Done' }, [BUGS_TO_DO]: { planExitTarget: 'Done' } }), profile('lost', { [BUGS_TO_DO]: { planExitTarget: 'Planning' } })] } },
  [
    ...[PLANNING, BUGS_TO_DO, BUGS_EXECUTING, BUGS_DONE].map((from) => plan(from, route)), plan(BUGS_TO_DO, { ...route, skipped_swimlane_ids: [BUGS_EXECUTING] }), plan('gone', route),
    plan(PLANNING, { profile_id: 'fast' }), plan(BUGS_TO_DO, { profile_id: 'fast' }), plan(BUGS_TO_DO, { profile_id: 'lost' }), plan(BUGS_TO_DO),
    // A target that names a column of the other board is followed.
    ['sql', 'p', `UPDATE swimlanes SET plan_exit_target_id = '${EXECUTING}' WHERE id = '${BUGS_TO_DO}'`], plan(BUGS_TO_DO),
  ],
]];

type Retry = Parameters<typeof onSystem>[1][number];
const RETRIES: Retry[] = [
  // A worktree that could not be removed when its task went to Done, in the column where the task is now.
  ...[BUGS_DONE, DONE, BUGS_EXECUTING, BUGS_TO_DO].map((swimlaneId): Retry => [
    { ...cleanupOf({ 'move-aside': true }), hasBoards: true, sql: { p: [...BUGS, ...board({ swimlane_id: swimlaneId })] } }, [retry(), look],
  ]),
  // No Done, and a project that has no folder of its own.
  [cleanupOf(), [['sql', "DELETE FROM tasks; DELETE FROM swimlanes WHERE role = 'done'"], retry(), retry({}, TASK, '/nowhere')]],
];

/** A task that went from board to board. Its route has the columns of one board and then those of the other. */
const visited = [TO_DO, BUGS_EXECUTING, PLANNING, BUGS_TO_DO, EXECUTING, BUGS_DONE];
const REPORTS: Array<[World, Call[]]> = [[
  {
    hasBoards: true, answers: { index: quick },
    sql: { p: [
      ...BUGS, taskRow('t', { display_id: 1, created_at: at(0) }),
      ...visited.map((to, index) => row('task_moves', { id: `m${index}`, task_id: 't', to_swimlane_id: to, origin: 'user', at: at(index) })),
      session('s', 't', { status: 'exited', total_cost_usd: 1, tool_breakdown: TOOLS, started_at: at(0), exited_at: at(9) }),
    ] },
  },
  [['report', 'p', 't'], ['route', 'p', 't']],
]];

export default {
  ...refusedCheckouts,
  'project-folders-left': projectScenarios(REMOVALS), 'plan-exits-on-boards': columnScenarios(PLANS), 'cleanup-retries-on-boards': onSystem('linux', RETRIES), 'task-reports-on-boards': reportScenarios(REPORTS),
};
