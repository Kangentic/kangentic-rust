/** What screens read from the stores and ask the main process: labels, models, git, base branches, new projects. */
import { play, type Step } from './page';
import { mount, type Mounted } from './hooks';
import { useAddProject } from '../../../../../src/renderer/hooks/useAddProject';
import { useAgentCapabilityResolution } from '../../../../../src/renderer/hooks/useAgentCapabilityResolution';
import { useAllExistingLabels } from '../../../../../src/renderer/hooks/useAllExistingLabels';
import { resolveBaseRef, shortRefLabel, useBaseRefKind, type BaseRefKind } from '../../../../../src/renderer/hooks/useBaseRefKind';
import { refreshGitWorkState, useGitWorkState, type GitWorkStateRequest } from '../../../../../src/renderer/hooks/useGitWorkState';
import { useKnownModels, useModelAliases, useModelContextWindows, useModelDisplayNames } from '../../../../../src/renderer/hooks/useKnownModels';
import { useLabelUsage } from '../../../../../src/renderer/hooks/useLabelUsage';
import { useLeftoverRecheck } from '../../../../../src/renderer/hooks/useLeftoverRecheck';
import { useLiveUsageAggregate } from '../../../../../src/renderer/hooks/useLiveUsageAggregate';
import { useBacklogStore } from '../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useLeftoverProcessesStore } from '../../../../../src/renderer/stores/leftover-processes-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { REPORTED_FAILURE_MARKER } from '../../../../../src/shared/error-reporting/reported-failure-marker';

const now = '2026-10-04T12:00:00.000Z';
/** The step `look` after each step writes down what shows then. */
export const looked = (steps: Step[]): Step[] => steps.flatMap((step): Step[] => [step, ['look']]);
/** What a hook gives when it is drawn once. */
const once = <Result>(hook: () => Result): Result => {
  const mounted = mount(hook, undefined);
  const result = mounted.result();
  mounted.unmount();
  return result;
};

const setConfig = (change: object): void => useConfigStore.setState({ config: { ...useConfigStore.getInitialState().config, ...change } } as never);

type Labels = { backlog: string[][]; tasks: string[][]; archived: string[][]; older: [string, number][]; colors: Record<string, string> };
const labels = ({ backlog, tasks, archived, older, colors }: Labels) => {
  const items = (lists: string[][]) => lists.map((list) => ({ labels: list }));
  useBacklogStore.setState({ items: items(backlog) } as never);
  useBoardStore.setState({ tasks: items(tasks), archivedTasks: items(archived), olderLabelCounts: older } as never);
  setConfig({ backlog: { ...useConfigStore.getInitialState().config.backlog, labelColors: colors } });
  return { usage: [...once(useLabelUsage)], names: once(useAllExistingLabels) };
};
const someLabels: Labels = { backlog: [['bug', 'ui'], []], tasks: [['bug'], ['Zebra']], archived: [['old', 'bug']], older: [['old', 4], ['older', 2]], colors: { bug: '#f00', unused: '#0f0' } };

const listed = (change: object = {}) => ({ name: 'claude', displayName: 'Claude Code', found: true, path: '/usr/bin/claude', version: '1.0.0', permissions: [], defaultPermission: 'default', ...change });
const models = (agent: string | null, agentList: object[], discoveredModelsByAgent: object, discoveredContextWindowsByAgent: object) => {
  useConfigStore.setState({ agentList } as never);
  setConfig({ discoveredModelsByAgent, discoveredContextWindowsByAgent });
  return { models: once(() => useKnownModels(agent)), aliases: once(() => useModelAliases(agent)), names: once(() => useModelDisplayNames(agent)), windows: once(() => useModelContextWindows(agent)) };
};
const claude = listed({ capabilities: { models: ['claude-opus-5-6', 'claude-Haiku-5-5', 'claude-haiku-5-5', 'Opus 5.6'], modelAliases: [{ id: 'opus', resolvesTo: 'claude-opus-5-6' }, { id: 'haiku' }], modelDisplayNames: { 'claude-opus-5-6': 'Opus 5.6' } } });

