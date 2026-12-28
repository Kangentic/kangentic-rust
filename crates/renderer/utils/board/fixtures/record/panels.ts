import type { CommandTerminalPanelGeometry, CommandTerminalPanelPlaces, CommandTerminalPanelShape } from '../../../../../../src/shared/types';
import * as panel from '../../../../../../src/renderer/utils/command-terminal-panel';
import * as scroll from '../../../../../../src/renderer/utils/diff-scroll-memory';
import { resolveFoldingEdgeDrag } from '../../../../../../src/renderer/utils/folding-edge-drag';
import { resolveGpuNotice } from '../../../../../../src/renderer/utils/gpu-notice';
import { DND_ACCESSIBILITY, SORTABLE_ATTRIBUTES } from '../../../../../../src/renderer/utils/dnd-accessibility';
import { POINTER_SENSOR_OPTIONS } from '../../../../../../src/renderer/utils/dnd-sensor-options';
import { constant, each, pairs, seeded } from './helpers';

const place = (x: number, y: number, w: number, h: number, maximized = false): CommandTerminalPanelGeometry => ({ x, y, w, h, maximized });
const AREA = { width: 2000, height: 1000 };
const TWO_MIN = { width: 1462, height: 242 };
const ONE_MIN = { width: 832, height: 242 };
const TALL_MIN = { width: 100, height: 500 };
const DEFAULT_PLACE = place(0.2, 0.15, 0.6, 0.7);
const next = seeded(5);
const share = () => next(1000) / 1000;
const shapes: CommandTerminalPanelShape[] = ['one', 'two', 'grid'];
const saved: CommandTerminalPanelPlaces[] = [
  {}, { one: place(0.3, 0.2, 0.45, 0.6) }, { two: place(0.3, 0.4, 0.2, 0.2, true) }, { grid: place(0.05, 0.05, 0.9, 0.9) },
  { one: place(0.1, 0.1, 0.3, 0.3), grid: place(0, 0, 1, 1) }, { one: place(0, 0, 0.1, 0.1), two: place(0.5, 0.6, 0.1, 0.1) }, { two: place(0.1, 0.1, 0.2, 0.2), grid: place(0.4, 0.4, 0.2, 0.2) },
  { one: place(0.1, 0.1, 0.2, 0.2), two: place(0.2, 0.2, 0.3, 0.3), grid: place(0.4, 0.4, 0.2, 0.2) },
];
const legacies = [null, undefined, place(0.1, 0.12, 0.85, 0.7, true), place(0, 0, 0.1, 0.1)];

const drag = (values: [number, number, number][]) => values.map(([raw, minWidth, maxWidth]): [{ raw: number; minWidth: number; maxWidth: number }] => [{ raw, minWidth, maxWidth }]);

const announcements = DND_ACCESSIBILITY.announcements;
type Sortable = { index?: unknown; items?: unknown } | null | undefined;
const over = (sortable: Sortable) => ({ id: 'item', rect: { width: 0, height: 0, top: 0, left: 0, bottom: 0, right: 0 }, disabled: false, data: { current: sortable === undefined ? undefined : { sortable } } });
const items = (count: number) => Array.from({ length: count }, (_, index) => `item-${index}`);

