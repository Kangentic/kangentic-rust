import type { OwnerReply } from '../../../../../../src/main/agent/shared/agent-reply';
import { closestIconNames, ICON_NAME_MAX_CHARS, isKnownIconName } from '../../../../../../src/main/board-prompts/prompt-icons';
import { planSpawnNeedsBypass, setPlanApprovalModeResolver } from '../../../../../../src/main/plan-approval/plan-approval-spawns';
import { resolvePlanApprovalDecision, type PlanApprovalDecisionInput } from '../../../../../../src/main/plan-approval/resolve-decision';
import { judgeOwnerReplies } from '../../../../../../src/main/running-work-approval/judge-reply';
import { ASK_JOIN_WINDOW_MS, PendingAsks, type ApprovalTask, type PendingAsk } from '../../../../../../src/main/running-work-approval/pending-asks';
import type { PermissionMode, PlanApproval } from '../../../../../../src/shared/types';

const question = 'This resets 1 running task. Any progress will be lost.\n- Task #212\nDo you want to proceed?';
const says = (text: string, shown = question): OwnerReply => ({ kind: 'message', text, shown });
const picks = (text: string, asked = question, shown = ''): OwnerReply => ({ kind: 'answer', text, question: asked, shown });
const stops: OwnerReply = { kind: 'interrupt', shown: question };

const words = ['yes', 'Yes (Recommended)', 'YES, go ahead', 'yes, but leave #215 running', 'yes, reset #212', 'yes 212', 'yes 2121', 'yes a212b', 'no', 'No, leave them', 'nope', 'no_', 'noé', 'go ahead', 'yesterday was better', 'why #212?', '', '  \n yes \t', '\uFEFFyes', '\u0085yes', 'yeſ', 'yes\u200d', 'ye', 'é', 'n', 'NO'];
const shown = ['Shall I rename the column?', 'Should I move #212 around?', 'This resets Task #2123.', 'Reset #212', 'preset #212', '_reset #212', 'éreset #212', 'reſet #212', '#212 will be RESETTING', '#2120 #212 reset', 'reset #212é', 'reset 212', 'reset #212#'];
const judged: [OwnerReply[], number[], number[]][] = [
  [[], [212], [212]],
  ...words.map((text): [OwnerReply[], number[], number[]] => [[says(text)], [212], [212]]),
  ...shown.map((text): [OwnerReply[], number[], number[]] => [[says('yes', text)], [212], [212]]),
  ...shown.map((text): [OwnerReply[], number[], number[]] => [[picks('yes', text)], [212], [212]]),
  [[says('yes'), says('wait')], [212], [212]],
  [[says('wait'), says('yes')], [212], [212]],
  [[says('yes'), stops], [212], [212]],
  [[stops, says('yes')], [212], [212]],
  [[picks('Yes', 'Which color?\nBlue'), picks('Yes'), picks('Large', 'Which size?\nLarge')], [212], [212]],
  [[picks('Large', 'Which size?\nLarge')], [212], [212]],
  [[picks('Yes')], [212, 214], [212, 214]],
  [[picks('Yes', 'Proceed?', question)], [212], [212]],
  [[picks('yes, not 214')], [212], [212, 214]],
  [[says('yes')], [], []],
  [[picks('yes')], [], []],
  [[says('yes', 'reset #0')], [0], [0]],
];

const task = (taskId: string, displayId: number, projectId = 'home'): ApprovalTask => ({ taskId, displayId, projectId });
const one = task('t1', 212);
const two = task('t2', 214);
const other = task('m1', 212, 'mobile');
type Step =
  | { do: 'add'; session: string; conversation: string; tasks: ApprovalTask[]; at: number }
  | { do: 'find'; session: string; conversation: string; tasks: ApprovalTask[] }
  | { do: 'use'; ask: number; tasks: ApprovalTask[] }
  | { do: 'retain'; sessions: string[] };
const add = (tasks: ApprovalTask[], at: number, session = 's1', conversation = 'c1'): Step => ({ do: 'add', session, conversation, tasks, at });
const find = (tasks: ApprovalTask[], session = 's1', conversation = 'c1'): Step => ({ do: 'find', session, conversation, tasks });

