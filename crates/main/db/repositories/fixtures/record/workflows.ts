// Workflows, and the plans they start from.
import type Database from 'better-sqlite3';
import { SUPERSEDED_MOVE_REASON_PREFIX, UNTITLED_WORKFLOW, WORKFLOW_COLOR_SLOTS, WorkflowRepository, parseDraft } from '../../../../../../src/main/db/repositories/workflow-repository';
import { DONE, EXECUTING, TO_DO, id, noteReports, projectCalls, row, task } from './harness';

const workflows = (db: Database.Database, asked: unknown[]) => { noteReports(asked); return new WorkflowRepository(db); };

const planned = (key: string, values: object = {}) => ({
  key, title: `Task ${key} é🚀`, description: 'D', project_id: null, existing_task_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: [], priority: 0, canvas_x: null, canvas_y: null,
  plan_approval: null, base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null, ...values,
});
const draft = { tasks: [planned('one', { labels: ['a'], priority: 2, canvas_x: 1.5, canvas_y: -3, plan_approval: 'automatic' }), planned('two', { run_mode: 'agent_override', agent_override: 'codex', use_worktree: 1 })], links: [{ blocker: 'one', blocked: 'two' }] };
const empty = { tasks: [], links: [] };
const workflow = (workflowId: string, values: object = {}) => row('workflows', { id: workflowId, title: workflowId, created_at: 't', ...values });
const move = (moveId: string, taskId: string, at: string, values: object = {}) => row('task_moves', { id: moveId, task_id: taskId, from_swimlane_id: TO_DO, to_swimlane_id: DONE, origin: 'workflow', reason: 'Superseded by One', at, ...values });
const reopened = [{ taskId: 'a', reopenedAt: 't-1' }, { taskId: 'b', reopenedAt: 't-2' }];

/** A title cut in the middle of an emoji. */
const CUT_PLAN = JSON.stringify({ tasks: [{ key: 'a', title: 'cut \ud83d' }], links: [] });
const storedPlans = [
  null, '', 'broken', 'null', '5', '[]', '{}', '{"tasks":{},"links":5}', JSON.stringify(draft), CUT_PLAN,
  JSON.stringify({ tasks: [null, 1, 'x', [], {}, { key: 'a' }, { title: 'a' }, { key: 5, title: 'a' }, { key: 'a', title: 'Least' }, {
    key: 'b', title: 'Wrong', description: 5, project_id: '', existing_task_id: 5, route_start_swimlane_id: 'x', route_last_swimlane_id: '', skipped_swimlane_ids: ['a', 5, null], wait_swimlane_ids: 'a', labels: ['a', []], priority: '2', canvas_x: '1', canvas_y: 0,
    plan_approval: 'later', base_branch: '', use_worktree: true, run_mode: 'later', profile_id: 5, agent_override: '', model_override: 'opus', effort_override: null, permission_mode: 'later', more: 1,
  }, { key: '', title: '', project_id: 'p', existing_task_id: 't', plan_approval: 'manual', permission_mode: 'plan', base_branch: 'main', use_worktree: 0, run_mode: 'agent_override' }],
  links: [null, {}, { blocker: 'a' }, { blocker: 'a', blocked: 5 }, { blocker: 'a', blocked: 'b', more: 1 }] }),
];

