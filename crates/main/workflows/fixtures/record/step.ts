// The check of a finished turn: who is asked, what is written down, and where the task goes.
import * as steps from '../../../../../src/main/workflows/workflow-step';
import {
  CODE_REVIEW, DONE, EXECUTING, MERGE, TESTING, TO_DO, automation, liveSession, row, scenarios, task, workflow,
  type App, type Call, type Methods, type World,
} from './app';
import type { JudgeAnswer, Turns, Work } from './turns';

export const answers = (met: Record<string, boolean | string>, callId = 'call-1'): JudgeAnswer => ({
  answers: Object.fromEntries(Object.entries(met).map(([key, answer]) => [key, typeof answer === 'string' ? { met: false, reason: answer } : { met: answer, reason: answer ? 'It is.' : null }])),
  callId,
});
export const DONE_ANSWER = answers({ 'workflow-step': true });
export const NOT_DONE = answers({ 'workflow-step': 'The tests were not run.' });
export const NO_BLOCKERS = answers({ 'workflow-step-blocker:resource': false, 'workflow-step-blocker:main-fails-too': false }, 'call-2');

export const work = (changes: Partial<Work> = {}): Work => ({ toolCalls: [], backgroundShells: [], backgroundSubagents: [], ...changes });

/** Everything of a result, the missing members too. */
export const resultOf = (result: steps.WorkflowStepResult | 'newer-turn' | undefined) => (typeof result === 'object' ? {
  verdict: result.verdict, reason: result.reason, workSerial: result.workSerial, firstThisVisit: result.firstThisVisit ?? null, blockers: result.blockers ?? [],
  heldMoveTo: result.heldMoveTo ?? null, heldNoChanges: result.heldNoChanges ?? false, finalLine: result.finalLine ?? null,
} : result ?? 'dropped');

interface Options {
  reply?: string | null;
  column?: string;
  serial?: number;
  acceptHeld?: boolean;
  release?: 'step' | 'no-changes';
  rows?: Record<string, { met: boolean; reason: string | null }>;
}

export const methods: Methods = {
  step: async (app: App, options: Options = {}) => {
    app.controller = new AbortController();
    return resultOf(await steps.runWorkflowStep(app.context, {
      payload: { sessionId: 's', taskId: 't', projectId: 'a', agentSessionId: null, isolatedSwimlaneId: null, turnStartedAt: null, workSerial: options.serial ?? 3, transcriptAnchor: null },
      columnId: options.column ?? EXECUTING,
      signal: app.controller.signal,
      readAgentReply: async () => {
        app.log.push(['read']);
        app.at('read');
        app.fails('read');
        return options.reply === undefined ? 'I am done.' : options.reply;
      },
      acceptHeld: options.acceptHeld,
      releaseHeldMove: options.release,
      rowConditionAnswers: options.rows && new Map(Object.entries(options.rows)),
    }));
  },
  applies: (app: App, projectId: string, taskId: string) => steps.workflowStepApplies(app.task(projectId, taskId), projectId),
  held: (app: App, sessionId: string) => steps.heldMoveReason(app.context, sessionId),
};

/** A task of a running workflow whose agent has just ended its turn. */
export const world = (turns: Turns = {}, fields: Record<string, unknown> = {}, changes: World = {}, more: string[] = []): World => ({
  sessions: [liveSession('s', 't')],
  activity: { s: 'idle' },
  ...changes,
  turns: { workSerials: { s: 3 }, ...turns },
  rows: { a: [workflow('w'), task('t', { workflow_id: 'w', swimlane_id: EXECUTING, session_id: 's', ...fields }), ...more], ...changes.rows },
});
export const asks = (judge: JudgeAnswer[], fields: Record<string, unknown> = {}, changes: World = {}, more: string[] = []) => world({ judge }, fields, changes, more);
const shell = (id: string, command: string | null = null) => ({ id, command, since: 1000 });
const long = `npm run\n\t  test ${'é🚀 --flag '.repeat(20)}`;
export const visit = (at: string, column = EXECUTING) => row('task_moves', { id: `visit-${at}`, task_id: 't', from_swimlane_id: TO_DO, to_swimlane_id: column, origin: 'workflow', at });

