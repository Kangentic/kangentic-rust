// What ties the windows to the stores: every bridge of the board's layer at once, as the app has them.
import { endings, page, play, replaceGlobals, type Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { createOverlayEntry } from '../../../../../src/renderer/utils/overlay-gate';
import { setRendererFailureSink, resetRendererFailureReports } from '../../../../../src/renderer/utils/renderer-failure';
import * as closing from '../../../../../src/renderer/utils/window-closing';
import { captureRetainedTasks, pruneRetainedTasks } from '../../../../../src/renderer/window-manager/bridge/retained-task-snapshots';
import { resolvePaneOpenAction } from '../../../../../src/renderer/window-manager/bridge/pane-open-action';
import { useClickOutsideToClose, type DismissScope } from '../../../../../src/renderer/window-manager/bridge/useClickOutsideToClose';
import { useWindowFocusReconcile } from '../../../../../src/renderer/window-manager/bridge/useWindowFocusReconcile';
import { shouldParkTaskDetailWindowOnClose, useParkedWindowReaper } from '../../../../../src/renderer/window-manager/bridge/window-parking';
import { useBrowserDownloadToast } from '../../../../../src/renderer/window-manager/bridge/useBrowserDownloadToast';
import { useBrowserPaneRequestBridge } from '../../../../../src/renderer/window-manager/bridge/useBrowserPaneRequestBridge';
import { useConversationWindowBridge } from '../../../../../src/renderer/window-manager/bridge/useConversationWindowBridge';
import { useDetailOwnershipSync } from '../../../../../src/renderer/window-manager/bridge/useDetailOwnershipSync';
import { useTaskDetailWindowBridge } from '../../../../../src/renderer/window-manager/bridge/useTaskDetailWindowBridge';
import { useWindowAutoCloseOnDone } from '../../../../../src/renderer/window-manager/bridge/useWindowAutoCloseOnDone';
import { useWindowSessionClaims } from '../../../../../src/renderer/window-manager/bridge/useWindowSessionClaims';
import { useWorkspacePersistence } from '../../../../../src/renderer/window-manager/bridge/useWorkspacePersistence';
// @ts-expect-error The original does not export it. The recorder takes it all the same.
import { WindowManagerContext } from '../../../../../src/renderer/window-manager/context';
// @ts-expect-error The original does not export it. The recorder takes it all the same.
import { BoardTaskDetailContent } from '../../../../../src/renderer/window-manager/components/WindowContent';
import { onWorkspaceRestored, restoreWorkspaceForProject, resumeRestoredTasks } from '../../../../../src/renderer/window-manager/persistence/restore-workspace';
import { createWorkspaceSaver } from '../../../../../src/renderer/window-manager/persistence/workspace-saver';
import { markLayerMounted } from '../../../../../src/renderer/window-manager/store/layer-mount-registry';
import type { ManagedWindow } from '../../../../../src/renderer/window-manager/store/types';
import { registerWindowCloser, unregisterWindowCloser } from '../../../../../src/renderer/window-manager/store/window-close-registry';
import { allWindowManagers, boardWindowManager, useWindowStore, type WindowManager } from '../../../../../src/renderer/window-manager/store/window-store';

type Store = { getState: () => object; setState: (state: object, replace?: boolean) => void };
const stores = [useBoardStore, useConfigStore, usePopOutStore, useProjectStore, useSessionStore, useToastStore, ...allWindowManagers.map(({ store }) => store)] as unknown as Store[];
const usual = stores.map((store) => store.getState());
const layers = Object.fromEntries(allWindowManagers.map((manager) => [manager.options.idPrefix, manager])) as Record<string, WindowManager>;

/** What the page's elements are. The terminal of a window writes down that it was focused. */
class FakeHtmlElement {
  constructor(readonly focus: () => void) {}
}

const reset = (): void => {
  replaceGlobals({ HTMLElement: FakeHtmlElement });
  stores.forEach((store, index) => store.setState(usual[index], true));
  for (const { sequences } of allWindowManagers) Object.assign(sequences, { window: 0, tile: 0 });
  resetRendererFailureReports();
  (WindowManagerContext as { _currentValue: unknown })._currentValue = { manager: boardWindowManager };
};

type FakeTask = { id: string; lane?: string; archived?: boolean };
type FakeSession = { id: string; task: string; status?: string };
const task = ({ id, lane = 'todo', archived = false }: FakeTask) => ({ id, title: `Task ${id}`, swimlane_id: lane, archived_at: archived ? '2026-04-30T00:00:00Z' : null });
const session = ({ id, task: taskId, status = 'running' }: FakeSession) => ({ id, taskId, status });
const swimlanes = [{ id: 'todo', role: 'todo' }, { id: 'doing', role: null }, { id: 'done', role: 'done' }];

interface World {
  project: string | null;
  tasks: FakeTask[];
  archived: FakeTask[];
  allArchived: boolean;
  sessions: FakeSession[];
}
export const world = (change: Partial<World> = {}): World => ({
  project: 'p', tasks: [{ id: 'a' }, { id: 'b' }, { id: 'c', lane: 'done' }], archived: [{ id: 'old', archived: true }], allArchived: false,
  sessions: [{ id: 's-a', task: 'a' }, { id: 's-b', task: 'b' }], ...change,
});

/** Fills the stores, and lets their actions only write down that they were called. */
const begin = (start: World, note: (...line: unknown[]) => void) => {
  reset();
  // The scene's own clock, from zero, so a recorded time says how long the scene has run.
  Date.now = () => performance.now();
  setRendererFailureSink((_error, tags) => note('report', tags.area, tags.op));
  endings.push(() => setRendererFailureSink(null));
  const board = useBoardStore as unknown as Store;
  const state = useSessionStore as unknown as Store;
  const tasks = (all: FakeTask[]) => board.setState({ tasks: all.map(task) });
  const archived = (all: FakeTask[], archivedFullyLoaded: boolean) => board.setState({ archivedTasks: all.map(task), archivedFullyLoaded });
  const sessions = (all: FakeSession[]) => {
    const made = all.map(session);
    state.setState({ sessions: made, _sessionByTaskId: new Map(made.map((one) => [one.taskId, one])) });
  };
  const project = (id: string | null) => useProjectStore.setState({ currentProject: (id === null ? null : { id }) as never });
  const { electronAPI } = globalThis as unknown as { electronAPI: { tasks: { listArchived: () => Promise<{ archived: FakeTask[] }> } } };
  board.setState({
    swimlanes,
    showBoardOfTask: (taskId: string) => note('show board of', taskId),
    loadArchivedTasks: async () => {
      const answer = await electronAPI.tasks.listArchived();
      archived(answer.archived, true);
    },
  });
  const change = (field: string, id: string, isIn: boolean) => {
    const next = new Set((useSessionStore.getState() as unknown as Record<string, Set<string>>)[field]);
    if (isIn) next.add(id);
    else next.delete(id);
    return next;
  };
  state.setState({
    setDetailTaskId: (detailTaskId: string | null) => { note('detail', detailTaskId); state.setState({ detailTaskId }); },
    setConversationSessionId: (conversationSessionId: string | null) => { note('conversation', conversationSessionId); state.setState({ conversationSessionId }); },
    resumeOnOpen: (taskId: string, projectId: string) => note('resume', taskId, projectId),
    setBrowserOpen: (id: string, open: boolean, options: { hold?: boolean; projectId?: string } = {}) => {
      note('browser', id, open, options.hold === true, options.projectId ?? null);
      state.setState({ browserOpenTasks: change('browserOpenTasks', id, open), browserHeldTasks: change('browserHeldTasks', id, options.hold === true) });
    },
  });
  useProjectStore.setState({ openProject: (id: string) => { note('open project', id); return Promise.resolve('opened'); } } as never);
  useConfigStore.setState({
    saveWorkspaceForProject: (id: string, workspace: object) => note('save', id, workspace),
    flushWorkspaceForProject: (id: string, workspace: object) => note('save now', id, workspace),
  } as never);
  tasks(start.tasks);
  archived(start.archived, start.allArchived);
  sessions(start.sessions);
  project(start.project);
  return { board, state, tasks, archived, sessions, project };
};

const windowOf = ({ id, kind, anchor, sessionId, title, state, zIndex, initialEdit, openedDone, skipEnterAnimation, retainedProjectId, parked, guestPendingUntil, conversationTab }: ManagedWindow) =>
  ({ id, kind, anchor, sessionId, title, state, zIndex, initialEdit: initialEdit || undefined, openedDone: openedDone || undefined, skipEnterAnimation: skipEnterAnimation || undefined, retainedProjectId: retainedProjectId ?? undefined, parked: parked || undefined, guestPendingUntil, conversationTab: conversationTab ?? undefined });
const windowsOf = (manager: WindowManager) => {
  const { windows, focusedWindowId, order } = manager.store.getState();
  return { windows: Object.values(windows).map(windowOf), focusedWindowId, order };
};
const sessionPart = () => {
  const { detailTaskId, conversationSessionId, conversationTab, dialogSessionIds, browserOpenTasks, browserHeldTasks, _pendingOpenTaskId: pendingOpenTaskId, browserUrlRefreshTokens } = useSessionStore.getState() as unknown as Record<string, unknown>;
  return { detailTaskId, conversationSessionId, conversationTab, dialogSessionIds, open: [...browserOpenTasks as Set<string>].sort(), held: [...browserHeldTasks as Set<string>].sort(), pendingOpenTaskId, browserUrlRefreshTokens };
};
/** Writes down each change of what can be seen, at the moment it comes. */
const watch = (note: (...line: unknown[]) => void): void => {
  const follow = (name: string, read: () => unknown, subscribe: (listener: () => void) => () => void) => {
    let last = JSON.stringify(read());
    endings.push(subscribe(() => {
      const now = read();
      const text = JSON.stringify(now);
      if (text === last) return;
      last = text;
      note(name, now);
    }));
  };
  for (const manager of allWindowManagers) follow(`windows ${manager.options.idPrefix}`, () => windowsOf(manager), (listener) => manager.store.subscribe(listener));
  follow('sessions', sessionPart, (listener) => useSessionStore.subscribe(listener));
};

/**
 * `BoardBridges` of WindowLayer.tsx, and the `useBoardDetailOwnership` in it, word for word. That file imports the
 * task window, whose build-time text macros this recorder's bundler does not know, so it cannot be imported.
 */
function useBoardBridges(): void {
  useTaskDetailWindowBridge();
  useBrowserPaneRequestBridge();
  useBrowserDownloadToast();
  useConversationWindowBridge();
  useWindowSessionClaims();
  useDetailOwnershipSync({
    manager: boardWindowManager,
    host: 'board',
    ready: () => useProjectStore.getState().currentProject?.id != null,
    anchorToDetail: (anchor) => {
      const projectId = useProjectStore.getState().currentProject?.id;
      if (!projectId) return null;
      const board = useBoardStore.getState();
      const known = board.tasks.some((task) => task.id === anchor)
        || board.archivedTasks.some((task) => task.id === anchor);
      return known ? { projectId, taskId: anchor } : null;
    },
    extraTriggers: [useBoardStore],
  });
  useWindowAutoCloseOnDone();
  useWindowFocusReconcile();
  useWorkspacePersistence();
  useClickOutsideToClose('board');
  useParkedWindowReaper();
}

export const playBridges = (start: World, steps: Step[]) => play(steps, ({ note, push }) => {
  const { board, state, tasks, archived, sessions, project } = begin(start, note);
  watch(note);
  let onOpen: (() => void) | undefined;
  useToastStore.setState({
    addToast: (({ onOpen: opens, ...toast }: { onOpen?: () => void }) => { onOpen = opens; note('toast', toast, opens !== undefined); return 'toast'; }) as never,
  });
  const unmounts = new Map<string, () => void>();
  const layer = (id: string, isMounted: boolean) => {
    unmounts.get(id)?.();
    if (isMounted) unmounts.set(id, markLayerMounted(layers[id]));
  };
  endings.push(() => { for (const end of unmounts.values()) end(); });
  layer('board', true);
  let mounted: ReturnType<typeof mount> | undefined;
  // The original never takes it back, because the window is gone by then.
  const { windowClosingState } = closing as unknown as { windowClosingState: { closing: boolean } };
  endings.push(() => { windowClosingState.closing = false; });
  return {
    closing: () => { windowClosingState.closing = true; },
    lanes: (lanes: [string, string | null][]) => board.setState({ swimlanes: lanes.map(([id, role]) => ({ id, role })) }),
    mount: () => { mounted = mount(useBoardBridges, undefined); },
    unmount: () => mounted?.unmount(),
    project,
    tasks,
    archived,
    sessions,
    completing: (ids: string[]) => board.setState({ completingTaskIds: new Set(ids) }),
    detail: (detailTaskId: string | null, detailTaskInitialEdit = false) => state.setState({ detailTaskId, detailTaskInitialEdit }),
    'board asked': (taskId: string) => state.setState({ taskBoardRequest: { taskId } }),
    conversation: (conversationSessionId: string | null, conversationRequestId: number, conversationTab: object | null = null) => state.setState({ conversationSessionId, conversationRequestId, conversationTab }),
    dialogs: (dialogSessionIds: string[]) => state.setState({ dialogSessionIds }),
    panes: (open: string[], held: string[], guests: string[]) => state.setState({ browserOpenTasks: new Set(open), browserHeldTasks: new Set(held), browserGuestTasks: new Map(guests.map((id) => [id, 1])) }),
    popped: (ids: string[]) => usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(ids.map((id) => [id, true])) } as never),
    layer,
    push,
    do: (id: string, action: string, ...values: unknown[]) => { (layers[id].store.getState() as unknown as Record<string, (...given: unknown[]) => void>)[action](...values); },
    click: () => onOpen?.(),
  };
});

