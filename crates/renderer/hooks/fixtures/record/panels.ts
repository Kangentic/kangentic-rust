/** The shortcuts that step from terminal to terminal. */
import { endings, page, play, type Step } from './page';
import { mount } from './hooks';
import { key, setGlobalConfig } from './keys';
import { session } from './sessions';
import { useCycleShortcuts, type CycleShortcutsOptions } from '../../../../../src/renderer/hooks/useCycleShortcuts';
import { useAnnouncementsStore } from '../../../../../src/renderer/stores/announcements-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../../src/renderer/stores/workflows-page-store';
import { createOverlayEntry } from '../../../../../src/renderer/utils/overlay-gate';
import { setRebindCaptureActive } from '../../../../../src/renderer/utils/rebind-state';
import { markLayerMounted } from '../../../../../src/renderer/window-manager/store/layer-mount-registry';
import { boardWindowManager, commandWindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
// The original does not export it. The recorder takes it all the same.
// @ts-expect-error -- see above
import { notifyWorkspaceRestored } from '../../../../../src/renderer/window-manager/persistence/restore-workspace';
import type { Project, ProjectGroup, Session } from '../../../../../src/shared/types';

const stores = [
  useAnnouncementsStore, useBoardStore, useConfigStore, useKnowledgeGraphStore, useMonitorStore, usePopOutStore, useProjectStore, useSessionStore, useToastStore, useUpdaterStore,
  useUsageDashboardStore, useWorkflowsPageStore, boardWindowManager.store, commandWindowManager.store,
] as unknown as Array<{ getState: () => object; setState: (state: object, replace: true) => void }>;
const usual = stores.map((store) => store.getState());
/** Puts every store back to what it was before any recording ran. */
export const reset = (): void => {
  stores.forEach((store, index) => store.setState(usual[index], true));
  setGlobalConfig({});
  setRebindCaptureActive(false);
};

export const project = (id: string, change: Partial<Project> = {}): Project => ({
  id, name: `Project ${id}`, path: `/work/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: '2026-04-30T00:00:00Z',
  created_at: '2026-04-30T00:00:00Z', ...change,
} as Project);
export const terminal = (projectId: string, slot: number, change: Partial<Session> = {}): Session => session({
  id: `${projectId}-terminal-${slot}`, taskId: `${projectId}-terminal-${slot}`, projectId, transient: true, commandTerminalSlot: `slot-${slot}`, commandTerminalBranch: 'main', ...change,
});
export const agent = (projectId: string, name: string, change: Partial<Session> = {}): Session => session({ id: `${projectId}-${name}`, taskId: `task-${projectId}-${name}`, projectId, ...change });

/** Which project's Command Terminal has a window of its own. */
export const popOut = (ids: string[]): void => usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(ids.map((id) => [`command-terminal:${id}`, true])) } as never);

/** What the page's focus is in: a window's frame, a terminal, both or neither. */
class FakeElement {
  constructor(private readonly frame: string | null, private readonly isTerminal: boolean) {}
  closest(selector: string): unknown {
    if (selector === '.xterm') return this.isTerminal ? this : null;
    return this.frame === null ? null : { getAttribute: () => `window-frame-${this.frame}` };
  }
}
type FakeWindow = { id: string; anchor: string; kind?: string; parked?: boolean; retainedProjectId?: string };
interface World {
  projects: Project[];
  groups: ProjectGroup[];
  open: string | null;
  sessions: Session[];
}
export const [A1, A2, B1] = [agent('a', 'one'), agent('a', 'two'), agent('b', 'one')];
export const world = (change: Partial<World> = {}): World => ({ projects: [project('a'), project('b')], groups: [], open: 'a', sessions: [A1, A2, terminal('a', 1), B1, terminal('b', 1)], ...change });

export const playCycle = (start: World, steps: Step[]) => play(steps, ({ note, send }) => {
  reset();
  let boardOf: Record<string, string> = {};
  const showBoardOfTask = (taskId: string) => {
    if (boardOf[taskId] === undefined) return;
    note('board of', taskId);
    useBoardStore.setState({ openBoardId: boardOf[taskId] } as never);
  };
  Object.assign(globalThis, { Element: FakeElement });
  Object.assign(page, {
    activeElement: null,
    querySelector: (selector: string) => ({ focus: () => note('focus', /window-frame-([^"]*)"\] \.xterm-helper-textarea$/.exec(selector)?.[1]) }),
  });
  const state = useSessionStore.setState as (state: object) => void;
  const open = (id: string | null): void => useProjectStore.setState({ currentProject: start.projects.find((one) => one.id === id) ?? null });
  const { electronAPI } = globalThis as unknown as { electronAPI: { projects: { open: (id: string) => Promise<never> } } };
  useProjectStore.setState({ projects: start.projects, groups: start.groups, hydrated: true, openProject: (id: string) => electronAPI.projects.open(id) } as never);
  open(start.open);
  useBoardStore.setState({ activeView: 'board', showBoardOfTask, setActiveView: (activeView: string) => { note('view', activeView); useBoardStore.setState({ activeView } as never); } } as never);
  state({
    sessions: start.sessions,
    selectActiveSession: (id: string) => { note('tab', id); state({ activeSessionId: id }); },
    setDetailTaskId: (id: string) => note('task', id),
  });
  boardWindowManager.store.setState({ focusWindow: (id: string) => { note('board window', id); boardWindowManager.store.setState({ focusedWindowId: id }); } } as never);
  commandWindowManager.store.setState({
    focusWindow: (id: string) => { note('terminal window', id); commandWindowManager.store.setState({ focusedWindowId: id }); },
    setExpandedWindow: (id: string) => { note('expanded', id); commandWindowManager.store.setState({ expandedWindowId: id, focusedWindowId: id }); },
  } as never);
  endings.push(
    markLayerMounted(boardWindowManager),
    useSessionStore.subscribe((now, last) => { if (now.commandBarHideNonce !== last.commandBarHideNonce) note('hide asked'); }),
    () => Object.assign(page, { activeElement: null, querySelector: () => null }),
  );
  const visible = (commandBarVisible: boolean) => { state({ commandBarVisible }); };
  let options: CycleShortcutsOptions = {
    commandBar: { open: () => { note('open'); visible(true); }, close: () => { note('close'); visible(false); } },
    panel: { rendered: true, collapsed: false, forceCollapsed: false, onToggleCollapse: () => note('toggle') },
    overlayShowing: false,
  };
  setGlobalConfig({ hotkeyOverrides: { 'session.cyclePrev': 'F1', 'session.cycleAllPrev': 'F2' } });
  const mounted = mount(useCycleShortcuts, options);
  const draw = (change: Partial<CycleShortcutsOptions>) => { options = { ...options, ...change }; mounted.update(options); };
  const overlay = createOverlayEntry();
  endings.push(() => overlay.close());
  let unmountLayer: (() => void) | undefined;
  endings.push(() => unmountLayer?.());
  const windows = (manager: typeof boardWindowManager, usualKind: string) => (all: FakeWindow[], more: object = {}) => {
    manager.store.setState({ windows: Object.fromEntries(all.map((one) => [one.id, { kind: usualKind, ...one }])), ...more } as never);
  };
  return {
    next: (more: object = {}) => send('keydown', key('Tab', { ctrlKey: true, ...more })),
    previous: () => send('keydown', key('F1')),
    'next of all': () => send('keydown', key('Tab', { ctrlKey: true, shiftKey: true })),
    'previous of all': () => send('keydown', key('F2')),
    'next project': (more: object = {}) => send('keydown', key('`', { code: 'Backquote', ctrlKey: true, ...more })),
    'previous project': () => send('keydown', key('~', { code: 'Backquote', ctrlKey: true, shiftKey: true })),
    panel: (panel: Partial<CycleShortcutsOptions['panel']>) => draw({ panel: { ...options.panel, ...panel } }),
    overlay: (overlayShowing: boolean) => draw({ overlayShowing }),
    dialog: (isOpen: boolean) => (isOpen ? overlay.open() : overlay.close()),
    hydrated: (hydrated: boolean) => useProjectStore.setState({ hydrated }),
    focus: (frame: string | null, isTerminal: boolean) => { page.activeElement = new FakeElement(frame, isTerminal); },
    project: open,
    restored: (id: string) => notifyWorkspaceRestored(id),
    'board windows': windows(boardWindowManager, 'task-detail'),
    'terminal windows': windows(commandWindowManager as never, 'command-terminal'),
    layer: (isMounted: boolean) => {
      unmountLayer?.();
      unmountLayer = isMounted ? markLayerMounted(commandWindowManager) : undefined;
    },
    visible,
    view: (activeView: string) => useBoardStore.setState({ activeView } as never),
    popped: popOut,
    /** The project's boards, the first one open, and the board of each task. */
    boards: (boards: string[], of: Record<string, string>) => { boardOf = of; useBoardStore.setState({ swimlanes: boards.map((id) => ({ id: `lane-${id}`, board_id: id })), openBoardId: boards[0] } as never); },
    state,
    unmount: () => mounted.unmount(),
  };
});