const WHO: Array<[World, Call[]]> = [
  [world({}, {}, {}, ["DELETE FROM tasks"]), [['step']]],
  ...[{ workflow_id: null }, { archived_at: 't' }, { session_id: null }, { session_id: 'other' }, { swimlane_id: TESTING }].map((fields): [World, Call[]] => [world({}, fields), [['step']]]),
  ...['draft', 'paused', 'completed'].map((state): [World, Call[]] => [world({}, {}, {}, [`UPDATE workflows SET state = '${state}'`]), [['step'], ['applies', 'a', 't']]]),
  [world({}, {}, {}, ['DELETE FROM workflows']), [['step']]],
  [world(), [['step', { serial: 2 }], ['applies', 'a', 't']]],
  [world({}, {}, { activity: { s: 'thinking' } }), [['step'], ['set', { held: ['s'], judge: [DONE_ANSWER] }], ['step'], ['step', { acceptHeld: true }]]],
  [world({}, { workflow_project_id: 'b' }, { projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }), [['step'], ['applies', 'a', 't']]],
  [world({}, {}, { projects: [{ id: 'a', at: 'closed' }] }), [['step']]],
  [world({}, {}, { fails: ['read'] }), [['step']]],
  [world({}, {}, { during: { read: [['abort']] } }), [['step']]],
];

const NEEDS_OWNER = 'I compared both.\n\nNeeds owner: keep the old export, or drop it?';
const NO_CHANGES = 'I read it.\n\nNo changes needed: the route already returns 404.';
const LINES: Array<[World, Call[]]> = [
  [world(), [['step', { reply: NEEDS_OWNER }], ['step', { reply: 'Needs owner:' }], ['step', { reply: NEEDS_OWNER, release: 'step' }]]],
  [world({}, {}, { during: { read: [['set', { activity: { s: 'thinking' } }]] } }), [['step', { reply: NEEDS_OWNER }]]],
  [world({}, {}, { during: { read: [['set', { workSerials: { s: 4 } }]] } }), [['step', { reply: NEEDS_OWNER }]]],
  [world({}, {}, { during: { read: [['sql', 'a', "UPDATE workflows SET state = 'paused'"]] } }), [['step', { reply: NEEDS_OWNER }]]],
  [world({}, {}, { during: { read: [['sql', 'a', 'DROP TABLE automation_runs']] } }), [['step', { reply: NEEDS_OWNER }]]],
  [world(), [['step', { reply: NO_CHANGES }]]],
  ...[{ resolved_base_branch: 'release', base_branch: 'main' }, { resolved_base_branch: '', base_branch: 'develop' }, {}].map((fields): [World, Call[]] => (
    [world({ branches: { '/tree': { commitsNotOnBase: 0, uncommittedFiles: 0 } } }, { worktree_path: '/tree', ...fields }, { config: { baseBranch: 'trunk' } }), [['step', { reply: NO_CHANGES }]]])),
  [world({}, { worktree_path: '/tree' }, { unlisted: ['a'], config: { baseBranch: 'trunk' } }), [['step', { reply: NO_CHANGES }]]],
  ...([[null, 0], [1, 0], [2, 1], [0, 2]] as Array<[number | null, number]>).map(([commitsNotOnBase, uncommittedFiles]): [World, Call[]] => (
    [world({ branches: { '/tree': { commitsNotOnBase, uncommittedFiles } } }, { worktree_path: '/tree', base_branch: 'main' }), [['step', { reply: NO_CHANGES }]]])),
  [world({}, { worktree_path: '/tree', base_branch: 'main' }, { during: { branch: [['abort']] } }), [['step', { reply: NO_CHANGES }]]],
  [world({}, { worktree_path: '/tree', base_branch: 'main' }, { during: { branch: [['set', { workSerials: { s: 4 } }]] } }), [['step', { reply: NO_CHANGES }]]],
  [world({ heldShells: { s: ['sh-1'] } }), [['step', { reply: NO_CHANGES }]]],
  [world(), [['step', { release: 'step' }]]],
  [world(), [['step', { release: 'no-changes', reply: null }]]],
  [world({}, {}, { during: { read: [['set', { activity: { s: 'thinking' } }]] } }), [['step', { release: 'step' }]]],
  // A worktree with commits holds a move that is let go with no line that says so.
  [world({ branches: { '/tree': { commitsNotOnBase: 1, uncommittedFiles: 0 } } }, { worktree_path: '/tree', base_branch: 'main' }), [['step', { release: 'no-changes', reply: null }]]],
];