const OPEN = 'taskDetailOwnership.requestOpen';
const [openHere, closeHere] = ['taskDetailOwnership.onOpenHere', 'taskDetailOwnership.onCloseHere'];
const [openPane, closePane, download] = ['browser.onPaneOpenRequest', 'browser.onPaneCloseRequest', 'browser.onDownloadDone'];
const taskWindow = (anchor: string, more: object = {}) => ({ kind: 'task-detail', anchor, sessionId: null, title: anchor, ...more });
/** A click on a card, up to its window. */
export const open = (id: string, project = 'p'): Step[] => [['detail', id], ['answer', OPEN, { kind: 'open-here', owner: { webContentsId: 1, host: 'board' }, closedElsewhere: null }], ['push', openHere, project, id, 'board']];
export const opened: Step[] = [['mount'], ...open('a'), ['wait', 500]];
const live: Step = ['panes', ['a'], [], ['a']];

const scenes: [World, Step[]][] = [
  // A card: its window, the same one again, another one, and closing.
  [world(), [['mount'], ...open('a'), ['do', 'board', 'focusWindow', 'board-window-1'], ...open('b'), ...open('a'), ['do', 'board', 'closeWindow', 'board-window-1'], ...open('a'), ['wait', 499], ['wait', 1]]],
  [world(), [['mount'], ['detail', 'a', true], ['push', openHere, 'p', 'a', 'board'], ['detail', null], ['do', 'board', 'closeWindow', 'board-window-1']]],
  // Shown elsewhere, refused, and for another place.
  [world(), [['mount'], ['detail', 'a'], ['answer', OPEN, { kind: 'focused-existing', owner: { webContentsId: 2, host: 'monitor' } }], ['detail', 'a'], ['fail', OPEN, 'boom'], ['push', openHere, 'p', 'a', 'monitor'], ['push', openHere, 'p', 'a', 'board'], ['push', closeHere, 'p', 'a', 'monitor'], ['push', closeHere, 'p', 'b', 'board'], ['push', closeHere, 'p', 'a', 'board']]],
  // No project, another project, and a task that is not there.
  [world({ project: null }), [['mount'], ['detail', 'a'], ['push', openHere, 'p', 'a', 'board']]],
  [world(), [['mount'], ['push', openHere, 'q', 'x', 'board'], ['project', 'q'], ['tasks', [{ id: 'x' }]], ...open('x', 'q'), ['wait', 500]]],
  [world({ allArchived: true }), [['mount'], ['push', openHere, 'p', 'gone', 'board'], ['push', openHere, 'p', 'old', 'board'], ['push', openHere, 'p', 'c', 'board']]],
  [world(), [['mount'], ['push', openHere, 'p', 'older', 'board'], ['answer', 'tasks.listArchived', { archived: [{ id: 'older', archived: true }] }], ['push', openHere, 'p', 'gone', 'board']]],
  [world(), [['mount'], ['push', openHere, 'p', 'older', 'board'], ['project', 'q'], ['answer', 'tasks.listArchived', { archived: [{ id: 'older', archived: true }] }]]],
  [world(), [['mount'], ['push', openHere, 'p', 'older', 'board'], ['fail', 'tasks.listArchived', 'boom']]],
  // The task leaves the board.
  [world(), [...opened, ['tasks', [{ id: 'a', lane: 'doing' }]], ['tasks', [{ id: 'a', lane: 'done' }]]]],
  [world(), [...opened, ['completing', ['a']]]],
  [world(), [...opened, ['lanes', [['todo', 'done'], ['doing', null], ['done', null]]]]],
  [world(), [...opened, ['tasks', []], ['push', openHere, 'p', 'old', 'board'], ['tasks', [{ id: 'b' }]]]],
  [world(), [...opened, ['do', 'board', 'retainWindows', 'p', ['a']], ['tasks', []], ['project', 'q']]],
  // A conversation: one, the same again at another place, another one, and closing.
  [world(), [['mount'], ['conversation', 's-1', 1], ['conversation', 's-1', 2, { swimlaneId: 'todo' }], ['conversation', 's-2', 3], ['do', 'board', 'closeWindow', 'board-window-2'], ['conversation', 's-1', 4], ['conversation', null, 4], ['do', 'board', 'closeWindow', 'board-window-1']]],
  // Whose terminal is in a window.
  [world(), [...opened, ['dialogs', []], ['sessions', [{ id: 's-new', task: 'a' }]], ['do', 'board', 'parkWindow', 'board-window-1'], ['sessions', []]]],
  [world(), [['mount'], ['do', 'mon', 'openWindow', taskWindow('q:b')], ['layer', 'mon', true], ['do', 'mon', 'openWindow', taskWindow('p:a')], ['do', 'mon', 'openWindow', taskWindow('nobody')], ['layer', 'mon', false], ['do', 'cmd', 'openWindow', { ...taskWindow('a'), kind: 'command-terminal' }], ['layer', 'cmd', true]]],
  // One task in two places at once.
  [world(), [...opened, ['do', 'mon', 'openWindow', taskWindow('p:a')], ['layer', 'mon', true], ['do', 'board', 'closeWindow', 'board-window-1'], ['layer', 'mon', false]]],
  // A hidden window: it comes back, or it ends with its page or its agent.
  [world(), [...opened, live, ['do', 'board', 'parkWindow', 'board-window-1'], ...open('a')]],
  [world(), [...opened, live, ['do', 'board', 'parkWindow', 'board-window-1'], ['panes', [], ['a'], ['a']], ['panes', [], ['a'], []]]],
  [world(), [...opened, live, ['do', 'board', 'parkWindow', 'board-window-1'], ['sessions', [{ id: 's-a', task: 'a', status: 'suspended' }]]]],
  [world(), [...opened, live, ['do', 'board', 'parkWindow', 'board-window-1'], ['do', 'mon', 'openWindow', taskWindow('p:a')], ['layer', 'mon', true]]],
  [world(), [...opened, live, ['do', 'board', 'parkWindow', 'board-window-1'], ['do', 'board', 'retainWindows', 'p', []], ['project', 'q'], ['layer', 'wf', true], ['do', 'wf', 'openWindow', taskWindow('q:a')], ['do', 'wf', 'openWindow', taskWindow('p:a')]]],
  [world(), [['mount'], ['panes', [], ['a', 'b', 'nobody', 'command-terminal::p::slot-1'], []], ['sessions', [{ id: 's-b', task: 'b' }]]]],
  // An agent opens a pane: with no window, with one, with a hidden one, and again.
  [world(), [['mount'], ['push', openPane, 'p', 'a', 'for-user'], ['wait', 5000], ['push', openPane, 'p', 'a', 'own-work'], ['wait', 11_999], ['wait', 1]]],
  [world(), [['mount'], ['push', openPane, 'p', 'a', 'own-work'], ['wait', 1000], ['panes', [], ['a'], ['a']], ['wait', 12_000], ...open('a'), ['push', openPane, 'p', 'a', 'for-user']]],
  [world(), [['mount'], ['push', openPane, 'p', 'a', 'for-user'], ['push', openPane, 'p', 'b', 'for-user'], ['wait', 3000], ['push', openPane, 'p', 'b', 'for-user'], ['wait', 9000], ['wait', 3000]]],
  [world(), [...opened, ['push', openPane, 'p', 'a', 'for-user'], ['push', openPane, 'q', 'x', 'for-user'], ['push', openPane, 'p', 'command-terminal::p::slot-1', 'for-user']]],
  [world(), [['mount'], ['detail', 'a'], ['push', openPane, 'p', 'a', 'for-user'], ['popped', ['task-detail:p:b']], ['push', openPane, 'p', 'b', 'for-user'], ['popped', ['browser:p:b']], ['push', openPane, 'p', 'b', 'for-user']]],
  [world(), [['mount'], ['layer', 'mon', true], ['do', 'mon', 'openWindow', taskWindow('p:a')], ['push', openPane, 'p', 'a', 'for-user']]],
  [world(), [['mount'], ['push', openPane, 'p', 'a', 'own-work'], ['wait', 1000], ['do', 'mon', 'openWindow', taskWindow('p:a')], ['layer', 'mon', true], ['wait', 12_000]]],
  // The board does not have the task yet.
  [world(), [['mount'], ['push', openPane, 'p', 'new', 'for-user'], ['wait', 1000], ['archived', [{ id: 'new', archived: true }], true], ['wait', 10_000]]],
  [world(), [['mount'], ['push', openPane, 'p', 'new', 'for-user'], ['wait', 1300], ['tasks', [{ id: 'a' }]], ['tasks', [{ id: 'a' }, { id: 'new' }]], ['wait', 10_000]]],
  [world(), [['mount'], ['push', openPane, 'p', 'new', 'own-work'], ['wait', 9999], ['push', openPane, 'p', 'new', 'own-work'], ['wait', 9999], ['wait', 1], ['tasks', [{ id: 'new' }]]]],
  [world(), [['mount'], ['push', openPane, 'p', 'new', 'for-user'], ['project', 'q'], ['tasks', [{ id: 'new' }]], ['wait', 10_000]]],
  [world(), [['mount'], ['push', openPane, 'p', 'new', 'for-user'], ['unmount'], ['tasks', [{ id: 'new' }]], ['wait', 10_000], ['push', openPane, 'p', 'a', 'for-user']]],
  // It closes some.
  [world(), [['mount'], ['panes', ['a', 'b'], [], []], ['popped', ['task-detail:p:b']], ['push', closePane, 'p', ['a', 'b', 'command-terminal::p::slot-1']], ['push', closePane, 'q', ['b']]]],
  [world(), [['mount'], ['panes', ['a'], [], []], ['closing'], ['push', closePane, 'p', ['a']]]],
  // Downloads.
  [world(), [['mount'], ['push', download, { fileName: 'a.zip', filePath: '/downloads/a.zip', state: 'completed' }], ['click'], ['push', download, { fileName: 'b.zip', filePath: '/downloads/b.zip', state: 'interrupted' }], ['click'], ['push', download, { fileName: 'c.zip', filePath: '/downloads/c.zip', state: 'cancelled' }]]],
  // What the main process hears of the board's windows.
  [world(), [['mount'], ['do', 'board', 'openWindow', taskWindow('b')], ['do', 'board', 'openWindow', taskWindow('a')], ['do', 'board', 'focusWindow', 'board-window-1'], ['project', null], ['do', 'board', 'closeWindow', 'board-window-1'], ['project', 'p'], ['tasks', [{ id: 'a' }]], ['do', 'board', 'parkWindow', 'board-window-2']]],
  // Another project while windows are open, and a change that waits to be saved.
  [world(), [...opened, ['do', 'board', 'setGeometry', 'board-window-1', { x: 0.1, y: 0.2, w: 0.5, h: 0.5 }], ['wait', 400], ['do', 'board', 'maximizeWindow', 'board-window-1'], ['wait', 400], ['project', null], ['wait', 100], ['project', 'q'], ['do', 'board', 'focusWindow', 'board-window-1'], ['do', 'board', 'toggleMaximizeWindow', 'board-window-1'], ['unmount'], ['wait', 1000]]],
];