const OPEN = 'projects.open';
/** Up to the frame that settles a step. */
export const frame: Step = ['wait', 16];
export const task = (id: string, of: Session, more: Partial<FakeWindow> = {}): FakeWindow => ({ id, anchor: of.taskId, ...more });
const slot = (id: string, number: number): FakeWindow => ({ id, anchor: `slot-${number}` });
const groups = [{ id: 'g2', name: 'Two', position: 1, is_collapsed: true }, { id: 'g1', name: 'One', position: 0, is_collapsed: false }];
const inGroups = [project('a'), project('b', { group_id: 'g2' }), project('c', { group_id: 'g1', position: 1 }), project('d', { group_id: 'g1', position: 0 }), project('e', { group_id: 'gone' })];
const transient = (...sessions: Session[]) => ({ transientSessions: Object.fromEntries(sessions.map((one) => [`${one.projectId}::${one.commandTerminalSlot}`, { projectId: one.projectId, slot: one.commandTerminalSlot, sessionId: one.id, branch: 'main' }])) });
const cycles: [World, Step[]][] = [
  // The tabs of the panel, then the Command Terminal, and around.
  [world(), [['next'], frame, ['next'], frame, ['next'], ['layer', true], frame, ['terminal windows', [slot('w1', 1)]], frame, frame, ['next'], frame]],
  [world({ sessions: [A1, A2] }), [['previous'], frame, ['previous'], frame, ['next', { repeat: true }], ['next'], frame]],
  [world({ sessions: [] }), [['next'], ['next of all']]],
  [world({ sessions: [A1] }), [['next'], frame, ['next'], ['next']]],
  [world({ open: null }), [['next'], ['next of all'], ['answer', OPEN, 'opened']]],
  [world({ projects: [], open: null }), [['next of all'], ['next project']]],
  // A quick second press goes on from the first one's target.
  [world({ sessions: [A1, A2, agent('a', 'three')] }), [['next'], ['next'], frame, frame, ['next']]],
  // Held off, a key goes on, except into a terminal.
  [world(), [['overlay', true], ['next'], ['focus', null, true], ['next'], ['next project'], ['overlay', false], ['focus', null, false], ['dialog', true], ['next'], ['focus', 'w', true], ['next'], ['dialog', false], ['hydrated', false], ['next'], ['hydrated', true], ['next']]],
  // The panel: collapsed, held shut, hidden, and a tab a phone shows.
  [world({ sessions: [A1, A2] }), [['panel', { collapsed: true }], ['next'], frame, ['panel', { forceCollapsed: true }], ['next'], frame, ['panel', { rendered: false, forceCollapsed: false }], ['next'], frame]],
  [world({ sessions: [A1, A2] }), [['state', { mobileTerminalStreamedSessionIds: [A2.id] }], ['next'], frame, ['state', { activeSessionId: A2.id }], ['next'], frame]],
  [world({ sessions: [A1, A2] }), [['state', { remoteDetailTaskIds: [A2.taskId] }], ['next'], frame, ['state', { activeSessionId: '__all__' }], ['previous'], frame]],
  // Windows of tasks: one with the focus, one behind it, and one that only keeps its page.
  [world({ sessions: [A1, A2] }), [['board windows', [task('w1', A1), task('w2', A2)]], ['focus', 'w1', true], ['next'], frame, ['focus', 'w2', true], ['next'], ['unmount'], frame]],
  [world({ sessions: [A1, A2] }), [['board windows', [task('w1', A1), task('w2', A2)], { focusedWindowId: 'w2' }], ['panel', { rendered: false }], ['next'], frame]],
  [world({ sessions: [A1, A2] }), [['board windows', [task('w1', A1), task('w2', A2, { parked: true })]], ['focus', 'w1', false], ['next'], frame, ['board windows', [task('w2', A2, { retainedProjectId: 'a' })]], ['next'], frame]],
  [world({ sessions: [A1, A2] }), [['board windows', [{ id: 'w1', anchor: A2.id, kind: 'conversation' }, { id: 'w3', anchor: 'no-session' }]], ['focus', 'w1', false], ['next'], frame, ['focus', 'w3', false], ['next'], frame, ['focus', 'gone', false], ['next']]],
  // From another view the board comes first, and the panel is read once it was drawn.
  [world({ sessions: [A1, A2] }), [['view', 'backlog'], ['panel', { rendered: false }], ['next'], ['panel', { rendered: true, collapsed: true }], frame, frame]],
  // The Command Terminal: open already, one that fills the panel, one whose window never comes.
  [world({ sessions: [terminal('a', 2), terminal('a', 1), terminal('a', 3)] }), [['visible', true], ['layer', true], ['state', transient(terminal('a', 1), terminal('a', 2), terminal('a', 3))], ['terminal windows', [slot('w1', 1), slot('w2', 2), slot('w3', 3)], { focusedWindowId: 'w1' }],
    ['next'], frame, frame, ['focus', 'w2', true], ['next'], frame, frame, ['state', { commandBarVisible: true }], ['terminal windows', [slot('w1', 1), slot('w2', 2), slot('w3', 3)], { expandedWindowId: 'w3' }], ['focus', 'w3', true], ['next'], frame, frame, ['next'], frame, frame, ['next'], frame, frame]],
  [world({ sessions: [terminal('a', 1), terminal('a', 2, { status: 'exited' })] }), [['next'], ['wait', 2990], ['wait', 20], ['layer', true], ['terminal windows', [slot('w1', 1), slot('w2', 2)]], ['wait', 50], ['focus', 'w2', false], ['next'], frame, frame]],
  [world({ sessions: [A1, terminal('a', 1)] }), [['visible', true], ['layer', true], ['terminal windows', [slot('w1', 1)], { focusedWindowId: 'w1' }], ['state', transient(terminal('a', 1))], ['next'], frame]],
  // The terminals of the other project come first in the list.
  [world({ sessions: [terminal('b', 1), A1, A2, terminal('a', 1)] }), [['visible', true], ['layer', true], ['terminal windows', [slot('w1', 1)]], ['focus', 'w1', true], ['previous'], frame, frame]],
  // Another project. It lands once that project's windows are back.
  [world(), [['state', { activeSessionId: A2.id }], ['previous of all'], frame, ['previous of all'], ['next of all'], ['restored', 'a'], ['project', 'b'], ['restored', 'b'], ['answer', OPEN, 'opened'], frame, frame]],
  [world({ sessions: [A1, B1] }), [['next of all'], ['answer', OPEN, 'opened'], ['restored', 'b'], ['restored', 'b'], frame, ['next']]],
  [world({ sessions: [A1, B1, agent('b', 'two')] }), [['previous of all'], ['project', 'b'], ['answer', OPEN, 'opened'], ['view', 'backlog'], ['panel', { collapsed: true }], ['restored', 'b'], frame, frame, ['next of all'], frame]],
  [world({ sessions: [A1, B1] }), [['next of all'], ['answer', OPEN, 'missing-path'], ['project', 'b'], ['restored', 'b'], frame]],
  [world({ sessions: [A1, B1] }), [['next of all'], ['answer', OPEN, 'failed'], ['wait', 9999], ['next'], ['wait', 10_000], ['project', 'b'], ['restored', 'b'], frame]],
  [world({ sessions: [A1, B1, agent('b', 'two')] }), [['next of all'], ['next'], ['next of all'], ['project', 'b'], ['answer', OPEN, 'opened'], ['restored', 'b'], frame, frame]],
  [world({ sessions: [A1, B1] }), [['next of all'], ['answer', OPEN, 'opened'], ['wait', 9999], ['next'], ['wait', 10_000], ['next'], frame, ['project', 'b'], ['restored', 'b'], frame]],
  [world({ sessions: [A1, B1] }), [['next of all'], ['unmount'], ['project', 'b'], ['restored', 'b'], ['wait', 10_000]]],
  [world({ sessions: [A1, terminal('b', 1), terminal('b', 2)] }), [['popped', ['b']], ['next of all'], frame, ['popped', []], ['next of all'], ['project', 'b'], ['restored', 'b'], frame, ['layer', true], ['terminal windows', [slot('w1', 1)]], frame, frame]],
  [world({ projects: inGroups, groups, sessions: inGroups.map(({ id }) => agent(id, 'one')) }), [['next of all'], ['answer', OPEN, 'not-found'], ['previous of all'], ['answer', OPEN, 'failed']]],
  // Projects.
  [world({ projects: inGroups, groups }), [['next project'], ['next project'], ['answer', OPEN, 'opened'], ['next project'], ['answer', OPEN, 'opened'], ['answer', OPEN, 'opened'], ['next project', { repeat: true }], ['previous project'], ['project', 'b'], ['answer', OPEN, 'opened'], ['previous project']]],
  [world(), [['next project'], ['next project'], ['answer', OPEN, 'opened'], ['answer', OPEN, 'opened'], ['next of all'], ['next project'], ['project', 'b'], ['restored', 'b'], frame]],
  // One step after another kind of step, before the first one has landed.
  [world({ sessions: [A1, B1] }), [['next of all'], ['next project'], ['answer', OPEN, 'opened'], ['answer', OPEN, 'opened'], ['project', 'b'], ['restored', 'b'], frame]],
  [world({ sessions: [A1, B1] }), [['next project'], ['next of all'], ['next project']]],
  [world({ projects: [project('a')] }), [['next project'], ['project', null], ['next project'], ['answer', OPEN, 'failed'], ['previous project']]],
];

export default {
  'cycle-shortcuts': { call: playCycle, inputs: cycles },
};
