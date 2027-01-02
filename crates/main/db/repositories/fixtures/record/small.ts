// The repositories with one table each.
import { ActionRepository } from '../../../../../../src/main/db/repositories/action-repository';
import { BackgroundCallRepository } from '../../../../../../src/main/db/repositories/background-call-repository';
import { DesignAgentUsageRepository } from '../../../../../../src/main/db/repositories/design-agent-usage-repository';
import { DesignGuideDeliveryRepository, GUIDE_DELIVERY_KEPT_MS, designGuideKey } from '../../../../../../src/main/db/repositories/design-guide-delivery-repository';
import { HandoffRepository } from '../../../../../../src/main/db/repositories/handoff-repository';
import { RemoteCommandTerminalRepository } from '../../../../../../src/main/db/repositories/remote-command-terminal-repository';
import { TaskLinkRepository } from '../../../../../../src/main/db/repositories/task-link-repository';
import { DONE, EXECUTING, PLANNING, TO_DO, projectCalls, row, session, task } from './harness';

const action = (id: string, type: string) => row('actions', { id, name: id, type, created_at: 't' });
const transition = (id: string, from: string, to: string, actionId: string, order: number) =>
  row('swimlane_transitions', { id, from_swimlane_id: from, to_swimlane_id: to, action_id: actionId, execution_order: order });

const handoff = (values: object = {}) =>
  ({ task_id: 'task-1', from_session_id: 's-1', to_session_id: null, from_agent: 'claude', to_agent: 'codex', trigger: 'column_change', session_history_path: 'C:\\Users\\dev\\history.jsonl', ...values });

const terminal = (sessionId: string, slot: string, values: object = {}) => ({
  sessionId, hostId: 'host-1', taskTag: 'tag', slot, cwd: '/home/dev/repo', hostCwd: '/home/dev', agentName: 'claude',
  agentSessionId: 'talk', branch: 'main', permissionMode: 'plan', used: 1, cols: 120, rows: 40, ...values,
});
const bareTerminal = { agentSessionId: null, branch: null, permissionMode: null, used: 0, cols: null, rows: null };

const usage = { model: 'claude-haiku', inputTokens: 10, cacheCreationInputTokens: 20, cacheReadInputTokens: 30, outputTokens: 40, costUsd: 0.0125 };
const backgroundCall = (id: string, startedAt: string, values: object = {}) => ({
  id, job: 'condition_check', taskId: 'task-1', swimlaneId: PLANNING, agent: 'claude', requestedModel: 'haiku', effort: 'low',
  usage, durationMs: 1200.5, outcome: 'succeeded', detail: null, startedAt, ...values,
});
const EVERY_CALL = [
  ['record', backgroundCall('c-1', '2026-12-20T10:00:00.000Z')],
  ['record', backgroundCall('c-2', '2026-12-20T10:59:59.999Z', { durationMs: 7.4999 })],
  ['record', backgroundCall('c-3', '2026-12-20T11:00:00.000Z', { usage: null, outcome: 'timed_out', detail: 'No answer\nafter 60 s' })],
  ['record', backgroundCall('c-4', '2026-12-20T10:30:00.000Z', { usage: { ...usage, model: null, costUsd: null }, durationMs: -3 })],
  ['record', backgroundCall('c-5', '2026-12-20T10:30:00.000Z', { usage: null, requestedModel: null, effort: null, taskId: null, swimlaneId: null, job: 'task_title', outcome: 'failed' })],
  ['record', backgroundCall('c-6', '1969-12-31T23:30:00.000Z', { agent: 'codex' })],
  ['record', backgroundCall('c-7', 'not a time')],
] as Array<[string, ...unknown[]]>;

const designUsage = (sessionId: string, values: object = {}) => ({
  sessionId, taskId: 'task-1', conversationId: 'talk', agent: 'claude', modelId: 'opus', modelDisplayName: 'Opus', effort: 'high',
  sessionStartedAt: '2026-12-20T10:00:00.000Z', cumulativeCostUsd: 1.25, cumulativeDurationMs: 5000,
  contextInputTokens: 100, contextOutputTokens: 200, toolCallCount: 3, compactionCount: 1, ...values,
});
const nothingReported = { conversationId: null, agent: null, modelId: null, modelDisplayName: null, effort: null, cumulativeDurationMs: null };

const link = (blocker: string, blocked: string, values: object = {}) =>
  ({ workflow_id: 'flow-1', blocker_project_id: 'p-1', blocker_task_id: blocker, blocked_project_id: 'p-1', blocked_task_id: blocked, ...values });