const playSaver = (steps: Step[], hasOwnFlush: boolean) => play(steps, ({ note }) => {
  let project: string | null = 'p';
  const saves = (name: string) => (id: string) => note(name, id);
  const saver = createWorkspaceSaver({
    getProjectId: () => project,
    getWorkspace: () => ({}) as never,
    save: saves('save'),
    ...(hasOwnFlush ? { saveSync: saves('save now') } : {}),
  });
  return { project: (id: string | null) => { project = id; }, change: saver.onChange, flush: saver.flush, 'flush pending': saver.flushPending, dispose: saver.dispose };
});

const saved = (anchors: [string, string][]) => ({
  version: 1, windows: anchors.map(([kind, taskId]) => ({ taskId, kind, title: taskId, geometry: { x: 0.1, y: 0.1, w: 0.5, h: 0.5 }, restoreGeometry: null, state: 'floating' })),
  tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 }, focusedTaskId: anchors[0][1],
});
const playRestore = (start: World, workspaces: Record<string, object>, steps: Step[]) => play(steps, ({ note }) => {
  const { sessions, tasks, project } = begin(start, note);
  watch(note);
  const { config } = useConfigStore.getState();
  useConfigStore.setState({ config: { ...config, workspaceByProject: workspaces } } as never);
  const stops = new Map<string, () => void>();
  endings.push(() => { for (const stop of stops.values()) stop(); });
  return {
    sessions, tasks, project,
    /** One can stop another, or start a third. */
    listen: (name: string, stopped?: string, started?: string) => {
      stops.set(name, onWorkspaceRestored((id) => {
        note('restored', name, id);
        if (stopped) stops.get(stopped)?.();
        if (started && !stops.has(started)) stops.set(started, onWorkspaceRestored(() => note('restored', started)));
      }));
    },
    restore: restoreWorkspaceForProject,
    resume: resumeRestoredTasks,
    do: (action: string, ...values: unknown[]) => { (boardWindowManager.store.getState() as unknown as Record<string, (...given: unknown[]) => void>)[action](...values); },
  };
});

