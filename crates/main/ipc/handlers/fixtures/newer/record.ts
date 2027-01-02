// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { by, DAY, event, FULL, later, limited, LIMITS, recorded, REFUSALS, week } from '../record/accounts';
import { card, edit, given, model, now, onLinux, profile, recordOf, running, TASKS } from '../record/settings';
import '../../../../agent/launch/fixtures/record/loading-ends';
import { isWaitingAtLimit } from '../../../../../../src/main/accounts/limit-wait';
import type { Call } from '../../../../automations/fixtures/record/steps';
import { BUGS, BUGS_EXECUTING } from '../../../../db/repositories/fixtures/record/second-board';
import type { World } from '../../../task-lifecycle/fixtures/record/world';

// A column of a project's second board is edited.

const there = (values: object = {}): World => ({ ...given([...BUGS, card({ swimlane_id: BUGS_EXECUTING, ...values }), recordOf()]), hasBoards: true });
const inTheirColumn = (values: object) => profile({ [BUGS_EXECUTING]: values });

const EDITS: Array<[World, Call[]]> = [
  [there(), [edit(model('opus'), model('haiku'), BUGS_EXECUTING), TASKS]],
  // The column is found on any board, so its Board Profile reaches the session there too.
  [there({ profile_id: 'fast' }), [['profiles', [inTheirColumn({})], [inTheirColumn({ modelOverride: 'haiku' })], 'p'], TASKS]],
];

// A session at the limit of its account.

const failed: Call = event('turn_failed', { detail: 'limit reached' });
const free: Call = now('usage', by({ 'claude own': FULL, 'claude two': [week(10, 9 * DAY)] }));
const waits = (answered: Call[], answers: object = {}): [World, Call[]] => [limited({ usage: FULL, ...answers }), [failed, ['tick', 61_000], ...answered, free, ['refresh']]];
const LATER: Array<[World, Call[]]> = [
  // The provider answers a session that waits. Its own agent's tool says so, and that of a subagent does not.
  waits([['turn-ended', 's']]),
  waits([event('tool_start', { tool: 'Bash', toolId: 'call' })]),
  waits([event('tool_start', { tool: 'Bash', toolId: 'call', subagentId: '' })]),
  waits([event('tool_start', { tool: 'Bash', toolId: 'call', subagentId: 'a' })]),
  waits([event('tool_end', { tool: 'Bash', toolId: 'call' })]),
  // The same while its account is read.
  [limited({ usage: later(FULL) }), [failed, event('tool_start', { tool: 'Bash', toolId: 'call' }), ['tick', 10], ['tick', 10], ['tick', 10]]],
  // The line is for the log of its own project, and for the one that is open when nobody knows the project.
  waits([], { sessions: [running('session-with-a-long-id', 't', { accountId: 'one' })] }),
  [limited({ usage: FULL, sessions: [running('s', 't', { accountId: 'one', projectId: 'nowhere' })] }), [failed]],
];

const waitsNow: Call = ['waits', 's'];
const WAITS: Array<[World, Call[]]> = [
  [limited({ usage: FULL }), [waitsNow, failed, waitsNow, ['waits', 'other'], ['turn-ended', 's'], waitsNow]],
  // Nobody waits any more once the accounts are stopped.
  [limited({ usage: FULL }), [failed, ['tick', 61_000], waitsNow, ['stop'], waitsNow]],
];

export default {
  'account-limits': recorded([...LIMITS, ...LATER]),
  'account-waits': recorded(WAITS, { waits: isWaitingAtLimit }),
  'account-refusals': recorded(REFUSALS),
  'column-edits-on-boards': onLinux(EDITS),
};