export default {
  'command-terminal-panel-shape': { call: panel.commandTerminalPanelShape, inputs: each([0, 1, 2, 3, 4, 9]) },
  'read-panel-places': {
    call: panel.readPanelPlaces,
    inputs: each<unknown>([
      null, undefined, 'one', '', 1, true, [], [place(0, 0, 1, 1)], {},
      { one: place(0.1, 0.1, 0.5, 0.5), two: { x: 'left', y: 0, w: 1, h: 1 }, grid: null, three: place(0.1, 0.1, 0.5, 0.5) },
      { one: { x: 0, y: 0, w: 1 }, two: place(NaN, 0, 1, 1), grid: place(0, 0, Infinity, 1) },
      { grid: place(0, 0, 1, 1, true), one: place(-0.25, 0.1, 0.5, 0.5) }, { one: [0, 0, 1, 1], two: 'x' },
    ]),
  },
  // Without `maximized` the original keeps the object as it was saved.
  'read-panel-places-without-maximized': {
    call: panel.readPanelPlaces,
    inputs: each<unknown>([{ one: { x: 0.1, y: 0.1, w: 0.5, h: 0.5 } }, { two: { x: 0, y: 0, w: 1, h: 1, maximized: 'yes' } }]),
  },
  'grow-place-around-center': {
    call: panel.growPlaceAroundCenter,
    inputs: [
      ...[AREA, { width: 0, height: 0 }, { width: 2000, height: 0 }, { width: 0, height: 1000 }, { width: -5, height: 10 }, { width: 1000, height: 600 }]
        .map((area): [CommandTerminalPanelGeometry, panel.PanelAreaSize, panel.PanelAreaSize] => [place(0.4, 0.4, 0.2, 0.2), area, TWO_MIN]),
      [place(0.8, 0.4, 0.18, 0.2), AREA, TWO_MIN], [place(0.4, 0.85, 0.2, 0.1), AREA, TALL_MIN], [place(0.4, 0, 0.2, 0.1), AREA, TALL_MIN], [place(0.1, 0.1, 0.8, 0.8, true), AREA, ONE_MIN],
      ...Array.from({ length: 60 }, (): [CommandTerminalPanelGeometry, panel.PanelAreaSize, panel.PanelAreaSize] => [place(share() * 1.4 - 0.2, share() * 1.4 - 0.2, share(), share(), next(2) === 0), { width: next(3000), height: next(2000) }, { width: next(1600), height: next(900) }]),
    ],
  },
  'resolve-panel-place': {
    call: panel.resolvePanelPlace,
    inputs: pairs(shapes, saved).flatMap(([shape, places]) => legacies.map((legacy): Parameters<typeof panel.resolvePanelPlace> => [{ places, legacy, shape, area: AREA, minSize: shape === 'one' ? ONE_MIN : TWO_MIN, defaultGeometry: DEFAULT_PLACE }]))
      // A single place that lacks a number.
      .concat([{ x: 'left', y: 0, w: 1, h: 1 }, { x: 0.1, y: 0.1, w: 0.5 }, place(NaN, 0, 1, 1), place(0, 0, Infinity, 1)].map((legacy) => [{ places: {}, legacy: legacy as never, shape: 'two', area: AREA, minSize: TWO_MIN, defaultGeometry: DEFAULT_PLACE }])),
  },

  'make-diff-scroll-key': { call: scroll.makeDiffScrollKey, inputs: [['task-1', 'src/app.ts'], ['', ''], ['a:b', 'C:\\x\\é.ts']] },
  'diff-scroll-memory': {
    call: (saves: [string, scroll.DiffScrollPosition][], key: string) => {
      for (const [name, position] of saves) scroll.saveDiffScroll(name, position);
      return scroll.getSavedDiffScroll(key);
    },
    inputs: [[[], 'never'], [[['a', { scrollTop: 420, scrollLeft: 12 }]], 'a'], [[['b', { scrollTop: 100, scrollLeft: 0 }], ['b', { scrollTop: 250.5, scrollLeft: 0 }]], 'b']],
  },
  'clamp-diff-scroll-top': {
    call: scroll.clampDiffScrollTop,
    inputs: [[300, 2000, 500], [4000, 2000, 500], [1500, 2000, 500], [800, 300, 500], [800, 0, 0], [-40, 2000, 500], [NaN, 2000, 500], [800, NaN, 500], [800, 2000, NaN], [Infinity, 2000, 500], [10.25, 20.75, 5.5]],
  },
  'resolve-diff-scroll-action': {
    call: scroll.resolveDiffScrollAction,
    inputs: [
      [{ scrollTop: 300, scrollLeft: 5 }, [{ modifiedStartLineNumber: 50 }]], [{ scrollTop: 80, scrollLeft: 0 }, null], [undefined, null],
      [undefined, [{ modifiedStartLineNumber: 87 }, { modifiedStartLineNumber: 140 }]], [undefined, [{ modifiedStartLineNumber: 0 }]], [undefined, []],
    ],
  },

  'resolve-folding-edge-drag': {
    call: resolveFoldingEdgeDrag,
    inputs: drag([
      [230, 200, 400], [301.6, 200, 400], [301.5, 200, 400], [900, 200, 400], [199, 200, 400], [150, 200, 400], [100, 200, 400], [99.99, 200, 400], [99, 200, 400], [36, 200, 400], [-50, 200, 400],
      [380, 200, 248], [380, 200, 200], [380, 200, 150], [200.5, 200.5, 400],
    ]),
  },

  'resolve-gpu-notice': {
    call: resolveGpuNotice,
    inputs: each([null, undefined, ...pairs([true, false], [true, false]).map(([softwareRendering, noticePending]) => ({ softwareRendering, webglAvailable: true, webglFeatureStatus: 'enabled', noticePending }))]),
  },

  'drag-announcements': {
    call: (sortable: Sortable, isOver: boolean) => {
      const target = isOver ? over(sortable) : null;
      return [announcements.onDragStart(), announcements.onDragOver({ over: target }), announcements.onDragEnd({ over: target }), announcements.onDragCancel()];
    },
    inputs: [[null, false], [undefined, true], [null, true], [{ index: 0, items: items(4) }, true], [{ index: 3, items: items(1234) }, true], [{ index: 1233, items: items(1234) }, true], [{ index: -1, items: items(4) }, true], [{ index: 0, items: [] }, true]],
  },
  'drag-attributes': constant([DND_ACCESSIBILITY.screenReaderInstructions.draggable, SORTABLE_ATTRIBUTES.roleDescription, POINTER_SENSOR_OPTIONS.activationConstraint.distance]),
};