const capabilities = (agent: string | null, model: string | null, agentList: object[]) => {
  useConfigStore.setState({ agentList } as never);
  setConfig({});
  const { info, availableAgents, ...rest } = once(() => useAgentCapabilityResolution(agent, model));
  return { info: info?.name ?? null, available: availableAgents.map(({ name }) => name), ...rest };
};
const levels = { effortLevels: ['low', 'high'], effortLevelsByModel: { 'big-1': ['low', 'max'], 'small-1': [] } };
const onHost = (change: object = {}) => listed({ hostId: 'host-1', ...change });

const usage = (cost: number, input: number, output: number) => ({
  contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: input, totalOutputTokens: output, contextWindowSize: 0 },
  cost: { totalCostUsd: cost, totalDurationMs: 0 }, model: { id: 'm', displayName: 'M' },
});
const live = (sessionUsage: object, sessionIds: string[]) => {
  useSessionStore.setState({ sessionUsage } as never);
  return once(() => useLiveUsageAggregate(new Set(sessionIds)));
};

const head = { sha: 'aaa', localSha: 'bbb', branch: 'fix', repository: 'fork/repo', maintainerCanPush: true };
const checkout = (change: Partial<GitWorkStateRequest> = {}): GitWorkStateRequest => ({
  worktreePath: '/repo/wt', projectPath: '/repo', baseBranch: 'main', cutFromBranch: null, pushedBranch: null, prMerged: false, prHead: null, sessionId: 's1', onHost: false, ...change,
});
const work = (branch: string) => ({
  branch, onBaseBranch: false, uncommittedFileCount: 0, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 0, aheadOfBaseCount: 0, addsNothingToBase: false, hasRemote: true, pushTarget: null,
  pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null,
});
const playGitWork = (steps: Step[]) => play(steps, ({ note, dispatch, push }) => {
  useSessionStore.setState({ sessionActivity: {} } as never);
  type Props = { request: GitWorkStateRequest | null; enabled: boolean };
  const badges = new Map<string, Mounted<Props, { branch: string | null } | null>>();
  return {
    show: (name: string, request: GitWorkStateRequest | null, enabled = true) => {
      const known = badges.get(name);
      if (known) known.update({ request, enabled });
      else badges.set(name, mount((props: Props) => useGitWorkState(props.request, props.enabled), { request, enabled }));
    },
    hide: (name: string) => {
      badges.get(name)?.unmount();
      badges.delete(name);
    },
    activity: (sessionId: string, activity: string) => useSessionStore.setState((state) => ({ sessionActivity: { ...state.sessionActivity, [sessionId]: activity } }) as never),
    changed: (folder: string) => push('git.onDiffChanged', folder),
    focus: () => dispatch('focus'),
    refresh: refreshGitWorkState,
    look: () => note('shown', [...badges].map(([name, badge]) => [name, badge.result()?.branch ?? null])),
  };
});
const WORK = 'git.workState';
const shownA: Step[] = [['show', 'a', checkout()], ['wait', 0], ['answer', WORK, work('one')]];
const gitWork: Step[][] = [
  // A file change, a focus and a burst of both read once per three seconds.
  [...shownA, ['changed', '/other'], ['wait', 5000], ['changed', '/repo/wt'], ['changed', '/repo/wt'], ['focus'], ['wait', 0], ['answer', WORK, work('two')], ['focus'], ['wait', 2999], ['wait', 1], ['answer', WORK, work('three')]],
  // Two places show one checkout.
  [['show', 'a', checkout()], ['show', 'b', checkout()], ['wait', 0], ['answer', WORK, work('one')], ['hide', 'a'], ['changed', '/repo/wt'], ['wait', 3000], ['answer', WORK, work('two')], ['hide', 'b'], ['changed', '/repo/wt'], ['wait', 5000], ['show', 'a', checkout()], ['wait', 0]],
  // Another key of the same folder keeps the badge, and another folder does not.
  [...shownA, ['show', 'a', checkout({ pushedBranch: 'pushed' })], ['wait', 0], ['answer', WORK, work('two')], ['show', 'a', checkout({ pushedBranch: 'pushed', prMerged: true })], ['show', 'a', checkout({ worktreePath: '/repo/other' })], ['wait', 0], ['answer', WORK, work('three')]],
  [...shownA, ['show', 'b', checkout({ prHead: head })], ['wait', 0], ['answer', WORK, work('two')], ['show', 'b', checkout({ prHead: { ...head, sha: 'ccc' } })], ['show', 'b', checkout({ prHead: { ...head, maintainerCanPush: null } })], ['show', 'b', checkout()], ['wait', 5000]],
  // Each part of what is asked makes it another question.
  [['show', 'a', checkout({ prHead: head })], ...[{ localSha: 'ddd' }, { branch: 'other' }, { repository: 'other/repo' }, { maintainerCanPush: false }, { maintainerCanPush: null }].map((change, index): Step => ['show', `head ${index}`, checkout({ prHead: { ...head, ...change } })]),
    ['show', 'cut', checkout({ cutFromBranch: 'next' })], ['show', 'pushed', checkout({ pushedBranch: 'fix' })], ['wait', 0], ...['one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight'].map((name): Step => ['answer', WORK, work(name)])],
  // Not on screen, and nothing to ask.
  [['show', 'a', checkout(), false], ['wait', 0], ['show', 'a', checkout()], ['wait', 0], ['answer', WORK, work('one')], ['show', 'a', checkout(), false], ['wait', 5000], ['show', 'a', checkout()], ['wait', 0], ['show', 'a', null], ['answer', WORK, work('two')]],
  // A read that is asked for while one runs.
  [['show', 'a', checkout()], ['wait', 0], ['changed', '/repo/wt'], ['wait', 3000], ['answer', WORK, work('one')], ['wait', 0], ['answer', WORK, work('two')], ['wait', 5000]],
  [['show', 'a', checkout()], ['wait', 0], ['changed', '/repo/wt'], ['wait', 3000], ['fail', WORK, 'host is away'], ['wait', 1000], ['answer', WORK, work('two')]],
  // Git could not say, which takes the badge away. A host that is away does not.
  [...shownA, ['changed', '/repo/wt'], ['wait', 3000], ['answer', WORK, null], ['changed', '/repo/wt'], ['wait', 3000], ['answer', WORK, work('two')], ['changed', '/repo/wt'], ['wait', 3000], ['fail', WORK, 'host is away']],
  // An action of the app: the read that ran before it does not count.
  [...shownA, ['changed', '/repo/wt'], ['wait', 3000], ['refresh', '/repo/wt'], ['answer', WORK, work('before')], ['answer', WORK, work('after')], ['refresh', '/repo'], ['refresh', '/repo/wt'], ['fail', WORK, 'busy'], ['wait', 5000]],
  [['show', 'a', checkout()], ['wait', 0], ['changed', '/repo/wt'], ['wait', 3000], ['refresh', '/repo/wt'], ['answer', WORK, work('before')], ['answer', WORK, work('after')], ['wait', 5000]],
  [['show', 'a', checkout({ worktreePath: null })], ['show', 'b', checkout({ worktreePath: null, baseBranch: 'next', cutFromBranch: 'main' })], ['wait', 0], ['answer', WORK, work('one')], ['answer', WORK, work('two')], ['refresh', '/repo']],
  // The end of a turn.
  [['activity', 's1', 'thinking'], ...shownA, ['wait', 5000], ['activity', 's1', 'permission'], ['wait', 0], ['answer', WORK, work('two')], ['activity', 's1', 'idle'], ['activity', 's1', 'thinking'], ['wait', 5000], ['activity', 's1', 'idle'], ['wait', 0]],
  [['activity', 's2', 'thinking'], ...shownA, ['wait', 5000], ['show', 'a', checkout({ sessionId: 's2' })], ['wait', 0], ['show', 'a', checkout({ sessionId: null })], ['wait', 0]],
  // On a host, whose folder nobody watches.
  [['show', 'a', checkout({ onHost: true })], ['wait', 0], ['answer', WORK, work('one')], ['wait', 5000], ['focus'], ['wait', 0], ['hide', 'a']],
  // It goes while it waits.
  [...shownA, ['focus'], ['hide', 'a'], ['wait', 5000], ['focus'], ['refresh', '/repo/wt'], ['wait', 5000]],
  [['show', 'a', checkout()], ['wait', 0], ['changed', '/repo/wt'], ['wait', 3000], ['hide', 'a'], ['answer', WORK, work('one')], ['wait', 5000], ['show', 'a', checkout()]],
];

