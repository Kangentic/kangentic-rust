// The runs of automations, and what the workflow engine did for a task.
import type Database from 'better-sqlite3';
import { AUTOMATION_RUN_RETENTION, AutomationRunRepository, WORKFLOW_RUNS_KEPT_AFTER_DONE_MS, workflowKeepsRuns } from '../../../../../../src/main/db/repositories/automation-run-repository';
import { type Call, DONE, EXECUTING, PLANNING, TO_DO, projectCalls, row, session, task, withMethods } from './harness';

const runs = (db: Database.Database) => withMethods(new AutomationRunRepository(db), {
  recordWorkflowRecoveryStart: (repository, input) => {
    const { at, ...start } = input as { taskId: string; swimlaneId: string; workflowId: string; at?: string };
    return repository.recordWorkflowRecoveryStart({ ...start, ...(at ? { at: new Date(at) } : {}) });
  },
  listedByDefault: (repository) => [repository.listForTask('a').length, repository.listForAutomation('auto').length],
  workflowIdsKeepingRuns: (repository, now, elsewhere) => repository.workflowIdsKeepingRuns(now as number, (home, workflow) => (elsewhere as string[]).includes(`${home}/${workflow}`)),
});

const automation = { id: 'auto', name: 'Auto é🚀', type: 'send_message', swimlane_id: PLANNING, trigger: 'enter' };
const start = (runId: string, values: object = {}) => ({ id: runId, automation, taskId: 'a', ...values });
const step = { taskId: 'a', swimlaneId: PLANNING, workflowId: 'flow' };
const run = (runId: string, startedAt: string, values: object = {}) => row('automation_runs', {
  id: runId, automation_id: 'auto', automation_name: 'Auto', type: 'send_message', task_id: 'a', swimlane_id: PLANNING, trigger: 'enter', status: 'succeeded', started_at: startedAt, ...values,
});
const move = (moveId: string, at: string, origin: string, values: object = {}) => row('task_moves', { id: moveId, task_id: 'a', from_swimlane_id: TO_DO, to_swimlane_id: PLANNING, origin, at, ...values });
const call = (callId: string, values: object = {}) => row('background_calls', { id: callId, job: 'condition_check', agent: 'claude', duration_ms: 12, outcome: 'succeeded', started_at: 't', ...values });
const workflow = (workflowId: string, state: string, values: object = {}) => row('workflows', { id: workflowId, title: workflowId, state, created_at: 't', ...values });
const tasks: Call = ['sql', task('a', { swimlane_id: PLANNING }), task('b', { swimlane_id: PLANNING })];
const at = (hour: number) => `2026-12-23T${String(hour).padStart(2, '0')}:00:00.000Z`;
const HERE = ['a', PLANNING];

