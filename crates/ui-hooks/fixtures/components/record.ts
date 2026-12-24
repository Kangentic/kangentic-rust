/** The Command Terminal panel. Its hook imports the panel's components, so `record.mjs` beside this file runs it. */
import { endings, play, type Step } from '../record/page';
import { mount } from '../record/hooks';
import { key } from '../record/keys';
import { agent, popOut, project, reset, terminal } from '../record/panels';
import { useCommandBar } from '../../../../src/renderer/hooks/useCommandBar';
import { isPanelEnterSkipped, reopenCommandTerminalPanelAfterRestart } from '../../../../src/renderer/components/command-bar/reopen-panel';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../src/renderer/stores/monitor-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../src/renderer/stores/workflows-page-store';
import { commandWindowManager } from '../../../../src/renderer/window-manager/store/window-store';
import type { Session } from '../../../../src/shared/types';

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
  [['popped', ['a']], ['mount'], ['launch', 'a', 'p1'], ['popped', []], ['answer', SPAWN, started('a')], ['answer', RESTORE, true]],
  [['popped', ['a']], ['mount'], ['launch', 'a', 'p1'], ['answer', SPAWN, started('a', 2, { checkoutError: 'It has changes.' })], ['answer', FOCUS, true], ['answer', FOCUS, false], ['close']],
];

export default {
  'command-bar': { call: playBar, inputs: bars.map((steps) => [steps]) },
};
