// How a task whose agent stopped is helped back to work: when, with which words, and when the user is told.
import * as recovery from '../../../../../src/main/workflows/workflow-recovery';
import { forgetWorkflowRecovery, getHeldMove, getRecoveryEntry } from '../../../../../src/main/workflows/workflow-recovery-state';
import { workflowMemoryGate } from '../../../../../src/main/workflows/workflow-memory-gate';
import type { WorkflowStepResult } from '../../../../../src/main/workflows/workflow-step';
import type { SessionResumer } from '../../../../../src/shared/types';
import { CODE_REVIEW, EXECUTING, NOW, TO_DO, liveSession, row, scenarios, task, workflow, type App, type Call, type Methods, type World } from './app';
import { DONE_ANSWER, NOT_DONE, NO_BLOCKERS, visit, work } from './step';
import type { Turns } from './turns';

const MINUTE = 60_000;
const start = Date.parse(NOW);
type Target = Partial<recovery.RecoveryTarget>;
const targetOf = (changes: Target = {}): recovery.RecoveryTarget => ({ projectId: 'a', taskId: 't', sessionId: 's', columnId: EXECUTING, workflowId: 'w', ...changes });
interface Options { target?: Target; startedAt?: number; resumedBy?: SessionResumer }

export const methods: Methods = {
  verdict: (app: App, result: Partial<WorkflowStepResult>, { target, startedAt, resumedBy }: Options = {}) =>
    recovery.afterWorkflowStep(app.context, targetOf(target), { reason: null, workSerial: 3, ...result } as WorkflowStepResult, startedAt, { resumedBy }),
  holdRow: (app: App, targetName: string | null, target?: Target) => recovery.holdRowMoveForBackgroundWork(app.context, targetOf(target), { rowId: 'row', targetName, workSerial: 3 }),
  resume: (app: App, resumedBy?: SessionResumer, target?: Target) => recovery.resumeWorkflowRecovery(app.context, targetOf(target), { resumedBy }),
  idle: (app: App, sessionId: string) => recovery.armWorkflowRecoveryOnIdle(app.context, sessionId),
  drained: (app: App, target?: Target) => recovery.noteHeldTurnDrained(app.context, targetOf(target)),
  repeats: (_app: App, taskId: string, columnId: string, line: string | null) => recovery.repeatsWorkingVerdict(taskId, columnId, line),
  turnEnded: (_app: App, sessionId: string) => recovery.noteRecoveryTurnEnded(sessionId),
  turnFailed: (app: App, sessionId: string) => recovery.noteRecoveryTurnFailed(app.context, sessionId),
  startOver: (app: App, after: number | null, detail: string | null) =>
    recovery.startWorkflowRecoveryOver(app.context, targetOf(), { after: after === null ? undefined : new Date(after), detail: detail ?? undefined }),
  stall: (app: App, target?: Target) => recovery.announceWorkflowStall(app.context, { ...targetOf(target), reason: 'it stopped.', countedNudges: 2 }),
  forget: (_app: App, taskId: string) => forgetWorkflowRecovery(taskId),
  thinking: (_app: App, sessionId: string, activity: string) => recovery.noteWorkflowSessionActivity(sessionId, activity),
  memory: (_app: App, freeGigabytes: number) => {
    const gigabyte = 1024 ** 3;
    workflowMemoryGate.onSample({
      ts: NOW, platform: 'win32', commitLimitBytes: 64 * gigabyte, commitRemainingBytes: freeGigabytes * gigabyte, physicalTotalBytes: 32 * gigabyte, physicalFreeBytes: gigabyte,
      physicalAvailableBytes: null, memAvailableBytes: null, swapTotalBytes: null, swapFreeBytes: null, macPressureLevel: null, macFreePercent: null,
    } as never);
    return workflowMemoryGate.reading();
  },
  noRunner: () => recovery.setRecoveryAttemptRunner(null),
  entry: (_app: App, taskId = 't') => {
    const entry = getRecoveryEntry(taskId);
    const { timer, verdict, ...rest } = entry ?? { timer: null, verdict: null };
    return {
      entry: entry ? { ...rest, timer: timer !== null, verdict: verdict && { ...verdict, finalLine: verdict.finalLine ?? null } } : null,
      held: getHeldMove(taskId) ?? null,
    };
  },
};

