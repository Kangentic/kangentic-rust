// What `walk.ts` goes through, in the original and in the port: each dialog and field, with the clicks and keys of its
// tests in `tests/ui/`.
import type { Answers, State, Walk } from './walk';

const ok = (value: unknown) => ({ ok: value });
const late = (after: number, value: unknown) => ({ ok: value, after });
const refused = (channel: string, reason: string) => ({ error: `Error invoking remote method '${channel}': RefusalError: ${reason}` });

const languages = [
  { value: 'en', label: 'English' }, { value: 'de', label: 'German' }, { value: 'zh-cn', label: 'Chinese', detail: '(zh-cn)' },
  ...['Czech', 'Danish', 'Dutch', 'Finnish', 'French', 'Greek', 'Italian', 'Polish'].map((label) => ({ value: label.toLowerCase(), label })),
];
const models = [
  'claude-opus-5-5', 'claude-opus-5-5[1m]', 'claude-sonnet-5-5', 'claude-sonnet-5', 'claude-sonnet-5[1m]', 'claude-haiku-4-5', 'claude-haiku-4-5-20251001', 'claude-haiku-4-5-20250901',
];
const modelDisplayNames = {
  'claude-opus-5-5': 'Opus 5.5', 'claude-sonnet-5-5': 'Sonnet 5.5', 'claude-sonnet-5': 'Sonnet 5', 'claude-haiku-4-5-20251001': 'Haiku 4.5', opus: 'Opus', sonnet: 'Sonnet',
};
const modelProps = {
  value: '', availableModels: models, modelDisplayNames, contextWindows: { 'claude-sonnet-5-5': 200000, 'claude-haiku-4-5': 1000000 },
  modelAliases: [{ id: 'opus', resolvesTo: 'claude-opus-5-5' }, { id: 'sonnet', resolvesTo: 'claude-sonnet-5-5' }, { id: 'best' }],
};

