import * as mark from '../../../../../src/artifact-viewer/mark-math';
import * as math from '../../../../../src/artifact-viewer/view-math';
import { boardsToKeep, linkedFilesKey } from '../../../../../src/artifact-viewer/board-reuse';

const at = (x: number, y: number) => ({ x, y });
const box = (x: number, y: number, width: number, height: number) => ({ x, y, width, height });
const view = (x: number, y: number, zoom: number) => ({ x, y, zoom });
const cross = <A, B>(first: A[], second: B[]): [A, B][] => first.flatMap((one) => second.map((two): [A, B] => [one, two]));

const insets = [{ top: 0, bottom: 0 }, { top: 38, bottom: 52 }, { top: 28.5, bottom: 20 }];
const contents: [number, number][] = [[0, 0], [600, 400], [1300, 900], [1700, 1100], [1300, 6000], [4000, 1100], [1300, 9000], [390, 3000], [496.5, 334.25], [6400, 90000], [96, 400]];
const viewports: [number, number][] = [[0, 0], [800, 400], [1200, 700], [1919.5, 1033], [100, 90]];
const zooms = [0.005, 0.01, 0.07, 0.1, 0.25, 1 / 3, 0.5, 0.75, 1, 1.15, 2, 4, 9];
const views = [view(0, 38, 1), view(-500, -2650, 1), view(33.7, -120.4, 0.35), view(900, 90, 4), view(-1200, -90000, 0.07)];
const fits = cross(cross(contents, viewports), insets).map(([[content, viewport], inset]) => [...content, ...viewport, inset]);

const boardWidths = [[], [800, 1200], [3000], [500], [390.5]];
const heights = [500, 300, 100];
const tops = math.boardTops(heights);
const origin = { left: 48, top: 98 };

const one = { file: 'board-one.html', title: 'One', width: 400 };
const two = { file: 'board-two.html', title: 'Two', width: 400 };
const options = { file: 'pick.html', title: 'Pick', width: 400, options: [{ label: 'A' }, { label: 'B', recommended: true as const }] };
const picked = { ...options, options: [{ label: 'A', picked: true as const }, { label: 'B', recommended: true as const }] };
const digest = (files: Record<string, string | null>) => ({ files });
const both = { 'canvas.json': 'm1', 'board-one.html': 'h1', 'board-two.html': 'h2', 'kit/styles.css': 's1' };
const shown = (...boards: [typeof one, boolean, boolean][]) => boards.map(([board, loaded, played]) => ({ board, loaded, played }));
const bothShown = shown([one, true, false], [two, true, false]);

const boards = [box(0, 0, 400, 300), box(0, 400, 400, 300), box(600, 0, 200, 900)];
const strokes = [
  [], [at(5, 5)], [at(-5, 5)], [at(500, 400)], [at(-50, 50), at(450, 50)], [at(10, 10), at(20, 20), at(30, 500)],
  [at(-20, -20), at(-10, 400)], [at(-30, 50), at(-10, 50)], [at(450, 10), at(410, 200), at(480, 290)], [at(-10, 310), at(410, 310)],
  [at(0, 0), at(0, 0)], [at(-10, -10), at(-10, -10)], [at(400, 300), at(500, 400)],
];