export const world = (turns: Turns = {}, changes: World = {}, more: string[] = []): World => ({
  sessions: [liveSession('s', 't', { agentSessionId: 'talk' })],
  activity: { s: 'idle' },
  ...changes,
  turns: { workSerials: { s: 3 }, ...turns },
  rows: { ...changes.rows, a: [workflow('w'), task('t', { workflow_id: 'w', swimlane_id: EXECUTING, session_id: 's', agent: 'planner' }), ...more] },
});
export const stopped: Call = ['verdict', { verdict: 'stopped', reason: 'The tests were not run.' }];
export const minutes = (count: number): Call => ['tick', count * MINUTE];
export const entry: Call = ['entry'];
export const reply = (text = 'I am done.', ts = start) => ({ s: { text, uuid: 'u', ts } });
const shell = (id: string, since: number, command: string | null = null, expiresAt?: number) => ({ id, command, since, ...(expiresAt === undefined ? {} : { expiresAt }) });
/** The agent's next turn, which ended as this result says. */
export const turn = (serial: number, result: Record<string, unknown> = { verdict: 'stopped', reason: 'Still not run.' }, options: Options = {}): Call[] => [
  ['turnEnded', 's'], ['set', { workSerials: { s: serial } }], ['verdict', { workSerial: serial, ...result }, options],
];

const SCHEDULE: Array<[World, Call[]]> = [
  [world(), [stopped, entry, minutes(4), minutes(1), entry, ...turn(4), entry, minutes(15), entry, ...turn(5), minutes(30), ...turn(6), minutes(60), entry, ...turn(7), entry, stopped, entry]],
  [world({ deliver: 'The terminal is gone.' }), [stopped, minutes(5), entry, minutes(15), minutes(30), minutes(60), entry, minutes(60), entry, ['set', { deliver: null }], minutes(60), entry, ...turn(4), entry, minutes(60)]],
  [world({ deliver: 'The terminal is gone.' }), [stopped, ...Array.from({ length: 27 }, () => minutes(60)), entry]],
  // The turn of a nudge fails, so it does not count.
  [world(), [stopped, minutes(5), ['turnFailed', 's'], entry, ['turnFailed', 's'], ['turnFailed', 'other'], ['turnEnded', 'other'], minutes(15), entry]],
  [world(), [stopped, minutes(5), ['sql', 'a', 'DROP TABLE automation_runs'], ['turnFailed', 's'], entry]],
  // No verdict, a verdict with no reason, and one that could not be had.
  ...[{ verdict: 'stopped', reason: ' \n ' }, { verdict: 'check-failed', reason: 'no agent' }, { verdict: 'check-failed' }, { verdict: 'move-failed', reason: ' it is stuck ' }].map((result): [World, Call[]] => (
    [world({}, {}, [row('automation_runs', { id: 'nudge', automation_id: 'x', automation_name: 'x', type: 'workflow_stalled', task_id: 't', swimlane_id: EXECUTING, trigger: 'turn_end', status: 'failed', attempts: 3, started_at: '2026-12-23T09:00:00.000Z' }), row('automation_runs', { id: 'later', automation_id: 'x', automation_name: 'x', type: 'workflow_recovery', task_id: 't', swimlane_id: EXECUTING, trigger: 'turn_end', status: 'succeeded', started_at: '2026-12-23T09:01:00.000Z' })]),
      [['verdict', result], entry]])),
  [world({ attemptsDropped: true }), [stopped, minutes(5), entry, ['set', { attemptsDropped: false }], minutes(1), entry]],
  [world(), [['noRunner'], stopped, minutes(5), entry]],
  // Another session of the task, another column, another project.
  [world(), [stopped, minutes(5), ['verdict', { verdict: 'stopped', reason: 'New.' }, { target: { sessionId: 's2' } }], entry, ['verdict', { verdict: 'stopped' }, { target: { columnId: CODE_REVIEW } }], entry]],
  // A person starts a turn after recovery gave up.
  [world({ deliver: 'Gone.' }), [stopped, minutes(5), minutes(15), minutes(30), minutes(60), ...turn(4, undefined, { startedAt: start + 200 * MINUTE }), entry]],
  [world({ deliver: 'Gone.' }), [stopped, minutes(5), minutes(15), minutes(30), minutes(60), ...turn(4, undefined, { startedAt: start + MINUTE }), entry]],
  [world({ deliver: 'Gone.' }), [stopped, minutes(5), minutes(15), minutes(30), minutes(60), ['forget', 't'], ...turn(4, undefined, { startedAt: start + 200 * MINUTE }), entry]],
  [world({ deliver: 'Gone.' }), [stopped, minutes(5), minutes(15), minutes(30), minutes(60), ['set', { deliver: null }], minutes(60), ...turn(4, undefined, { startedAt: start + 200 * MINUTE }), entry, ['forget', 't'], ...turn(5, undefined, { startedAt: start + 400 * MINUTE }), entry]],
  [world(), [['startOver', null, null], ['startOver', start + 1, 'It starts over.'], stopped, entry]],
];

