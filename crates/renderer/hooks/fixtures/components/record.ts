/** The Command Terminal panel, the Branch row and dictation. The hooks import components, so `record.mjs` beside this file runs them. */
import { endings, play, type Step } from '../record/page';
import { mount } from '../record/hooks';
import { key } from '../record/keys';
import { agent, popOut, project, reset, terminal } from '../record/panels';
import { looked } from '../record/data';
import dictation from './dictation';
import { useBranchSettings, type UseBranchSettingsOptions } from '../../../../../src/renderer/hooks/useBranchSettings';
import { invalidateGitBranchesCache } from '../../../../../src/renderer/utils/git-branches';
import { invalidateProjectProbeCache } from '../../../../../src/renderer/utils/project-probe';
import { useCommandBar } from '../../../../../src/renderer/hooks/useCommandBar';
import { isPanelEnterSkipped, reopenCommandTerminalPanelAfterRestart } from '../../../../../src/renderer/components/command-bar/reopen-panel';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../src/renderer/stores/monitor-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../../src/renderer/stores/workflows-page-store';
import { commandWindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import type { Session } from '../../../../../src/shared/types';

const pages = {
  stats: { store: useUsageDashboardStore, flag: 'statsOpen' },
  monitor: { store: useMonitorStore, flag: 'monitorOpen' },
  'knowledge-graph': { store: useKnowledgeGraphStore, flag: 'graphOpen' },
  workflows: { store: useWorkflowsPageStore, flag: 'pageOpen' },
} as unknown as Record<string, { store: { setState: (state: object) => void }; flag: string }>;

const playBar = (steps: Step[]) => play(steps, ({ note, send }) => {
  reset();
  const set = useSessionStore.setState as (state: object) => void;
  useProjectStore.setState({ currentProject: project('a') });
  let settingsOpen = false;
  let isQuiet = false;
  useConfigStore.setState({
    leaveSettings: () => {
      if (settingsOpen) note('settings left');
      const wasOpen = settingsOpen;
      settingsOpen = false;
      return wasOpen;
    },
    saveCommandTerminalOpenProject: (id: string | null) => note('saved', id),
  } as never);
  useToastStore.setState({ addToast: ((toast: object) => { note('toast', toast); return 'toast'; }) as never });
  for (const [name, { store, flag }] of Object.entries(pages)) store.setState({ close: () => { store.setState({ [flag]: false }); note('page closed', name); } });
  // The panel gets its windows: one whose slot has no terminal goes.
  commandWindowManager.store.setState({
    windows: { stale: { id: 'stale', anchor: 'slot-9', kind: 'command-terminal' } },
    closeWindow: () => note('windows'),
    openWindow: () => 'new',
    arrangeTiles: () => undefined,
  } as never);
  const shown = () => {
    const { commandBarVisible, commandBarOpening, commandTerminalReveal, commandTerminalPromptLaunches } = useSessionStore.getState();
    return ['bar', commandBarVisible, commandBarOpening, commandTerminalReveal?.sessionId ?? null, commandTerminalPromptLaunches.map(({ promptId }) => promptId)];
  };
  let before = JSON.stringify(shown());
  endings.push(
    useSessionStore.subscribe(() => {
      const now = shown();
      if (JSON.stringify(now) === before) return;
      before = JSON.stringify(now);
      if (!isQuiet) note(...now);
    }),
    useUpdaterStore.subscribe((now, last) => { if (now.pageOpen !== last.pageOpen) note('updates', now.pageOpen); }),
  );
  let bar: { result: () => ReturnType<typeof useCommandBar> } = { result: () => { throw new Error('no bar'); } };
  return {
    mount: () => { bar = mount(useCommandBar, undefined); },
    open: (promptSessionId?: string) => bar.result().open(promptSessionId),
    close: () => bar.result().close(),
    launch: (projectId: string, promptId: string) => bar.result().launchBoardPrompt(projectId, promptId),
    press: () => send('keydown', key('P', { code: 'KeyP', ctrlKey: true, shiftKey: true })),
    project: (id: string | null) => useProjectStore.setState({ currentProject: id === null ? null : project(id) }),
    popped: popOut,
    page: (name: string, isOpen: boolean) => pages[name].store.setState({ [pages[name].flag]: isOpen }),
    updates: (pageOpen: boolean) => useUpdaterStore.setState({ pageOpen }),
    settings: (isOpen: boolean) => { settingsOpen = isOpen; },
    terminals: (...sessions: Session[]) => set({ sessions }),
    reveal: (projectId: string, sessionId: string) => set({ commandTerminalReveal: { projectId, sessionId } }),
    queue: (projectId: string, promptId: string) => useSessionStore.getState().requestCommandTerminalPromptLaunch(projectId, promptId),
    pending: () => useSessionStore.getState().setPendingOpenCommandTerminal(true),
    hide: () => useSessionStore.getState().requestHideCommandBar(),
    visible: (isVisible: boolean) => useSessionStore.getState().setCommandBarVisible(isVisible),
    /** A launch that finds its panel was open: the panel paints flat, and opens by the pending flag. */
    reopen: () => {
      const { electronAPI } = globalThis as unknown as { electronAPI: object };
      const { syncSessions, sessions } = useSessionStore.getState();
      isQuiet = true;
      Object.assign(globalThis, { electronAPI: { sessions: { waitForCommandTerminalRestore: () => { Object.assign(globalThis, { electronAPI }); return Promise.resolve(true); } } } });
      useConfigStore.setState({ globalConfig: { ...useConfigStore.getState().globalConfig, commandTerminalOpenProjectId: 'a' } } as never);
      useUpdaterStore.setState({ launchChecked: true, landing: false } as never);
      set({ syncSessions: () => Promise.resolve(true), sessions: [terminal('a', 1)] });
      void reopenCommandTerminalPanelAfterRestart('a').then(() => {
        isQuiet = false;
        set({ syncSessions, sessions });
      });
    },
    skipped: () => note('skipped', isPanelEnterSkipped()),
  };
});

const RESTORE = 'sessions.waitForCommandTerminalRestore';
const [SPAWN, FOCUS] = ['sessions.spawnTransient', 'popOut.focus'];
const opened: Step[] = [['mount'], ['open'], ['answer', RESTORE, true]];
const started = (projectId: string, slot = 1, more: object = {}) => ({ session: terminal(projectId, slot), slot: `slot-${slot}`, branch: 'main', ...more });
const bars: Step[][] = [
  [['mount'], ['project', null], ['open'], ['press']],
  [...opened, ['open'], ['answer', RESTORE, true], ['close'], ['press'], ['answer', RESTORE, false], ['press']],
  // The wait shows once it is long, and a second press does not start another.
  [['mount'], ['open'], ['wait', 149], ['open'], ['wait', 1], ['press'], ['fail', RESTORE, 'gone']],
  [['mount'], ['open'], ['wait', 200], ['close'], ['answer', RESTORE, true]],
  [['mount'], ['open'], ['close'], ['wait', 200], ['open'], ['answer', RESTORE, true], ['answer', RESTORE, true]],
  [['mount'], ['press'], ['wait', 200], ['hide'], ['press'], ['wait', 200], ['answer', RESTORE, true], ['answer', RESTORE, true]],
  // Another project while it waits, and back.
  [['mount'], ['open'], ['wait', 150], ['project', 'b'], ['answer', RESTORE, true], ['open'], ['project', 'a'], ['open'], ['answer', RESTORE, true], ['answer', RESTORE, true]],
  [...opened, ['reveal', 'a', 's1'], ['project', 'b'], ['reveal', 'b', 's2'], ['visible', true], ['project', 'c'], ['project', null]],
  [['reveal', 'b', 's2'], ...opened, ['project', 'b'], ['project', 'b']],
  // In a window of its own.
  [['popped', ['a']], ['mount'], ['open'], ['reveal', 'a', 's1'], ['open', 's2'], ['open', 's1'], ['press'], ['project', 'b'], ['open'], ['popped', ['a', 'b']], ['answer', RESTORE, true]],
  [['mount'], ['reveal', 'a', 's1'], ['open', 's1'], ['popped', ['a']], ['answer', RESTORE, true]],
  // Pages over the board and the settings.
  [['mount'], ['page', 'monitor', true], ['page', 'stats', true], ['updates', true], ['settings', true], ['press'], ['open'], ['answer', RESTORE, true]],
  [['mount'], ['page', 'workflows', true], ['reveal', 'a', 's1'], ['open', 's1'], ['answer', RESTORE, true]],
  [...opened, ['settings', true], ['press'], ['press'], ['settings', true], ['press'], ['answer', RESTORE, true]],
  // Asked for from outside: a notification, a deep link, a launch.
  [['mount'], ['project', null], ['pending'], ['project', 'b'], ['answer', RESTORE, true], ['hide'], ['hide']],
  [['pending'], ['mount'], ['answer', RESTORE, true]],
  [['hide'], ['visible', true], ['mount'], ['visible', false]],
  [['mount'], ['reopen'], ['skipped'], ['answer', RESTORE, true], ['skipped'], ['reveal', 'a', 's1'], ['close'], ['skipped']],
  [['mount'], ['reopen'], ['popped', ['a']], ['open'], ['skipped'], ['answer', RESTORE, true]],
  // Prompts.
  [['mount'], ['launch', 'b', 'p1'], ['launch', 'a', 'p1'], ['launch', 'a', 'p2'], ['answer', RESTORE, true]],
  [['mount'], ['launch', 'a', 'p1'], ['queue', 'b', 'p2'], ['close'], ['answer', RESTORE, true], ['answer', SPAWN, started('a')], ['answer', SPAWN, started('b')]],
  [['mount'], ['launch', 'a', 'p1'], ['page', 'stats', true], ['answer', RESTORE, true], ['fail', SPAWN, 'no terminal']],
  [['mount'], ['launch', 'a', 'p1'], ['project', 'b'], ['answer', SPAWN, started('a')], ['answer', RESTORE, true]],
  // The panel goes while a prompt waits for a slot, and one queued while an open waits stays.
  [...opened, ['queue', 'a', 'p1'], ['visible', false], ['answer', SPAWN, started('a')]],
  [...opened, ['visible', false], ['open'], ['queue', 'a', 'p1'], ['visible', true], ['visible', false], ['answer', RESTORE, true]],
  [['mount'], ['page', 'stats', true], ['queue', 'b', 'p1'], ['open'], ['answer', RESTORE, true]],
  [['mount'], ['terminals', terminal('a', 1), terminal('a', 2, { status: 'queued' }), terminal('a', 3, { status: 'exited' }), terminal('b', 1), agent('a', 'one')], ['launch', 'a', 'p1'], ['launch', 'a', 'p2'], ['launch', 'a', 'p3']],
  [['mount'], ['terminals', terminal('a', 1), terminal('a', 2), terminal('a', 3), terminal('a', 4)], ['launch', 'a', 'p1'], ['project', null], ['launch', 'a', 'p1']],
  // A prompt that waits for another project takes no slot of this one.
  [['mount'], ['terminals', terminal('a', 1), terminal('a', 2), terminal('a', 3)], ['queue', 'b', 'p9'], ['launch', 'a', 'p1'], ['launch', 'a', 'p2']],
  [['popped', ['a']], ['mount'], ['launch', 'a', 'p1'], ['popped', []], ['answer', SPAWN, started('a')], ['answer', RESTORE, true]],
  [['popped', ['a']], ['mount'], ['launch', 'a', 'p1'], ['answer', SPAWN, started('a', 2, { checkoutError: 'It has changes.' })], ['answer', FOCUS, true], ['answer', FOCUS, false], ['close']],
];

/** The hint as its parts. A branch is an element of its own in the sentence. */
const hintParts = (node: unknown): object[] => {
  if (Array.isArray(node)) return node.flatMap(hintParts);
  if (typeof node === 'string') return [{ text: node }];
  return [{ branch: (node as { props: { children: string } }).props.children }];
};
const row: UseBranchSettingsOptions = { title: 'Fix login', initial: { baseBranch: '', customBranchName: '', useWorktree: null }, worktreesEnabled: true, defaultBaseBranch: 'main', active: true, projectPath: '/repo', remoteAgent: false };
const playBranches = (steps: Step[]) => play(steps, ({ note }) => {
  invalidateGitBranchesCache();
  invalidateProjectProbeCache();
  useProjectStore.setState({ currentProject: project('a') });
  let options = row;
  let settings: ReturnType<typeof mount<UseBranchSettingsOptions, ReturnType<typeof useBranchSettings>>>;
  return {
    mount: (change: object = {}) => {
      options = { ...row, ...change };
      settings = mount(useBranchSettings, options);
    },
    options: (change: object) => {
      options = { ...options, ...change };
      settings.update(options);
    },
    base: (name: string) => settings.result().setBaseBranch(name),
    name: (name: string) => settings.result().setCustomBranchName(name),
    worktree: (choice: boolean | null) => settings.result().setUseWorktree(choice),
    reset: (next: UseBranchSettingsOptions['initial']) => settings.result().reset(next),
    unmount: () => settings.unmount(),
    look: () => {
      const { branchHint, ...shown } = settings.result();
      const hint = branchHint as { props: { children: unknown } } | null;
      const values = Object.fromEntries(Object.entries(shown).filter(([, value]) => typeof value !== 'function'));
      note('shown', { ...values, branchHint: hint ? hintParts(hint.props.children) : [] });
    },
  };
});
const [BRANCHES, PROBE, REF] = ['git.listBranches', 'projects.probePath', 'git.resolveRef'];
const branch = (name: string) => ({ name, local: true });
const probe = (change: object = {}) => ({ exists: true, isDirectory: true, isGitRepo: true, isInsideWorktree: false, hasCommits: true, currentBranch: 'develop', suggestedName: 'Repo', alreadyRegisteredProjectId: null, ...change });
const ref = (kind: string) => ({ ok: true, kind, sha: 'abc' });
const drawn = (change: object = {}): Step[] => [['mount', change], ['answer', BRANCHES, [branch('main'), branch('taken')]], ['answer', PROBE, probe()]];
// The original keeps what a base names for as long as it runs, so every scene has bases of its own.
const branchRows: Step[][] = [
  [...drawn(), ['name', 'taken'], ['name', ' taken '], ['worktree', false], ['name', 'new-one'], ['worktree', true], ['name', 'not..valid'], ['name', ''], ['worktree', false], ['worktree', null]],
  [...drawn({ title: '  ' }), ['options', { title: 'A title that is a good deal longer than a branch' }], ['options', { title: '!!!' }], ['options', { worktreesEnabled: false }], ['worktree', true], ['options', { defaultBaseBranch: '' }]],
  [...drawn({ defaultBaseBranch: 'develop' }), ['base', 'w1/x'], ['answer', REF, ref('branch')], ['worktree', false], ['base', '  '], ['base', '']],
  // A tag and a commit need a named branch in the project folder.
  [...drawn({ initial: { baseBranch: 'w2-tag', customBranchName: '', useWorktree: false } }), ['answer', REF, ref('tag')], ['name', 'release'], ['name', ''], ['worktree', true], ['base', '0123456789abcdef'], ['worktree', false], ['answer', REF, ref('commit')], ['name', 'from-commit'], ['worktree', null]],
  [...drawn({ initial: { baseBranch: 'w3-tag', customBranchName: '', useWorktree: null }, remoteAgent: true }), ['answer', REF, ref('tag')], ['options', { remoteAgent: false }]],
  // What the folder is rules a worktree out.
  ...[{ isGitRepo: false, currentBranch: null }, { isInsideWorktree: true }, { hasCommits: false }, { currentBranch: null }].map((change): Step[] => [['mount'], ['answer', PROBE, probe(change)], ['worktree', false], ['name', 'mine']]),
  [['mount'], ['fail', BRANCHES, 'gone'], ['fail', PROBE, 'gone'], ['name', 'taken']],
  // What is asked, and what an answer that comes late does.
  [['mount', { active: false }], ['options', { probesFolder: true }], ['answer', PROBE, probe({ hasCommits: false })], ['base', 'w4'], ['options', { active: true }], ['answer', REF, ref('tag')], ['options', { active: false, probesFolder: false }], ['answer', BRANCHES, [branch('taken')]], ['name', 'taken']],
  [['mount', { probesFolder: false }], ['options', { probesFolder: true, projectPath: null }], ['options', { projectPath: '' }], ['options', { projectPath: '/one' }], ['options', { projectPath: '/two' }], ['answer', PROBE, probe({ hasCommits: false })], ['answer', PROBE, probe({ isGitRepo: false })]],
  [['mount', { projectId: 'a' }], ['name', 'taken'], ['options', { projectId: 'b' }], ['answer', BRANCHES, [branch('taken')]], ['answer', BRANCHES, [branch('main')]], ['base', 'w5'], ['answer', REF, ref('branch')]],
  // A question that fails after one that was answered.
  [...drawn(), ['name', 'taken'], ['options', { projectId: 'b' }], ['fail', BRANCHES, 'gone']],
  [['mount'], ['answer', PROBE, probe({ hasCommits: false })], ['options', { projectPath: '/two' }], ['fail', PROBE, 'gone']],
  // It goes while its questions are out.
  [['mount'], ['unmount'], ['answer', BRANCHES, [branch('taken')]], ['answer', PROBE, probe({ hasCommits: false })]],
  [...drawn({ initial: { baseBranch: 'w7', customBranchName: '', useWorktree: false } }), ['unmount'], ['answer', REF, ref('tag')]],
  [...drawn({ initial: { baseBranch: 'w6', customBranchName: 'mine', useWorktree: false } }), ['options', { initial: { baseBranch: '', customBranchName: 'other', useWorktree: true } }], ['reset', { baseBranch: '', customBranchName: 'taken', useWorktree: null }]],
];

export default {
  ...dictation,
  'branch-settings': { call: playBranches, inputs: branchRows.map((steps) => [looked(steps)]), now: '2026-10-04T12:00:00.000Z' },
  'command-bar': { call: playBar, inputs: bars.map((steps) => [steps]) },
};
