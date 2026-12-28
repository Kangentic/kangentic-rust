// Geometry, the tile tree and the grid: functions whose answer comes from their arguments.
import {
  clamp,
  clampGeometry,
  defaultWindowGeometry,
  fractionalToPixels,
  pixelsToFractional,
} from '../../../../../src/renderer/window-manager/store/geometry';
import { monitorAnchorToTaskId, monitorDetailAnchor, parseMonitorAnchor } from '../../../../../src/renderer/window-manager/store/monitor-anchor';
import { findWindowTreeViolations } from '../../../../../src/renderer/window-manager/store/tree-invariants';
import type { ManagedWindow, TileNode } from '../../../../../src/renderer/window-manager/store/types';
import { hostArrangementTree, isHostArranged, windowIdsInReadingOrder } from '../../../../../src/renderer/window-manager/tiling/host-arrangement';
import { heldSplitSizes, resolveTileLayout } from '../../../../../src/renderer/window-manager/tiling/resolve-layout';
import {
  clampTileRatio,
  collectWindowIds,
  equalSizes,
  insertWindowIntoTree,
  removeWindowFromTree,
  seamPairRatio,
  setSeamRatio,
  setSplitSizes,
  swapWindowsInTree,
  treeContainsWindow,
  wrapTreeWithRoot,
} from '../../../../../src/renderer/window-manager/tiling/tree-ops';

export const leaf = (id: string): TileNode => ({ kind: 'leaf', id: `leaf-${id}`, windowId: id });
export const split = (id: string, direction: 'horizontal' | 'vertical', children: TileNode[], sizes?: number[]): TileNode => ({
  kind: 'split',
  id,
  direction,
  children,
  sizes: sizes ?? children.map(() => 1 / children.length),
});

const pair = split('row', 'horizontal', [leaf('a'), leaf('b')]);
const thirds = split('row', 'horizontal', [leaf('a'), leaf('b'), leaf('c')], [0.2, 0.3, 0.5]);
const nested = split('row', 'horizontal', [leaf('a'), split('column', 'vertical', [leaf('b'), leaf('c')], [0.3, 0.7])], [0.6, 0.4]);
const grid = split('row', 'horizontal', [
  split('left', 'vertical', [leaf('a'), leaf('c')], [0.7, 0.3]),
  split('right', 'vertical', [leaf('b'), leaf('d')], [0.2, 0.8]),
]);
const deep = split('column', 'vertical', [
  leaf('a'),
  split('row', 'horizontal', [leaf('b'), split('inner', 'vertical', [leaf('c'), leaf('d'), leaf('e')], [1, 2, 3])], [3, 1]),
], [0.25, 0.75]);
// What a damaged file can hold: too few sizes, too many, and none that say anything.
const short = split('row', 'horizontal', [leaf('a'), leaf('b'), leaf('c')], [0.5, 0.5]);
const long = split('row', 'vertical', [leaf('a'), leaf('b')], [0.2, 0.2, 0.6]);
const zero = split('row', 'horizontal', [leaf('a'), leaf('b')], [0, 0]);
const trees = [leaf('a'), pair, thirds, nested, grid, deep, zero];

const sizes = [{ width: 1000, height: 800 }, { width: 333, height: 77 }, { width: 0, height: 0 }];
const same = (tree: TileNode, next: TileNode | null) => ({ tree: next, isSame: next === tree });

const windowOf = (id: string, change: Partial<ManagedWindow> = {}): ManagedWindow => ({
  id,
  kind: 'task-detail',
  anchor: `task-${id}`,
  sessionId: null,
  geometry: { x: 0.1, y: 0.1, w: 0.5, h: 0.5 },
  state: 'floating',
  zIndex: 1,
  leafId: null,
  sessionStatus: 'closed',
  restoreGeometry: null,
  title: id,
  ...change,
});
const tiled = (id: string): ManagedWindow => windowOf(id, { state: 'tiled', leafId: `leaf-${id}` });
const byId = (...windows: ManagedWindow[]) => Object.fromEntries(windows.map((window) => [window.id, window]));
const full = { x: 0, y: 0, w: 1, h: 1 };

