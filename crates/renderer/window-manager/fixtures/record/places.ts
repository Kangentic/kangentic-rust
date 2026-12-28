// Where a dragged window lands, what a click outside closes, and what a project switch keeps.
import type { WindowLightDismiss } from '../../../../../src/shared/types';
import { planWindowRetention } from '../../../../../src/renderer/window-manager/bridge/retained-task-snapshots';
import { collectCandidatePanes, resolveDockTarget, type CandidatePane } from '../../../../../src/renderer/window-manager/dnd/drop-zone';
import { detectScreenDockEdge, snapEdgeToGeometry } from '../../../../../src/renderer/window-manager/dnd/snap';
import { classifySnapZone, nextSnap, type SnapZone } from '../../../../../src/renderer/window-manager/dnd/snap-zones';
import { resolveLightDismissTargets } from '../../../../../src/renderer/window-manager/light-dismiss/resolve-targets';
import type { ManagedWindow } from '../../../../../src/renderer/window-manager/store/types';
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
  title: id,
  ...change,
});
const byId = (...windows: ManagedWindow[]) => Object.fromEntries(windows.map((window) => [window.id, window]));
const overlay = { width: 1000, height: 800 };
const full = { x: 0, y: 0, w: 1, h: 1 };
const left = { x: 0, y: 0, w: 0.5, h: 1 };
const pair = split('row', 'horizontal', [leaf('a'), leaf('b')], [0.4, 0.6]);
const zones: SnapZone[] = ['maximized', 'floating', 'left-half', 'right-half', 'top-half', 'top-left', 'top-right', 'bottom-left', 'bottom-right'];

const pane = (windowId: string, zIndex: number, rect: [number, number, number, number]): CandidatePane =>
  ({ windowId, zIndex, rect: { left: rect[0], top: rect[1], width: rect[2], height: rect[3] } });
const one = [pane('a', 1, [100, 100, 300, 200])];
const overlapping = [pane('a', 2, [100, 100, 300, 200]), pane('b', 5, [300, 100, 300, 200]), pane('c', 5, [300, 100, 200, 200])];
const across = [100, 199, 200, 201, 250, 299, 300, 301, 400, 401];
const parked = windowOf('p', { parked: true });
const kept = windowOf('k', { retainedProjectId: 'other' });
const talk = windowOf('t', { kind: 'conversation' });

export const placeRecordings = {
  'detect-screen-dock-edge': {
    call: detectScreenDockEdge,
    inputs: [[0, 0], [6, 6], [6, 7], [7, 7], [993, 400], [994, 400], [994, 794], [500, 794], [500, 793], [-20, 900], [500, -3]]
      .map(([x, y]) => [x, y, overlay]),
  },
  'snap-edge-to-geometry': { call: snapEdgeToGeometry, inputs: [['left'], ['right'], ['bottom'], ['maximize']] },
  'classify-snap-zone': {
    call: classifySnapZone,
    inputs: [
      ...[0, 0.05, 0.08, 0.081, 0.25, 0.42, 0.5, 0.58].flatMap((x) => [0, 0.079, 0.3, 0.5].flatMap((y) =>
        [[0.5, 0.5], [0.5, 1], [1, 0.5], [1, 1], [0.42, 0.93], [0.3, 0.3]].map(([w, h]) => [{ x, y, w, h }]))),
    ],
  },
  'next-snap': { call: nextSnap, inputs: zones.flatMap((zone) => ['left', 'right', 'up', 'down'].map((direction) => [zone, direction])) },
  'collect-candidate-panes': {
    call: collectCandidatePanes,
    inputs: [
      ['a', byId(windowOf('a'), windowOf('b', { zIndex: 4 })), null, overlay, full],
      ['a', byId(windowOf('a'), windowOf('b', { state: 'maximized' }), parked, kept), null, overlay, full],
      ['a', byId(windowOf('b', { zIndex: 3 }), windowOf('a', { zIndex: 2 }), windowOf('c')), pair, overlay, full],
      ['c', byId(windowOf('b'), windowOf('a'), windowOf('c'), windowOf('d', { zIndex: 9 })), pair, overlay, left],
      ['c', byId(windowOf('b')), pair, overlay, { x: 0.25, y: 0.5, w: 0.5, h: 0.5 }],
    ],
  },
  'resolve-dock-target': {
    call: resolveDockTarget,
    inputs: [
      ...across.flatMap((pointerX) => [100, 199, 200, 300, 301].map((pointerY) => [{ pointerX, pointerY, candidates: one, deltaX: 200, deltaY: 0 }])),
      ...[350, 450, 550].map((pointerX) => [{ pointerX, pointerY: 150, candidates: overlapping, deltaX: 0, deltaY: -200 }]),
      ...[[0, 0], [120, 0], [0, -121], [85, 85], [84, 84]].map(([deltaX, deltaY]) => [{ pointerX: 150, pointerY: 150, candidates: one, deltaX, deltaY }]),
      [{ pointerX: 5, pointerY: 5, candidates: [pane('flat', 1, [0, 0, 0, 10]), pane('all', 0, [0, 0, 50, 50])], deltaX: 200, deltaY: 0 }],
      [{ pointerX: 0, pointerY: 5, candidates: [pane('flat', 1, [0, 0, 0, 10]), pane('all', 0, [0, 0, 50, 50])], deltaX: 200, deltaY: 0 }],
    ],
  },
  'resolve-light-dismiss-targets': {
    call: (policy: WindowLightDismiss, windows: Record<string, ManagedWindow>, focused: string | null) => resolveLightDismissTargets(policy, windows, focused),
    inputs: (['off', 'single', 'focused', 'all'] as const).flatMap((policy) => [
      [policy, {}, null],
      [policy, byId(windowOf('a')), 'a'],
      [policy, byId(windowOf('a'), parked, kept), 'p'],
      [policy, byId(windowOf('a'), windowOf('b')), 'b'],
      [policy, byId(windowOf('a'), windowOf('b')), null],
    ]),
  },
  'plan-window-retention': {
    call: (windows: ManagedWindow[], mounted: string[]) => {
      const plan = planWindowRetention(windows, new Set(mounted));
      return { retainAnchors: plan.retainAnchors, snapshotTaskIds: [...plan.snapshotTaskIds].sort() };
    },
    inputs: [
      [[], ['task-a']],
      [[windowOf('a'), windowOf('b'), parked, kept, talk], ['task-a', 'task-p', 'task-k', 'task-t']],
      [[windowOf('a'), kept], []],
    ],
  },
};
