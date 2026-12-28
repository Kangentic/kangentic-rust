import { cascadePopOutPosition } from '../../../../../../../src/main/pop-out/cascade';
import { choosePopOutPlacement, type PlacementDisplay, type PlacementRect, type PlacementSize } from '../../../../../../../src/main/pop-out/placement';

const rect = (x: number, y: number, width: number, height: number): PlacementRect => ({ x, y, width, height });
const display = (bounds: PlacementRect, taskbar = 40): PlacementDisplay => ({ bounds, workArea: { ...bounds, height: bounds.height - taskbar } });

const LEFT = display(rect(0, 0, 1920, 1080));
const MIDDLE = display(rect(1920, 0, 2560, 1440));
const RIGHT = display(rect(4480, 0, 1920, 1080));
const ABOVE = display(rect(0, -1080, 1920, 1080), 25);
const SMALL = display(rect(1920, 0, 1024, 600));
const TINY = display(rect(-401, 3, 401, 301), 0);
const DISPLAYS: PlacementDisplay[][] = [
  [], [LEFT], [LEFT, MIDDLE], [MIDDLE, LEFT], [LEFT, MIDDLE, RIGHT], [LEFT, RIGHT, MIDDLE], [LEFT, SMALL], [LEFT, TINY], [ABOVE, LEFT, RIGHT],
  // Two that mirror each other, and two as far from the one between them. The original tells displays apart by
  // object, and Electron makes one for each, so the mirror is a copy.
  [LEFT, { ...LEFT }],[display(rect(0, 0, 1000, 1000)), display(rect(1000, 0, 1000, 1000)), display(rect(2000, 0, 1000, 1000))],
];
const OPENERS = [
  rect(100, 100, 1400, 900), rect(2200, 200, 1100, 800), rect(1700, 100, 1400, 900), rect(4600, 100, 1000, 700), rect(-5000, 100, 1000, 700),
  rect(1000, 0, 1000, 1000), rect(500, 0, 1000, 1000), rect(0, 0, 0, 0),
];
const SAVED = [
  null, rect(300, 100, 1000, 700), rect(4600, 100, 1000, 700), rect(9000, 100, 1000, 700), rect(4000, 900, 1000, 700), rect(300, 100, 330, 250),
  rect(2000, 100, 1001, 701), rect(1920, 0, 2560, 1400), rect(100.5, 20.25, 800.5, 600.5),
];
const SIZES: [PlacementSize, PlacementSize][] = [[{ width: 1100, height: 800 }, { width: 640, height: 480 }], [{ width: 1280, height: 820 }, { width: 820, height: 520 }]];

const AREA = rect(0, 0, 1920, 1080);
const SECOND_AREA = rect(-1280, 25, 1280, 775);

export default {
  'pop-out-cascade': {
    call: cascadePopOutPosition,
    inputs: [
      ...[0, 1, 2, 7, 8, 40].flatMap((count) => [rect(110, 90, 900, 700), rect(1000, 352, 900, 700), rect(0, 0, 1892, 1052), rect(0, 0, 1893, 1053), rect(5, 5, 4000, 3000)].map((base) => [base, count, AREA] as const)),
      ...[-1, 1, 3, 20].flatMap((count) => [rect(-1280, 25, 900, 700), rect(-300, 90, 272, 200), rect(-1100.5, 60.25, 640, 480)].map((base) => [base, count, SECOND_AREA] as const)),
    ],
  },
  'pop-out-placement': {
    call: (displays: PlacementDisplay[], openerBounds: PlacementRect, savedBounds: PlacementRect | null, defaultSize: PlacementSize, minSize: PlacementSize) =>
      choosePopOutPlacement({ displays, openerBounds, savedBounds, defaultSize, minSize }),
    inputs: DISPLAYS.flatMap((displays) => OPENERS.flatMap((opener) => SAVED.map((saved, index) => [displays, opener, saved, ...SIZES[index % SIZES.length]] as const))),
  },
};