/** The board's window of a task: what it shows, who holds the archive open, and when it asks for it. */
const playContent = (start: World, steps: Step[]) => play(steps, ({ note }) => {
  const { tasks, archived } = begin(start, note);
  boardWindowManager.store.getState().openWindow(taskWindow('a', { initialEdit: true }) as never);
  let viewers = 0;
  endings.push(useBoardStore.subscribe(({ archiveViewers }) => {
    if (archiveViewers !== viewers) note('viewers', viewers = archiveViewers);
  }));
  endings.push(() => pruneRetainedTasks(new Set()));
  type Shown = { props: { task?: { title: string; swimlane_id: string }; windowId: string; isFocused: boolean; isMaximized: boolean; initialEdit?: boolean; retainedProjectId?: string; parked: boolean } };
  const content = (): Shown => BoardTaskDetailContent({
    managedWindow: useWindowStore((state) => state.windows['board-window-1']), isFocused: true, isMaximized: false, titleBarPointerDown: () => {}, requestClose: () => {},
  });
  let mounted: { result: () => Shown; unmount: () => void } | undefined;
  return {
    mount: () => { mounted = mount(content, undefined); },
    unmount: () => mounted?.unmount(),
    tasks,
    archived,
    /** Keeps these tasks for windows whose project is not open. */
    keep: (all: FakeTask[]) => captureRetainedTasks(all.map(task) as never),
    do: (action: string, ...values: unknown[]) => { (boardWindowManager.store.getState() as unknown as Record<string, (...given: unknown[]) => void>)[action](...values); },
    look: () => {
      const { task: shown, windowId, isFocused, isMaximized, initialEdit = false, retainedProjectId = null, parked } = mounted!.result().props;
      note('look', shown ? { title: shown.title, lane: shown.swimlane_id, windowId, isFocused, isMaximized, initialEdit, retainedProjectId, parked } : null);
    },
  };
});