export default {
  workflows: projectCalls(workflows, [
    [
      ['listAll'], ['listOpen'], ['hasActive'], ['getById', 'gone'], ['create', {}], ['create', { title: '  Named é🚀 ', brief: 'Brief', sourceTaskId: 'a' }], ['at', '2026-12-24T00:00:00.000Z'], ['create', { title: ' ', brief: null, sourceTaskId: null }],
      ['saveDraft', id(8), draft], ['saveDraft', id(8), empty, { title: ' New ', expectedRevision: 2 }], ['saveDraft', id(8), draft, { title: ' ', expectedRevision: 2 }], ['saveDraft', id(8), draft, { title: null, expectedRevision: null }], ['saveDraft', 'gone', draft],
      ['writeDraftLayout', id(8), empty], ['writeDraftLayout', 'gone', empty], ['writeAdoptedDraft', id(8), draft], ['writeAdoptedDraft', 'gone', draft],
      ['rename', id(8), '  Renamed '], ['rename', id(8), ' '], ['rename', 'gone', 'x'], ['hasActive'], ['markStarted', id(8)], ['getById', id(8)], ['hasActive'], ['saveDraft', id(8), draft], ['writeDraftLayout', id(8), draft], ['writeAdoptedDraft', id(8), draft],
      ['setReopenedTasks', id(8), reopened], ['setState', id(8), 'paused', reopened], ['getById', id(8)], ['hasActive'], ['setReopenedTasks', id(8), [reopened[0]]], ['setReopenedTasks', id(8), []], ['setReopenedTasks', id(8), reopened], ['setReopenedTasks', id(8), null],
      ['setState', id(8), 'paused', []], ['setState', id(8), 'running', reopened], ['setState', id(8), 'done'], ['setState', id(8), 'paused'], ['setState', id(8), 'done'], ['setState', 'gone', 'done'], ['listAll'], ['listOpen'], ['bumpRevision', id(8)], ['bumpRevision', 'gone'],
      ['setAgentConversation', id(8), { agentName: 'claude', agentSessionId: 'talk', cwd: '/repo', cliTarget: '{"kind":"wsl"}' }], ['getById', id(8)], ['forgetAgentSessionId', id(8)], ['setAgentConversation', id(8), { agentName: 'codex', agentSessionId: null, cwd: '/repo' }], ['setAgentConversation', id(8), null],
      ['getAgentGrid', id(8)], ['getAgentGrid', 'gone'], ['setAgentGrid', id(8), { cols: 120, rows: 40 }], ['getAgentGrid', id(8)], ['addAgentReadProject', id(8), 'p-1'], ['addAgentReadProject', id(8), 'p-1'], ['addAgentReadProject', id(8), 'p-2'], ['addAgentReadProject', 'gone', 'p-1'],
      ['delete', id(8)], ['delete', 'gone'],
    ],
    // A plan that cannot be read, and what a later version stored.
    [
      ['sql', workflow('broken', { draft_json: 'broken' }), workflow('later', { state: 'later', plan_approval: 'later', agent_read_project_ids: '["a",5]', reopened_tasks: JSON.stringify(reopened) }), workflow('blank', { draft_json: '', plan_approval: 'manual', agent_read_project_ids: 'broken' }), workflow('cut', { draft_json: CUT_PLAN }),
        ...['broken', '{}', '[]', '[null,1,{"taskId":"a"},{"taskId":"a","reopenedAt":5}]', '[{"reopenedAt":"t","taskId":"a","more":1}]', '[["a","t"]]'].map((text, index) => workflow(`paused-${index}`, { state: 'paused', reopened_tasks: text }))],
      ['getById', 'broken'], ['saveDraft', 'broken', draft], ['writeDraftLayout', 'broken', draft], ['writeAdoptedDraft', 'broken', draft], ['getById', 'later'], ['getById', 'blank'], ['saveDraft', 'blank', empty], ['getById', 'cut'], ['saveDraft', 'cut', empty], ['clearLegacyPlanApproval', 'blank'], ['listAll'],
      ['sql', "UPDATE workflows SET agent_pty_cols = 5 WHERE id = 'blank'"], ['getAgentGrid', 'blank'],
    ],
    // The colors.
    [['sql', ...[1, 2, 4].map((slot) => workflow(`w-${slot}`, { color_slot: slot })), workflow('w-3', { color_slot: 3, state: 'done' })], ['create', {}], ['create', {}], ['create', {}], ['create', {}]],
    [
      ['sql', ...[3, 5, 1, 2, 6, 4].map((slot, index) => workflow(`w-${slot}`, { color_slot: slot, created_at: `2026-12-0${index + 1}` })), workflow('w-7', { color_slot: 3, created_at: '2026-12-09' }), workflow('w-8', { color_slot: 9, created_at: '2020' })],
      ['create', {}], ['create', {}],
    ],
    // What took the place of a task.
    [
      ['sql', ...['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'].map((taskId) => task(taskId)),
        workflow('one', { source_task_id: 'a', state: 'running', started_at: '2', color_slot: 4 }), workflow('two', { source_task_id: 'a', state: 'done', started_at: '3', color_slot: 5 }), move('m-1', 'a', '3'), move('m-2', 'a', '4', { to_swimlane_id: EXECUTING, origin: 'renderer' }),
        workflow('three', { source_task_id: 'b', state: 'running', started_at: '2' }), move('m-3', 'b', '3'), move('m-4', 'b', '3', { origin: 'renderer' }), workflow('four', { source_task_id: 'c', state: 'running', started_at: '4' }), move('m-5', 'c', '3'),
        workflow('five', { source_task_id: 'd', state: 'draft', started_at: '2' }), move('m-6', 'd', '3'), workflow('six', { source_task_id: 'e', state: 'running' }), move('m-7', 'e', '3'), workflow('seven', { source_task_id: 'f', state: 'running', started_at: '2' }), move('m-8', 'f', '3', { reason: 'superseded by One' }),
        workflow('eight', { source_task_id: 'g', state: 'paused', started_at: '1' }), move('m-9', 'g', '1'), workflow('nine', { source_task_id: 'h', state: 'running', started_at: '1' }), move('m-10', 'h', '1', { reason: null })],
      ['listSupersessions'],
    ],
  ]),
  'parse-draft': {
    call: (raw: string | null) => {
      const reported: unknown[] = [];
      noteReports(reported);
      return [parseDraft(raw), reported];
    },
    inputs: storedPlans.map((text) => [text]),
  },
  'workflow-names': { call: () => [WORKFLOW_COLOR_SLOTS, UNTITLED_WORKFLOW, SUPERSEDED_MOVE_REASON_PREFIX], inputs: [[]] },
};