export default {
  'automation-runs': projectCalls(runs, [
    [
      tasks, ['sql', call('c-1', { model: 'haiku', requested_model: 'x', effort: 'low', input_tokens: 1, cache_creation_input_tokens: 2, cache_read_input_tokens: 3, output_tokens: 4, cost_usd: 0.5 }), call('c-2', { requested_model: 'asked', outcome: 'later' }), call('c-3', { outcome: 'timed_out' })],
      ['listForTask', 'a'], ['start', start('r-1')], ['at', at(10)], ['start', start('r-2', { condition: { met: true, reason: 'Yes', callId: 'c-1' }, finalLine: { met: false, reason: 'Not there' }, backgroundCallId: 'c-2' })],
      ['at', at(11)], ['start', start('r-3', { condition: { met: false, reason: null }, finalLine: { met: true, reason: '' }, backgroundCallId: 'c-2' })], ['start', start('r-1')], ['start', start('r-9', { taskId: 'gone' })],
      ['at', at(12)], ['finish', 'r-1', 'succeeded', null], ['finish', 'r-2', 'failed', 'Why é🚀', 3], ['finish', 'gone', 'failed', 'x'], ['updateDetail', 'r-1', 'Sent'],
      ['reviseOutcome', 'r-1', 'failed', 'It was not'], ['reviseOutcome', 'r-1', 'interrupted', 'x'], ['reviseOutcome', 'r-3', 'failed', 'x'], ['reviseOutcome', 'gone', 'failed', 'x'],
      ['recordSkipped', start('r-4', { condition: { met: true, reason: null, callId: 'c-3' } }), 'The filter'], ['at', at(13)], ['recordDeliveredByCaller', start('r-5', { backgroundCallId: 'gone' }), 'Sent'],
      ['sql', run('r-6', at(14), { trigger: 'later' }), run('r-7', at(15), { type: 'later', status: 'later', trigger: 'exit', background_call_id: 'c-1' }), run('r-8', at(16), { background_call_id: '', condition_met: 2, final_line_met: 2 })],
      ['listForTask', 'a'], ['listForTask', 'a', 2], ['listForAutomation', 'auto'], ['listForAutomation', 'auto', 1], ['listForAutomation', 'gone'],
      ['markStaleRunsInterrupted', at(11)], ['markStaleRunsInterrupted', at(12)],
    ],
    // A workflow's step, and its recovery.
    [
      tasks, ['latestWorkflowWaitingAt', ...HERE, null], ['latestWorkflowRecoveryBoundaryAt', ...HERE, null], ['workflowRecoverySince', ...HERE, null], ['isWaitingOnUser', ...HERE, null], ['listStalledTasks'], ['isStalled', 'a'],
      ['at', at(1)], ['recordWorkflowStep', { ...step, met: null, reason: null, detail: 'Nothing judged it' }], ['recordWorkflowStep', { ...step, met: null, reason: null, detail: 'Skipped', unjudgedStatus: 'skipped', backgroundCallId: 'c' }],
      ['hasWorkflowStepSince', ...HERE, at(1)], ['at', at(2)], ['recordWorkflowStep', { ...step, met: true, reason: 'Done', detail: 'd', backgroundCallId: 'c' }], ['recordWorkflowStep', { ...step, taskId: 'b', met: false, reason: 'Not yet', detail: 'd' }],
      ['hasWorkflowStepSince', ...HERE, at(2)], ['hasWorkflowStepSince', ...HERE, at(3)], ['hasWorkflowStepSince', 'a', TO_DO, at(1)], ['hasWorkflowStepDetailSince', ...HERE, null, 'Skipped'], ['hasWorkflowStepDetailSince', ...HERE, at(2), 'Skipped'], ['hasWorkflowStepDetailSince', ...HERE, null, 'x'],
      ['at', at(3)], ['recordWorkflowWaiting', { ...step, reason: 'A question é🚀' }], ['isWaitingOnUser', ...HERE, null], ['isWaitingOnUser', ...HERE, at(4)], ['at', at(4)], ['recordWorkflowStep', { ...step, met: null, reason: null, detail: 'x' }], ['isWaitingOnUser', ...HERE, null],
      ['recordWorkflowStep', { ...step, met: false, reason: null, detail: 'x' }], ['isWaitingOnUser', ...HERE, null], ['at', at(5)], ['recordWorkflowRecovery', { ...step, status: 'succeeded', detail: 'Nudged' }], ['at', at(6)], ['recordWorkflowRecovery', { ...step, status: 'failed', detail: 'No' }],
      ['recordWorkflowInterrupt', { ...step, detail: 'Stopped it' }], ['recordWorkflowRecoveryStart', step], ['recordWorkflowRecoveryStart', { ...step, at: at(2), detail: 'Because' }],
      ['latestWorkflowRecoveryBoundaryAt', ...HERE, null], ['latestWorkflowRecoveryBoundaryAt', ...HERE, at(7)], ['latestWorkflowWaitingAt', ...HERE, at(3)], ['workflowRecoverySince', ...HERE, null], ['workflowRecoverySince', ...HERE, at(6)],
      ['at', at(7)], ['recordWorkflowStall', { ...step, reason: 'It is stuck', countedNudges: 2 }], ['workflowRecoverySince', ...HERE, null], ['workflowRecoverySince', ...HERE, at(7)], ['listStalledTasks'], ['isStalled', 'a'], ['isStalled', 'b'],
      ['at', at(8)], ['recordWorkflowRecovery', { ...step, status: 'failed', detail: 'No' }], ['isStalled', 'a'], ['workflowRecoverySince', ...HERE, null], ['recordWorkflowRecovery', { ...step, status: 'succeeded', detail: 'Yes' }], ['isStalled', 'a'], ['listStalledTasks'],
    ],
    // A recovery at the moment of the stall is from before it.
    [
      tasks, ['recordWorkflowStall', { ...step, reason: 'It is stuck', countedNudges: 2 }], ['recordWorkflowRecovery', { ...step, status: 'succeeded', detail: 'Nudged' }], ['workflowRecoverySince', ...HERE, null],
      ['at', '2026-12-23T09:08:07.655Z'], ['recordWorkflowRecovery', { ...step, status: 'succeeded', detail: 'Nudged' }], ['workflowRecoverySince', ...HERE, null],
    ],
    [tasks, ['sql', ...Array.from({ length: 51 }, (_, index) => run(`r-${index}`, at(1)))], ['listedByDefault']],
    // When a task is stalled no longer.
    [
      tasks, ['sql', run('r-1', at(2), { type: 'workflow_stalled', trigger: 'turn_end' }), run('r-2', at(1), { type: 'workflow_stalled', condition_reason: 'Old' }), run('r-3', at(2), { task_id: 'b', type: 'workflow_stalled', condition_reason: 'Why' })], ['listStalledTasks'],
      ['sql', move('m-1', at(2), 'agent')], ['isStalled', 'a'], ['sql', move('m-2', at(3), 'agent')], ['isStalled', 'a'], ['listStalledTasks'], ['sql', run('r-4', at(3), { task_id: 'b', type: 'workflow_step' })], ['isStalled', 'b'],
      ['sql', "UPDATE automation_runs SET condition_met = 0 WHERE id = 'r-4'"], ['isStalled', 'b'], ['sql', "DELETE FROM automation_runs WHERE id = 'r-4'", "UPDATE tasks SET archived_at = 'x' WHERE id = 'b'"], ['isStalled', 'b'],
      ['sql', "UPDATE tasks SET archived_at = NULL, swimlane_id = (SELECT id FROM swimlanes WHERE role = 'todo') WHERE id = 'b'"], ['isStalled', 'b'],
    ],
    // A stop in a column.
    [
      tasks, ['columnStop', ...HERE, null], ['recordColumnStop', { taskId: 'a', swimlaneId: PLANNING, cause: 'spent-row', reason: 'Its runs are spent' }], ['columnStop', ...HERE, null], ['at', at(10)],
      ['recordColumnStop', { taskId: 'a', swimlaneId: PLANNING, cause: 'reply', reason: 'It asked', backgroundCallId: 'c' }], ['columnStop', ...HERE, null], ['columnStop', ...HERE, at(11)], ['columnStop', 'a', EXECUTING, null],
      ['recordColumnStopCleared', { taskId: 'a', swimlaneId: PLANNING, reason: 'It went on', backgroundCallId: 'c' }], ['columnStop', ...HERE, null], ['recordColumnStopCleared', { taskId: 'a', swimlaneId: PLANNING, reason: 'Again' }],
      ['sql', run('r-1', at(12), { type: 'column_stopped', automation_id: 'later' })], ['columnStop', ...HERE, null],
    ],
    // Which runs count.
    [
      tasks, ['sql', run('r-1', at(1)), run('r-2', at(2), { status: 'running' }), run('r-3', at(3), { status: 'failed' }), run('r-4', at(4), { status: 'interrupted' }), run('r-5', at(5), { status: 'skipped', detail: 'Why' }), run('r-6', at(6), { task_id: 'b', status: 'skipped', trigger: 'exit' })],
      ['hasRunSince', 'auto', 'a', null], ['hasRunSince', 'auto', 'a', at(4)], ['hasRunSince', 'auto', 'a', at(5)], ['hasRunSince', 'auto', 'b', null], ['hasEnterRunSince', ...HERE, null], ['hasEnterRunSince', ...HERE, at(5)], ['hasEnterRunSince', ...HERE, at(6)], ['hasEnterRunSince', 'b', PLANNING, null],
      ['hasSkipSince', 'auto', 'a', null, 'Why'], ['hasSkipSince', 'auto', 'a', at(6), 'Why'], ['hasSkipSince', 'auto', 'a', null, 'x'], ['countRuns', 'auto', 'a'], ['countRuns', 'auto', 'b'], ['countRuns', 'gone', 'a'],
      ...['agent', 'auto-move', 'workflow', 'automation', 'rollback', 'unarchive', 'create'].map((origin, index): Call => ['sql', move(`m-${index}`, at(2), origin)]), ['countRuns', 'auto', 'a'],
      ['sql', move('n-1', at(2), 'renderer', { from_swimlane_id: PLANNING })], ['countRuns', 'auto', 'a'], ['sql', move('n-2', at(2), 'agent', { owner_requested: 1 })], ['countRuns', 'auto', 'a'],
      ['sql', move('n-3', at(3), 'renderer')], ['countRuns', 'auto', 'a'], ['sql', move('n-4', at(4), 'mobile')], ['countRuns', 'auto', 'a'], ['sql', move('n-5', at(5), 'rollback', { from_swimlane_id: DONE })], ['countRuns', 'auto', 'a'],
      ['sql', move('n-6', at(5), 'unarchive', { from_swimlane_id: DONE })], ['countRuns', 'auto', 'a'],
    ],
    // What is kept when old runs go.
    [
      ['sql', task('a', { swimlane_id: PLANNING }), task('b', { swimlane_id: PLANNING, workflow_id: 'flow' }), task('c', { swimlane_id: PLANNING, workflow_id: 'kept' }), task('d', { swimlane_id: TO_DO }), task('e', { swimlane_id: PLANNING, archived_at: 'x' }), task('f', { swimlane_id: PLANNING }), session('s-1', 'f'),
        row('column_automations', { id: 'counted', swimlane_id: PLANNING, name: 'Counted', type: 'send_message', position: 0, config_json: '{}', max_runs: 1, created_at: 't', updated_at: 't' }),
        ...['a', 'b', 'c', 'd', 'e', 'f'].flatMap((taskId) => [
          run(`${taskId}-enter-1`, at(1), { task_id: taskId, swimlane_id: taskId === 'd' ? TO_DO : PLANNING }), run(`${taskId}-enter-2`, at(1), { task_id: taskId, swimlane_id: taskId === 'd' ? TO_DO : PLANNING }), run(`${taskId}-counted`, at(1), { task_id: taskId, automation_id: 'counted', trigger: 'exit' }),
          run(`${taskId}-skipped`, at(1), { task_id: taskId, automation_id: 'counted', status: 'skipped', trigger: 'exit' }), run(`${taskId}-step`, at(1), { task_id: taskId, type: 'workflow_step', trigger: 'turn_end' }), run(`${taskId}-interrupt`, at(1), { task_id: taskId, type: 'workflow_interrupt', trigger: 'turn_end', swimlane_id: EXECUTING }),
          run(`${taskId}-stop`, at(1), { task_id: taskId, type: 'column_stopped', trigger: 'turn_end', status: 'skipped' }), run(`${taskId}-cleared`, at(1), { task_id: taskId, type: 'column_stop_cleared', trigger: 'turn_end', status: 'skipped', swimlane_id: EXECUTING }),
        ]), run('new-1', at(5), { trigger: 'exit' }), run('new-2', at(6), { trigger: 'exit' })],
      ['pruneTo'], ['pruneTo', 1, ['kept', 'gone']], ['pruneTo', 0],
    ],
    // The workflows that still need their runs.
    [
      ['workflowIdsKeepingRuns', 0, []],
      ['sql', workflow('running', 'running'), workflow('done', 'done', { finished_at: '2026-12-22T00:00:00.000Z' }), workflow('fresh', 'done', { finished_at: '2026-12-22T00:00:00.001Z' }), workflow('no-time', 'done'),
        ...['running', 'done', 'fresh', 'no-time'].map((name) => task(`t-${name}`, { workflow_id: name, workflow_project_id: 'home' })), task('u-1', { workflow_id: 'far', workflow_project_id: 'home' }), task('u-2', { workflow_id: 'far', workflow_project_id: 'other' }), task('u-3', { workflow_id: 'lost' })],
      ['workflowIdsKeepingRuns', Date.parse('2026-12-23T00:00:00.000Z'), []], ['workflowIdsKeepingRuns', Date.parse('2026-12-23T00:00:00.000Z'), ['other/far', 'home/done']],
    ],
  ]),
  'workflow-keeps-runs': {
    call: workflowKeepsRuns,
    inputs: [['running', null, 0], ['later', '2026-12-01', 1e15], ['done', null, 1e15], ['done', '', 1e15], ['done', 'some time', 1e15], ['done', '1970-01-01T00:00:00.000Z', WORKFLOW_RUNS_KEPT_AFTER_DONE_MS], ['done', '1970-01-01T00:00:00.000Z', WORKFLOW_RUNS_KEPT_AFTER_DONE_MS - 1]],
  },
  'automation-run-limits': { call: () => [AUTOMATION_RUN_RETENTION, WORKFLOW_RUNS_KEPT_AFTER_DONE_MS], inputs: [[]] },
};
