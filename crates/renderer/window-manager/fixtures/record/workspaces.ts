// A layout to save, and one that comes back from a file.
import type { SerializedWorkspace } from '../../../../../src/shared/types';
import type { ManagedWindow, TileNode, WindowContentKind } from '../../../../../src/renderer/window-manager/store/types';
import { deserializeWorkspace, serializeWorkspace } from '../../../../../src/renderer/window-manager/persistence/workspace';
import { leaf, split } from './pure';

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
  title: `Task ${id}`,
  ...change,
});
const full = { x: 0, y: 0, w: 1, h: 1 };
type SavedWindow = SerializedWorkspace['windows'][number];
const savedWindow = (taskId: string, change: Record<string, unknown> = {}): SavedWindow => ({
  taskId,
  kind: 'task-detail',
  title: `Task ${taskId}`,
  geometry: { x: 0.2, y: 0.2, w: 0.5, h: 0.5 },
  restoreGeometry: null,
  state: 'floating',
  ...change,
}) as SavedWindow;
const saved = (windows: SavedWindow[], more: Record<string, unknown> = {}): SerializedWorkspace => ({
  version: 1, windows, tileTree: null, tileTreeRect: full, focusedTaskId: null, ...more,
}) as SerializedWorkspace;
const at = (taskId: string) => ({ kind: 'leaf', taskId });
const row = (children: unknown[], sizes: number[], direction = 'horizontal') => ({ kind: 'split', direction, children, sizes });
const tiled = (taskId: string, change: Record<string, unknown> = {}) => savedWindow(taskId, { state: 'tiled', ...change });

export const workspaceRecordings = {
  'serialize-workspace': {
    call: (windows: ManagedWindow[], tree: TileNode | null, rect: typeof full, focused: string | null) => serializeWorkspace(windows, tree, rect, focused),
    inputs: [
      [[], null, full, null],
      [[windowOf('a'), windowOf('b', { state: 'maximized', restoreGeometry: { x: 0.1, y: 0.2, w: 0.3, h: 0.4 }, skipEnterAnimation: true })], null, full, 'b'],
      [[windowOf('a'), windowOf('b', { kind: 'conversation', title: 'D\u00e9j\u00e0 \u{1f600}' })], split('row', 'horizontal', [leaf('a'), split('in', 'vertical', [leaf('b'), leaf('gone')])], [0.4, 0.6]), { x: 0, y: 0.5, w: 1, h: 0.5 }, 'gone'],
    ],
  },
  'deserialize-workspace': {
    call: (workspace: SerializedWorkspace, kind: WindowContentKind, known: string[] | null) => {
      let windows = 0;
      let tiles = 0;
      return deserializeWorkspace(workspace, {
        kind,
        resolveSessionId: (anchor, windowKind) => (windowKind === 'conversation' ? anchor : `${windowKind}-session`),
        isKnownAnchor: (anchor, windowKind) => known === null || windowKind === 'conversation' || known.includes(anchor),
        makeWindowId: () => `window-${(windows += 1)}`,
        makeTileId: (prefix) => `${prefix}-${(tiles += 1)}`,
      });
    },
    inputs: [
      [saved([]), 'task-detail', null],
      [saved([savedWindow('a')], { version: 2 }), 'task-detail', null],
      [saved([savedWindow('a'), savedWindow('b', { state: 'maximized', restoreGeometry: { x: 0.1, y: 0.1, w: 0.2, h: 0.2 } })], { focusedTaskId: 'b' }), 'task-detail', null],
      [saved([savedWindow('a'), savedWindow('gone')], { focusedTaskId: 'gone' }), 'task-detail', ['a']],
      [saved([savedWindow('gone')]), 'task-detail', []],
      // Kinds: none, one nobody knows, and one other than the layer's.
      [saved([savedWindow('1', { kind: undefined }), savedWindow('2', { kind: 'other' }), savedWindow('s', { kind: 'conversation' })]), 'command-terminal', ['1', '2']],
      // Places outside the overlay, and a state nobody knows.
      [saved([savedWindow('a', { geometry: { x: 5, y: -5, w: 9, h: 0.001 }, restoreGeometry: { x: -1, y: 0.99, w: 0, h: 2 } }), savedWindow('b', { state: 'minimized' })], { tileTreeRect: { x: 0.9, y: 0, w: 0.5, h: 0 } }), 'task-detail', null],
      // Tiles.
      [saved([tiled('a'), tiled('b')], { tileTree: row([at('a'), at('b')], [0.3, 0.7]), focusedTaskId: 'a' }), 'task-detail', null],
      [saved([tiled('a'), tiled('b'), tiled('c')], { tileTree: row([at('a'), row([at('b'), at('c')], [0.5, 0.5], 'vertical')], [0.3, 0.7]) }), 'task-detail', null],
      [saved([tiled('a', { restoreGeometry: { x: 0.3, y: 0.3, w: 0.3, h: 0.3 } }), tiled('gone')], { tileTree: row([at('a'), at('gone')], [0.3, 0.7]) }), 'task-detail', ['a']],
      [saved([tiled('a'), savedWindow('b')], { tileTree: null }), 'task-detail', null],
      [saved([savedWindow('a', { state: 'maximized' }), tiled('b')], { tileTree: row([at('a'), at('b')], [0.5, 0.5]) }), 'task-detail', null],
      [saved([tiled('a'), tiled('b')], { tileTree: row([at('a'), at('b')], [1]) }), 'task-detail', null],
      [saved([savedWindow('a'), savedWindow('a')], { focusedTaskId: 'a', tileTree: row([at('a'), at('a')], [0.5, 0.5]) }), 'task-detail', null],
    ],
  },
};