const quiet: World = { fails: ['desktop', 'phone'] };
const VERDICTS: Array<[World, Call[]]> = [
  [world(), [stopped, ['verdict', { verdict: 'done' }], entry]],
  ...[{}, { reason: 'keep it?' }, { reason: 'keep it?', firstThisVisit: true }, { reason: 'keep it?', firstThisVisit: false }].flatMap((fields): Array<[World, Call[]]> => (
    ['waiting', 'human-gate'].map((verdict) => [world(), [stopped, ['verdict', { verdict, ...fields }], entry]]))),
  [world({}, { ...quiet, projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }), [['verdict', { verdict: 'waiting' }], ['stall'], ['stall', { projectId: 'b' }]]],
  [world({}, { projects: [{ id: 'a' }, { id: 'b' }], rows: { b: [workflow('w')] } }, ["UPDATE tasks SET workflow_project_id = 'b'"]), [['stall']]],
  [world({}, {}, ['DROP TABLE automation_runs']), [['verdict', { verdict: 'waiting' }], ['stall'], stopped, ['holdRow', 'Testing'], ['resume'], ['idle', 's'], ['startOver', null, null], entry]],
  [world({}, { projects: [{ id: 'a', at: 'closed' }] }), [stopped]],
  [world(), [['sql', 'a', 'DROP TABLE tasks'], ['idle', 's'], stopped, minutes(5), entry]],
  // Work that the agent left running.
  [world(), [['verdict', { verdict: 'working', finalLine: 'Waiting.' }], entry, ['repeats', 't', EXECUTING, 'Waiting.'], ['repeats', 't', EXECUTING, 'Other.'], ['repeats', 't', EXECUTING, null], ['repeats', 't', CODE_REVIEW, 'Waiting.'], ['repeats', 'other', EXECUTING, 'Waiting.'], stopped, ['repeats', 't', EXECUTING, 'Waiting.']]],
  [world({ openWork: { s: work({ backgroundShells: [shell('sh-1', start - 20 * MINUTE, 'npm test')] }) }, output: { 'sh-1': 512 }, marksServices: ['s'] }), [['verdict', { verdict: 'working', reason: 'They run.' }], minutes(39), entry, minutes(1), entry]],
  [world({ openWork: { s: work({ backgroundShells: [shell('sh-3', start - 2 * MINUTE, 'npm "x"'), shell('sh-1', start - 200 * MINUTE, 'npm test'), shell('sh-2', start - 90 * MINUTE)], backgroundSubagents: [{ id: 'g', type: null, since: start - 5 * MINUTE }] }) }, output: { 'sh-1': null } }), [['verdict', { verdict: 'working' }], ['tick', 1], entry]],
  [world({ openWork: { s: work({ backgroundShells: [shell('background-hold', start - 61 * MINUTE)] }) } }), [['verdict', { verdict: 'working' }], ['tick', 1]]],
  // Each command ends by itself.
  [world({ openWork: { s: work({ backgroundShells: [shell('sh-1', start, null, start + 5 * MINUTE), shell('sh-2', start, null, start + 2 * MINUTE)] }) } }), [['verdict', { verdict: 'working' }], minutes(5), entry, minutes(5), entry]],
  [world({ openWork: { s: work({ backgroundShells: [shell('sh-1', start, null, start + 5 * MINUTE), shell('sh-2', start)] }) } }), [['verdict', { verdict: 'working' }], minutes(10), entry]],
  // It ended, so the task has stopped.
  [world({ openWork: { s: work({ backgroundShells: [shell('sh-1', start)] }) } }), [['verdict', { verdict: 'working', reason: 'They run.' }], ['drained'], entry, ['set', { openWork: {} }], ['drained', { columnId: CODE_REVIEW }], ['drained', { taskId: 'other' }], ['drained'], entry, ['drained'], minutes(5), entry]],
  [world({ openWork: { s: work({ backgroundSubagents: [{ id: 'g', type: 'x', since: start }] }) } }), [['verdict', { verdict: 'working', reason: 'They run.' }], minutes(30), ['set', { openWork: {} }], minutes(30), entry]],
  // A step that is done, and a move that waits.
  [world({ heldShells: { s: ['sh-1', 'gone'] }, held: ['s'], openWork: { s: work({ backgroundShells: [shell('sh-1', start - 125 * MINUTE, 'npm run "gate"')] }) }, output: { 'sh-1': 0 }, marksServices: ['s'] }, { activity: { s: 'thinking' } }), [['verdict', { verdict: 'move-held', heldMoveTo: 'Testing' }], entry, ['tick', 1], entry, minutes(15), entry]],
  [world(), [['verdict', { verdict: 'move-held', heldNoChanges: true }], ['tick', 1], entry]],
  [world({ judge: [NOT_DONE, NO_BLOCKERS] }), [['holdRow', 'Testing'], entry, ['tick', 1], ['holdRow', null, { sessionId: 's2' }], ['tick', 1], entry]],
  [world({ replies: reply(), judge: [NOT_DONE, NO_BLOCKERS] }), [['holdRow', 'Testing', { sessionId: 's2' }], ['tick', 1], entry]],
];

