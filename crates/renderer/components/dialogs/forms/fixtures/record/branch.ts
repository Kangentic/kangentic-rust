// The Branch field, and how a task runs.
import { drawn } from '../../../../../../../scripts/port-record-page';
import React from 'react';
import type { ComponentProps } from 'react';
import { AdvancedOverridesSection } from '../../../../../../../src/renderer/components/dialogs/AdvancedOverridesSection';
import { BranchPicker } from '../../../../../../../src/renderer/components/dialogs/BranchPicker';
import { TaskBranchRow } from '../../../../../../../src/renderer/components/dialogs/TaskBranchRow';
import { useBoardStore } from '../../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import type { AgentDetectionInfo, BoardProfile, GitBranchChoice, PermissionMode, Project, Swimlane } from '../../../../../../../src/shared/types';
import { opened } from './menus';
import { pieces } from './pieces';

const nothing = () => {};

type PickerProps = Partial<ComponentProps<typeof BranchPicker>>;
/** A picker with its menu shut. `kind` is what its base names. */
export const branchPicker = (props: PickerProps, kind: 'branch' | 'tag' | 'commit' | null) => {
  useProjectStore.setState({ currentProject: null });
  const resolved = kind && { key: `\u0000${props.value}`, result: { ok: true, kind, sha: '0123456789abcdef0123456789abcdef01234567' } };
  const states = [false, 0, null, '', { vertical: 'below', horizontal: 'right' }, false, null, resolved];
  return pieces(opened(BranchPicker, states, { value: '', defaultBranch: 'main', onChange: nothing, ...props }));
};

type Check = { query: string; status: string; reason?: string; error?: string } | null;
/** What is in an open menu. Without `branches` the list is on its way. */
export const branchMenu = (current: string, typed: string, branches: GitBranchChoice[] | null, failure: string | null, acceptsTypedRef: boolean, check: Check) => {
  const fetched = branches && { openGeneration: 0, branches, failure };
  const states = [true, 0, fetched, typed, { vertical: 'below', horizontal: 'right' }, true, check, null];
  const html = opened(BranchPicker, states, { value: current, defaultBranch: 'main', onChange: nothing, acceptsTypedRef });
  const inside = html.slice(html.indexOf('>', html.indexOf('data-testid="branch-picker-dropdown"')) + 1);
  return pieces(inside.slice(0, inside.lastIndexOf('</div></div>')));
};

type RowProps = Partial<ComponentProps<typeof TaskBranchRow>>;
/** `isEditable` gives it a way to change the name. */
export const branchRow = (props: RowProps, isEditable: boolean) => pieces(drawn(React.createElement(TaskBranchRow, {
  baseBranch: '', setBaseBranch: nothing, defaultBaseBranch: '', effectiveWorktree: true, setUseWorktree: nothing,
  ...(isEditable ? { setCustomBranchName: nothing } : {}), ...props,
})));

export interface RunState { agentList?: AgentDetectionInfo[]; project?: Project; swimlanes?: Swimlane[]; boardProfiles?: BoardProfile[]; permissionMode?: PermissionMode }
type RunProps = Partial<ComponentProps<typeof AdvancedOverridesSection>>;
export const howItRuns = (props: RunProps, state: RunState) => {
  useProjectStore.setState({ currentProject: state.project ?? null });
  useBoardStore.setState({ swimlanes: state.swimlanes ?? [], boardProfiles: state.boardProfiles ?? [] });
  useConfigStore.setState((config) => ({
    agentList: state.agentList ?? [],
    config: { ...config.config, agent: { ...config.config.agent, permissionMode: state.permissionMode ?? 'acceptEdits' } },
  }));
  return pieces(drawn(React.createElement(AdvancedOverridesSection, {
    swimlaneId: 'lane', runMode: 'column_settings', setRunMode: nothing, agentOverride: '', setAgentOverride: nothing, modelOverride: '',
    setModelOverride: nothing, effortOverride: '', setEffortOverride: nothing, permissionOverride: '', setPermissionOverride: nothing,
    profileId: null, setProfileId: nothing, ...props,
  })));
};

const branches = [
  { name: 'main', local: false }, { name: 'Feature/Login', local: true }, { name: 'fix-login', local: false }, { name: 'release', local: true },
];
type MenuInput = Parameters<typeof branchMenu>;
const failed = (reason: string): MenuInput => ['', ' v1.0 ', branches, null, true, { query: 'v1.0', status: 'error', reason, error: 'fatal: "v1.0" <gone>' }];
export const menuInputs: MenuInput[] = [
  ['', '', null, null, false, null],
  ['', 'v1', null, null, true, null],
  ['', '', branches, null, false, null],
  ['release', '', branches, null, true, null],
  ['', 'LOGIN', branches, null, false, null],
  ['', ' login', branches, null, false, null],
  ['', '  ', branches, null, true, null],
  ['', 'fix-login', branches, null, true, null],
  ['', ' fix-login ', branches, null, true, null],
  ['', 'v1.0 "x"', branches, null, true, null],
  ['', '<b>x</b>', branches, null, false, null],
  ['', '', [], null, false, null],
  ['', 'x', [], null, true, null],
  ['', '', [], 'fatal: detected dubious ownership\n  in repository', true, null],
  ['', 'v1.0', branches, null, true, { query: 'v1.0', status: 'checking' }],
  ['', 'v1.0', branches, null, true, { query: 'v1', status: 'checking' }],
  ...['empty', 'option-shaped', 'not-a-repo', 'not-a-base', 'git'].map(failed),
];