const workflows = ['sql', row('workflows', { id: 'flow-1', title: 'One', created_at: 't' }), row('workflows', { id: 'flow-2', title: 'Two', created_at: 't' })] as [string, ...unknown[]];

export default {
  actions: projectCalls((db) => new ActionRepository(db), [
    [
      ['list'], ['getById', 'gone'],
      ['create', { name: 'Zeta', type: 'spawn_agent', config_json: '{}' }],
      ['create', { name: 'alpha', type: 'webhook', config_json: '{"url":"https://example.com/é🚀"}', id: 'mine' }],
      ['create', { name: 'Again', type: 'webhook', config_json: '{}', id: 'mine' }],
      ['list'], ['getById', 'mine'],
      ['update', { id: 'gone', name: 'x' }], ['update', { id: 'mine' }], ['update', { id: 'mine', name: '' }],
      ['update', { id: 'mine', type: 'run_script', config_json: '{"script":"npm test"}' }],
      ['delete', 'mine'], ['delete', 'gone'], ['list'],
    ],
    [
      ['sql', action('spawn', 'spawn_agent'), action('send', 'send_command'), action('odd', 'from_a_newer_version')],
      ['listTransitions'], ['getAgentSwimlaneIds'], ['getTransitionsFor', TO_DO, PLANNING], ['list'],
      ['setTransitions', '*', PLANNING, ['spawn', 'send']], ['setTransitions', TO_DO, PLANNING, ['send']],
      ['setTransitions', '*', EXECUTING, ['send', 'spawn', 'spawn']],
      ['listTransitions'], ['getAgentSwimlaneIds'],
      ['getTransitionsFor', TO_DO, PLANNING], ['getTransitionsFor', EXECUTING, PLANNING], ['getTransitionsFor', '*', PLANNING], ['getTransitionsFor', TO_DO, DONE],
      ['setTransitions', TO_DO, PLANNING, []], ['getTransitionsFor', TO_DO, PLANNING],
      ['setTransitions', '*', EXECUTING, ['send', 'gone']], ['setTransitions', TO_DO, 'gone', ['send']],
      ['delete', 'spawn'], ['listTransitions'],
    ],
    // The order of the rows, not of their making.
    [
      ['sql', action('spawn', 'spawn_agent'), transition('t-1', 'b', PLANNING, 'spawn', 2), transition('t-2', 'b', PLANNING, 'spawn', 1), transition('t-3', 'a', EXECUTING, 'spawn', 0)],
      ['listTransitions'], ['getTransitionsFor', 'b', PLANNING], ['getAgentSwimlaneIds'],
    ],
  ]),

  handoffs: projectCalls((db) => new HandoffRepository(db), [
    [
      ['sql', task('task-1'), task('task-2'), session('s-1', 'task-1'), session('s-2', 'task-1'), session('s-3', 'task-1')],
      ['getLatestForTask', 'task-1'], ['getByFromSession', 's-1'], ['listByTaskId', 'task-1'],
      ['insert', handoff()],
      ['at', '2026-12-23T10:00:00.000Z'], ['insert', handoff({ from_session_id: 's-2', to_session_id: 's-3', session_history_path: null })],
      ['at', '2026-12-22T10:00:00.000Z'], ['insert', handoff({ to_session_id: 's-3', trigger: '' })],
      ['insert', handoff({ task_id: 'task-2', from_session_id: null })],
      ['insert', handoff({ task_id: 'gone' })], ['insert', handoff({ from_session_id: 'gone' })],
      ['listByTaskId', 'task-1'], ['getLatestForTask', 'task-1'], ['getByFromSession', 's-1'], ['getByToSession', 's-3'], ['getByToSession', 's-1'],
      ['updateToSession', '00000000-0000-4000-8000-000000000008', 's-2'], ['updateToSession', 'gone', 's-2'],
      ['updateToSession', '00000000-0000-4000-8000-000000000008', 'gone'],
    ],
  ]),

  'design-guide-deliveries': projectCalls((db) => new DesignGuideDeliveryRepository(db), [
    [
      ['hasGuide', 'talk'], ['record', 'talk', 'Guide é🚀'], ['hasGuide', 'talk'], ['hasGuide', 'other'],
      ['at', '2027-01-22T09:08:07.654Z'], ['record', 'other', '\ufeff Guide\u0085 \n'], ['hasGuide', 'talk'],
      ['at', '2027-01-22T09:08:07.655Z'], ['record', 'other', ''], ['hasGuide', 'talk'],
      ['forget', 'other'], ['forget', 'gone'], ['hasGuide', 'other'],
    ],
  ]),
  'design-guide-key': { call: designGuideKey, inputs: [[''], ['a'], [' a\n'], ['\ufeffone\u0085'], ['é🚀 ' + 'x'.repeat(200)]] },
  'guide-delivery-kept-ms': { call: () => GUIDE_DELIVERY_KEPT_MS, inputs: [[]] },

  'remote-command-terminals': projectCalls((db) => new RemoteCommandTerminalRepository(db), [
    [
      ['list'], ['record', terminal('s-1', 'slot-1')], ['record', terminal('s-2', 'slot-2', bareTerminal)],
      ['record', terminal('s-1', 'slot-3')], ['record', terminal('s-3', 'slot-1')], ['list'],
      ['setConversation', 's-2', 'talk-2'], ['setConversation', 'gone', 'talk-2'], ['end', 's-1'], ['end', 'gone'], ['list'],
    ],
  ]),

  'background-calls': projectCalls((db) => new BackgroundCallRepository(db), [
    [['listForTask', 'task-1'], ['listGroups', null, null, 3_600_000], ...EVERY_CALL, ['record', backgroundCall('c-1', 't')],
      ['listForTask', 'task-1'], ['listForTask', 'gone'],
      ['listGroups', null, null, 3_600_000], ['listGroups', null, null, 900_000], ['listGroups', null, null, 86_400_000],
      ['listGroups', '2026-12-20T10:30:00.000Z', null, 3_600_000], ['listGroups', null, '2026-12-20T11:00:00.000Z', 3_600_000],
      ['listGroups', '2026-12-20T10:00:00.000Z', '2026-12-20T10:59:59.999Z', 3_600_000]],
    [['sql', 'DROP TABLE background_calls'], ['listForTask', 'task-1'], ['listGroups', null, null, 1000]],
  ]),

  'design-agent-usage': projectCalls((db) => new DesignAgentUsageRepository(db), [
    [
      ['listForTask', 'task-1'], ['taskOfSession', 's-1'],
      ['record', designUsage('s-1')], ['at', '2026-12-23T10:00:00.000Z'],
      ['record', designUsage('s-1', { ...nothingReported, taskId: 'task-9', sessionStartedAt: 'later', cumulativeCostUsd: 2.5, contextInputTokens: 0, toolCallCount: 4 })],
      ['record', designUsage('s-1', { conversationId: 'talk-2', agent: 'codex', modelId: 'gpt', modelDisplayName: 'GPT', effort: 'low', cumulativeDurationMs: 6000 })],
      ['record', designUsage('s-0', { ...nothingReported, taskId: 'task-1' })],
      ['record', designUsage('s-2', { taskId: 'task-2', conversationId: 'talk-2', sessionStartedAt: '2026-12-21T10:00:00.000Z' })],
      ['listForTask', 'task-1'], ['taskOfSession', 's-1'], ['taskOfSession', 'talk-2'], ['taskOfSession', 'gone'],
    ],
  ]),

  'task-links': projectCalls((db) => new TaskLinkRepository(db), [
    [
      workflows, ['listForWorkflow', 'flow-1'], ['deleteForProject', 'p-1'],
      ['insert', link('a', 'b')], ['insert', link('a', 'b', { workflow_id: 'flow-2' })], ['insert', link('b', 'a')],
      ['at', '2026-12-22T00:00:00.000Z'], ['insert', link('a', 'c', { blocked_project_id: 'p-2' })], ['insert', link('c', 'b', { workflow_id: 'flow-2', blocker_project_id: 'p-2' })],
      ['insert', link('x', 'y', { workflow_id: 'gone' })],
      ['listForWorkflow', 'flow-1'], ['listBlockersOf', 'b'], ['listBlockedBy', 'a'], ['listBlockedBy', 'gone'],
      ['delete', 'b', 'a'], ['delete', 'b', 'a'], ['deleteForProject', 'p-2'], ['deleteForTask', 'b'], ['deleteForTask', 'b'],
    ],
    [workflows, ['insert', link('a', 'b')], ['insert', link('b', 'c', { workflow_id: 'flow-2' })], ['insert', link('d', 'a')], ['deleteForTask', 'a'], ['deleteForProject', 'p-1']],
    // Two links of one workflow, which is named once.
    [workflows, ['insert', link('a', 'b')], ['insert', link('a', 'c')], ['deleteForProject', 'p-1']],
  ]),
};
