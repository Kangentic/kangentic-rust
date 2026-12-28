/** Which cards show on the board, and what a card says of its workflow. */
import type { SwimlaneRole, Task, WorkflowSummary } from '../../../../../../src/shared/types';
import { WORKFLOW_REFUSALS } from '../../../../../../src/shared/workflows/workflow-refusals';
import { boardTaskFilter, isOpenFilter, matchesBoardTaskFilter, type FilterableTask } from '../../../../../../src/renderer/utils/board-task-filter';
import * as workflows from '../../../../../../src/renderer/utils/board-workflow';
import { pairs, seeded } from './helpers';
import { task } from './samples';

const next = seeded(4242);
const pick = <Value>(values: readonly Value[]) => values[next(values.length)];
const some = <Value>(values: readonly Value[]) => values.filter(() => next(3) === 0);

const queries = ['', '   ', '#', '#1', '#12', ' #12 ', '# 12', '#12a', '12', 'fix', ' FIX the ', 'caf\u00c9', '\u0130stanbul', '\ufeffboard\u00a0', 'nothing has this', '#0', 'a'];
const titles = ['Fix the board', 'fix', 'Caf\u00e9 menu', 'i\u0307stanbul trip', 'Board filters', 'A', '\u03a3\u0391\u03a3', ''];
const filterCase = () => {
  const card = { priority: next(4), labels: some(['ui', 'bug', 'UI']), title: pick(titles), description: pick([...titles, 'see #12']), display_id: pick([null, 0, 1, 2, 12, 123, 120, 21]) };
  return [card, pick(queries), next(3) === 0 ? some([0, 1, 2, 3]) : [], next(3) === 0 ? some(['ui', 'bug', 'none']) : []] as [FilterableTask, string, number[], string[]];
};

const summary = (id: string, fields: Record<string, unknown> = {}, boardTasks: Record<string, unknown> = {}) => ({
  workflow: {
    id, title: `Flow ${id}`, brief: null, source_task_id: null, state: 'running', draft: null, color_slot: 2, revision: 1, created_at: '2026-01-01T00:00:00.000Z',
    started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
    ...fields,
  },
  taskCount: 0, doneCount: 0, inProgressCount: 0, queuedCount: 0, blockedCount: 0, neverStartedCount: 0, boardTasks, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [],
}) as unknown as WorkflowSummary;
const facts = { displayId: 7, waitingFor: ['#413', '#9'], hasLinks: true, stallReason: 'Its agent is gone' };
const here = [
  summary('w1', {}, { t1: facts, t2: { displayId: 8, waitingFor: [], hasLinks: false, stallReason: null } }),
  summary('w2', { state: 'paused', title: '' }, { t1: { ...facts, stallReason: null } }),
  summary('w1', { title: 'the second w1' }),
];
const elsewhere = { p2: [summary('w3', { state: 'draft', color_slot: 0 }, { t1: facts })], p1: [summary('w1', { title: 'never read' })], p3: [] };
const ofCases = pairs(['t1', 't2', 't3'], [null, '', 'w1', 'w2', 'w3', 'w4']).flatMap(([id, workflow_id]) =>
  [null, '', 'p1', 'p2', 'p3', 'p4'].flatMap((workflow_project_id) => ['p1', 'p2', null].map((board) => [task(id, { workflow_id, workflow_project_id }), board] as const)));

const states = ['running', 'paused', 'draft', 'done', 'later'];
const roles: (SwimlaneRole | null)[] = [null, 'todo', 'done'];
const flow = (state: string, title = 'Ship it', waitingFor: string[] = []) => ({
  workflowId: 'w1', homeProjectId: 'p1', title, colorSlot: 1, state, waitingFor, hasLinks: false, stallReason: null,
}) as unknown as workflows.BoardWorkflow;
const card: Task = task('t1', { display_id: 12, swimlane_id: 'l1' });

const moves = states.flatMap((state) => roles.flatMap((fromRole) => roles.flatMap((role) => ['l1', 'l2'].flatMap((id) =>
  [false, true].map((stopped) => [flow(state), { id, role }, stopped, fromRole] as const)))));
const messages = (title: string) => [
  WORKFLOW_REFUSALS.pauseToMove, WORKFLOW_REFUSALS.locked('#12', title), WORKFLOW_REFUSALS.toDoNeedsRemove('#12', title), WORKFLOW_REFUSALS.pausedForAgents('#12', title),
  WORKFLOW_REFUSALS.removeFirst('#12', title), WORKFLOW_REFUSALS.locked('#1', title), WORKFLOW_REFUSALS.removeFirst('#1', title),
];
const texts = [...messages('Ship it'), ...messages(''), ...messages('Caf\u00e9 \u{1f600} first.'), 'Remove #12 from first.', 'Remove #12 from  first', ' first.', '', 'The disk is full'];

export default {
  'board-task-filter': {
    call: (record: FilterableTask, query: string, priorities: number[], labels: string[]) => {
      const filter = boardTaskFilter(query, new Set(priorities), new Set(labels));
      return { search: filter.normalizedSearch, digits: filter.ticketDigits, open: isOpenFilter(filter), matches: matchesBoardTaskFilter(record, filter) };
    },
    inputs: Array.from({ length: 500 }, filterCase),
  },
  'board-workflow-of': {
    call: (record: Task, board: string | null) => workflows.boardWorkflowOf(here, elsewhere, record, board),
    inputs: ofCases as never,
  },
  /** The summaries the cases above read, as arguments. */
  'board-workflow-summaries': { call: () => null, inputs: [[here, elsewhere]] as never },
  'board-move-refusal': {
    call: (workflow: workflows.BoardWorkflow | null, target: { id: string; role: SwimlaneRole | null } | null, stopped: boolean, fromRole: SwimlaneRole | null) => ({
      refusal: workflows.boardMoveRefusal(workflow, card, target, stopped, fromRole),
      locked: workflow && workflows.isLockedOnBoard(workflow, stopped, fromRole),
      sendAway: workflows.sendAwayRefusal(workflow, card, stopped),
    }),
    inputs: [...moves, [null, { id: 'l2', role: null }, false, null], [flow('running'), null, false, null]] as never,
  },
  'workflow-refusal-texts': {
    call: (message: string, workflow: workflows.BoardWorkflow | null) => [workflows.isWorkflowLockMessage(message, card, workflow), workflows.translatedWorkflowRefusal(message, 12)],
    inputs: pairs(texts, [flow('running'), flow('paused', ''), null]),
  },
  'board-waiting': {
    call: workflows.boardWaiting,
    inputs: [[null], ...pairs(states, [[], ['#1'], ['#1', '#2'], ['#1', '#2', '#3'], ['#1', '#2', '#3', '#4', '#5']]).map(([state, waiting]) => [flow(state, 'Ship it', waiting)])] as never,
  },
};