export const pickerInputs: Parameters<typeof branchPicker>[] = [
  [{}, null],
  [{ value: 'dev', className: 'ml-2' }, null],
  [{ defaultBranch: '' }, null],
  [{ variant: 'input', value: 'dev', className: 'mt-1' }, null],
  [{ variant: 'input' }, null],
  [{ variant: 'subtitle', defaultBranch: 'trunk' }, null],
  [{ variant: 'segment' }, null],
  [{ hideTrigger: true }, null],
  [{ variant: 'segment', value: 'v1.0', acceptsTypedRef: true }, null],
  [{ variant: 'segment', value: 'v1.0', acceptsTypedRef: true }, 'tag'],
  [{ variant: 'segment', value: 'dev', acceptsTypedRef: true }, 'branch'],
  [{ variant: 'segment', value: '0123456789abcdef0123456789abcdef01234567', acceptsTypedRef: true }, 'commit'],
  [{ variant: 'segment', value: '0123456789abcdef0123456789abcdef01234567' }, 'commit'],
];

export const rowInputs: Parameters<typeof branchRow>[] = [
  [{ customBranchName: '', branchPlaceholder: 'fix-login-1a2b', branchHint: 'Runs in a worktree' }, true],
  [{ customBranchName: 'bad name', branchNameError: 'Invalid git branch name', branchHint: 'Hidden', baseBranch: 'dev' }, true],
  [{ customBranchName: 'x', effectiveWorktree: false, defaultBaseBranch: 'trunk', fixedBranchName: 'unused' }, true],
  [{ fixedBranchName: 'fix/login "now"', showWorktree: false }, false],
  [{ fixedBranchName: '', branchNameError: 'No' }, false],
  [{ worktreeBlocker: 'no-commits' }, false],
];

export const agent = (name: string, displayName: string, more: object = {}) => ({
  name, displayName, found: true, path: `/bin/${name}`, version: '1', defaultPermission: 'default',
  permissions: [{ mode: 'default', label: 'Ask "first"' }, { mode: 'plan', label: 'Plan' }], ...more,
});
export const claude = agent('claude', 'Claude Code', {
  capabilities: { supportsModelOverride: true, models: ['claude-opus-5-5', 'claude-sonnet-5'], effortLevels: ['low', 'high'], modelDisplayNames: { 'claude-opus-5-5': 'Opus 5.5' } },
});
export const codex = agent('codex', 'Codex', { capabilities: { supportsModelOverride: false, effortLevels: ['minimal'] } });
const other = agent('other', 'Other', { permissions: [] });
export const project = (more: object = {}) => ({
  id: 'p', name: 'Sample', path: '/work', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null,
  position: 0, last_opened: '', created_at: '', ...more,
});
export const lane = (more: object = {}) => ({
  id: 'lane', name: 'To Do', description: null, role: 'todo', position: 0, color: '#fff', icon: null, is_archived: false, is_ghost: false,
  permission_mode: null, auto_spawn: false, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: false, first_message: null,
  first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'user', agent_override: null, model_override: null,
  effort_override: null, handoff_context: false, session_target: 'main', session_spawn_strategy: 'resume', max_agents: null, created_at: '', ...more,
});
export const profiles = [{ id: 'fast', name: 'Fast <one>', columns: {} }, { id: 'deep', name: 'Deep', columns: {} }];
const board = (more: object) => ({ project: project(), lane: lane(), boardProfiles: profiles, permissionMode: 'plan', isOpenBoard: false, loading: false, ...more });
const override = { runMode: 'agent_override' };
export const runInputs = [
  [{}, {}],
  [{}, { boardProfiles: profiles }],
  [{ profileId: 'deep' }, { boardProfiles: profiles }],
  [{ profileId: 'gone' }, { boardProfiles: profiles }],
  [{ profileId: 'gone', board: board({}) }, {}],
  [{ profileId: 'gone', board: board({ boardProfiles: [], isOpenBoard: true }) }, {}],
  [{ profileId: 'gone', board: board({ boardProfiles: [], loading: true }) }, {}],
  [override, {}],
  [override, { agentList: [claude], project: project() }],
  [override, { agentList: [claude, codex, { ...other, found: false }], project: project({ default_model: 'claude-opus-5-5', default_effort: 'high' }), swimlanes: [lane()], permissionMode: 'plan' }],
  [override, { agentList: [claude, codex], project: project(), swimlanes: [lane({ agent_override: 'codex', effort_override: 'minimal', model_override: 'gpt', permission_mode: 'bypassPermissions' })] }],
  [{ ...override, agentOverride: 'claude', modelOverride: 'claude-opus-5-5', effortOverride: 'low', permissionOverride: 'plan' }, { agentList: [claude, codex], project: project({ default_agent: 'codex' }) }],
  [{ ...override, board: board({ project: project({ default_agent: 'codex' }) }) }, { agentList: [claude, codex], project: project() }],
  [{ ...override, board: board({ project: null, lane: null }) }, { agentList: [claude, codex], project: project() }],
  [{ ...override, board: board({ lane: lane({ agent_override: 'codex', effort_override: 'minimal', permission_mode: 'plan' }), permissionMode: 'default' }) }, { agentList: [claude, codex], project: project() }],
  [{ ...override, board: board({ project: project({ default_model: 'claude-sonnet-5', default_effort: 'low' }), lane: lane({ model_override: 'claude-opus-5-5' }) }) }, { agentList: [claude, codex], project: project() }],
  [override, { agentList: [claude, codex], project: project({ default_model: 'claude-opus-5-5', default_effort: 'high' }), swimlanes: [lane({ agent_override: '', model_override: '', effort_override: '' })] }],
  [override, { agentList: [other, codex], project: project({ default_agent: 'other' }) }],
  [override, { agentList: [other], project: project({ default_agent: 'other' }) }],
] as unknown as Parameters<typeof howItRuns>[];
