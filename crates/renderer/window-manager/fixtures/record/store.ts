// The store: a list of actions, and what each one leaves.
import type { SerializedWorkspace } from '../../../../../src/shared/types';
import { createWindowManagerStore, type WindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import type { ManagedWindow, WindowContentKind } from '../../../../../src/renderer/window-manager/store/types';

export type Step = [name: string, ...values: unknown[]];

const WINDOW_KEYS: (keyof ManagedWindow)[] = [
  'id', 'kind', 'anchor', 'sessionId', 'geometry', 'state', 'zIndex', 'leafId', 'sessionStatus', 'restoreGeometry', 'title',
  'initialEdit', 'openedDone', 'skipEnterAnimation', 'retainedProjectId', 'parked', 'guestPendingUntil', 'scrollToTurnUuid',
  'conversationTab', 'projectId',
];

/** The window with its keys in one order. A key that was taken out and put back comes last in the original. */
const plain = (window: ManagedWindow) => Object.fromEntries(WINDOW_KEYS.filter((key) => window[key] !== undefined).map((key) => [key, window[key]]));

const stateOf = (manager: WindowManager) => {
  const { windows, order, focusedWindowId, zCounter, tileTree, tileTreeRect, expandedWindowId } = manager.store.getState();
  return {
    windows: Object.fromEntries(Object.entries(windows).map(([id, window]) => [id, plain(window)])),
    order, focusedWindowId, zCounter, tileTree, tileTreeRect, expandedWindowId,
  };
};

const act = (manager: WindowManager, [name, ...values]: Step): unknown => {
  const state = manager.store.getState();
  if (name === 'applyWorkspace') {
    const [workspace, sessions, known] = values as [SerializedWorkspace, Record<string, string>, string[] | null];
    // The kind goes along, so a wrong one shows.
    const isKnown = (anchor: string, kind: WindowContentKind) => known === null || known.includes(anchor) || known.includes(`${kind}/${anchor}`);
    return state.applyWorkspace(workspace, (anchor) => sessions[anchor] ?? null, isKnown);
  }
  // Saves the layout and brings it back at once.
  if (name === 'restoreOwn') return state.applyWorkspace(state.serializeWorkspace(), () => null, () => true);
  return (state[name as keyof typeof state] as (...given: unknown[]) => unknown)(...values);
};

const play = (kind: WindowContentKind, steps: Step[]) => {
  const manager = createWindowManagerStore({ idPrefix: 'w', kind });
  return steps.map((step) => {
    const before = manager.store.getState();
    const answer = act(manager, step);
    const after = manager.store.getState();
    return {
      answer,
      isSameWindows: before.windows === after.windows,
      isSameTree: before.tileTree === after.tileTree,
      state: stateOf(manager),
    };
  });
};

/** One line for each window, for runs with many steps. */
const playShort = (kind: WindowContentKind, steps: Step[]) => {
  const manager = createWindowManagerStore({ idPrefix: 'w', kind });
  return steps.map((step) => {
    act(manager, step);
    const { windows, order, focusedWindowId, zCounter, tileTree, tileTreeRect, expandedWindowId } = manager.store.getState();
    const places = (rect: { x: number; y: number; w: number; h: number } | null) => rect && [rect.x, rect.y, rect.w, rect.h];
    return [
      Object.values(windows).map((window) => [
        window.id, window.state, window.zIndex, window.leafId, places(window.geometry), places(window.restoreGeometry),
        window.parked === true, window.retainedProjectId ?? null,
      ]),
      order, focusedWindowId, zCounter, tileTree, places(tileTreeRect), expandedWindowId,
    ];
  });
};

const open = (anchor: string, more: Record<string, unknown> = {}): Step => ['openWindow', { anchor, sessionId: `session-${anchor}`, title: `Task ${anchor}`, ...more }];
const id = (number: number) => `w-window-${number}`;
const opened = (...anchors: string[]) => anchors.map((anchor) => open(anchor));
const left = { x: 0, y: 0, w: 0.5, h: 1 };
const right = { x: 0.5, y: 0, w: 0.5, h: 1 };
const row = [...opened('a', 'b', 'c'), ['dockWindow', id(1), 'left'], ['dockWindow', id(2), 'right'], ['dockIntoWindow', id(3), id(2), 'right']] as Step[];
const task: WindowContentKind = 'task-detail';
const terminal: WindowContentKind = 'command-terminal';
const tab = { swimlaneId: 'lane', visitStartedAt: '2026-01-02T03:04:05.000Z' };

/** The same numbers each time it is recorded. */
const numbers = (seed: number) => {
  let state = seed;
  return (below: number) => {
    state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff;
    return Math.floor((state / 0x80000000) * below);
  };
};
const sides = ['left', 'right', 'top', 'bottom'];
const wander = (seed: number, length: number): Step[] => {
  const next = numbers(seed);
  const one = <Value,>(values: readonly Value[]) => values[next(values.length)];
  const rect = () => ({ x: next(80) / 100, y: next(80) / 100, w: (next(90) + 10) / 100, h: (next(90) + 10) / 100 });
  const steps: Step[] = opened('a', 'b', 'c', 'd');
  const any = () => id(next(5) + 1);
  const some = () => ['a', 'b', 'c', 'd', 'e'].filter(() => next(3) === 0);
  while (steps.length < length) {
    steps.push(one<() => Step>([
      () => open(one(['a', 'b', 'c', 'd', 'e'])),
      () => ['closeWindow', any()],
      () => ['focusWindow', any()],
      () => ['dockWindow', any(), one(['left', 'right'])],
      () => ['dockWindow', any(), one(['left', 'right'])],
      () => ['dockIntoWindow', any(), any(), one(sides)],
      () => ['dockIntoWindow', any(), any(), one(sides)],
      () => ['dockIntoWindow', any(), any(), one(sides)],
      () => ['snapWindow', any(), rect()],
      () => ['setGeometry', any(), rect()],
      () => ['toggleMaximizeWindow', any()],
      () => ['untileWindow', any()],
      () => ['swapWindows', any(), any()],
      () => ['setTileTreeRect', rect()],
      () => ['enforceMinPaneSize', 400, 300, 1000, 800],
      () => ['parkWindow', any()],
      () => ['unparkWindow', any()],
      () => ['retainWindows', 'project', some()],
      () => ['releaseRetainedWindows', 'project'],
      () => ['restoreOwn'],
    ])());
  }
  return steps;
};

const saved = (anchors: string[], more: Partial<SerializedWorkspace> = {}): SerializedWorkspace => ({
  version: 1,
  windows: anchors.map((anchor, index) => ({
    taskId: anchor,
    kind: 'task-detail',
    title: `Saved ${anchor}`,
    geometry: { x: 0.1 * index, y: 0.1, w: 0.4, h: 0.4 },
    restoreGeometry: null,
    state: 'floating',
  })),
  tileTree: null,
  tileTreeRect: { x: 0, y: 0, w: 1, h: 1 },
  focusedTaskId: null,
  ...more,
});
const savedPair = (anchors: string[]): SerializedWorkspace => saved(anchors, {
  tileTree: { kind: 'split', direction: 'horizontal', children: anchors.map((taskId) => ({ kind: 'leaf', taskId })), sizes: anchors.map(() => 1 / anchors.length) },
  focusedTaskId: anchors[1],
});

export const storeRecordings = {
  'window-store': {
    call: play,
    inputs: [
      // Opening, focusing and closing.
      [task, [...opened('a', 'b'), open('a'), ['focusWindow', id(2)], ['focusWindow', id(2)], ['focusWindow', 'none'], ['closeWindow', id(2)], ['closeWindow', id(2)], ['closeWindow', id(1)]]],
      [task, [open('a', { sessionId: null, initialEdit: true, openedDone: true, skipEnterAnimation: true }), open('b', { sessionId: '', projectId: 'project' }), open('c', { projectId: '', scrollToTurnUuid: '' }), open('a', { kind: 'conversation' })]],
      [task, [...opened('a', 'b'), ['setExpandedWindow', id(1)], open('p', { parked: true, guestPendingUntil: 1000 }), open('p', { parked: true, title: 'Another' }), ['focusWindow', id(3)], ['extendGuestGrace', id(3), 500], ['extendGuestGrace', id(3), 5000], ['extendGuestGrace', id(1), 5000], ['setGeometry', id(3), left], ['maximizeWindow', id(3)], ['serializeWorkspace'], ['unparkWindow', id(3)], ['unparkWindow', id(3)], ['closeWindow', id(3)]]],
      ['conversation', [open('s1', { scrollToTurnUuid: 'turn-1', conversationTab: tab }), open('s2'), open('s1', { conversationTab: { ...tab, swimlaneId: null } }), open('s1', { scrollToTurnUuid: 'turn-2' }), open('s1'), ['clearConversationTab', id(1)], ['clearConversationTab', id(1)], ['clearConversationTab', 'none'], ['clearWindowScrollTarget', id(1)], ['clearWindowScrollTarget', id(1)], ['clearWindowScrollTarget', 'none'], ['serializeWorkspace']]],
      // Maximizing, snapping and moving.
      [task, [open('a'), ['maximizeWindow', id(1)], ['maximizeWindow', id(1)], ['restoreWindow', id(1)], ['restoreWindow', id(1)], ['snapWindow', id(1), left], ['snapWindow', id(1), right], ['toggleMaximizeWindow', id(1)], ['toggleMaximizeWindow', id(1)], ['setGeometry', id(1), { x: 2, y: -1, w: 0.01, h: 5 }], ['toggleMaximizeWindow', 'none'], ['restoreWindow', 'none'], ['maximizeWindow', 'none'], ['snapWindow', 'none', left], ['setGeometry', 'none', left]]],
      // Docking to an edge.
      [task, [...opened('a', 'b'), ['dockWindow', id(1), 'left'], ['dockWindow', id(2), 'right'], ['setSeamRatio', 'w-split-3', 0, 0.7], ['setSeamRatio', 'w-split-3', 0, 0.99], ['setSeamRatio', 'none', 0, 0.5], ['setSplitSizes', 'w-split-3', [1, 3]], ['setSplitSizes', 'w-split-3', [1]], ['untileWindow', id(1)], ['dockWindow', id(1), 'left']]],
      [task, [...opened('a', 'b'), ['dockWindow', id(1), 'right'], ['dockWindow', id(2), 'left'], ['closeWindow', id(1)]]],
      [task, [...opened('a', 'b'), ['setGeometry', id(1), { x: 0.4, y: 0, w: 0.6, h: 1 }], ['dockWindow', id(2), 'left'], open('c'), ['dockWindow', id(3), 'right'], ['dockWindow', id(1), 'left'], ['dockWindow', 'none', 'left']]],
      [task, [...opened('a', 'b'), ['setGeometry', id(1), { x: 0, y: 0, w: 0.95, h: 1 }], ['dockWindow', id(2), 'right'], ['setSeamRatio', 'any', 0, 0.5], ['setSplitSizes', 'any', [1, 1]], ['setTileTreeRect', left], ['untileWindow', id(1)], ['enforceMinPaneSize', 400, 300, 1000, 800]]],
      // Docking into another window.
      ...sides.map((side) => [task, [...opened('a', 'b', 'c'), ['dockIntoWindow', id(1), id(2), side], ['dockIntoWindow', id(3), id(1), side], ['dockIntoWindow', id(3), id(2), side], ['maximizeWindow', id(3)], ['restoreWindow', id(3)], ['closeWindow', id(2)]]]),
      [task, [...opened('a', 'b', 'c', 'd'), ['dockWindow', id(1), 'left'], ['dockIntoWindow', id(2), id(1), 'bottom'], ['snapWindow', id(3), right], ['dockIntoWindow', id(4), id(3), 'top'], ['closeWindow', id(1)], ['closeWindow', id(2)], ['serializeWorkspace'], ['snapWindow', id(3), left]]],
      [task, [...opened('a', 'b', 'c', 'd'), ['dockIntoWindow', id(1), id(2), 'left'], ['setGeometry', id(3), { x: 0.1, y: 0, w: 0.3, h: 0.2 }], ['dockIntoWindow', id(4), id(3), 'right']]],
      [task, [...opened('a', 'b', 'c', 'd'), ['dockIntoWindow', id(1), id(2), 'left'], ['setGeometry', id(3), { x: 0.3, y: 0.8, w: 0.4, h: 0.2 }], ['dockIntoWindow', id(4), id(3), 'right']]],
      [task, [...opened('a', 'b'), ['maximizeWindow', id(2)], ['dockIntoWindow', id(1), id(2), 'top'], ['dockIntoWindow', id(1), id(1), 'top'], ['dockIntoWindow', id(1), 'none', 'top'], ['dockIntoWindow', 'none', id(1), 'top'], ['parkWindow', id(2)], ['dockIntoWindow', id(1), id(2), 'top'], ['dockIntoWindow', id(2), id(1), 'top'], ['dockWindow', id(1), 'left']]],
      // Three in a row.
      [task, [...row, ['untileWindow', id(2)], ['untileWindow', id(3)]]],
      [task, [...row, ['closeWindow', id(1)], ['closeWindow', id(3)]]],
      [task, [...row, ['snapWindow', id(2), left], ['setGeometry', id(1), left]]],
      [task, [...row, ['swapWindows', id(1), id(3)], ['swapWindows', id(1), id(1)], ['swapWindows', id(1), 'none'], ['parkWindow', id(3)], ['parkWindow', id(3)], ['unparkWindow', id(3)]]],
      [task, [...row, ['setTileTreeRect', { x: 0.5, y: 0.2, w: 0.3, h: 0.3 }], ['enforceMinPaneSize', 400, 300, 0, 800], ['enforceMinPaneSize', 200, 400, 1000, 800], ['enforceMinPaneSize', 200, 400, 1000, 800], ['enforceMinPaneSize', 9000, 100, 1000, 800], ['closeWindow', id(1)], ['untileWindow', id(2)]]],
      [task, [...opened('a', 'b', 'c', 'd'), ['dockIntoWindow', id(1), id(2), 'top'], ['dockIntoWindow', id(3), id(2), 'bottom'], ['dockIntoWindow', id(4), id(2), 'left'], ['untileWindow', id(1)], ['untileWindow', id(3)]]],
      [task, [...opened('a', 'b', 'c'), ['dockIntoWindow', id(1), id(2), 'top'], ['dockIntoWindow', id(3), id(2), 'bottom'], ['untileWindow', id(2)]]],
      // The grid of the Command Terminal.
      [terminal, [...opened('1', '2', '3', '4', '5'), ['arrangeTiles', [id(1)]], ['arrangeTiles', [id(1), id(2)]], ['setExpandedWindow', id(2)], ['arrangeTiles', [id(1), id(2), id(3)]], ['arrangeTiles', [id(1), 'none', id(3), id(4)]], ['arrangeTiles', [id(1), id(2), id(3), id(4), id(5)]], ['setExpandedWindow', id(5)], ['setExpandedWindow', id(5)], ['setExpandedWindow', 'none'], ['swapWindows', id(1), id(4)], ['swapWindows', id(1), id(5)], ['closeWindow', id(5)], ['setExpandedWindow', id(1)], open('6'), ['setExpandedWindow', null], ['setExpandedWindow', id(1)], ['arrangeTiles', []], ['arrangeTiles', []]]],
      [terminal, [...opened('1', '2'), ['setExpandedWindow', id(1)], ['closeWindow', id(2)], ['arrangeTiles', [id(1)]], open('3'), ['setExpandedWindow', id(1)], ['parkWindow', id(1)], ['arrangeTiles', [id(1), id(3)]], ['restoreOwn']]],
      [terminal, [...opened('1', '2', '3'), ['arrangeTiles', [id(1), id(2), id(3)]], ['parkWindow', id(2)], ['extendGuestGrace', id(2), 5000], ['parkWindow', id(1)], ['unparkWindow', id(2)]]],
      // Kept for a project, and brought back.
      [task, [...opened('a', 'b', 'c'), ['dockWindow', id(1), 'left'], ['dockWindow', id(2), 'right'], ['focusWindow', id(1)], ['retainWindows', 'one', ['a']], ['serializeWorkspace'], ['retainWindows', 'one', ['b']], ['retainWindows', 'one', []], ['retainWindows', 'one', ['a', 'b']], ['releaseRetainedWindows', 'two'], ['releaseRetainedWindows', 'one']]],
      [task, [...opened('a', 'b'), ['retainWindows', 'one', ['a']], ['applyWorkspace', saved(['x', 'y'], { focusedTaskId: 'y' }), { x: 'session-x' }, null], ['applyWorkspace', savedPair(['a', 'b']), { a: 'session-new' }, null], ['applyWorkspace', saved(['x']), {}, []], ['applyWorkspace', saved(['x']), {}, ['task-detail/x']]]],
      [task, [...opened('a', 'b', 'c'), ['parkWindow', id(1)], ['retainWindows', 'one', ['a', 'b']], ['setExpandedWindow', id(3)], ['applyWorkspace', savedPair(['a', 'b', 'c']), {}, null], ['unparkWindow', id(1)], ['releaseRetainedWindows', 'one']]],
      [task, [...opened('a', 'b'), ['parkWindow', id(1)], ['applyWorkspace', savedPair(['b', 'a']), {}, null], ['applyWorkspace', saved(['a']), {}, null]]],
      [task, [open('a'), open('a', { kind: 'conversation' }), ['retainWindows', 'one', ['a']], ['applyWorkspace', saved(['a', 'a']), {}, null]]],
      [task, [...opened('a', 'b'), ['setExpandedWindow', id(1)], ['applyWorkspace', saved(['x'], { version: 2 }), {}, null], ['applyWorkspace', saved(['x']), {}, null]]],
    ],
  },
  'window-store-wanders': {
    call: playShort,
    inputs: Array.from({ length: 24 }, (_, seed) => [task, wander(seed * 7919 + 1, 34)]),
  },
};