export const mathRecordings = {
  'view-math-constants': {
    call: () => Object.fromEntries([
      'CANVAS_PADDING', 'BOARD_GAP', 'BOARD_HEADER_HEIGHT', 'MIN_BOARD_HEIGHT', 'MAX_BOARD_HEIGHT', 'MAX_BOARD_HEIGHT_CHANGES',
      'HEADER_TOP_ROOM', 'HEADER_LEFT_ROOM', 'HEADER_RIGHT_ROOM', 'HEADER_TITLE_ROOM', 'HEADER_PART_GAP', 'SIDE_TAB_TOP_ROOM', 'MIN_FIT_ZOOM', 'NO_INSETS',
    ].map((name) => [name, (math as Record<string, unknown>)[name]])),
    inputs: [[]],
  },
  'sanitize-view': {
    call: math.sanitizeView,
    inputs: [[{ x: 1, y: 2, zoom: 9 }], [{ x: 1, y: 2, zoom: 0.07 }], [{ x: 1.5, y: -2, zoom: 0.001, fit: 'view' }], [{ x: Number.NaN, y: 2, zoom: 1 }], [{ x: 1, y: 2 }], [{ x: '1', y: 2, zoom: 1 }], ['view'], [null], [[1, 2, 3]], [7]],
  },
  'clamp-pan': {
    call: math.clampPan,
    inputs: [
      ...cross(cross(views, contents.slice(0, 6)), cross(viewports.slice(1, 3), [null, 37])).map(([[from, content], [viewport, rest]], index) => [from, ...content, ...viewport, insets[index % 3], rest]),
      [view(-900, 900, 1), 500, 300, 0, 0, insets[0], null],
      ...[-100, 0, 50].map((y) => [view(150, y, 1), 500, 420, 800, 400, insets[0], null]),
      [view(150, -1000, 1), 500, 400 + 96 + 1, 800, 400, insets[0], null],
      // Where a fit put one board: past the edges the others set and inside of them, at the same zoom and at another.
      ...cross(cross([view(400, 300, 1), view(120, 90, 1), view(-2500, -5900, 1), view(-700, -300, 1), view(900, 700, 0.5)], [view(250, 180, 1), view(-1900, -5600, 1), view(-20, -40, 1), view(300, 200, 2)]), [[1300, 6000], [600, 400]])
        .map(([[from, rest], content], index) => [from, ...content, 800, 600, insets[index % 3], index % 2 ? 37 : null, rest]),
    ],
  },
  'header-scale': { call: math.headerScale, inputs: zooms.map((zoom) => [zoom]) },
  'board-tab-side': { call: math.boardTabSide, inputs: [[330, 715], [3252, 520], [800, 800]] },
  'held-header': {
    call: math.heldHeader,
    inputs: [
      ...cross(cross([0, -500, -1200, -2000, 300], [0.05, 0.3, 0.5, 1, 1.7]), [600, 1280]).map(([[x, zoom], boardWidth]) => [{ view: view(x, 0, zoom), viewportWidth: 800, origin, boardWidth, besideTitleWidth: 120 }]),
      [{ view: view(0, 0, 1), viewportWidth: 48 + 600 + 12 - 0.4, origin, boardWidth: 600, besideTitleWidth: 0 }],
      [{ view: view(0, 0, 1), viewportWidth: 48 + 600 + 12 - 0.6, origin, boardWidth: 600, besideTitleWidth: 0 }],
    ],
  },
  'held-side-tab': {
    call: math.heldSideTab,
    inputs: [
      ...cross(cross([0, -400, -1000, -50000], [0.05, 0.5, 1, 1.15]), [20, 2000]).map(([[y, zoom], boardHeight]) => [{ view: view(0, y, zoom), viewportWidth: 712, bandTop: 62, origin, boardWidth: 600, boardHeight, tabWidth: 58, tabHeight: 50 }]),
      ...[706, 705.6, 705.4].map((viewportWidth) => [{ view: view(0, 0, 1), viewportWidth, bandTop: 62, origin, boardWidth: 600, boardHeight: 2000, tabWidth: 58, tabHeight: 50 }]),
    ],
  },
  'insets-at-zoom': { call: math.insetsAtZoom, inputs: cross(insets, zooms) },
  'centered-top': { call: math.centeredTop, inputs: cross(cross([400, 900, 6000.5], zooms), insets).map(([[height, zoom], inset]) => [height, 700, zoom, inset]) },
  'view-between': { call: math.viewBetween, inputs: [0, 0.3, 0.77, 1].map((progress) => [view(10, -20, 1), view(-333.3, 47, 0.42), progress]) },
  'fit-view': { call: math.fitView, inputs: fits },
  'open-fit': { call: math.openFit, inputs: fits },
  'zoom-floor': { call: math.zoomFloor, inputs: fits },
  'fit-board': {
    call: math.fitBoard,
    inputs: cross(cross([[0, 0], [1280, 800], [300, 200], [60, 40], [390, 844], [400, 600], [700, 5000], [90, 3000], [3200, 90000], [6400, 800], [800, 800], [30, 40], [0, 800], [800, 0]], viewports), cross(insets, [0, 34]))
      .map(([[[width, height], [viewportWidth, viewportHeight]], [inset, tabWidth]], index) => [{ frame: { left: 48 + (index % 4) * 31.5, top: 84 + (index % 5) * 977, width, height }, viewportWidth, viewportHeight, insets: inset, tabWidth }]),
  },
  'top-under-controls': { call: math.topUnderControls, inputs: cross(cross([48, 700.5], [0.05, 1 / 3, 0.6, 1, 2]), insets).map(([[top, zoom], inset]) => [top, zoom, inset]) },
  'held-board': {
    call: math.heldBoard,
    inputs: [
      ...cross([view(0, 0, 1), view(0, -500, 1), view(0, -760, 1), view(0, -640, 0.5), view(-900, -500, 1), view(5000, 0, 1), view(0, -3000, 1), view(0, 900, 1), view(0, -20, 0.2)], insets)
        .map(([from, inset]) => [from, [{ left: 48, top: 84, width: 800, height: 600 }, { left: 48, top: 784, width: 300, height: 400 }, { left: 48, top: 1284, width: 800, height: 600 }], 900, 620, inset]),
      [view(0, 0, 1), [{ left: 0, top: 36, width: 100, height: 100 }, { left: 0, top: 236, width: 100, height: 100 }], 900, 620, insets[0]],
      [view(0, 0, 1), [], 900, 620, insets[0]],
    ],
  },
  'board-to-hold': {
    call: math.boardToHold,
    inputs: [
      ...[['abcd', 'abcd'], ['abcd', 'bcda'], ['abcd', 'acdb'], ['abcd', 'dabc'], ['abcd', 'abd'], ['abcd', 'ad'], ['abcd', 'xaybzc'], ['abcd', 'dcba'], ['abcd', 'xyz'], ['abcd', ''], ['ab', 'ba'], ['abcdef', 'cabfde'], ['abcdef', 'dacfbe']]
        .flatMap(([before, after]) => [...before].flatMap((file) => ['', file, 'bd'].map((settled) => [[...before], [...after], file, [...settled]]))),
      [['a', 'b'], ['a', 'b'], 'z', []],
    ],
  },
  'header-step': {
    call: math.headerStep,
    inputs: cross([
      { title: 200, chip: 60, chipMark: 20, fidelity: 80, tabWords: 190, tabIcons: 90 },
      { title: 200, chip: 60, chipMark: 20, fidelity: 0, tabWords: 0, tabIcons: 0 },
      { title: 50, chip: 0, chipMark: 0, fidelity: 0, tabWords: 190, tabIcons: 90 },
      { title: 0, chip: 0, chipMark: 0, fidelity: 0, tabWords: 0, tabIcons: 0 },
    ], [0, 50, 148, 163.9, 164, 247.9, 248, 267.9, 268, 349.9, 350, 553.9, 554]).map(([parts, width]) => [width, parts]),
  },
  'least-beside-title': {
    call: math.leastBesideTitle,
    inputs: [[20, 80, 90], [0, 80, 90], [0, 0, 90], [20, 0, 0], [0, 0, 0]].map(([chipMark, fidelity, tabIcons]) => [{ title: 200, chip: 60, chipMark, fidelity, tabWords: 190, tabIcons }]),
  },
  'fit-width': {
    call: math.fitWidth,
    inputs: cross(cross(views, contents.slice(0, 8)), cross(viewports.slice(0, 4), ['middle', 'top'] as const)).map(([[from, content], [viewport, hold]], index) => [from, ...content, ...viewport, insets[index % 3], hold]),
  },
  'initial-view': { call: math.initialView, inputs: cross(cross(boardWidths, [2000, 1200, 401]), [0, 30]).map(([[widths, viewport], top]) => [widths, viewport, top]) },
  'board-tops': { call: math.boardTops, inputs: [[[]], [heights], [[250.5]]] },
  'board-at-view-top': {
    call: math.boardAtViewTop,
    inputs: [...[view(0, 0, 1), view(0, -450, 0.5), view(0, -(tops[0] + 36 + 500 + 32), 1), view(0, -(tops[0] + 536), 1), view(0, -100000, 1)].map((from) => [from, tops, heights]), [view(0, 0, 1), [], []], [view(0, -90, 1), [48, 148], []]],
  },
  'y-held-on-board': { call: math.yHeldOnBoard, inputs: [[-1600, 0.96, 700, 900], [-1600, 0.96, 700, 500], [-1600.37, 0.96, 700, 700]] },
  'starting-board-height': { call: math.startingBoardHeight, inputs: [[400], [1280], [333], [4]] },
  'accept-board-height': {
    call: math.acceptBoardHeight,
    inputs: cross(
      cross([[500, 0, 0], [900, 1, 400], [400, 1, -400], [499, 1, 0], [500, 8, 3], [30000, 2, 9], [500, 7, -3]], [1400, 500, 499, 501, 501.2, 10, 1e9, 1300, 1301.5, 1303, 200, 398, '900', Number.POSITIVE_INFINITY, undefined]),
      [false, true],
    ).map(([[[height, changes, lastChange], reported], own]) => [{ height, changes, lastChange }, reported, own]),
  },
  'append-stroke-point': {
    call: mark.appendStrokePoint,
    inputs: [[[], at(1.26, -2.25)], [[at(1, 1)], at(2, 2)], [[at(1, 1)], at(3, 1)], [[at(1, 1)], at(2.99, 1)], [[at(0, 0), at(10, 10)], at(12.345, 19.95)], [[at(0, 0)], at(-7.25, -7.35)]],
  },
  'append-stroke-point-when-full': {
    call: (count: number) => mark.appendStrokePoint(Array.from({ length: count }, () => at(0, 0)), at(50, 50)).length,
    inputs: [[1999], [2000], [4000], [5000], [20000]],
  },
  'clip-to-board': { call: mark.clipToBoard, inputs: [box(10, 10, 50, 50), box(-20, -30, 50, 60), box(380, 280, 100, 100), box(500, 10, 20, 20), box(-90, 5, 20, 400)].map((rect) => [rect, 400, 300]) },
  'strokes-on-board': { call: mark.strokesOnBoard, inputs: [[[], 400, 300], [strokes, 400, 300], [strokes, 33.3, 7]] },
  'badge-spots': { call: mark.badgeSpots, inputs: [[[], 400, 300], [[box(10, 10, 80, 20), box(25, 25, 10, 10), box(31, 10, 5, 5), box(10, 200, 5, 5), box(900, 900, 5, 5)], 400, 300]] },
  'view-showing': {
    call: mark.viewShowing,
    inputs: [
      ...cross(cross([...views, view(100, 100, 0.05)], [box(60, 90, 40, 40), box(900, 5000, 80, 20), box(0, 0, 5000, 200), box(10, 20, 0, 0), box(48, 84, 1280, 800)]), cross([[1200, 700], [400, 300], [40, 40]], insets)).map(([[from, rect], [size, inset]]) => [from, rect, ...size, inset]),
    ],
  },
  'view-centered-on': { call: mark.viewCenteredOn, inputs: views.map((from) => [from, at(120.5, 900), 1200, 701]) },
  'stroke-board': { call: mark.strokeBoard, inputs: [...strokes.map((stroke) => [stroke, boards]), [[at(1, 1)], []], [[at(500, 350), at(590, 350), at(610, 350)], boards]] },
  'box-board': { call: mark.boxBoard, inputs: [[at(10, 10), box(10, 10, 10, 10), boards], [at(-10, 280), box(-10, 280, 100, 300), boards], [at(450, 100), box(450, 100, 300, 50), boards], [at(500, 380), box(500, 380, 5, 5), boards], [at(0, 0), box(0, 0, 5, 5), []], [at(500, -20), box(300, -20, 400, 100), boards]] },
  'nearest-board': { call: mark.nearestBoard, inputs: [at(10, 10), at(410, 350), at(590, 350), at(500, 0), at(-1, 2000)].map((point) => [point, boards]).concat([[at(0, 0), []]]) },
  'ease-out-cubic': { call: mark.easeOutCubic, inputs: [-1, ...Array.from({ length: 101 }, (_, step) => step / 100), ...Array.from({ length: 900 }, (_, step) => (step * 0.6180339887) % 1),1 / 3, 2].map((progress) => [progress]) },
  'linked-files-key': {
    call: linkedFilesKey,
    inputs: [[digest(both), [one, two]], [digest(both), [one]], [digest({ ...both, 'big.bin': null }), [one, two]], [digest({}), []], [digest({ 'z.css': '1', '\u{1f600}.css': '2', '\uff5e.css': '3', 'a.css': '4' }), []]],
  },
  'boards-to-keep': {
    call: boardsToKeep,
    inputs: [
      [{ boards: bothShown, digest: digest(both) }, { boards: [one, two], digest: digest({ ...both, 'canvas.json': 'm2', 'board-two.html': 'h3' }) }],
      [{ boards: bothShown, digest: digest(both) }, { boards: [two, one], digest: digest(both) }],
      [{ boards: bothShown, digest: null }, { boards: [one, two], digest: digest(both) }],
      [{ boards: bothShown, digest: digest(both) }, { boards: [one, two], digest: null }],
      [{ boards: [], digest: digest(both) }, { boards: [one, two], digest: digest(both) }],
      [{ boards: bothShown, digest: digest(both) }, { boards: [one, two], digest: digest({ ...both, 'kit/styles.css': 's2' }) }],
      [{ boards: bothShown, digest: digest({ ...both, 'x.css': null }) }, { boards: [one, two], digest: digest({ ...both, 'x.css': null }) }],
      [{ boards: shown([one, false, false], [two, true, true]), digest: digest(both) }, { boards: [one, two], digest: digest(both) }],
      [{ boards: shown([one, true, false], [one, true, false]), digest: digest(both) }, { boards: [one, one, one], digest: digest(both) }],
      [{ boards: bothShown, digest: digest(both) }, { boards: [{ ...one, title: 'Renamed' }, { ...two, width: 500 }], digest: digest(both) }],
      [{ boards: bothShown, digest: digest({ ...both, 'board-one.html': null }) }, { boards: [one, two], digest: digest({ ...both, 'board-one.html': null }) }],
      [{ boards: shown([options as typeof one, true, false]), digest: digest({ 'pick.html': 'p' }) }, { boards: [picked, options], digest: digest({ 'pick.html': 'p' }) }],
      [{ boards: shown([one, true, false]), digest: digest({}) }, { boards: [one], digest: digest({}) }],
    ],
  },
};