const named = (kind: BaseRefKind['kind'], sha = 'abc') => ({ ok: true, kind, sha });
const missing = { ok: false, reason: 'not-a-base', error: 'no such base' };
const playBaseRefs = (steps: Step[]) => play(steps, ({ note }) => {
  const project = (id: string | null) => useProjectStore.setState({ currentProject: (id === null ? null : { id }) as never });
  project('a');
  type Props = { ref: string; projectId: string | null; enabled: boolean };
  const rows = new Map<string, Mounted<Props, BaseRefKind | null>>();
  return {
    ask: (name: string, ref: string, projectId: string | null, fetchTag?: boolean) => {
      resolveBaseRef(ref, projectId, fetchTag === undefined ? undefined : { fetchTag }).then((result) => note('answered', name, result), (error: Error) => note('failed', name, error.message));
    },
    show: (name: string, ref: string, projectId: string | null, enabled = true) => {
      const known = rows.get(name);
      if (known) known.update({ ref, projectId, enabled });
      else rows.set(name, mount((props: Props) => useBaseRefKind(props.ref, props.projectId, props.enabled), { ref, projectId, enabled }));
    },
    hide: (name: string) => {
      rows.get(name)?.unmount();
      rows.delete(name);
    },
    project,
    look: () => note('shown', [...rows].map(([name, row]) => [name, row.result()])),
  };
});
const REF = 'git.resolveRef';
// The original keeps its answers for as long as it runs, so every scene has names of its own.
const baseRefs: Step[][] = [
  [['ask', 'one', 'r1', 'a'], ['ask', 'two', 'r1', null], ['answer', REF, named('tag')], ['ask', 'three', 'r1', 'a', true], ['project', 'b'], ['ask', 'four', 'r1', null], ['answer', REF, named('branch')], ['ask', 'five', 'r1', 'a']],
  [['ask', 'one', 'r2', 'a'], ['answer', REF, missing], ['ask', 'two', 'r2', 'a'], ['fail', REF, 'gone'], ['ask', 'three', 'r2', 'a']],
  [['ask', 'fetches', 'r3', 'a', true], ['ask', 'local', 'r3', 'a'], ['ask', 'also local', 'r3', 'a', false], ['ask', 'also fetches', 'r3', 'a', true], ['answer', REF, named('tag', 'one')], ['answer', REF, named('tag', 'two')], ['ask', 'late', 'r3', 'a']],
  [['project', null], ['ask', 'one', 'r4', null], ['answer', REF, named('commit')], ['project', 'a'], ['ask', 'two', 'r4', null]],
  [['show', 'row', '  r5 ', 'a'], ['show', 'header', 'r5', null], ['answer', REF, named('commit')], ['show', 'late', 'r5', 'a'], ['show', 'row', 'r5b', 'a'], ['show', 'row', 'r5', 'a'], ['answer', REF, named('branch')], ['show', 'row', 'r5b', 'a']],
  [['show', 'row', 'r6', 'a', false], ['show', 'row', 'r6', 'a'], ['show', 'row', 'r6', 'a', false], ['answer', REF, named('tag')], ['show', 'row', 'r6', 'a'], ['show', 'row', '  ', 'a'], ['show', 'row', '', null]],
  [['show', 'row', 'r7', null], ['answer', REF, missing], ['show', 'row', 'r7', null], ['project', 'b'], ['show', 'row', 'r7', null], ['answer', REF, named('tag')], ['project', 'a'], ['show', 'row', 'r7', null], ['fail', REF, 'gone']],
  [['show', 'row', 'r8', 'a'], ['hide', 'row'], ['answer', REF, named('tag')], ['show', 'row', 'r8', 'a']],
  // No id is not the open project's.
  [['ask', 'one', 'r9', ''], ['ask', 'two', 'r9', null], ['answer', REF, named('tag')], ['answer', REF, named('branch')], ['ask', 'three', 'r9', 'a'], ['ask', 'four', 'r9', '']],
];

