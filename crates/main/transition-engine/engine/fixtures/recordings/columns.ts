import type { BoardProfile, Swimlane } from '../../../../../../src/shared/types';
import type { CappedColumnTask } from '../../../../../../src/main/db/repositories/task-move-repository';
import type { ColumnHolder, QueuedInput } from '../../../../../../src/main/pty/session-queue';
import { columnKey, columnRoom, createColumnCapacityGate, orderByColumnLine } from '../../../../../../src/main/transition-engine/column-capacity';
import {
  applyProfileToLane,
  findTaskProfile,
  isMoveBetweenAgentColumns,
  resolveColumnMessage,
  resolveColumnStrategy,
  resolveEffectiveAutoCommand,
} from '../../../../../../src/main/transition-engine/column-strategy';
import { resolveForceFresh, resolveIsolatedSwimlaneId, resolveSessionTarget } from '../../../../../../src/main/transition-engine/session-isolation';
import { automation, lane, task } from './rows';

function capped(taskId: string, position: number, swimlaneId = 'merge', maxAgents = 1): CappedColumnTask {
  return { taskId, swimlaneId, swimlaneName: swimlaneId, maxAgents, position };
}

function queued(taskId: string, fields: Partial<QueuedInput> = {}): QueuedInput {
  return { id: `session-${taskId}`, taskId, projectId: 'project-a', command: 'mock', cwd: '/tmp', ...fields } as QueuedInput;
}

function holder(taskId: string, projectId = 'project-a', sessionId: string | null = `session-${taskId}`): ColumnHolder {
  return { projectId, taskId, sessionId };
}

/** One gate asked all three questions, and which projects each question read. */
function askGate(
  tasks: Record<string, CappedColumnTask[] | null>,
  holders: ColumnHolder[],
  start: QueuedInput,
  waiting: QueuedInput[],
): unknown {
  let reads: string[] = [];
  const gate = createColumnCapacityGate({
    listCappedTasks: (projectId) => {
      reads.push(projectId);
      return tasks[projectId] ?? null;
    },
    listHolders: () => {
      reads.push('holders');
      return holders;
    },
  });
  const ask = (question: () => unknown): unknown => {
    reads = [];
    return { answer: question(), reads };
  };
  return {
    mustWait: ask(() => gate.mustWait(start, waiting)),
    pick: ask(() => gate.pick(waiting)),
    countBlocked: ask(() => gate.countBlocked(waiting)),
  };
}

function profile(columns: BoardProfile['columns'], id = 'profile-1234567890'): BoardProfile {
  return { id, name: 'Fast', columns };
}

const PINNED = lane({
  agent_override: 'codex',
  model_override: 'opus',
  effort_override: 'high',
  permission_mode: 'acceptEdits',
  handoff_context: true,
  session_target: 'isolated',
  session_spawn_strategy: 'always_spawn_new',
  plan_exit_target_id: 'lane-2',
});
const COLUMNS = [PINNED, lane({ id: 'lane-2', name: 'Review' }), lane({ id: 'lane-3', name: 'Pr\u00fcfung \u{1F680}' })];

const ENTRIES: Array<BoardProfile['columns'][string]> = [
  {},
  { modelOverride: 'sonnet' },
  { agentOverride: null, modelOverride: null, effortOverride: null, permissionMode: null },
  { agentOverride: 'gemini', effortOverride: 'low', permissionMode: 'plan' },
  { agentOverride: '' },
  { autoSpawn: false, handoffContext: false },
  { autoSpawn: true, handoffContext: true },
  { sessionTarget: 'main', sessionSpawnStrategy: 'create_or_resume' },
  { planExitTarget: 'Review' },
  { planExitTarget: 'Pr\u00fcfung \u{1F680}' },
  { planExitTarget: 'No such column' },
  { planExitTarget: '' },
  { autoCommand: '/old', autoCommandMode: 'deferred' },
];