/** An attempt that has no verdict of the turn yet. */
const judged = (turns: Turns, changes: World = {}, more: string[] = [], calls: Call[] = [entry, minutes(60), entry]): [World, Call[]] => (
  [world(turns, changes, more), [['resume'], minutes(5), ...calls]]);
const ATTEMPTS: Array<[World, Call[]]> = [
  judged({ judge: [NOT_DONE, NO_BLOCKERS], replies: reply() }),
  judged({ judge: [DONE_ANSWER], replies: reply() }),
  judged({ judge: [], replies: reply('Needs owner: which?') }),
  judged({ judge: [{ cause: 'unavailable', reason: 'No agent.' }], replies: reply() }),
  judged({ judge: [{ cause: 'failed', reason: 'No agent.' }, NOT_DONE, NO_BLOCKERS], replies: reply() }),
  judged({ judge: [{ cause: 'stopped', reason: 'No agent.' }, NOT_DONE, NO_BLOCKERS], replies: reply() }),
  judged({ judge: [DONE_ANSWER, NOT_DONE, NO_BLOCKERS], replies: reply(), moveFails: 'The worktree is busy.' }),
  judged({ judge: [DONE_ANSWER], replies: reply(), heldShells: { s: ['sh-1'] } }, {}, [], [entry, ['tick', 1], entry]),
  judged({ judge: [NOT_DONE], replies: reply(), openWork: { s: work({ backgroundShells: [shell('sh-1', start)] }) } }),
  judged({ replies: { s: 'unreadable' } }),
  judged({ judge: [NOT_DONE] }, { sessions: [liveSession('s', 't', { isolatedSwimlaneId: EXECUTING })] }),
  judged({ replies: reply('Old.', start - 60 * MINUTE) }, {}, [visit('2026-12-23T09:00:00.000Z')]),
  judged({ judge: [NOT_DONE, NO_BLOCKERS], replies: reply() }, {}, [visit('2026-12-23T09:00:00.000Z')]),
  judged({}, { during: { reply: [['abort']] } }),
  judged({ replies: reply(), judge: [NOT_DONE] }, { during: { judge: [['abort']] } }),
  judged({ replies: reply(), judge: [NOT_DONE, NO_BLOCKERS] }, { during: { reply: [['forget', 't']] } }),
  judged({ replies: reply() }, { during: { reply: [['sql', 'a', `UPDATE tasks SET swimlane_id = '${CODE_REVIEW}'`]] } }),
  judged({ replies: reply() }, { during: { reply: [['sql', 'a', 'DROP TABLE task_moves']] } }),
  // What comes in while an attempt runs starts no other one.
  ...([['resume'], ['idle', 's']] as Call[]).map((call) => judged({ judge: [NOT_DONE, NO_BLOCKERS], replies: reply() }, { during: { judge: [call, minutes(60)] } })),
  // The next turn starts while an old reply is read.
  judged({ judge: [NOT_DONE, NO_BLOCKERS], replies: reply('Old.', start - 60 * MINUTE) }, { during: { reply: [['set', { activity: { s: 'thinking' } }]] } }, [visit('2026-12-23T09:00:00.000Z')]),
  judged({ judge: [NOT_DONE, NO_BLOCKERS], replies: reply('Old.', start - 60 * MINUTE) }, { during: { reply: [['set', { workSerials: { s: 4 } }]] } }, [visit('2026-12-23T09:00:00.000Z')]),
  // Nobody to help any more.
  ...["DELETE FROM tasks", "UPDATE tasks SET archived_at = 't'", 'UPDATE tasks SET workflow_id = NULL', 'UPDATE tasks SET session_id = NULL', `UPDATE tasks SET swimlane_id = '${CODE_REVIEW}'`, "UPDATE tasks SET workflow_id = 'x'", "UPDATE workflows SET state = 'paused'", "UPDATE tasks SET session_id = 'gone'"]
    .map((sql): [World, Call[]] => [world(), [stopped, ['sql', 'a', sql], minutes(5), entry]]),
  [world(), [stopped, ['set', { status: { s: 'suspended' } }], minutes(5), entry]],
  [world(), [stopped, ['set', { activity: { s: 'permission' } }], minutes(5), entry]],
  [world(), [stopped, ['set', { activity: { s: 'thinking' } }], minutes(5), entry, ['set', { activity: { s: 'idle' } }], minutes(5), entry]],
  [world(), [stopped, ['set', { activity: { s: 'thinking' } }], ...Array.from({ length: 25 }, () => minutes(60)), entry]],
  [world(), [stopped, ['set', { workSerials: {} }], minutes(5), entry]],
  [world({ judge: [NOT_DONE, NO_BLOCKERS], replies: reply() }), [stopped, ['set', { workSerials: { s: 4 } }], minutes(5), entry]],
];