const leftover = (id: string, change: object = {}) => ({ id, taskId: 'task-a', taskTitle: 'Fix login', pid: 40000, label: 'node (vite)', outcome: 'kept', reason: null, place: 'worktree', ...change });
const reportOf = (id: string, reportedAt: string, ...processes: object[]) => ({ id, stoppingEnabled: true, processes, reportedAt });
const playRecheck = (steps: Step[]) => play(steps, ({ note }) => {
  useToastStore.setState({ toasts: [] });
  useLeftoverProcessesStore.setState({ reports: {}, reportToasts: {}, openReportId: null, stopStates: {} });
  let mounted: Mounted<void, void> | null = null;
  return {
    mount: () => { mounted = mount(useLeftoverRecheck, undefined); },
    unmount: () => mounted?.unmount(),
    leftover: (change: object) => useLeftoverProcessesStore.setState(change),
    toasts: (...ids: string[]) => useToastStore.setState({ toasts: ids.map((id) => ({ id })) as never }),
    look: () => {
      const { reportToasts, openReportId, stopStates } = useLeftoverProcessesStore.getState();
      note('shown', { reportToasts, openReportId, stopStates, toasts: useToastStore.getState().toasts.map(({ id }) => id) });
    },
  };
});
const CHECK = 'leftoverProcesses.check';
const fresh = reportOf('fresh', '2026-10-04T11:59:50.000Z', leftover('p1'), leftover('p2', { outcome: 'stopped' }));
const older = reportOf('older', '2026-10-04T11:50:00.000Z', leftover('p3'), leftover('p4', { outcome: 'failed' }));
const oneToast: Step[] = [['toasts', 't1'], ['leftover', { reports: { fresh }, reportToasts: { fresh: 't1' } }]];
const rechecks: Step[][] = [
  // It asks every 5 seconds in the first minute, then every 30.
  [['mount'], ...oneToast, ['wait', 4999], ['wait', 1], ['answer', CHECK, []], ['wait', 40000], ['answer', CHECK, []], ['wait', 5000], ['answer', CHECK, []], ['wait', 29999], ['wait', 1], ['answer', CHECK, ['p1']], ['wait', 60000]],
  [...oneToast, ['mount'], ['wait', 5000], ['fail', CHECK, 'gone'], ['wait', 5000], ['unmount'], ['answer', CHECK, []], ['wait', 60000]],
  [...oneToast, ['mount'], ['wait', 2000], ['unmount'], ['wait', 60000], ['leftover', { openReportId: 'fresh' }]],
  // A closed toast ends the questions, and an open list goes on.
  [['mount'], ...oneToast, ['toasts'], ['wait', 5000], ['leftover', { openReportId: 'fresh' }], ['answer', CHECK, []], ['wait', 5000], ['leftover', { openReportId: null }], ['answer', CHECK, []], ['wait', 60000]],
  // An older report waits longer, and a new one brings the question forward.
  [['mount'], ['toasts', 't1', 't2'], ['leftover', { reports: { older }, reportToasts: { older: 't2' } }], ['wait', 10000], ['leftover', { reports: { older, fresh }, reportToasts: { older: 't2', fresh: 't1' } }], ['wait', 5000], ['answer', CHECK, ['p1', 'p3', 'p9']], ['wait', 30000], ['answer', CHECK, ['p4']], ['wait', 60000]],
  // A list that opens asks at once, beside a question that runs.
  [['mount'], ...oneToast, ['wait', 5000], ['leftover', { reports: { older, fresh }, openReportId: 'older' }], ['answer', CHECK, []], ['wait', 60000], ['answer', CHECK, []], ['wait', 30000]],
  [['mount'], ['leftover', { reports: { older }, openReportId: 'older', stopStates: { p3: 'stopping', p4: 'stopped' } }], ['leftover', { stopStates: { p3: 'failed', p4: 'stopped' } }], ['wait', 30000]],
  // From one open list straight to another.
  [['mount'], ['leftover', { reports: { older, fresh }, openReportId: 'older' }], ['answer', CHECK, ['p3']], ['wait', 1000], ['leftover', { openReportId: 'fresh' }], ['wait', 30000]],
  // A toast whose programs are all gone closes.
  [['mount'], ['toasts', 't1', 't2', 't3'], ['leftover', { reports: { fresh, older }, reportToasts: { fresh: 't1', older: 't2', gone: 't3' } }], ['leftover', { stopStates: { p1: 'stopped' } }], ['leftover', { stopStates: { p1: 'stopped', p3: 'ended', p4: 'ended' } }], ['wait', 60000]],
  [['leftover', { reports: { older }, openReportId: 'older' }], ['mount'], ['wait', 29999], ['leftover', { openReportId: null }], ['leftover', { openReportId: 'older' }], ['answer', CHECK, []], ['wait', 30000]],
];

