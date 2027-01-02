// A workflow in words.
import * as format from '../../../../../src/main/workflows/workflow-format';
import type { WorkflowTaskView, WorkflowView } from '../../../../../src/main/workflows/workflow-service';
import type { Workflow, WorkflowState } from '../../../../../src/shared/types';

const settings = { base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null };
const allSettings = { base_branch: 'main', use_worktree: 1, run_mode: 'agent_override', profile_id: 'p', agent_override: 'codex', model_override: 'opus', effort_override: 'high', permission_mode: 'plan' };
const approval = (values: object = {}) => ({ set: null, value: 'manual', columnValue: 'manual', canApprove: true, column: { name: 'Planning', boardName: 'home' }, agentName: 'Claude Code', waitingAgentName: null, passed: false, ...values });

const task = (key: string, values: object = {}) => ({
  key, taskId: null, displayId: null, projectId: 'home', boardName: null, otherProject: null, title: `Task ${key}`, column: 'To Do', place: 'todo', route: ['Planning', 'Executing', 'Testing'], wait: [], boardWait: [], planWait: [], waitsFor: [], runSettings: settings, profileName: null, stalled: null, planApproval: null, ownPlanApproval: null, ...values,
}) as unknown as WorkflowTaskView;

const workflow = (values: object = {}) => ({
  id: 'w-1', title: 'Budgets é🚀', brief: null, source_task_id: null, state: 'running', draft: null, color_slot: 1, revision: 3, created_at: 't', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null, ...values,
}) as unknown as Workflow;

const gate = (column: string, purpose: string) => ({ column, purpose });
const taskLists: WorkflowTaskView[][] = [
  [],
  [task('#12', { taskId: 'a', displayId: 12 }), task('#3', { taskId: 'b', displayId: 3, otherProject: 'mobile', place: 'done', column: 'Done', waitsFor: ['#12', '#4 on "x"'], route: [] }), task('#9', { taskId: 'c', displayId: 9, stalled: 'it stopped.', wait: ['Testing'], boardWait: ['Executing'], planWait: ['Planning'] })],
  [task('api', { runSettings: allSettings, otherProject: 'mobile', taskId: 'a', profileName: 'Fast', ownPlanApproval: 'manual', wait: ['Testing', 'Executing'], planApproval: approval() }), task('ui', { runSettings: { ...settings, use_worktree: 0, base_branch: '' }, otherProject: '', planApproval: approval({ value: 'automatic', set: 'automatic' }) }), task('x', { planApproval: approval({ value: 'automatic', canApprove: false, waitingAgentName: 'Example Agent' }) })],
  [task('one', { displayId: 1, planApproval: approval({ passed: true }), boardWait: ['Planning'], planWait: ['Planning'], wait: ['Planning'] })],
  [task('one', { displayId: 1, planApproval: approval({ value: 'automatic' }) })],
  // On a named board of this project, and of another one.
  [task('one', { displayId: 1, taskId: 'a', boardName: 'Bugfix' }), task('two', { displayId: 2, boardName: 'Bugfix', otherProject: 'mobile' }), task('three', { boardName: 'Bugfix', otherProject: 'mobile', planApproval: approval() })],
  [task('a', { displayId: 1, defaultRouteGates: [gate('Testing', 'A person tests it'), gate('Merge', 'Ready?')] }), task('b', { displayId: 2, defaultRouteGates: [gate('Testing', 'A person tests it')], wait: ['Executing'] }), task('c', { displayId: 3, otherProject: 'mobile', defaultRouteGates: [gate('Testing', 'A person tests it')] }), task('d', { defaultRouteGates: [gate('Testing', 'Other!\n')] })],
];
const reopened = (...ids: string[]) => ids.map((taskId) => ({ taskId, reopenedAt: 't' }));
const views: Array<[object, string[]]> = [
  [{}, []], [{ state: 'draft', brief: 'Do it.\nWell.' }, []], [{ state: 'paused', reopened_tasks: reopened('a') }, ['mobile']], [{ state: 'paused', reopened_tasks: reopened('a', 'c', 'b', 'gone') }, ['mobile', 'api']], [{ state: 'done', brief: '' }, []], [{ state: 'later' }, []],
];

export default {
  'format-workflow': {
    call: (view: WorkflowView, shown: WorkflowState | null) => [format.formatWorkflow(view, shown ?? undefined), format.describeState(view.workflow, shown ?? undefined), format.describePlanApprovalForReply(view)],
    inputs: taskLists.flatMap((tasks) => views.flatMap(([values, hiddenBoards]) => (Object.keys(values).length === 0 ? [null, 'running', 'paused'] : [null]).map((shown) => [{ workflow: workflow(values), homeProjectId: 'home', tasks, hiddenBoards }, shown]))),
  },
  'format-waits': {
    call: (tasks: WorkflowTaskView[], isDraft: boolean, listed: string[]) => [format.describeWaitsForReply(tasks, isDraft, listed), format.describeRoutesForReply(tasks, isDraft, listed)],
    inputs: taskLists.flatMap((tasks) => [true, false].flatMap((isDraft) => [[], ['Code Review', 'Testing', 'Code Review']].map((listed) => [tasks, isDraft, listed]))),
  },
  'format-lists': { call: format.listOf, inputs: [[[]], [['#1']], [['#1', '#2']], [['#1', '#2', '#3']], [['']]] },
  'board-task-label': { call: format.boardTaskLabel, inputs: [[null, 12], ['mobile é', 3], ['', 3]] },
};