const HELD_OFF: Array<[World, Call[]]> = [
  [world({ drafts: { s: ' half a tho' } }), [stopped, minutes(5), entry, ...Array.from({ length: 15 }, () => minutes(1)), entry, ['set', { drafts: { s: ' \n' } }], minutes(1), entry]],
  [world({ typedAt: { s: start + 4 * MINUTE } }), [stopped, minutes(5), minutes(3), minutes(1), entry]],
  [world({}, { pending: { message: ['t'] } }), [stopped, minutes(5), entry]],
  [world({}, { pending: { submit: ['t'] } }), [stopped, minutes(5), entry]],
  // The user stays there until recovery gives up.
  [world({ drafts: { s: 'x' } }), [stopped, ...Array.from({ length: 25 }, () => minutes(60)), entry]],
  [world({}, { blockedKeys: ['s'] }), [stopped, minutes(5), entry]],
  [world({ openWork: { s: work({ toolCalls: [{ id: 'c', tool: 'Bash', since: start - 4 * MINUTE, command: null }] }) } }, { blockedKeys: ['s'] }), [stopped, minutes(5), entry, minutes(1), entry]],
  // Memory is low, then it is not.
  [world(), [['memory', 1], stopped, minutes(3), ['memory', 1], minutes(2), entry, ['memory', 1], minutes(1), ['memory', 30], minutes(1), entry]],
  // One nudge at a time.
  [world({ workSerials: { s: 3, s2: 1 } }, { sessions: [liveSession('s', 't'), liveSession('s2', 't2')], activity: { s: 'idle', s2: 'idle' } }, [task('t2', { workflow_id: 'w', swimlane_id: EXECUTING, session_id: 's2' })]),
    [stopped, ['verdict', { verdict: 'stopped', workSerial: 1 }, { target: { taskId: 't2', sessionId: 's2' } }], minutes(5), ['entry', 't2'], minutes(1), ['thinking', 's', 'idle'], minutes(1), ['thinking', 's', 'thinking'], minutes(1), ['entry', 't2']]],
  [world({ workSerials: { s: 3, s2: 1 } }, { sessions: [liveSession('s', 't'), liveSession('s2', 't2')], activity: { s: 'idle', s2: 'idle' } }, [task('t2', { workflow_id: 'w', swimlane_id: EXECUTING, session_id: 's2' })]),
    [stopped, ['verdict', { verdict: 'stopped', workSerial: 1 }, { target: { taskId: 't2', sessionId: 's2' } }], minutes(5), ['verdict', { verdict: 'done' }], minutes(1), ['entry', 't2']]],
];