/** An element of the page: what is around it, whose layer it is in (`null` is nobody's), and its cursor. */
type Target = { in?: string[]; layer?: string | null; cursor?: string } | null;
class FakeElement {
  constructor(readonly target: NonNullable<Target>) {}
  closest(selector: string): unknown {
    if (selector === '[data-dismiss-layer]') return this.target.layer == null ? null : { getAttribute: () => this.target.layer };
    const around = this.target.in ?? [];
    return selector.split(', ').some((one) => around.includes(one)) ? this : null;
  }
}
const playClicks = (scope: DismissScope, steps: Step[]) => play(steps, ({ note, send }) => {
  begin(world(), note);
  replaceGlobals({ Element: FakeElement, getComputedStyle: ({ target }: FakeElement) => ({ cursor: target.cursor ?? 'auto' }) });
  let menu = false;
  Object.assign(page, { querySelector: () => (menu ? {} : null) });
  endings.push(() => Object.assign(page, { querySelector: () => null }));
  const overlay = createOverlayEntry();
  endings.push(() => overlay.close());
  boardWindowManager.store.getState().openWindow(taskWindow('a') as never);
  registerWindowCloser('board-window-1', () => note('close'));
  endings.push(() => unregisterWindowCloser('board-window-1'));
  const policy = (windowLightDismiss: string) => useConfigStore.setState({ config: { ...useConfigStore.getState().config, windowLightDismiss } } as never);
  policy('single');
  mount(useClickOutsideToClose, scope);
  const event = (name: string) => (x: number, y: number, target: Target = {}, more: object = {}) =>
    send(name, { pointerId: 1, button: 0, clientX: x, clientY: y, target: target && new FakeElement({ layer: 'board', ...target }), ...more });
  return { down: event('pointerdown'), move: event('pointermove'), up: event('pointerup'), cancel: () => send('pointercancel', {}), menu: (isOpen: boolean) => { menu = isOpen; }, overlay: (isOpen: boolean) => (isOpen ? overlay.open() : overlay.close()), policy };
});
const click = (target: Target = {}): Step[] => [['down', 10, 10, target], ['up', 10, 10, target]];