const MOVES: Array<[World, Call[]]> = [
  [asks([DONE_ANSWER]), [['step']]],
  [asks([{ answers: { 'workflow-step': { met: true, reason: null, callId: 'own' } }, callId: 'whole' }], {}, { unlisted: ['a'] }), [['step', { reply: null }]]],
  [asks([DONE_ANSWER], { swimlane_id: MERGE }), [['step', { column: MERGE }]]],
  [asks([DONE_ANSWER], { route_last_swimlane_id: EXECUTING }), [['step']]],
  [asks([DONE_ANSWER], { skipped_swimlane_ids: JSON.stringify([CODE_REVIEW]) }), [['step']]],
  [asks([DONE_ANSWER], { swimlane_id: DONE }), [['step', { column: DONE }]]],
  [world({ judge: [DONE_ANSWER], heldShells: { s: ['sh-1'] }, openWork: { s: work({ backgroundShells: [shell('sh-1', long)] }) } }), [['step'], ['held', 's'], ['held', 'other']]],
  [world({ judge: [DONE_ANSWER], heldShells: { s: ['sh-1', 'sh-2', 'gone', 'sh-4'] }, openWork: { s: work({ backgroundShells: [shell('sh-1', 'npm  test'), shell('sh-2'), shell('sh-1', 'the last of two')] }) } }), [['step']]],
  [world({ judge: [DONE_ANSWER], moveFails: 'The worktree is busy.' }), [['step']]],
  [world({ judge: [DONE_ANSWER], moveFails: 'The worktree is busy.' }, {}, { during: { move: [['sql', 'a', "UPDATE workflows SET state = 'paused'"]] } }), [['step']]],
  [world({ judge: [DONE_ANSWER], moveStays: true }), [['step']]],
  [asks([DONE_ANSWER], {}, { during: { judge: [['sql', 'a', `UPDATE tasks SET route_last_swimlane_id = '${EXECUTING}'`]] } }), [['step']]],
  [asks([DONE_ANSWER], {}, { during: { judge: [['abort']] } }), [['step']]],
  [asks([DONE_ANSWER], {}, { during: { judge: [['set', { workSerials: { s: 4 } }]] } }), [['step']]],
  [asks([DONE_ANSWER], {}, { during: { judge: [['set', { activity: { s: 'thinking' } }]] } }), [['step']]],
  [asks([DONE_ANSWER], {}, { during: { judge: [['sql', 'a', `UPDATE tasks SET swimlane_id = '${TESTING}'`]] } }), [['step']]],
  ...(['unavailable', 'failed', 'stopped'] as const).map((cause): [World, Call[]] => [asks([{ cause, reason: 'No agent.', callId: 'call-3' }, { cause, reason: 'No agent.' }]), [['step'], ['step']]]),
  [asks([{ cause: 'unavailable', reason: 'No agent.' }, { cause: 'unavailable', reason: 'No agent.' }]), [['step'], ['tick', 1000], ['sql', 'a', visit('2026-12-23T09:08:08.654Z')], ['step']]],
];

const back = (id: string, line: string, values: Record<string, unknown> = {}) => automation(id, EXECUTING, { final_line: line, config_json: '{"targetColumn":"Planning"}', ...values });
const on = (id: string, line: string, values: Record<string, unknown> = {}) => automation(id, EXECUTING, { final_line: line, ...values });
const EXITS: Array<[World, Call[]]> = [
  [asks([DONE_ANSWER, DONE_ANSWER], { wait_swimlane_ids: JSON.stringify([EXECUTING]) }), [['step'], ['step']]],
  [asks([DONE_ANSWER, NO_BLOCKERS], { wait_swimlane_ids: JSON.stringify([EXECUTING]) }), [['step', { reply: null }]]],
  [asks([DONE_ANSWER], {}, {}, [on('ready', 'Verdict: Ready'), back('blocked', 'Verdict: Blocked')]), [['step', { reply: 'All good.\n\nVerdict: Ready' }]]],
  [asks([DONE_ANSWER, NO_BLOCKERS], {}, {}, [on('ready', 'Verdict: Ready'), back('blocked', 'Verdict: Blocked')]), [['step', { reply: 'Verdict: Blocked' }]]],
  [asks([DONE_ANSWER, NO_BLOCKERS], {}, {}, [on('ready', 'Verdict: Ready')]), [['step', { reply: 'All good.' }]]],
  [asks([DONE_ANSWER], {}, {}, [back('blocked', 'Verdict: Blocked')]), [['step', { reply: 'All good.' }]]],
  [asks([DONE_ANSWER], {}, { during: { judge: [['sql', 'a', on('ready', 'Verdict: Ready'), "UPDATE column_automations SET final_line = 'I am done.'"]] } }), [['step']]],
];
const held = (values: Record<string, unknown> = {}, rows?: Options['rows'], judge = [DONE_ANSWER, NO_BLOCKERS], more: string[] = []): [World, Call[]] =>
  [asks(judge, { priority: 1, labels: '["ui"]' }, {}, [on('ready', 'I am done.', { condition: 'Is it safe?', ...values }), ...more]), [['step', { rows }]]];