const landed = (id: string, values: Record<string, unknown> = {}) => task(id, { workflow_id: 'w', swimlane_id: EXECUTING, pr_state: 'merged', archived_at: '2026-12-23T09:10:00.000Z', base_branch: 'main', ...values });
const DELIVERY: Array<[World, Call[]]> = [
  [world({ deliver: 'permission' }), [stopped, minutes(5), entry, ['set', { deliver: null }], minutes(1), entry]],
  [world({ deliver: 'hangs' }), [stopped, minutes(5), entry, ['tick', 119_999], entry, ['tick', 1], entry]],
  [world({}, { during: { deliver: [['forget', 't']] } }), [stopped, minutes(5), entry]],
  [world({ deliver: 'Gone.' }, { during: { deliver: [['abort']] } }), [stopped, minutes(5), entry]],
  [world({ deliver: 'Gone.' }, { during: { deliver: [['forget', 't']] } }), [stopped, minutes(5), entry]],
  [world({ moved: { t: 'Read the review first.' } }), [stopped, minutes(5), minutes(15), entry]],
  [world({ moved: { t: 'Read it.' }, deliver: 'Gone.' }), [stopped, minutes(5), entry]],
  [world({ moved: { t: 'Read it.' }, deliver: 'Gone.', holdFails: 'its task is gone' }), [stopped, minutes(5), entry]],
  [world({ moved: { t: 'Read it.' }, deliver: 'Gone.' }, { during: { deliver: [['abort']] } }), [stopped, minutes(5), entry]],
  [world({ openWork: { s: work({ backgroundShells: [shell('sh-1', start - 61 * MINUTE)] }) } }, { during: { output: [['abort']] } }), [['verdict', { verdict: 'working' }], ['tick', 1], entry]],
  // Time passes and the work ends while the size of its output is read.
  ...([[minutes(60)], [['set', { openWork: {} }], minutes(60)], [['drained'], minutes(60)], [['set', { openWork: {} }], ['drained'], minutes(60)]] as Call[][])
    .map((output): [World, Call[]] => [world({ openWork: { s: work({ backgroundShells: [shell('sh-1', start - 61 * MINUTE)] }) } }, { during: { output } }), [['verdict', { verdict: 'working' }], ['tick', 1], entry]]),
  [world({}, { during: { deliver: [['sql', 'a', 'DROP TABLE automation_runs']] } }), [stopped, minutes(5), entry]],
  [world(), [['memory', 12.34], ['verdict', { verdict: 'stopped', reason: 'Killed.', blockers: ['resource', 'main-fails-too'] }], minutes(2), ['memory', 12.34], minutes(3), entry]],
  // Tasks of the workflow that are merged by now.
  [world({}, {}, ["UPDATE tasks SET base_branch = 'main'", visit('2026-12-23T09:00:00.000Z'), landed('new', { title: 'A <new>\n thing' }), landed('old', { archived_at: '2026-12-23T08:00:00.000Z' }), landed('open', { pr_state: 'open' }), landed('here', { archived_at: null }), landed('base', { base_branch: 'other' })]), [stopped, minutes(5), minutes(15)]],
  [world({}, { projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }, []), [stopped, minutes(5)]],
  [world({}, {}, []), [stopped, ['sql', 'a', 'DROP TABLE task_moves', 'CREATE VIEW task_moves AS SELECT 1 AS id'], minutes(5), entry]],
];

