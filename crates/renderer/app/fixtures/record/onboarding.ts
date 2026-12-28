// What needs no page: the steps of the tour, and small questions about a task or a workflow.
import '../../../hooks/fixtures/record/page';
import { buildSwimlaneSignature, deriveOnboardingProgress, resolveAutoSpawnLane, type OnboardingDefaults } from '../../../../../src/renderer/hooks/useOnboardingProgress';
import { prFixCount, taskHasCheckablePr } from '../../../../../src/renderer/hooks/usePrChecks';
import { selectAgentSession } from '../../../../../src/renderer/hooks/useWorkflowAgentWorking';
import type { OnboardingBaseline, OnboardingStepKey, PRChecks, Session, Swimlane, Task } from '../../../../../src/shared/types';

type Lane = Partial<Swimlane>;
const lane = (id: string, position: number, more: Lane = {}): Lane => ({ id, name: id, color: '#fff', position, ...more });
const board: Lane[] = [
  lane('todo', 0, { role: 'todo' }),
  lane('planning', 1, { auto_spawn: true, permission_mode: 'plan' }),
  lane('executing', 2, { auto_spawn: true }),
  lane('done', 3, { role: 'done' }),
];
const boards: Lane[][] = [
  [],
  board,
  [board[3], board[1], board[2], board[0]],
  board.map((one) => ({ ...one, position: (one.position ?? 0) * 10 + 5 })),
  [board[0], { ...board[1], name: 'Prévoir 🧭', color: '#000', icon: 'map', description: 'Plans' }, board[2], board[3]],
  [...board, lane('ghost', 4, { is_ghost: true, auto_spawn: true, permission_mode: 'plan' }), lane('old', -1, { is_archived: true, auto_spawn: true })],
  [board[0], board[2], lane('review', 1, { auto_spawn: true, auto_command: '/review', agent_override: 'codex', model_override: 'opus', effort_override: 'high' })],
  [lane('b', 1), lane('a', 1, { auto_spawn: true }), lane('c', 0.5, { auto_spawn: true })],
  [board[0], board[3]],
];
const defaults: OnboardingDefaults = { defaultAgent: 'claude', defaultModel: null, defaultEffort: null, permissionMode: 'default' };
const signature = buildSwimlaneSignature(board.map(filled) as Swimlane[]);
const baseline = { ...defaults, swimlaneSignature: signature } as OnboardingBaseline;

function filled(one: Lane): Lane {
  return { description: null, role: null, icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null, agent_override: null, model_override: null, effort_override: null, ...one };
}
const task = (swimlane: string): Partial<Task> => ({ id: 't', swimlane_id: swimlane });
type Derived = [Array<Partial<Task>>, Lane[], OnboardingBaseline | null, OnboardingDefaults | null, OnboardingStepKey[]];
const derived: Derived[] = [
  [[], board, baseline, defaults, []],
  [[], board, null, defaults, []],
  [[], board, baseline, { ...defaults, defaultAgent: 'codex' }, []],
  [[], board, baseline, { ...defaults, defaultModel: 'opus' }, []],
  [[], board, baseline, { ...defaults, defaultEffort: 'high' }, []],
  [[], board, baseline, { ...defaults, permissionMode: 'plan' }, []],
  [[], [...board.slice(0, 3), { ...board[3], name: 'Shipped' }], baseline, defaults, []],
  [[], [], baseline, defaults, []],
  [[task('todo')], board, baseline, defaults, []],
  [[task('executing')], board, baseline, defaults, []],
  [[task('ghost')], boards[5], baseline, defaults, []],
  [[task('executing')], [...board.slice(0, 3), { ...board[3], name: 'Shipped' }], baseline, { ...defaults, defaultAgent: 'codex' }, ['taskDetailOpened']],
  [[], board, baseline, null, []],
  [[], [], null, null, ['defaultsChosen', 'boardShaped', 'taskCreated', 'draggedToAutoSpawnLane', 'taskDetailOpened']],
  [[], board, baseline, defaults, ['taskCreated']],
];

const checks = (...statuses: string[]) => ({ checks: statuses.map((status, index) => ({ id: `${index}`, name: 'ci', group: null, url: 'https://ci', status, hasLog: false })), checksPageUrl: null }) as unknown as PRChecks;
const pr = (more: Partial<Task> = {}): Partial<Task> => ({ id: 't', pr_url: 'https://example.com/pull/1', pr_number: 1, pr_state: 'open', pr_merge_readiness: null, ...more });

type Row = { id: string; status: string; workflowId?: string | null };
const rows = (...all: Array<[string, string, (string | null)?]>): Row[] => all.map(([id, status, workflowId]) => ({ id, status, ...(workflowId === undefined ? {} : { workflowId }) }));

export default {
  'build-swimlane-signature': { call: (lanes: Lane[]) => buildSwimlaneSignature(lanes.map(filled) as Swimlane[]), inputs: boards.map((lanes) => [lanes]) },
  'resolve-auto-spawn-lane': { call: (lanes: Lane[]) => resolveAutoSpawnLane(lanes.map(filled) as Swimlane[])?.id ?? null, inputs: boards.map((lanes) => [lanes]) },
  'derive-onboarding-progress': {
    call: (...[tasks, lanes, start, current, steps]: Derived) => deriveOnboardingProgress(tasks as Task[], lanes.map(filled) as Swimlane[], start ?? undefined, current, new Set(steps)),
    inputs: derived,
  },
  'pr-fix-count': {
    call: (one: Partial<Task> | null, answer: PRChecks | null) => [taskHasCheckablePr(one as Task | null), prFixCount(one as Task | null, answer)],
    inputs: [
      [null, checks('failed')],
      [pr(), null],
      [pr(), checks()],
      [pr(), checks('failed', 'passed', 'failed', 'pending', 'skipped')],
      [pr({ pr_merge_readiness: 'conflicting' }), null],
      [pr({ pr_merge_readiness: 'conflicting' }), checks('failed')],
      [pr({ pr_state: 'draft', pr_merge_readiness: 'ready' }), checks('failed')],
      [pr({ pr_state: 'merged', pr_merge_readiness: 'conflicting' }), checks('failed')],
      [pr({ pr_state: 'closed' }), checks('failed')],
      [pr({ pr_state: null }), checks('failed')],
      [pr({ pr_url: '' }), checks('failed')],
      [pr({ pr_url: null }), checks('failed')],
      [pr({ pr_number: null }), checks('failed')],
      [pr({ pr_number: 0 }), checks('failed')],
    ],
  },
  'select-agent-session': {
    call: (sessions: Row[], workflowId: string) => selectAgentSession(sessions as unknown as Session[], workflowId)?.id ?? null,
    inputs: [
      [[], 'w'],
      [rows(['a', 'running'], ['b', 'running', null], ['c', 'running', 'v']), 'w'],
      [rows(['a', 'exited', 'w'], ['b', 'running', 'w'], ['c', 'queued', 'w']), 'w'],
      [rows(['a', 'exited', 'w'], ['b', 'exited', 'w'], ['c', 'running', 'v']), 'w'],
      [rows(['a', 'suspended', 'w'], ['b', 'running', 'w']), 'w'],
    ],
  },
};