/** Runs the steps on one set of questions. Every step answers with the question it gave, as it was then. */
const runAsks = (steps: Step[]): unknown[] => {
  const asks = new PendingAsks();
  const given: PendingAsk[] = [];
  const view = (ask: PendingAsk | null): unknown => ask && {
    ask: given.indexOf(ask), conversation: ask.agentSessionId, tasks: [...ask.tasks.values()], askedIds: [...ask.askedIds], answered: ask.answered, lastAddedAt: ask.lastAddedAt,
  };
  const now = Date.now;
  try {
    return steps.map((step) => {
      if (step.do === 'add') {
        Date.now = () => step.at;
        const ask = asks.add(step.session, step.conversation, step.tasks);
        if (!given.includes(ask)) given.push(ask);
        return view(ask);
      }
      if (step.do === 'find') return view(asks.find(step.session, step.conversation, step.tasks));
      if (step.do === 'use') asks.use(given[step.ask], step.tasks);
      else asks.retain((session) => step.sessions.includes(session));
      return null;
    });
  } finally {
    Date.now = now;
  }
};
const askRuns: Step[][] = [
  [find([one]), add([one], 0), find([one]), find([two]), find([one, two]), find([]), find([one], 's2'), find([one], 's1', 'c2')],
  [add([one], 0), add([two], ASK_JOIN_WINDOW_MS), find([one, two]), add([task('t3', 215)], 2 * ASK_JOIN_WINDOW_MS + 1), find([one]), find([task('t3', 215)])],
  [add([one], 0), add([other], 1), find([one]), find([other]), add([two], 2), find([other, two])],
  [add([one, two], 0), { do: 'use', ask: 0, tasks: [one] }, find([one]), find([two]), add([one], 1), find([two]), { do: 'use', ask: 0, tasks: [two] }, find([two]), add([two], 2)],
  [add([one, two], 0), { do: 'use', ask: 0, tasks: [one, two] }, find([]), add([one], 1), find([])],
  [add([one, two], 0), add([one], 1), find([one, two])],
  [add([one], 0), add([one], ASK_JOIN_WINDOW_MS + 1), find([one])],
  [add([one], 0), add([two], 1, 's1', 'c2'), find([one]), find([two], 's1', 'c2')],
  [add([one], 0), add([two], 0, 's2'), { do: 'retain', sessions: ['s2'] }, find([one]), find([two], 's2')],
  [add([one], 0), { do: 'retain', sessions: [] }, { do: 'use', ask: 0, tasks: [one] }, find([one])],
  [add([], 0), add([one], 1), find([one])],
];

const modes: (PermissionMode | null)[] = [null, 'plan', 'bypassPermissions', 'acceptEdits', 'later' as PermissionMode];
const decision: PlanApprovalDecisionInput = {
  agentCanApprove: true, automationsDisabled: false, bypassAvailable: false,
  column: { name: 'Planning', permission_mode: 'plan', plan_approval: 'automatic' },
  workflowTaskValue: null, target: { name: 'Executing', permission_mode: 'acceptEdits' }, taskPermissionMode: null, globalPermissionMode: 'default',
};
const decisions: PlanApprovalDecisionInput[] = [
  decision,
  { ...decision, agentCanApprove: false },
  { ...decision, automationsDisabled: true },
  { ...decision, column: { ...decision.column, plan_approval: 'manual' } },
  { ...decision, workflowTaskValue: 'manual' },
  { ...decision, workflowTaskValue: 'automatic', column: { ...decision.column, plan_approval: 'manual' } },
  { ...decision, workflowTaskValue: 'later' as PlanApproval },
  ...modes.map((permissionMode) => ({ ...decision, column: { ...decision.column, permission_mode: permissionMode }, target: null })),
  ...[false, true].flatMap((bypassAvailable) => modes.flatMap((lane) => modes.flatMap((taskPermissionMode) => modes.filter((mode) => mode !== null).map((globalPermissionMode) => ({
    ...decision, bypassAvailable, target: { name: 'Executing', permission_mode: lane }, taskPermissionMode, globalPermissionMode,
  }))))),
];

const iconQueries: [string, number][] = [
  ['rocket', 5], ['notebook pen', 5], [' Notebook__Pen\t', 3], ['roket', 5], ['', 4], ['a', 5], ['git-pull', 8], ['Übung', 3], ['🚀 rocket', 3], ['x\u0000 y', 2], ['ΑΣ', 2], ['pen-', 4], ['--', 3], ['Circle Check Big', 0], ['z'.repeat(64), 2],
];

export default {
  'judge-owner-replies': { call: judgeOwnerReplies, inputs: judged },
  'ask-join-window': { call: () => ASK_JOIN_WINDOW_MS, inputs: [[]] },
  'pending-asks': { call: runAsks, inputs: askRuns.map((steps) => [steps]) },
  'plan-approval-decision': { call: resolvePlanApprovalDecision, inputs: decisions.map((input) => [input]) },
  'plan-spawn-needs-bypass': {
    call: (permissionMode: PermissionMode | null, agentApprovesPlans: boolean, answer: string | null) => {
      setPlanApprovalModeResolver(answer === 'none' ? null : () => {
        if (answer === 'throws') throw new Error('no such project');
        return answer as PermissionMode | null;
      });
      return planSpawnNeedsBypass({ permissionMode, agentApprovesPlans, projectId: 'p1', taskId: 'task-1' });
    },
    inputs: [['plan', true, 'bypassPermissions'], ['plan', false, 'bypassPermissions'], ['acceptEdits', true, 'bypassPermissions'], [null, true, 'bypassPermissions'], ['plan', true, 'acceptEdits'], ['plan', true, null], ['plan', true, 'throws'], ['plan', true, 'none']],
  },
  'icon-name-max-chars': { call: () => ICON_NAME_MAX_CHARS, inputs: [[]] },
  'is-known-icon-name': { call: isKnownIconName, inputs: [['rocket'], ['Rocket'], [''], ['notebook-pen'], ['constructor']] },
  'closest-icon-names': { call: closestIconNames, inputs: iconQueries },
};