const back = 'recovery' as const;
const AGAIN: Array<[World, Call[]]> = [
  [world(), [['verdict', { verdict: 'stopped', reason: 'Stopped.' }, { resumedBy: back }], entry, ['tick', 1], entry]],
  [world(), [['verdict', { verdict: 'working' }, { resumedBy: back }], entry]],
  [world(), [['verdict', { verdict: 'done' }, { resumedBy: back }], entry]],
  [world({ replies: reply(), judge: [NOT_DONE, NO_BLOCKERS] }), [['resume', 'recovery'], entry, ['tick', 1], entry]],
  // By a person it starts the day over since then: `newer/at-limit.ts`.
  [world(), [stopped, minutes(4), ['resume'], entry]],
  [world(), [['resume', 'user'], entry]],
  [world(), [['verdict', { verdict: 'waiting' }], ['resume'], ['resume', 'recovery'], entry, ['idle', 's'], entry]],
  // What was tried is read again.
  [world(), [stopped, minutes(5), minutes(15), ['forget', 't'], ['resume'], entry]],
  [world({ deliver: 'Gone.' }), [stopped, minutes(5), minutes(15), minutes(30), minutes(60), ['set', { deliver: null }], minutes(60), ['forget', 't'], ['resume'], entry]],
  [world(), [stopped, minutes(5), ['sql', 'a', visit('2026-12-23T09:30:00.000Z')], ['forget', 't'], ['resume'], entry]],
  // An agent that goes idle with no turn to judge.
  [world(), [['idle', 's'], entry, ['idle', 's'], entry]],
  [world({ ownCalls: ['s'] }), [['idle', 's'], entry]],
  [world(), [['idle', 'other'], entry]],
  [world(), [['noRunner'], stopped, minutes(5), entry, ['idle', 's'], entry, ['set', { workSerials: { s: 4 } }], ['idle', 's'], entry]],
  ...[{ transient: true }, { workflowId: 'w' }].map((changes): [World, Call[]] => [world({}, { sessions: [liveSession('s', 't', changes)] }), [['idle', 's'], entry]]),
  ...["DELETE FROM tasks", "UPDATE tasks SET archived_at = 't'", 'UPDATE tasks SET workflow_id = NULL', "UPDATE tasks SET session_id = 'x'", `UPDATE tasks SET swimlane_id = '${TO_DO}'`, "UPDATE workflows SET state = 'draft'"]
    .map((sql): [World, Call[]] => [world({}, {}, [sql]), [['idle', 's'], entry]]),
];