export const pureRecordings = {
  'fractional-to-pixels': {
    call: fractionalToPixels,
    inputs: sizes.flatMap((size) => [[{ x: 0.5, y: 0.25, w: 0.5, h: 0.5 }, size], [{ x: 0.3, y: 0.1, w: 0.7, h: 1 / 3 }, size]]),
  },
  'pixels-to-fractional': {
    call: pixelsToFractional,
    inputs: sizes.map((size) => [{ left: 100, top: 50, width: 200, height: 100 }, size]),
  },
  clamp: { call: clamp, inputs: [[5, 0, 10], [-1, 0, 10], [11, 0, 10], [5, 10, 0], [0.5, 0.5, 0.5]] },
  'clamp-geometry': {
    call: clampGeometry,
    inputs: [
      [{ x: 1.5, y: -0.2, w: 0.01, h: 0.01 }],
      [{ x: 0.3, y: 0.4, w: 0.4, h: 0.5 }],
      [{ x: 0.9, y: 0.9, w: 0.5, h: 3 }],
      [{ x: -4, y: 7, w: 2, h: 0 }],
    ],
  },
  'default-window-geometry': { call: defaultWindowGeometry, inputs: [0, 1, 2, 3, 4, 5, 11].map((index) => [index]) },
  'monitor-anchor': {
    call: (anchor: string) => ({ parsed: parseMonitorAnchor(anchor), taskId: monitorAnchorToTaskId(anchor) }),
    inputs: [['project:task'], ['task'], [':task'], ['project:'], [''], ['project:task:more'], ['pr\u00f6ject:t\u{1f600}']],
  },
  'monitor-detail-anchor': { call: monitorDetailAnchor, inputs: [['project', 'task'], ['', '']] },

  'clamp-tile-ratio': { call: clampTileRatio, inputs: [[0], [0.1], [0.5], [0.95], [-3]] },
  'equal-sizes': { call: equalSizes, inputs: [[0], [1], [3], [7]] },
  'read-tree': {
    call: (tree: TileNode | null) => ({
      ids: collectWindowIds(tree),
      contains: ['a', 'c', 'e', 'x'].map((id) => treeContainsWindow(tree, id)),
      readingOrder: windowIdsInReadingOrder(tree),
    }),
    inputs: [[null], ...trees.map((tree) => [tree]), [long], [split('column', 'vertical', [leaf('a'), pair.kind === 'split' ? split('low', 'horizontal', [leaf('y'), leaf('x')]) : pair])]],
  },
  'swap-windows-in-tree': {
    call: (tree: TileNode, first: string, second: string) => same(tree, swapWindowsInTree(tree, first, second)),
    inputs: [[pair, 'a', 'b'], [deep, 'a', 'e'], [grid, 'd', 'a'], [pair, 'a', 'a'], [pair, 'a', 'x'], [pair, 'x', 'b']],
  },
  'remove-window-from-tree': {
    call: (tree: TileNode, id: string) => same(tree, removeWindowFromTree(tree, id)),
    inputs: [
      ...[leaf('a'), pair, thirds, nested, grid, deep].flatMap((tree) => ['a', 'b', 'c', 'x'].map((id) => [tree, id])),
      [deep, 'd'],
      [zero, 'a'],
      [split('row', 'horizontal', [leaf('a'), leaf('b'), leaf('c')], [0, 0, 1]), 'c'],
      [split('row', 'horizontal', [leaf('a'), leaf('a')]), 'a'],
    ],
  },
  'insert-window-into-tree': {
    call: (tree: TileNode, target: string, side: 'left' | 'right' | 'top' | 'bottom') =>
      same(tree, insertWindowIntoTree(tree, target, 'new', 'new-leaf', 'new-split', side)),
    inputs: [leaf('a'), pair, nested, deep].flatMap((tree) =>
      ['a', 'c', 'x'].flatMap((target) => ['left', 'right', 'top', 'bottom'].map((side) => [tree, target, side])),
    ),
  },
  'wrap-tree-with-root': {
    call: (tree: TileNode, side: 'left' | 'right' | 'top' | 'bottom') => wrapTreeWithRoot(tree, leaf('new'), side, 'new-split'),
    inputs: [leaf('a'), thirds, deep].flatMap((tree) => ['left', 'right', 'top', 'bottom'].map((side) => [tree, side])),
  },
  'set-seam-ratio': {
    call: (tree: TileNode, id: string, index: number, ratio: number) => {
      const next = setSeamRatio(tree, id, index, ratio);
      return { ...same(tree, next), ratio: seamPairRatio(next, id, index) };
    },
    inputs: [
      [pair, 'row', 0, 0.3],
      [thirds, 'row', 1, 0.99],
      [thirds, 'row', 2, 0.5],
      [nested, 'column', 0, 0.01],
      [deep, 'inner', 1, 0.6],
      [deep, 'missing', 0, 0.6],
      [leaf('a'), 'row', 0, 0.5],
      [zero, 'row', 0, 0.5],
    ],
  },
  'set-split-sizes': {
    call: (tree: TileNode, id: string, next: number[]) => same(tree, setSplitSizes(tree, id, next)),
    inputs: [
      [pair, 'row', [1, 3]],
      [thirds, 'row', [0.1, 0.1, 0.1]],
      [deep, 'inner', [3, 2, 1]],
      [thirds, 'row', [1, 2]],
      [pair, 'row', [0, 1]],
      [pair, 'row', [-1, 2]],
      [pair, 'missing', [1, 2]],
      [leaf('a'), 'row', [1]],
    ],
  },
  'resolve-tile-layout': {
    call: (tree: TileNode, container: { width: number; height: number }, gap: number, seam: number, origin?: { left: number; top: number }, minPane?: { width: number; height: number }) =>
      resolveTileLayout(tree, container, gap, seam, origin, minPane),
    inputs: [
      ...trees.flatMap((tree) => [
        [tree, sizes[0], 0, 6],
        [tree, sizes[1], 8, 4, { left: 12.5, top: 30 }],
        [tree, sizes[0], 0, 6, { left: 0, top: 0 }, { width: 300, height: 220 }],
        [tree, sizes[1], 4, 6, { left: 0, top: 0 }, { width: 300, height: 220 }],
      ]),
      [short, sizes[0], 0, 6],
      [short, sizes[0], 0, 6, { left: 0, top: 0 }, { width: 300, height: 220 }],
      [long, sizes[0], 0, 6],
      [long, sizes[0], 0, 6, { left: 0, top: 0 }, { width: 300, height: 220 }],
    ],
  },
  'held-split-sizes': {
    call: heldSplitSizes,
    inputs: [
      ...trees.flatMap((tree) => sizes.map((size) => [tree, size, 0, { width: 300, height: 220 }])),
      [deep, { width: 1000, height: 800 }, 10, { width: 260, height: 180 }],
      [thirds, { width: 900.4, height: 800 }, 0, { width: 180.4, height: 100 }],
      [short, sizes[0], 0, { width: 300, height: 220 }],
    ],
  },
  'host-arrangement-tree': {
    call: (ids: string[]) => {
      let made = 0;
      return hostArrangementTree(ids, (prefix) => `${prefix}-${(made += 1)}`);
    },
    inputs: [[[]], [['a']], [['a', 'b']], [['a', 'b', 'c']], [['a', 'b', 'c', 'd']], [['a', 'b', 'c', 'd', 'e']]],
  },
  'is-host-arranged': {
    call: isHostArranged,
    inputs: [
      [{}, null, full],
      [{}, pair, full],
      [byId(windowOf('a', { geometry: full })), null, full],
      [byId(windowOf('a')), null, full],
      [byId(windowOf('a', { geometry: full, state: 'snapped' })), null, full],
      [byId(windowOf('a', { geometry: full }), windowOf('b', { parked: true })), null, full],
      [byId(tiled('a'), tiled('b')), pair, full],
      [byId(tiled('a'), tiled('b')), pair, { x: 0, y: 0, w: 0.5, h: 1 }],
      [byId(tiled('a'), tiled('b')), pair, { x: 0.0000001, y: 0, w: 1, h: 1 }],
      [byId(tiled('a'), windowOf('b')), pair, full],
      [byId(tiled('a'), tiled('b'), tiled('c')), nested, full],
      [byId(tiled('a'), tiled('b'), tiled('c')), thirds, full],
      [byId(tiled('a'), tiled('b'), tiled('c'), tiled('d')), grid, full],
      [byId(tiled('a'), tiled('b'), tiled('c'), tiled('d')), nested, full],
      [byId(tiled('a'), tiled('b')), null, full],
    ],
  },
  'find-window-tree-violations': {
    call: findWindowTreeViolations,
    inputs: [
      [{}, null],
      [byId(windowOf('a')), null],
      [byId(tiled('a'), tiled('b')), pair],
      [byId(windowOf('a'), tiled('b')), pair],
      [byId(tiled('a')), null],
      [byId(windowOf('a', { leafId: 'leaf-a' })), null],
      [byId(windowOf('a', { state: 'snapped', leafId: 'leaf-a' }), tiled('b')), pair],
      [byId(tiled('a'), tiled('b')), split('row', 'horizontal', [leaf('a'), leaf('b'), leaf('a')])],
      [byId(tiled('a')), pair],
      [byId(tiled('a')), leaf('a')],
      [byId(windowOf('a', { state: 'maximized', leafId: 'leaf-a' }), tiled('b')), pair],
      [byId(windowOf('a', { state: 'maximized' }), tiled('b')), pair],
      [byId(windowOf('a', { state: 'maximized', leafId: 'leaf-a' })), null],
      [byId({ ...tiled('a'), parked: true }, { ...tiled('b'), retainedProjectId: 'project' }), pair],
      [byId(windowOf('a', { state: 'tiled', leafId: '' })), null],
    ],
  },
};