const agent = (name: string, displayName: string, more: object = {}) => ({
  name, displayName, found: true, path: `/bin/${name}`, version: '1', defaultPermission: 'default',
  permissions: [{ mode: 'default', label: 'Ask first' }, { mode: 'plan', label: 'Plan' }], ...more,
});
const agentList = [
  agent('claude', 'Claude Code', {
    supportsSummarize: true,
    capabilities: { supportsModelOverride: true, models: ['claude-opus-5-5', 'claude-sonnet-5'], effortLevels: ['low', 'high'], modelDisplayNames: { 'claude-opus-5-5': 'Opus 5.5' } },
  }),
  agent('codex', 'Codex', { capabilities: { supportsModelOverride: false, effortLevels: ['minimal'] } }),
];
const project = (id: string, name: string, more: object = {}) => ({
  id, name, path: `/work/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: '2026-11-02T09:00:00.000Z', created_at: '2026-11-02T09:00:00.000Z', ...more,
});
const lane = {
  id: 'lane', name: 'To Do', description: null, role: 'todo', position: 0, color: '#fff', icon: null, is_archived: false, is_ghost: false, permission_mode: null,
  auto_spawn: false, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: false, first_message: null, first_message_filter: null,
  first_message_condition: null, plan_exit_target_id: null, plan_approval: 'user', agent_override: null, model_override: null, effort_override: null,
  handoff_context: false, session_target: 'main', session_spawn_strategy: 'resume', max_agents: null, created_at: '2026-11-02T09:00:00.000Z',
};
const boardProfiles = [{ id: 'fast', name: 'Fast', columns: {} }, { id: 'deep', name: 'Deep', columns: {} }];
const sample = project('p', 'Sample');
const board: State = {
  project: sample, projects: [sample, project('q', 'Other', { position: 1 })], groups: [], swimlanes: [lane], boardProfiles, agentList, worktreesEnabled: true,
  defaultBaseBranch: 'main', permissionMode: 'acceptEdits',
};

const branches = [{ name: 'main', local: false }, { name: 'Feature/Login', local: true }, { name: 'fix-login', local: false }, { name: 'release', local: true }];
const listed: Answers = { 'git.listBranches': ok(branches) };
const sha = '0123456789abcdef0123456789abcdef01234567';
const probe = { exists: true, isDirectory: true, isGitRepo: true, isInsideWorktree: false, hasCommits: true, currentBranch: 'main', suggestedName: 'p', alreadyRegisteredProjectId: 'p' };
const known: Answers = { ...listed, 'projects.probePath': ok(probe) };

/** Longer than any menu is high. The names are letters, because a model whose name has digits reads as a version. */
const many = [...'abcdefghijklmnopqrstuvwxyzabcdefghijklmn'].map((letter, index) => `sample-${index < 26 ? 'a' : 'b'}${letter}`);
const lists: Walk[] = [
  { name: 'many options', draw: 'combobox', props: { value: 'sample-ac', options: many.map((name) => ({ value: name, label: name })) }, steps: [
    { click: 'combobox-toggle' }, { key: 'ArrowDown' }, { key: 'Escape' }, { click: 'combobox-toggle' },
  ] },
  { name: 'many fonts', draw: 'font', props: { value: 'sample-ac', fonts: many }, steps: [{ focus: 'font-combobox' }, { key: 'ArrowDown' }, { key: 'Escape' }, { focus: 'font-combobox' }] },
  { name: 'many models', draw: 'model', props: { value: '', availableModels: many }, steps: [{ focus: 'model-combobox' }, { key: 'ArrowDown' }, { key: 'Escape' }] },
  { name: 'many branches', draw: 'branch', props: { value: '', defaultBranch: 'main', variant: 'input' }, answers: { 'git.listBranches': ok(many.map((name) => ({ name, local: false }))) }, steps: [
    { click: 'branch-picker-input' }, { key: 'Escape' }, { click: 'branch-picker-input' },
  ] },
];
const combobox: Walk[] = [
  { name: 'combobox keys', draw: 'combobox', props: { value: 'de', options: languages }, steps: [
    { focus: 'combobox' }, { type: 'en' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }, { key: 'ArrowUp' }, { key: 'ArrowDown' }, { key: 'Enter' },
  ] },
  { name: 'combobox mouse', draw: 'combobox', props: { value: 'zh-cn', options: languages, hasIcon: true, className: 'w-full' }, steps: [
    { click: 'combobox-toggle' }, { click: 'combobox-toggle' }, { click: 'combobox-toggle' }, { click: 'combobox-option-de' }, { click: 'css:[aria-label="Clear"]' }, { press: 'page' },
  ] },
  { name: 'combobox escape', draw: 'combobox', props: { value: '', options: languages, placeholder: 'Agent default', placeholderVariant: 'muted' }, steps: [
    { focus: 'combobox' }, { type: 'nothing here' }, { key: 'Escape' }, { type: 'da' }, { key: 'ArrowDown' }, { key: 'Escape' }, { key: 'Enter' },
  ] },
  { name: 'combobox disabled', draw: 'combobox', props: { value: 'en', options: languages, disabled: true, allowClear: false }, steps: [{ click: 'combobox-toggle' }] },
];

const fonts: Walk[] = [
  { name: 'font keys', draw: 'font', props: { value: 'Consolas', fonts: ['Consolas', 'Courier New', 'JetBrains Mono'] }, steps: [
    { focus: 'font-combobox' }, { type: 'mono' }, { key: 'ArrowDown' }, { key: 'Enter' }, { focus: 'font-combobox' }, { type: '' }, { type: 'Own Font' }, { key: 'Enter' },
  ] },
  { name: 'font mouse', draw: 'font', props: { value: '', fonts: ['Consolas', 'Courier New'] }, steps: [
    { click: 'css:[aria-label="Open dropdown"]' }, { click: 'font-combobox-option-Courier New' }, { focus: 'font-combobox' }, { key: 'Escape' },
  ] },
];

const model: Walk[] = [
  { name: 'model mouse', draw: 'model', props: { ...modelProps, value: 'claude-sonnet-5' }, steps: [
    { click: 'css:[aria-label="Open dropdown"]' }, { click: 'css:[data-model-pinned-toggle]' }, { click: 'css:[data-model-pinned-toggle]' }, { click: 'css:[data-model-1m]' },
    { click: 'css:[aria-label="Open dropdown"]' }, { click: 'css:[data-model-alias="opus"]' }, { click: 'css:[aria-label="Clear"]' }, { press: 'page' },
  ] },
  { name: 'model keys', draw: 'model', props: modelProps, steps: [
    { focus: 'model-combobox' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowRight' }, { key: 'ArrowDown' }, { key: 'ArrowUp' },
    { key: 'ArrowRight' }, { key: 'ArrowLeft' }, { key: 'Escape' },
  ] },
  { name: 'model typed', draw: 'model', props: { ...modelProps, placeholder: 'Agent default', placeholderVariant: 'muted' }, steps: [
    { focus: 'model-combobox' }, { type: '4-5-2025' }, { type: 'Opus 5.5' }, { key: 'Enter' }, { type: 'sonnet 5' }, { press: 'page' }, { focus: 'model-combobox' }, { type: 'zzz' }, { key: 'Escape' },
  ] },
  { name: 'model none', draw: 'model', props: { value: '', availableModels: [] }, steps: [{ focus: 'model-combobox' }, { type: 'my-model' }, { key: 'Enter' }] },
];

const icons: Walk[] = [
  { name: 'icons', draw: 'icons', props: { selectedIcon: 'rocket', accentColor: '#22c55e', usedIcons: ['anchor'] }, steps: [
    { wait: 600 }, { type: 'rock' }, { click: 'css:[aria-label="None"]' }, { click: 'css:[aria-label="Rocket"]' }, { focus: 'css:[data-base-dialog] input' }, { type: 'anchor' }, { click: 'css:[aria-label="Anchor"]' },
    { focus: 'css:[data-base-dialog] input' }, { type: 'no such icon' }, { key: 'Escape' }, { wait: 300 },
  ] },
  { name: 'icons renamed', draw: 'icons', props: { selectedIcon: 'triangle-alert', usedIcons: [] }, steps: [{ wait: 600 }, { type: 'triangle' }] },
  { name: 'icons required', draw: 'icons', props: { selectedIcon: null, hideNone: true, usedIcons: [] }, steps: [{ wait: 600 }, { type: 'arrow up' }] },
];

const picker = { value: '', defaultBranch: 'main' };
const branch: Walk[] = [
  { name: 'branch chip', draw: 'branch', props: picker, answers: listed, steps: [
    { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'LOGIN' }, { click: 'css:[data-testid="branch-picker-dropdown"] button' }, { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'x' }, { key: 'Enter' },
    { key: 'Escape' }, { click: 'branch-picker-chip' }, { press: 'page' },
  ] },
  { name: 'branch back to default', draw: 'branch', props: { ...picker, value: 'release' }, answers: listed, steps: [
    { click: 'branch-picker-chip' }, { click: 'css:[data-testid="branch-picker-dropdown"] button' }, { click: 'branch-picker-chip' }, { click: 'branch-picker-chip' },
  ] },
  { name: 'branch input', draw: 'branch', props: { ...picker, variant: 'input', projectId: 'q' }, answers: listed, steps: [
    { click: 'branch-picker-input' }, { click: 'css:[data-testid="branch-picker-dropdown"] button' },
  ] },
  { name: 'branch subtitle', draw: 'branch', props: { ...picker, variant: 'subtitle' }, answers: listed, steps: [{ click: 'branch-picker-chip' }] },
  { name: 'branch slow', draw: 'branch', props: { ...picker, acceptsTypedRef: true }, steps: [{ click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'v1' }, { key: 'Enter' }] },
  { name: 'branch late', draw: 'branch', props: picker, answers: { 'git.listBranches': late(600, branches) }, steps: [
    { click: 'branch-picker-chip' }, { key: 'Escape' }, { wait: 800 }, { click: 'branch-picker-chip' }, { wait: 800 },
  ] },
  { name: 'branch late check', draw: 'branch', props: { ...picker, variant: 'segment', acceptsTypedRef: true }, answers: { ...listed, 'git.resolveRef': late(600, { ok: true, kind: 'tag', sha }) }, steps: [
    { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'v4.0' }, { key: 'Enter' }, { key: 'Escape' }, { wait: 800 },
    { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'v4.1' }, { key: 'Enter' }, { type: 'v4' }, { wait: 800 },
  ] },
  { name: 'branch refused', draw: 'branch', props: picker, answers: { 'git.listBranches': refused('git:list-branches', 'fatal: detected dubious ownership\n  in repository') }, steps: [
    { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'x' },
  ] },
  { name: 'branch failed', draw: 'branch', props: picker, answers: { 'git.listBranches': { error: 'git is gone' } }, steps: [{ click: 'branch-picker-chip' }] },
  { name: 'branch typed', draw: 'branch', props: { ...picker, variant: 'segment', acceptsTypedRef: true },
    answers: { ...listed, 'git.resolveRef': ok({ ok: false, reason: 'not-a-base', error: 'fatal: no' }) }, steps: [
      { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: ' v2.0 ' }, { key: 'Enter' }, { type: 'v2.1' }, { answers: { 'git.resolveRef': ok({ ok: true, kind: 'tag', sha }) } }, { click: 'branch-picker-use-typed' },
      { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'release' }, { key: 'Enter' },
    ] },
  { name: 'branch check gone', draw: 'branch', props: { ...picker, variant: 'segment', acceptsTypedRef: true }, answers: listed, steps: [
    { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'v3.0' }, { key: 'Enter' }, { type: 'v3' }, { type: 'v3.0' }, { key: 'Escape' },
  ] },
  { name: 'branch commit', draw: 'branch', props: { ...picker, value: sha, variant: 'segment', acceptsTypedRef: true }, answers: { 'git.resolveRef': ok({ ok: true, kind: 'commit', sha }) } },
  { name: 'branch anchored', draw: 'branch', props: { ...picker, isAnchored: true }, answers: listed, steps: [
    { click: 'anchor' }, { key: 'Escape' }, { click: 'anchor' }, { click: 'css:[data-testid="branch-picker-dropdown"] button + button' }, { click: 'anchor' }, { click: 'anchor' },
  ] },
];

const rows: Walk[] = [
  { name: 'branch row', draw: 'branch-row', width: 780, props: { isEditable: true, baseBranch: '', defaultBaseBranch: 'main', effectiveWorktree: true, branchPlaceholder: 'fix-login-1a2b', branchHint: 'Runs in a worktree' },
    answers: listed, steps: [{ focus: 'custom-branch-name-input' }, { type: 'fix/login' }, { click: 'worktree-option-project' }, { click: 'worktree-option-worktree' }, { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'rel' }] },
  { name: 'branch row blocked', draw: 'branch-row', width: 780, props: { baseBranch: '', defaultBaseBranch: 'main', effectiveWorktree: false, fixedBranchName: 'fix/a-long-name-of-a-branch', worktreeBlocker: 'no-commits' }, answers: listed,
    steps: [{ click: 'worktree-option-worktree' }, { focus: 'worktree-option-project' }] },
  { name: 'placement', draw: 'placement', props: { value: 'worktree', blockedReason: null }, steps: [{ click: 'worktree-option-project' }, { key: 'ArrowLeft' }, { key: 'ArrowRight' }] },
  { name: 'run', draw: 'run', width: 780, props: { runMode: 'column_settings' }, state: board, steps: [
    { choose: ['task-profile-select', 'deep'] }, { click: 'task-advanced-toggle' }, { click: 'task-agent-override-toggle' }, { click: 'task-agent-override-option-codex' }, { choose: ['task-effort-override', 'minimal'] },
    { choose: ['task-permission-override', 'plan'] }, { click: 'task-run-mode-profile' },
  ] },
  { name: 'run models', draw: 'run', width: 780, props: { runMode: 'agent_override' }, state: board, answers: { 'agents.list': ok(agentList) }, steps: [
    { focus: 'task-model-override' }, { type: 'opus' }, { key: 'ArrowDown' }, { key: 'Enter' }, { click: 'task-agent-edit' },
  ] },
  { name: 'run edit profiles', draw: 'run', width: 780, props: { runMode: 'column_settings' }, state: board, steps: [{ click: 'task-profile-edit' }] },
  { name: 'run agent resets', draw: 'run', width: 780, props: { runMode: 'agent_override' }, state: board, answers: { 'agents.list': ok(agentList) }, steps: [
    { focus: 'task-model-override' }, { type: 'opus' }, { key: 'ArrowDown' }, { key: 'Enter' }, { choose: ['task-effort-override', 'high'] }, { focus: 'task-model-override' }, { key: 'Escape' },
    { click: 'task-agent-override-toggle' }, { click: 'task-agent-override-option-codex' },
  ] },
  { name: 'run project defaults', draw: 'run', width: 780, props: { runMode: 'agent_override' },
    state: { ...board, project: project('p', 'Sample', { default_model: 'claude-opus-5-5', default_effort: 'high' }), swimlanes: [lane, { ...lane, id: 'other', position: 1, model_override: 'claude-sonnet-5' }] } },
  { name: 'run no agent', draw: 'run', width: 780, props: { runMode: 'agent_override' }, state: { ...board, agentList: [] } },
  { name: 'run no profiles', draw: 'run', width: 780, props: { runMode: 'column_settings' }, state: { ...board, boardProfiles: [], agentList: [] } },
  { name: 'limit', draw: 'limit', props: { overage: 1234 } },
];

const left = (id: string, more: object = {}) => ({ id, taskId: 'a', taskTitle: 'Fix login', pid: 48211, label: 'node (vite)', outcome: 'stopped', reason: null, place: 'worktree', ...more });
const kept = { outcome: 'kept', reason: 'shared' };
const report = (processes: object[], stoppingEnabled = true) => ({ id: 'r', stoppingEnabled, processes, reportedAt: '2026-11-02T09:00:00.000Z' });
const leftover: Walk[] = [
  { name: 'leftover stop', draw: 'leftover', state: { report: report([left('1', kept), left('2', kept), left('3', { taskId: 'b', taskTitle: 'Add menu' })]), openReport: 'r' },
    answers: { 'leftoverProcesses.stop': ok('stopped'), 'leftoverProcesses.check': ok([]) }, steps: [
      { click: 'leftover-process-stop' }, { answers: { 'leftoverProcesses.stop': { error: 'access denied' } } }, { click: 'leftover-process-stop' }, { click: 'leftover-processes-close' }, { wait: 300 },
    ] },
  { name: 'leftover late stop', draw: 'leftover', state: { report: report([left('1', kept), left('2', kept)]), openReport: 'r' },
    answers: { 'leftoverProcesses.stop': late(900, 'stopped'), 'leftoverProcesses.check': ok([]) }, steps: [
      { click: 'leftover-process-stop' }, { wait: 1000 }, { click: 'leftover-process-stop' }, { key: 'Escape' }, { wait: 300 }, { wait: 1000 }, { set: { openReport: 'r' } },
    ] },
  { name: 'leftover reasons', draw: 'leftover', state: { report: report(['window', 'multiplexer', 'shared', 'outside'].map((reason) => left(reason, { outcome: 'kept', reason }))), openReport: 'r' },
    answers: { 'leftoverProcesses.stop': ok('stopped'), 'leftoverProcesses.check': ok([]) }, steps: [{ click: 'leftover-process-stop' }] },
  { name: 'leftover ended', draw: 'leftover', state: { report: report([left('1', kept)]), openReport: 'r' }, answers: { 'leftoverProcesses.stop': ok('ended'), 'leftoverProcesses.check': ok([]) }, steps: [{ click: 'leftover-process-stop' }] },
  { name: 'leftover checked', draw: 'leftover', state: { report: report([left('1', kept), left('2', kept)]), openReport: 'r' }, answers: { 'leftoverProcesses.check': ok(['1']) } },
  { name: 'leftover off', draw: 'leftover', state: { report: report([left('1', kept)], false), openReport: 'r' }, steps: [{ click: 'css:[data-testid="leftover-processes-stopping-off"] button' }, { wait: 300 }] },
  { name: 'leftover opens later', draw: 'leftover', state: { report: report([left('1')]) }, steps: [{ set: { openReport: 'r' } }, { key: 'Escape' }, { wait: 300 }] },
];

const gone = project('gone', 'Gone');
const missing: Walk[] = [
  { name: 'missing found', draw: 'missing', state: { ...board, project: null, missingPathProject: gone },
    answers: { 'dialog.selectFolder': ok('/found'), 'projects.relocate': ok({ project: { ...gone, path: '/found' }, warnings: [] }) },
    steps: [{ click: 'text:Locate Folder...' }, { wait: 300 }] },
  { name: 'missing late', draw: 'missing', state: { ...board, project: null, missingPathProject: gone },
    answers: { 'dialog.selectFolder': late(900, '/found'), 'projects.relocate': ok({ project: { ...gone, path: '/found' }, warnings: [] }) },
    steps: [{ click: 'text:Locate Folder...' }, { key: 'Escape' }, { wait: 300 }, { wait: 1000 }] },
  { name: 'missing not chosen', draw: 'missing', state: { missingPathProject: gone }, answers: { 'dialog.selectFolder': ok(null) }, steps: [{ click: 'text:Locate Folder...' }, { click: 'text:Cancel' }, { wait: 300 }] },
  { name: 'missing refused', draw: 'missing', state: { missingPathProject: gone }, answers: { 'dialog.selectFolder': ok('/found'), 'projects.relocate': refused('project:relocate', 'the folder is another project') },
    steps: [{ click: 'text:Locate Folder...' }, { key: 'Escape' }, { wait: 300 }] },
];

const host = (id: string, name: string, state: string) => ({
  host: { id, name, destination: id, key_path: null, key_created: false, created_at: '2026-11-02T09:00:00.000Z', removed_at: null, reveal_pending: false }, state, detail: null, since: null, projectCount: 0,
});
const hosts = [host('h', 'Build box', 'connected'), host('i', 'Old box', 'unreachable')];
const folders = (path: string, names = ['api', 'app', 'docs'], more: object = {}) => ({
  path, insideHome: true, exists: true, truncated: false, entries: names.map((name, index) => ({ name, isGitRepo: index % 2 === 0 })), ...more,
});
const remote = { hosts, addProject: { hostId: 'h' }, projects: [] };
const home: Answers = { 'ssh.listDirectories': ok(folders('/home/dev')) };
const addProject: Walk[] = [
  { name: 'add chooser', draw: 'add-project', state: { hosts, addProject: 'chooser' }, answers: { 'dialog.selectFolder': ok(null) }, steps: [{ click: 'add-project-this-computer' }, { wait: 300 }] },
  { name: 'add chooser host', draw: 'add-project', state: { hosts, addProject: 'chooser' }, answers: home, steps: [{ click: 'add-project-host' }, { wait: 300 }, { set: { hosts: [host('h', 'Build box', 'reconnecting')] } }, { wait: 300 }, { click: 'add-remote-project-cancel' }, { wait: 300 }] },
  { name: 'add suggestions', draw: 'add-project', state: remote, answers: home, steps: [
    { wait: 300 }, { type: 'ap' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }, { key: 'Enter' }, { answers: { 'ssh.listDirectories': ok(folders('/home/dev/api', ['src'])) } }, { wait: 300 },
    { key: 'Escape' }, { type: '~/api/s' }, { click: 'add-remote-project-suggestion' }, { focus: 'add-remote-project-name' }, { type: 'Mine' },
  ] },
  { name: 'add browse', draw: 'add-project', state: remote, answers: home, steps: [
    { click: 'add-remote-project-browse' }, { wait: 300 }, { click: 'add-remote-project-browse' }, { answers: { 'ssh.listDirectories': ok(folders('/home/dev/api', [])) } }, { click: 'add-remote-project-browse-entry' },
    { answers: { 'ssh.listDirectories': { error: 'permission denied' } } }, { click: 'add-remote-project-crumb' }, { click: 'add-remote-project-browse-cancel' }, { answers: home }, { click: 'add-remote-project-browse' },
    { click: 'add-remote-project-browse-choose' }, { wait: 300 },
  ] },
  { name: 'add missing folder', draw: 'add-project', state: remote, answers: { ...home, 'ssh.probeRemoteFolder': ok({ exists: false, path: '/home/dev/nope', isGitRepo: false }) }, steps: [
    { wait: 300 }, { type: '~/nope' }, { key: 'Enter' }, { answers: { 'ssh.probeRemoteFolder': { error: 'connection lost' } } }, { click: 'add-remote-project-submit' },
  ] },
  { name: 'add late folders', draw: 'add-project', state: remote, answers: { 'ssh.listDirectories': late(900, folders('/home/dev')) }, steps: [
    { wait: 300 }, { answers: { 'ssh.listDirectories': ok(folders('/home/dev/api', ['src'])) } }, { type: '~/api/' }, { wait: 300 }, { wait: 1000 }, { type: '~/api/s' },
  ] },
  { name: 'add gone meanwhile', draw: 'add-project', state: remote, steps: [{ wait: 300 }, { type: '~/api' }, { key: 'Enter' }, { key: 'Escape' }, { wait: 300 }, { wait: 1000 }],
    answers: { ...home, 'ssh.probeRemoteFolder': late(900, { exists: true, path: '/home/dev/api', isGitRepo: true }), 'projects.create': ok(project('new', 'api')) } },
  { name: 'add done', draw: 'add-project', state: remote, steps: [
    { type: '~/code/api' }, { answers: { 'ssh.probeRemoteFolder': ok({ exists: true, path: '/home/dev/code/api', isGitRepo: true }) } }, { click: 'add-remote-project-submit' }, { wait: 300 },
  ], answers: { 'projects.create': ok(project('new', 'api')) } },
  { name: 'add in flight', draw: 'add-project', state: remote, answers: { ...home, 'ssh.listDirectories': { error: 'ssh: could not connect' } }, steps: [
    { wait: 300 }, { type: '~/api' }, { focus: 'add-remote-project-name' }, { key: 'Enter' }, { key: 'Escape' }, { wait: 300 },
  ] },
];

const nothing = Object.fromEntries([
  'agent', 'session_id', 'worktree_path', 'worktree_folder', 'worktree_skip_reason', 'branch_name', 'pr_number', 'pr_url', 'pr_state', 'pr_merge_readiness', 'pr_head_sha', 'pr_head_branch',
  'pr_head_repository', 'pr_maintainer_can_push', 'pr_head_local_sha', 'head_sha', 'pushed_branch', 'external_id', 'external_source', 'external_url', 'base_branch', 'resolved_base_branch',
  'use_worktree', 'model_override', 'effort_override', 'agent_override', 'permission_mode', 'auto_command', 'auto_command_state', 'auto_command_text', 'auto_command_error', 'auto_command_at',
  'detail_view_state', 'profile_id', 'workflow_id', 'workflow_project_id', 'route_start_swimlane_id', 'route_last_swimlane_id', 'canvas_x', 'canvas_y', 'plan_approval', 'archived_at',
].map((name) => [name, null]));
const task = {
  ...nothing, id: 't', display_id: 7, title: 'Fix login', description: '', issue_links: [], artifacts: [], swimlane_id: 'lane', position: 0, labels: [], priority: 0, run_mode: 'column_settings',
  automations_disabled: false, skipped_swimlane_ids: [], wait_swimlane_ids: [], attachment_count: 0, created_at: '2026-11-02T09:00:00.000Z', updated_at: '2026-11-02T09:00:00.000Z',
};
const changes: Walk[] = [
  { name: 'changes no project', draw: 'changes', props: { task }, state: { project: null }, steps: [{ key: 'Escape' }, { wait: 300 }] },
];

const image = { name: 'shot.png', type: 'image/png', base64: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==' };
const note = { name: 'notes.txt', type: 'text/plain', base64: 'SGk=' };
const created: Answers = { ...known, 'tasks.create': ok({ ...task, id: 'new' }) };
const title = 'css:[data-testid="new-task-dialog"] input[placeholder="Task title"]';
const plain = { base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null };
const planned = { title: 'Planned', description: 'Do it', labels: ['ui', 'api'], priority: 2, project_id: 'p', existing_task_id: null, ...plain };
const newTask: Walk[] = [
  { name: 'task create', draw: 'new-task', state: board, answers: created, steps: [
    { wait: 100 }, { key: 'Mod+s' }, { type: 'Fix login' }, { key: 'Mod+s' }, { wait: 300 },
  ] },
  { name: 'task create enter', draw: 'new-task', state: board, answers: { ...known, 'tasks.create': { error: 'disk I/O error' } }, steps: [{ type: 'Fix login' }, { key: 'Enter' }, { click: 'text:Create' }] },
  { name: 'task held key', draw: 'new-task', state: board, answers: known, steps: [{ type: 'Fix login' }, { key: 'Mod+s', repeats: true }, { key: 'Mod+s' }, { key: 'Mod+s' }] },
  { name: 'task saved after close', draw: 'new-task', state: board, answers: { ...known, 'tasks.create': late(1500, { ...task, id: 'new' }) }, steps: [
    { type: 'Fix login' }, { key: 'Mod+s' }, { key: 'Escape' }, { click: 'text:Discard' }, { wait: 300 }, { set: { open: true } }, { type: 'Second' }, { wait: 1700 },
  ] },
  { name: 'task keys that save nothing', draw: 'new-task', state: board, answers: known, steps: [
    { focus: 'task-description' }, { key: 'Mod+s' }, { drop: [image] }, { wait: 200 }, { type: 'x' }, { click: 'attachment-open' }, { key: 'Mod+s' }, { key: 'Escape' },
    { focus: 'custom-branch-name-input' }, { type: 'bad name' }, { key: 'Mod+s' }, { focus: 'custom-branch-name-input' }, { type: '' }, { key: 'Escape' }, { key: 'Mod+s' }, { click: 'text:Keep editing' },
  ] },
  { name: 'task menu escape', draw: 'new-task', state: board, answers: known, steps: [
    { type: 'x' }, { click: 'branch-picker-chip' }, { key: 'Escape' }, { click: 'task-advanced-toggle' }, { click: 'task-agent-override-toggle' }, { key: 'Escape' }, { key: 'Escape' },
  ] },
  { name: 'task agent edit', draw: 'new-task', state: board, answers: known, steps: [{ type: 'x' }, { click: 'task-advanced-toggle' }, { click: 'task-agent-edit' }, { key: 'Escape' }, { key: 'Mod+Shift+W' }] },
  { name: 'task closing', draw: 'new-task', state: board, answers: known, steps: [{ focus: title }, { keys: ['Escape', 'Mod+s'] }, { wait: 300 }] },
  { name: 'task label typed', draw: 'new-task', state: board, answers: created, steps: [{ type: 'Fix login' }, { focus: 'task-labels' }, { type: 'ui' }, { key: 'Mod+s' }, { wait: 300 }] },
  { name: 'task same placement', draw: 'new-task', state: board, answers: created, steps: [{ type: 'Fix login' }, { click: 'worktree-option-worktree' }, { key: 'Mod+s' }, { wait: 300 }] },
  { name: 'task in a worktree', draw: 'new-task', state: board, answers: { ...created, 'projects.probePath': ok({ ...probe, isInsideWorktree: true }) }, steps: [
    { wait: 100 }, { type: 'Fix login' }, { focus: 'worktree-option-project' }, { key: 'ArrowLeft' }, { key: 'Mod+s' }, { wait: 300 },
  ] },
  { name: 'task no worktrees', draw: 'new-task', state: { ...board, worktreesEnabled: false }, answers: known },
  { name: 'task pinned', draw: 'new-task', state: board, answers: { ...created, 'agents.list': ok(agentList) }, steps: [
    { type: 'Fix login' }, { click: 'task-advanced-toggle' }, { focus: 'task-model-override' }, { key: 'Escape' }, { type: 'opus' }, { key: 'ArrowDown' }, { key: 'Enter' }, { choose: ['task-effort-override', 'high'] },
    { choose: ['task-permission-override', 'plan'] }, { key: 'Mod+s' }, { wait: 300 },
  ] },
  { name: 'task profile', draw: 'new-task', state: board, answers: created, steps: [{ type: 'Fix login' }, { choose: ['task-profile-select', 'deep'] }, { key: 'Mod+s' }, { wait: 300 }] },
  { name: 'task other mode', draw: 'new-task', state: board, answers: known, steps: [{ click: 'task-advanced-toggle' }, { key: 'Escape' }] },
  { name: 'task discard', draw: 'new-task', state: board, answers: known, steps: [
    { type: 'x' }, { key: 'Escape' }, { key: 'Escape' }, { wait: 300 }, { key: 'Escape' }, { click: 'text:Discard' }, { wait: 300 },
  ] },
  { name: 'task close', draw: 'new-task', state: board, answers: known, steps: [{ key: 'Escape' }, { wait: 300 }] },
  { name: 'task cancel', draw: 'new-task', state: board, answers: known, steps: [{ type: 'x' }, { click: 'text:Cancel' }, { click: 'text:Keep editing' }, { wait: 300 }] },
  { name: 'task files', draw: 'new-task', state: board, answers: known, steps: [
    { drag: 'over' }, { drag: 'leave' }, { drop: [image, note] }, { wait: 200 }, { focus: 'task-description' }, { paste: [image] }, { wait: 300 }, { paste: [image, note] }, { wait: 300 },
    { click: 'attachment-open' }, { key: 'Escape' }, { click: 'attachment-open' }, { click: 'attachment-preview-overlay' }, { click: 'attachment-remove' }, { key: 'Escape' },
  ] },
  { name: 'task fields', draw: 'new-task', state: board, answers: created, steps: [
    { type: 'Fix login' }, { focus: 'task-description' }, { type: 'It breaks' }, { focus: 'custom-branch-name-input' }, { type: 'bad name' }, { click: 'text:Create' }, { focus: 'custom-branch-name-input' },
    { type: 'fix/login' }, { click: 'worktree-option-project' }, { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' }, { type: 'release' }, { key: 'Enter' }, { click: 'task-advanced-toggle' }, { click: 'text:Create' }, { wait: 300 },
  ] },
  { name: 'task maximize', draw: 'new-task', state: board, answers: known, steps: [{ click: 'css:[aria-label="Maximize dialog"]' }, { wait: 300 }] },
  { name: 'task no commits', draw: 'new-task', state: board, answers: { ...listed, 'projects.probePath': ok({ ...probe, hasCommits: false, currentBranch: null }) }, steps: [{ wait: 100 }] },
  { name: 'task remote agent', draw: 'new-task', state: { ...board, execution: { claude: { mode: 'remote', workingDirectory: '/srv/app' } } }, answers: known },
  { name: 'task too long', draw: 'new-task', state: board, answers: known, steps: [{ type: 'x' }, { focus: 'task-description' }, { type: 'a '.repeat(14_000) }, { key: 'Mod+s' }] },
  { name: 'task settings open', draw: 'new-task', state: board, answers: known, steps: [{ set: { boardManagerOpen: true } }, { key: 'Escape' }, { key: 'Mod+Shift+W' }, { set: { boardManagerOpen: false } }, { key: 'Escape' }, { wait: 300 }] },
  { name: 'plan new', draw: 'new-task', props: { workflow: { homeProjectId: 'p', saves: true } }, state: board, answers: known, steps: [{ type: 'Plan it' }, { drop: [note] }, { key: 'Mod+s' }, { wait: 300 }] },
  { name: 'plan edit', draw: 'new-task', props: { workflow: { title: 'Edit Task', submitLabel: 'Save', initial: planned, homeProjectId: 'p', saves: false } }, state: board, answers: known, steps: [
    { click: 'workflow-task-project-toggle' }, { click: 'workflow-task-project-option-p' }, { focus: title }, { type: 'Planned twice' }, { click: 'text:Save' }, { click: 'text:Cancel' },
  ] },
  { name: 'plan other board', draw: 'new-task', props: { workflow: { homeProjectId: 'p', saves: true } }, state: board, answers: known, steps: [
    { type: 'Plan it' }, { choose: ['task-profile-select', 'deep'] }, { click: 'workflow-task-project-toggle' }, { click: 'workflow-task-project-option-q' }, { click: 'branch-picker-chip' }, { focus: 'branch-picker-search' },
    { type: 'release' }, { key: 'Enter' }, { key: 'Mod+s' }, { wait: 300 },
  ] },
  { name: 'plan pinned', draw: 'new-task', props: { workflow: { title: 'Edit Task', submitLabel: 'Save', initial: { ...planned, profile_id: 'gone' }, homeProjectId: 'p', saves: true } }, state: board, answers: known, steps: [
    { choose: ['task-profile-select', 'deep'] }, { click: 'task-advanced-toggle' }, { choose: ['task-effort-override', 'high'] }, { click: 'text:Save' }, { wait: 300 },
  ] },
  { name: 'plan held', draw: 'new-task', props: { workflow: { homeProjectId: 'p', saves: true } }, state: { ...board, working: true }, answers: known, steps: [{ type: 'x' }, { key: 'Mod+s' }, { set: { working: false } }, { key: 'Mod+s' }, { wait: 300 }] },
];

const all: Walk[] = [...lists, ...combobox, ...fonts, ...model, ...icons, ...branch, ...rows, ...leftover, ...missing, ...addProject, ...changes, ...newTask];
export const walks = all;