const plain: recovery.NudgeInput = { columnName: 'Executing', reason: null, leftRunning: false, blockers: [], restarted: false, memory: { low: false, freeBytes: null }, landedSiblings: [], baseBranch: 'main', canMarkServices: true };
const fact = (id: string, changes: Partial<recovery.OpenShellFact> = {}): recovery.OpenShellFact => ({ id, command: 'npm test', ageMs: 60_000, outputBytes: null, ...changes });
const sibling = (number: number, title: string) => ({ number, title });
const NUDGES: Array<Partial<recovery.NudgeInput>> = [
  {}, { leftRunning: true }, ...['', ' ', '...', 'It stopped', 'It stopped.', 'It stopped!!. ', 'It stopped...', 'It\u0007 \n\u009bstopped\u2028now', ' . ', 'é🚀'].map((reason) => ({ reason })),
  { restarted: true }, { restarted: true, reason: 'x', leftRunning: true }, { blockers: ['resource'] }, { blockers: ['resource'], memory: { low: false, freeBytes: 4_026_531_840 } }, { blockers: ['main-fails-too', 'resource'], baseBranch: 'release\n1' },
  { landedSiblings: [sibling(4, 'A\tthing'), sibling(12, '')] }, { landedSiblings: [sibling(4, 'A')], restarted: true, openShells: [fact('sh-1')] },
  ...[true, false].flatMap((canMarkServices) => [
    [fact('sh-1')], [fact('sh-1', { command: null, outputBytes: 0 })], [fact('sh-1', { command: '' })], [fact('background-hold')], [fact('background-hold'), fact('sh-2')], [fact('sh-1', { ageMs: 0 }), fact('sh-2', { ageMs: 3_599_999, outputBytes: 1_234_567 }), fact('sh-3')],
    [fact('sh-1', { ageMs: 3_600_000 }), fact('sh\n2', { ageMs: 5_430_000 }), fact('sh-3'), fact('sh-4')], [fact('sh-1', { command: `npm run "x" ${'é🚀'.repeat(60)}` })],
  ].map((openShells) => ({ canMarkServices, openShells }))),
  { heldMove: { targetName: null } }, { heldMove: { targetName: '' } }, { heldMove: { targetName: 'Code\nReview' }, openShells: [fact('sh-1')], restarted: true, reason: 'x' },
  // Too long: the commands go first, then what runs and what landed, then the end.
  ...[280, 330, 420, 500, 1200].map((length) => ({ reason: 'r'.repeat(length), openShells: [fact('sh-1', { command: 'c'.repeat(90) })], landedSiblings: [sibling(1, 'One')] })),
  { reason: '🚀'.repeat(600) }, { landedSiblings: Array.from({ length: 20 }, (_, index) => sibling(index, 'A longer title')) },
];

export default {
  nudge: { call: (input: recovery.NudgeInput) => recovery.nudgeMessage(input), inputs: NUDGES.map((changes) => [{ ...plain, ...changes }]) },
  'recovery-schedule': scenarios(methods, SCHEDULE),
  'recovery-verdicts': scenarios(methods, VERDICTS),
  'recovery-attempts': scenarios(methods, ATTEMPTS),
  'recovery-held-off': scenarios(methods, HELD_OFF),
  'recovery-delivery': scenarios(methods, DELIVERY),
  'recovery-again': scenarios(methods, AGAIN),
};