const windowAt = (id: string, zIndex: number, more: Partial<ManagedWindow> = {}) => ({ id, kind: 'task-detail', anchor: id, sessionId: null, geometry: { x: 0, y: 0, w: 1, h: 1 }, state: 'floating', zIndex, leafId: null, sessionStatus: 'closed', restoreGeometry: null, title: id, ...more });
const [one, two, three] = [windowAt('one', 1), windowAt('two', 5), windowAt('three', 5)];

const refused: Step = ['fail', 'tasks.listArchived', 'boom'];
const facts = { projectId: 'p', currentProjectId: 'p' as string | null, hasBoardWindow: false, browserPoppedOut: false, monitorMountsDetail: false };

export const bridgeRecordings = {
  'board-bridges': { call: playBridges, inputs: scenes },
  'workspace-saver': {
    call: playSaver,
    inputs: ([
      [['change'], ['wait', 499], ['change'], ['wait', 499], ['wait', 1], ['wait', 1000]],
      [['change'], ['project', 'q'], ['wait', 500], ['change'], ['project', null], ['wait', 500], ['flush'], ['project', 'q']],
      [['flush'], ['change'], ['flush'], ['wait', 1000]],
      [['flush pending'], ['change'], ['flush pending'], ['flush pending'], ['wait', 1000]],
      [['change'], ['dispose'], ['wait', 1000]],
    ] as Step[][]).flatMap((steps) => [[steps, true], [steps, false]]),
  },
  'restore-workspace': {
    call: playRestore,
    inputs: [
      [world(), { p: saved([['task-detail', 'a'], ['task-detail', 'gone'], ['conversation', 's-9'], ['task-detail', 'old']]) }, [['listen', 'first'], ['restore', 'p'], ['resume', 'p'], ['restore', 'q'], ['resume', 'q']]],
      [world(), { p: saved([['task-detail', 'a']]), q: saved([['task-detail', 'x']]) }, [
        ['restore', 'p'], ['do', 'openWindow', taskWindow('b')], ['do', 'retainWindows', 'p', ['a']], ['project', 'q'], ['tasks', [{ id: 'x' }]], ['restore', 'q'], ['resume', 'q'], ['do', 'retainWindows', 'q', []], ['project', 'p'], ['tasks', [{ id: 'a' }, { id: 'b' }]], ['restore', 'p'], ['resume', 'p']]],
      [world(), {}, [['do', 'openWindow', taskWindow('a')], ['do', 'parkWindow', 'board-window-1'], ['do', 'retainWindows', 'p', []], ['restore', 'p'], ['resume', 'p'], ['tasks', []], ['do', 'openWindow', taskWindow('b')], ['resume', 'p']]],
      [world(), {}, [['listen', 'first', 'second', 'third'], ['listen', 'second'], ['restore', 'p'], ['restore', 'p']]],
    ] as [World, Record<string, object>, Step[]][],
  },
  'window-content': {
    call: playContent,
    inputs: [
      [world(), [['mount'], ['look'], ['tasks', []], ['look'], ['answer', 'tasks.listArchived', { archived: [{ id: 'a', lane: 'done', archived: true }] }], ['look'], ['unmount']]],
      [world({ tasks: [] }), [['mount'], refused, ['look'], ['tasks', [{ id: 'a' }]], ['look'], ['unmount']]],
      [world({ tasks: [], allArchived: true }), [['mount'], ['look'], ['archived', [{ id: 'a', archived: true }], true], ['look'], ['archived', [], true], ['unmount']]],
      [world({ tasks: [] }), [['mount'], ['unmount'], ['answer', 'tasks.listArchived', { archived: [] }]]],
      // One that is kept for another project shows what was kept, and looks nowhere else.
      [world(), [['mount'], ['keep', [{ id: 'a', lane: 'doing' }]], ['do', 'retainWindows', 'p', ['a']], ['look'], ['tasks', []], ['look'], ['do', 'releaseRetainedWindows', 'p'], ['look'], ['unmount']]],
      [world(), [['mount'], ['do', 'retainWindows', 'p', ['a']], ['tasks', []], ['look'], ['unmount']]],
      [world(), [['mount'], ['do', 'parkWindow', 'board-window-1'], ['look'], ['unmount']]],
    ] as [World, Step[]][],
  },
  'click-outside': {
    call: playClicks,
    inputs: [
      ['board', [...click(), ...click(null), ...click({ layer: 'monitor' }), ...click({ layer: null }), ...click({ cursor: 'pointer' }), ...click({ cursor: 'grab' }), ['policy', 'off'], ...click(), ['policy', 'unheard-of'], ...click(), ['policy', 'all'], ...click()]],
      ['board', ['[data-window-layer-root]', '[data-task-id]', 'button', 'a', 'input', 'textarea', 'select', '[contenteditable="true"]', '[data-no-dismiss]', '.xterm', '[role="button"]'].flatMap((around) => click({ in: [around] }))],
      // How far a press may go, and where it may end.
      ['board', [['down', 0, 0], ['up', 4, 0], ['down', 0, 0], ['up', 3, 3], ['down', 0, 0], ['move', 5, 0], ['up', 0, 0], ['down', 0, 0], ['move', 0, 4], ['up', 0, 0], ['down', 0, 0], ['up', 0, 0, { in: ['button'] }], ['up', 0, 0]]],
      ['board', [['down', 0, 0], ['up', 0, 0, {}, { pointerId: 2 }], ['up', 0, 0], ['down', 0, 0], ['move', 50, 0, {}, { pointerId: 2 }], ['up', 0, 0], ['down', 0, 0, {}, { button: 2 }], ['up', 0, 0], ['down', 0, 0], ['down', 0, 0, { in: ['a'] }], ['up', 0, 0], ['down', 0, 0], ['cancel'], ['up', 0, 0]]],
      // A menu or a dialog that was open closes itself on the press.
      ['board', [['menu', true], ['down', 0, 0], ['menu', false], ['up', 0, 0], ['overlay', true], ...click(), ['overlay', false], ['down', 0, 0], ['menu', true], ['up', 0, 0]]],
      ...['monitor', 'knowledge-graph', 'workflows'].map((scope) => [scope, [...click(), ...click({ layer: scope })]]),
    ] as [DismissScope, Step[]][],
  },
  'window-focus-reconcile': {
    /** `active` is what has the keyboard: nothing, the page itself, or something on it. */
    call: (all: ManagedWindow[][], active?: 'body' | 'field') => play(all.map((windows) => ['windows', windows]), ({ note }) => {
      reset();
      const elements = { body: {}, field: {} };
      Object.assign(page, { body: elements.body, activeElement: active ? elements[active] : null, querySelector: (frame: string) => ({ querySelector: (inside: string) => new FakeHtmlElement(() => note(`${frame} ${inside}`)) }) });
      endings.push(() => { Object.assign(page, { activeElement: null, querySelector: () => null }); delete page.body; });
      const show = (windows: ManagedWindow[]) => boardWindowManager.store.setState({ windows: Object.fromEntries(windows.map((window) => [window.id, window])) });
      mount(useWindowFocusReconcile, undefined);
      return { windows: show };
    }),
    inputs: [
      [[[one, two, three], [one, three], [one], [one, two], [{ ...one, parked: true }, two], []]],
      [[[one, two, three], [two, three, { ...one, retainedProjectId: 'q' }], [{ ...two, parked: true }, one], [one]]],
      [[[one, two], [one]], 'body'],
      [[[one, two], [one]], 'field'],
    ],
  },
  'pane-open-action': {
    call: resolvePaneOpenAction,
    inputs: [facts, { ...facts, currentProjectId: 'q' }, { ...facts, currentProjectId: null }, { ...facts, hasBoardWindow: true }, { ...facts, browserPoppedOut: true }, { ...facts, monitorMountsDetail: true }].map((given) => [given]),
  },
  'should-park-on-close': {
    call: (window: ManagedWindow, status: string | null, open: string[], held: string[], guests: string[]) => {
      reset();
      useSessionStore.setState({
        _sessionByTaskId: new Map(status === null ? [] : [['one', { id: 's', status }]]), browserOpenTasks: new Set(open), browserHeldTasks: new Set(held), browserGuestTasks: new Map(guests.map((id) => [id, 1])),
      } as never);
      return shouldParkTaskDetailWindowOnClose(window);
    },
    inputs: [
      [one, 'running', ['one'], [], ['one']], [one, 'running', [], ['one'], ['one']], [one, 'running', ['one'], [], []], [one, 'running', [], [], ['one']], [one, 'suspended', ['one'], [], ['one']],
      [one, null, ['one'], [], ['one']], [{ ...one, kind: 'conversation' }, 'running', ['one'], [], ['one']],
    ],
  },
};