const ran = (at: string) => row('automation_runs', { id: `ran-${at}`, automation_id: 'ready', automation_name: 'Ready', type: 'move_to_column', task_id: 't', swimlane_id: EXECUTING, trigger: 'turn_end', status: 'succeeded', started_at: at });
EXITS.push(
  held(), held({ condition: '  ' }), held({}, { ready: { met: true, reason: null } }), held({}, { ready: { met: false, reason: ' Not yet. ' } }), held({}, { ready: { met: false, reason: null } }), held({}, { other: { met: true, reason: null } }),
  held({ filter_json: '{"labels":["ui"]}' }), held({ filter_json: '{"labels":["api"]}' }), held({ max_runs: 1 }), held({ max_runs: 1 }, undefined, [DONE_ANSWER], [ran('2026-12-22T00:00:00.000Z')]),
  held({}, undefined, [DONE_ANSWER, NO_BLOCKERS], [ran('2026-12-22T00:00:00.000Z'), visit('2026-12-23T00:00:00.000Z')]), held({}, undefined, [DONE_ANSWER], [ran('2026-12-23T01:00:00.000Z'), visit('2026-12-23T00:00:00.000Z')]),
);

const LATER: Array<[World, Call[]]> = [
  [asks([NOT_DONE, NO_BLOCKERS]), [['step']]],
  [asks([{ answers: {} }, answers({ 'workflow-step-blocker:resource': true, 'workflow-step-blocker:main-fails-too': true })]), [['step']]],
  [asks([{ answers: { 'workflow-step': { met: false, reason: null } }, callId: 'call-1' }, answers({ 'workflow-step-blocker:main-fails-too': true })], { base_branch: 'develop' }), [['step']]],
  [asks([NOT_DONE, answers({ 'workflow-step-blocker:resource': true })], { base_branch: 'develop', resolved_base_branch: 'release' }), [['step']]],
  [asks([NOT_DONE, NOT_DONE, NOT_DONE]), [['step', { reply: null }], ['step', { reply: '' }], ['step', { reply: ' \n\ufeff' }]]],
  ...[work({ backgroundShells: [shell('sh-1', long), shell('sh-2')] }), work({ backgroundShells: [shell('sh-1')], backgroundSubagents: [{ id: 'g', type: null, since: 5 }] }), work({ backgroundSubagents: [{ id: 'g', type: 'reviewer', since: 5 }] }), work({ backgroundSubagents: [{ id: 'g', type: null, since: 5 }] })]
    .map((open): [World, Call[]] => [world({ judge: [NOT_DONE], openWork: { s: open } }), [['step', { reply: 'Waiting for the tests.\n\n**Still running.**\n' }]]]),
  [world({ judge: [NOT_DONE], openWork: { s: work({ backgroundShells: [shell('sh-1', 'npm test')] }) } }), [['step', { reply: null }]]],
  ...(['unavailable', 'failed', 'stopped'] as const).map((cause): [World, Call[]] => [asks([NOT_DONE, { cause, reason: 'No agent.' }]), [['step']]]),
  // What changes while the judge says why.
  ...([['abort'], ['set', { workSerials: { s: 4 } }], ['set', { activity: { s: 'thinking' } }], ['sql', 'a', `UPDATE tasks SET swimlane_id = '${TESTING}'`]] as Call[])
    .map((change): [World, Call[]] => [asks([NOT_DONE, NO_BLOCKERS], { labels: '["ui"]' }, { during: { 'judge-again': [change] } }), [['step']]]),
];

export default {
  'step-who': scenarios(methods, WHO),
  'step-lines': scenarios(methods, LINES),
  'step-moves': scenarios(methods, MOVES),
  'step-exits': scenarios(methods, EXITS),
  'step-later': scenarios(methods, LATER),
};
