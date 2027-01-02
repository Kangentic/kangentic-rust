// What the desktop app at d1b1d8652 does, which is newer than 0.74.0: with a task when its project has two boards, and with a worktree that git
// does not repair. Record it with `--original <clone>`.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { ENTERS, moved, paused, RESUME, resumeScenarios, world as pausedWorld } from '../record/resumes';
import { busy, card, HELD, move, MOVES, moveScenarios, PLACE, RECORDS, running, world } from '../record/task-move';
import { refusedRepairs } from '../record/relocations';
import '../../../../agent/launch/fixtures/record/loading-ends';
import type { Call } from '../../../../automations/fixtures/record/steps';
import { DONE, EXECUTING, PLANNING, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { BUGS, BUGS_DONE, BUGS_EXECUTING, BUGS_TO_DO } from '../../../../db/repositories/fixtures/record/second-board';
import type { World } from '../../../task-lifecycle/fixtures/record/world';

const both = (given: World): World => ({ ...given, hasBoards: true, sql: { p: [...BUGS, ...given.sql!.p] } });

const LINKED = { worktree_path: '/w/t', branch_name: 'fix-login', pr_url: 'https://github.com/owner/repo/pull/7', pr_number: 7, pr_state: 'open', pushed_branch: 'fix-login' };
const WORK: Call = ['rows', 'p', 'SELECT swimlane_id, archived_at, worktree_path, branch_name, pr_number, pushed_branch FROM tasks'];
const FINISHED = { swimlane_id: DONE, archived_at: '2026-10-04T11:30:00.000Z', worktree_path: '/w/t', branch_name: 'fix-login' };
const hold: Call = ['hold', 't', 'Later'];

const MOVED: Array<[World, Call[]]> = [
  // From one To Do to the other, which resets nothing. Its agent, when one runs, is put aside.
  [both(world([card({ swimlane_id: TO_DO, ...LINKED })])), [hold, move(BUGS_TO_DO), PLACE, WORK, HELD, MOVES]],
  [both(busy({}, { card: { swimlane_id: TO_DO, ...LINKED } })), [hold, move(BUGS_TO_DO, { origin: 'agent' }), PLACE, WORK, HELD, RECORDS]],
  [both(busy({ group: { $by: { exit: { says: [{ message: 'Say it', mode: 'immediate', run: 'run' }] } } } }, { card: { swimlane_id: TO_DO } })), [move(BUGS_TO_DO), RECORDS]],
  // From work to the other To Do, which does.
  [both(busy({}, { card: LINKED })), [hold, move(BUGS_TO_DO), PLACE, WORK, HELD]],
  // From a column that is gone, or out of Done.
  [both(world([card({ swimlane_id: 'gone', ...LINKED })].map((statement) => `PRAGMA foreign_keys = OFF; ${statement}; PRAGMA foreign_keys = ON`))), [move(BUGS_TO_DO), WORK]],
  [both(world([card(FINISHED)])), [move(BUGS_TO_DO), PLACE, WORK]],
  // From one Done to the other, which finishes nothing a second time. One that is in Done without a day of its end finishes now.
  [both(world([card(FINISHED)])), [move(BUGS_DONE), PLACE, WORK, MOVES]],
  [both(world([card({ ...FINISHED, archived_at: null })])), [move(BUGS_DONE), PLACE, WORK]],
  [both(world([card(FINISHED), running({ status: 'suspended', suspended_by: 'system' })])), [move(BUGS_DONE), move(DONE), WORK, RECORDS]],
  // Back to work on the other board, and done there.
  [both(world([card(FINISHED)])), [move(BUGS_EXECUTING), PLACE, WORK]],
  [both(busy({}, { card: LINKED })), [move(BUGS_DONE), PLACE, WORK, RECORDS]],
  // Work that goes on.
  [both(busy({}, { card: { ...LINKED, swimlane_id: EXECUTING } })), [move(BUGS_EXECUTING), PLACE, WORK, RECORDS, move(PLANNING), PLACE]],
];

/** A task that was paused, and then came into a column that starts agents. */
const entered = (from: string, to: string): [World, Call[]] => [
  both(pausedWorld([card({ swimlane_id: to }), paused(), moved(from, undefined, to)], ENTERS)), [RESUME],
];
const ENTERED: Array<[World, Call[]]> = [
  // Out of the Done of either board, which goes on without the column's first message.
  entered(BUGS_DONE, BUGS_EXECUTING), entered(BUGS_DONE, EXECUTING), entered(DONE, BUGS_EXECUTING),
  // From work.
  entered(PLANNING, BUGS_EXECUTING), entered(BUGS_EXECUTING, EXECUTING),
];

export default { ...refusedRepairs, 'moves-between-boards': moveScenarios(MOVED), 'resume-entries-on-boards': resumeScenarios(ENTERED) };