const probe = (change: object = {}) => ({ exists: true, isDirectory: true, isGitRepo: true, isInsideWorktree: false, hasCommits: true, currentBranch: 'main', suggestedName: 'Code', alreadyRegisteredProjectId: null, ...change });
const [SELECT, PROBE, GIT, OPEN, ADD] = ['dialog.selectFolder', 'projects.probePath', 'projects.ensureGit', 'projects.open', 'projects.openByPath'];
const playAddProject = (steps: Step[]) => play(steps, ({ note }) => {
  const { electronAPI: { projects } } = globalThis as unknown as { electronAPI: { projects: Record<string, (...values: unknown[]) => unknown> } };
  useProjectStore.setState({ probePath: projects.probePath, ensureGit: projects.ensureGit, openProject: projects.open, openProjectByPath: projects.openByPath } as never);
  useSshStore.setState({ hosts: [], openAddProjectChooser: () => note('chooser') } as never);
  useToastStore.setState({ addToast: ((toast: { variant: string; reported?: boolean }) => { note('toast', toast.variant === 'error' ? { ...toast, reported: toast.reported ?? false } : toast); return 'toast'; }) as never });
  const adding = mount(useAddProject, undefined);
  return {
    start: () => { void adding.result().startAddProject(); },
    'start here': () => { void adding.result().startLocalAddProject(); },
    hosts: (count: number) => useSshStore.setState({ hosts: Array.from({ length: count }, () => ({})) } as never),
  };
});
const picked: Step[] = [['start'], ['answer', SELECT, '/work/code'], ['answer', PROBE, probe()]];
const gitReady: Step[] = [...picked, ['answer', GIT, { ok: true, created: false, error: null }]];
const adds: Step[][] = [
  [['start'], ['answer', SELECT, null]],
  [['start'], ['answer', SELECT, '']],
  [['hosts', 1], ['start'], ['start here'], ['answer', SELECT, null], ['hosts', 0], ['start']],
  [['start'], ['answer', SELECT, '/work/code'], ['fail', PROBE, "Error invoking remote method 'project:probePath': Error: EACCES"]],
  [['start'], ['answer', SELECT, '/work/code'], ['fail', PROBE, `Error invoking remote method 'project:probePath': Error: broken${REPORTED_FAILURE_MARKER}`]],
  [['start'], ['answer', SELECT, '/work/code'], ['answer', PROBE, probe({ alreadyRegisteredProjectId: 'known', exists: false })], ['answer', OPEN, 'opened']],
  [['start'], ['answer', SELECT, '/work/code'], ['answer', PROBE, probe({ exists: false })]],
  [['start'], ['answer', SELECT, '/work/code'], ['answer', PROBE, probe({ isDirectory: false })]],
  [...gitReady, ['answer', ADD, { id: 'new' }]],
  [...gitReady, ['answer', ADD, null]],
  [...gitReady, ['fail', ADD, "Error invoking remote method 'project:openByPath': RefusalError: PROJECT_FOLDER_NOT_WRITABLE: EPERM"]],
  [...gitReady, ['fail', ADD, `Error invoking remote method 'project:openByPath': Error: database is locked${REPORTED_FAILURE_MARKER}`]],
  [...gitReady, ['fail', ADD, null]],
  [...picked, ['answer', GIT, { ok: true, created: true, error: null }], ['answer', ADD, { id: 'new' }]],
  [...picked, ['answer', GIT, { ok: true, created: true, error: null }], ['answer', ADD, null]],
  [...picked, ['answer', GIT, { ok: false, created: false, error: 'git is not installed' }], ['answer', ADD, { id: 'new' }]],
  [...picked, ['answer', GIT, { ok: false, created: false, error: 'git is not installed' }], ['answer', ADD, null]],
  [...picked, ['fail', GIT, 'gone'], ['answer', ADD, { id: 'new' }]],
];

