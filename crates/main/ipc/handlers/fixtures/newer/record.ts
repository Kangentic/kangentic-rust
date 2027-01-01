// What the desktop app does when a column of a project's second board is edited, since it changed after 0.74.0. Recorded from a clone of its repo.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { card, edit, given, model, onLinux, profile, recordOf, TASKS } from '../record/settings';
import '../../../../agent/launch/fixtures/record/loading-ends';
import type { Call } from '../../../../automations/fixtures/record/steps';
import { BUGS, BUGS_EXECUTING } from '../../../../db/repositories/fixtures/record/second-board';
import type { World } from '../../../task-lifecycle/fixtures/record/world';

const there = (values: object = {}): World => ({ ...given([...BUGS, card({ swimlane_id: BUGS_EXECUTING, ...values }), recordOf()]), hasBoards: true });
const inTheirColumn = (values: object) => profile({ [BUGS_EXECUTING]: values });

const EDITS: Array<[World, Call[]]> = [
  [there(), [edit(model('opus'), model('haiku'), BUGS_EXECUTING), TASKS]],
  // The column is found on any board, so its Board Profile reaches the session there too.
  [there({ profile_id: 'fast' }), [['profiles', [inTheirColumn({})], [inTheirColumn({ modelOverride: 'haiku' })], 'p'], TASKS]],
];

export default { 'column-edits-on-boards': onLinux(EDITS) };