const DESIGN = lane({ id: 'design' });
const PLANNING = lane({ id: 'planning' });
const REVIEW = lane({ id: 'review', auto_spawn: false });
const TODO = lane({ id: 'todo', role: 'todo' });
const DONE = lane({ id: 'done', role: 'done' });

const PRIORITY_ONE = { priorities: { with: [1], without: [] }, labels: { with: [], without: [] } };

export const recordings = {
  'column-capacity-gate': {
    call: askGate,
    inputs: [
      [{ 'project-a': [] }, [], queued('free'), []],
      [{ 'project-a': [] }, [], queued('free'), [queued('free'), queued('other')]],
      [{ 'project-a': [capped('running', 1), capped('next', 2)] }, [holder('running')], queued('next'), [queued('next')]],
      [{ 'project-a': [capped('restarting', 1)] }, [holder('restarting')], queued('restarting'), [queued('restarting')]],
      [{ 'project-a': [capped('elsewhere', 1, 'testing'), capped('next', 2)] }, [holder('elsewhere')], queued('next'), [queued('next')]],
      [{ 'project-a': [capped('first', 1), capped('second', 2), capped('third', 3)] }, [holder('first'), holder('second')], queued('third'), [queued('third')]],
      [{ 'project-a': [capped('earlier', 1), capped('later', 2)] }, [], queued('later'), [queued('earlier')]],
      [{ 'project-a': [capped('earlier', 1), capped('later', 2)] }, [], queued('earlier'), [queued('later')]],
      [{ 'project-a': [capped('top', 1), capped('bottom', 2)] }, [], queued('top'), [queued('bottom'), queued('top')]],
      [{ 'project-a': [capped('earlier', 1), capped('kept', 2)] }, [holder('kept', 'project-a', null)], queued('kept'), [queued('earlier')]],
      [{ 'project-a': [capped('running', 1), capped('kept', 2)] }, [holder('running'), holder('kept', 'project-a', null)], queued('kept'), [queued('kept')]],
      [{ 'project-a': [capped('earlier', 1), capped('kept', 2)] }, [holder('kept', 'project-b', null)], queued('kept'), [queued('earlier')]],
      [{ 'project-a': [capped('kept', 1), capped('asking', 2)] }, [holder('kept', 'project-a', null)], queued('asking'), []],
      [{ 'project-a': [capped('terminal', 1), capped('other', 2)] }, [holder('other')], queued('terminal', { transient: true }), [queued('terminal', { workflowId: 'workflow-1' })]],
      [{ 'project-a': [capped('pane', 1), capped('other', 2)] }, [holder('other')], queued('pane', { shellFor: { kind: 'task', id: 'pane' } as unknown as QueuedInput['shellFor'] }), [queued('other')]],
      [{ 'project-a': null }, [holder('other')], queued('closed'), [queued('closed'), queued('other')]],
      [{ 'project-a': [capped('running', 1), capped('waiting', 2), capped('open', 3, 'testing')] }, [holder('running')], queued('waiting'), [queued('waiting'), queued('open')]],
      [{ 'project-a': [capped('tied-a', 5), capped('tied-b', 5)] }, [], queued('tied-b'), [queued('tied-b'), queued('tied-a')]],
      [{ 'project-a': [capped('tied-a', 5), capped('tied-b', 5)] }, [], queued('tied-b'), [queued('tied-a')]],
      [
        { 'project-a': [capped('mine', 2)], 'project-b': [capped('theirs', 1)] },
        [holder('theirs', 'project-b')],
        queued('mine'),
        [queued('theirs', { projectId: 'project-b' }), queued('mine'), queued('unlisted', { projectId: 'project-c' })],
      ],
      [
        { 'project-a': [capped('one', 1, 'merge', 2), capped('two', 2, 'merge', 2), capped('three', 3, 'merge', 2), capped('four', 4, 'merge', 2)] },
        [holder('one')],
        queued('four'),
        [queued('three'), queued('two'), queued('four')],
      ],
      [{ 'project-a': [capped('shut', 1, 'merge', 0)] }, [], queued('shut'), [queued('shut')]],
      // One column is full, and another has room for more than wait.
      [{ 'project-a': [capped('full', 1), capped('w', 2), capped('slack', 1, 'testing', 3)] }, [holder('full')], queued('slack'), [queued('w'), queued('slack')]],
    ],
  },
  'order-by-column-line': {
    call: (inputs: Array<{ task: { id: string }; waiting: boolean }>, tasks: CappedColumnTask[]): string[] =>
      orderByColumnLine(inputs, tasks, (input) => input.waiting).map((input) => input.task.id),
    inputs: [
      [[], []],
      [[{ task: { id: 'b' }, waiting: false }, { task: { id: 'a' }, waiting: false }], [capped('a', 1), capped('b', 2)]],
      [[{ task: { id: 'top' }, waiting: true }, { task: { id: 'ran' }, waiting: false }], [capped('top', 1), capped('ran', 2)]],
      [[{ task: { id: 'z' }, waiting: true }, { task: { id: 'y' }, waiting: false }, { task: { id: 'x' }, waiting: false }], []],
      [
        [{ task: { id: 'capped' }, waiting: false }, { task: { id: 'free' }, waiting: true }, { task: { id: 'tied' }, waiting: false }],
        [capped('capped', 0), capped('tied', 0)],
      ],
      [[{ task: { id: 'b' }, waiting: true }, { task: { id: 'a' }, waiting: true }], [capped('a', 1), capped('b', 2)]],
    ],
  },
  'column-room': {
    call: (column: { id: string; max_agents: number | null }, tasks: CappedColumnTask[], claimed: string[]): number =>
      columnRoom(column, tasks, new Set(claimed)),
    inputs: [
      [{ id: 'merge', max_agents: null }, [capped('a', 1)], ['a']],
      [{ id: 'merge', max_agents: 3 }, [capped('a', 1), capped('b', 2)], ['a']],
      [{ id: 'merge', max_agents: 1 }, [capped('a', 1), capped('b', 2), capped('c', 3, 'testing')], ['a', 'b', 'c']],
      [{ id: 'merge', max_agents: 2 }, [], ['a']],
    ],
  },
  'column-key': { call: columnKey, inputs: [['project-a', 'merge'], ['', '']] },
  'find-task-profile': {
    call: (profiles: BoardProfile[] | null, profileId: string | null, taskId?: string) => findTaskProfile({ profiles, profileId, taskId }),
    inputs: [
      [[profile({})], null, 'task-1'],
      [[profile({})], '', 'task-1'],
      [[profile({}), profile({ 'lane-1': { modelOverride: 'opus' } }, 'second')], 'second', 'task-1'],
      [[profile({})], 'Fast', 'task-1234567890'],
      [[profile({})], 'gone-1234567890', undefined],
      [null, 'profile-1234567890', 'task-1'],
    ],
  },
  'resolve-column-strategy': {
    call: (laneRow: Swimlane | null, chosen: BoardProfile | null, columns?: Swimlane[]) =>
      resolveColumnStrategy({ lane: laneRow, profile: chosen, columns }),
    inputs: [
      [null, null],
      [null, profile({ 'lane-1': { modelOverride: 'opus' } })],
      [lane(), null],
      [PINNED, null],
      [PINNED, profile({ 'lane-9': { modelOverride: 'sonnet' } }), COLUMNS],
      ...ENTRIES.map((entry): [Swimlane, BoardProfile, Swimlane[]] => [PINNED, profile({ 'lane-1': entry }), COLUMNS]),
      [PINNED, profile({ 'lane-1': { planExitTarget: 'Review' } })],
      [lane(), profile({ 'lane-1': { planExitTarget: 'Gone' } }), COLUMNS],
    ],
  },
  'apply-profile-to-lane': {
    call: applyProfileToLane<Swimlane>,
    inputs: [
      [null, profile({})],
      [PINNED, null],
      [PINNED, profile({}), COLUMNS],
      [PINNED, profile({ 'lane-1': { agentOverride: null, autoSpawn: false, planExitTarget: 'Review' } }), COLUMNS],
      [lane({ role: 'done' }), profile({ 'lane-1': { autoSpawn: true, modelOverride: 'opus' } }), COLUMNS],
    ],
  },
  'is-move-between-agent-columns': {
    call: isMoveBetweenAgentColumns,
    inputs: [
      [DESIGN, PLANNING, profile({})],
      [DESIGN, PLANNING, null],
      [DESIGN, DESIGN, profile({})],
      [TODO, PLANNING, profile({})],
      [DESIGN, DONE, profile({})],
      [REVIEW, PLANNING, profile({})],
      [DESIGN, REVIEW, profile({})],
      [DESIGN, PLANNING, profile({ design: { autoSpawn: false } })],
      [DESIGN, PLANNING, profile({ planning: { autoSpawn: false } })],
      [REVIEW, PLANNING, profile({ review: { autoSpawn: true } })],
      [DESIGN, REVIEW, profile({ review: { autoSpawn: true } })],
      [null, PLANNING, profile({})],
      [DESIGN, null, profile({})],
    ],
  },
  'resolve-effective-auto-command': {
    call: resolveEffectiveAutoCommand,
    inputs: [['/task', '/column'], [null, '/column'], [undefined, undefined], ['', '/column'], [null, '']],
  },
  'resolve-column-message': {
    call: resolveColumnMessage,
    inputs: [
      [[]],
      [[automation({ id: 'late', position: 2 }), automation({ id: 'early', position: 1, config: { message: 'first' } })]],
      [[automation({ id: 'tie-a', position: 1 }), automation({ id: 'tie-b', position: 1 })]],
      [[automation({ enabled: false }), automation({ trigger: 'exit' }), automation({ type: 'notify', config: { title: 'x' } }), automation({ id: 'left', position: 9 })]],
      [[automation({ config: { message: '  /go now \n', mode: 'deferred' } })]],
      [[automation({ config: { command: '/legacy' } })]],
      [[automation({ config: { message: '', command: '/legacy' } })]],
      [[automation({ config: {} })]],
      [[automation({ config: { message: '\ufeff\u00a0 ' } })]],
      [[automation({ condition: 'Only when it is late' })]],
      [[automation({ condition: '   ' })]],
      [[automation({ max_runs: 0 })]],
      [[automation({ final_line: 'Ready' })]],
      [[automation({ filter: PRIORITY_ONE })]],
      [[automation({ enabled: false, condition: 'guarded' }), automation({ id: 'next', position: 1 })]],
      [[automation({ id: 'one', filter: PRIORITY_ONE }), automation({ id: 'any', position: 1 })], task({ priority: 1 })],
      [[automation({ id: 'one', filter: PRIORITY_ONE }), automation({ id: 'any', position: 1 })], task({ priority: 2 })],
      [[automation({ id: 'one', filter: PRIORITY_ONE, condition: 'Only when it is late' })], task({ priority: 1 })],
      [[automation({ id: 'one', filter: PRIORITY_ONE })], task({ priority: 3 })],
    ],
  },
  'session-isolation': {
    call: (laneRow: Swimlane | null) => ({
      target: resolveSessionTarget(laneRow),
      isolatedSwimlaneId: resolveIsolatedSwimlaneId(laneRow),
      forceFresh: resolveForceFresh(laneRow),
    }),
    inputs: [
      [null],
      [lane()],
      [PINNED],
      [lane({ session_target: 'isolated' })],
      [lane({ session_spawn_strategy: 'always_spawn_new' })],
    ],
  },
};