export default {
  'label-usage': { call: labels, inputs: [[someLabels], [{ backlog: [], tasks: [], archived: [], older: [], colors: {} }], [{ ...someLabels, tasks: [['b', 'a', 'B', '\u{1F600}', '\uFFFD', 'é']], colors: { 'b': '#000', '\uFF5E': '#111' } }]] },
  'known-models': {
    call: models,
    inputs: [
      ['claude', [claude], { claude: ['claude-haiku-5-5', 'claude-fable-5-2', 'a-10', 'a-9', 'B-1', 'b-1'] }, { claude: { 'claude-opus-5-6': 1000000 } }],
      ['claude', [listed()], {}, {}], ['claude', [], { claude: ['only-cached'] }, {}], ['codex', [claude], { claude: ['x-1'] }, { claude: { 'x-1': 5 } }], [null, [claude], { claude: ['x-1'] }, {}], ['', [claude], {}, {}], ['', [claude], { '': ['x-1'] }, { '': { 'x-1': 5 } }],
      ['claude', [listed({ capabilities: { modelAliases: [] } })], {}, {}],
    ],
  },
  'agent-capabilities': {
    call: capabilities,
    inputs: [
      [null, null, [claude]], ['claude', null, [claude, listed({ name: 'codex' })]], ['claude', null, [claude, listed({ name: 'codex', found: false })]], ['codex', null, [claude]],
      ['claude', 'big-1', [listed({ capabilities: { ...levels, supportsModelOverride: true } })]],
      ...[null, '', 'big-1', 'small-1', 'other-1'].map((model) => ['claude', model, [listed({ capabilities: { ...levels, sessionEffortFollowsModel: true } })]] as const),
      ['claude', null, [onHost()]], ['claude', null, [onHost({ hostStatus: 'missing' })]], ['claude', null, [onHost({ hostStatus: 'unknown' })]], ['claude', null, [onHost({ unsupportedOnHost: true })]], ['claude', null, [onHost({ unsupportedOnHost: false })]],
      ['claude', null, [onHost({ capabilities: {} })]], ['claude', null, [onHost({ capabilities: { supportsModelOverride: false } })]],
    ],
  },
  'live-usage': { call: live, inputs: [[{}, ['s1']], [{ s1: usage(0.1, 10, 1), s2: usage(0.2, 20, 2), s3: usage(5, 500, 50) }, ['s1', 's2', 'gone']], [{ s1: usage(0.1, 10, 1) }, []]] },
  'short-ref-label': { call: shortRefLabel, inputs: (['commit', 'tag', 'branch', null, undefined] as const).flatMap((kind) => ['0123456789abcdef', 'ABCDEF12', 'abcdef1', 'main', '', 'f'.repeat(65)].map((ref) => [ref, kind] as const)) },
  'git-work-state': { call: playGitWork, inputs: gitWork.map((steps) => [looked(steps)]), now },
  'base-refs': { call: playBaseRefs, inputs: baseRefs.map((steps) => [looked(steps)]) },
  'leftover-recheck': { call: playRecheck, inputs: rechecks.map((steps) => [looked(steps)]), now },
  'add-project': { call: playAddProject, inputs: adds.map((steps) => [steps]) },
};
