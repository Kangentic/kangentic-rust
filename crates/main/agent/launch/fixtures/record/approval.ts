import { closestIconNames, ICON_NAME_MAX_CHARS, isKnownIconName } from '../../../../../../src/main/board-prompts/prompt-icons';
import { planSpawnNeedsBypass, setPlanApprovalModeResolver } from '../../../../../../src/main/plan-approval/plan-approval-spawns';
import { resolvePlanApprovalDecision, type PlanApprovalDecisionInput } from '../../../../../../src/main/plan-approval/resolve-decision';
import { ASK_JOIN_WINDOW_MS } from '../../../../../../src/main/running-work-approval/pending-asks';
import type { PermissionMode, PlanApproval } from '../../../../../../src/shared/types';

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
  'ask-join-window': { call: () => ASK_JOIN_WINDOW_MS, inputs: [[]] },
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
