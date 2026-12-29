// Where monaco-editor puts the marks beside the text that stand for all of it.
import './monaco-languages';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { DecorationsOverviewRuler } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/overviewRuler/decorationsOverviewRuler.js';
// @ts-expect-error the same
import { OverviewRuler } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/overviewRuler/overviewRuler.js';
// @ts-expect-error the same
import { OverviewRulerZone, OverviewZoneManager } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/overviewZoneManager.js';
// @ts-expect-error the same
import { Selection } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/core/selection.js';
// @ts-expect-error the same
import { LinesLayout } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewLayout/linesLayout.js';

const ROW_HEIGHT = 18;
/** The row above it and its height. */
type Zone = [number, number];

function layoutOf(rowCount: number, zones: Zone[]) {
  const layout = new LinesLayout(rowCount, ROW_HEIGHT, 0, 0, []);
  layout.changeWhitespace((accessor: { insertWhitespace(after: number, ordinal: number, height: number, minWidth: number): string }) => {
    for (const [after, height] of zones) accessor.insertWhitespace(after, 0, height, 0);
  });
  return layout;
}

/** A canvas that notes from where to where each filled part goes. */
function notingCanvas() {
  const marks: [number, number][] = [];
  const context = { clearRect() {}, beginPath() {}, moveTo() {}, lineTo() {}, stroke() {}, fillRect: (_left: number, top: number, _width: number, height: number) => { marks.push([top, top + height]); } };
  return { marks, domNode: { getContext: () => context } };
}

function changes(rowCount: number, zones: Zone[], content: number, height: number, ratio: number, rows: [number, number][]) {
  const layout = layoutOf(rowCount, zones);
  const manager = new OverviewZoneManager((row: number) => layout.getVerticalOffsetForLineNumber(row));
  manager.setDOMWidth(15);
  manager.setDOMHeight(height);
  manager.setOuterHeight(content);
  manager.setLineHeight(ROW_HEIGHT);
  manager.setPixelRatio(ratio);
  manager.setZones(rows.map(([first, end]) => new OverviewRulerZone(first, end, end - first, 'red')));
  const canvas = notingCanvas();
  OverviewRuler.prototype._renderOneLane(canvas.domNode.getContext(), manager.resolveColorZones(), manager.getId2Color(), 15);
  return canvas.marks;
}

function decorations(rowCount: number, zones: Zone[], content: number, height: number, ratio: number, rows: [number, number][], cursors: number[]) {
  const layout = layoutOf(rowCount, zones);
  const canvas = notingCanvas();
  const full = [0, 1, 1, 1, 1, 1, 1, 1];
  const data = rows.flatMap(([first, last]) => [7, first, last]);
  const ruler = Object.assign(Object.create(DecorationsOverviewRuler.prototype), {
    _settings: { cursorColorSingle: 'white', cursorColorPrimary: 'white', cursorColorSecondary: 'white', overviewRulerLanes: 2, backgroundColor: null, canvasWidth: 14, canvasHeight: (height * ratio) | 0, lineHeight: ROW_HEIGHT, pixelRatio: ratio, x: full, w: full, hideCursor: false, renderBorder: false },
    _context: { theme: null, viewLayout: { getScrollHeight: () => content, getVerticalOffsetForLineNumber: (row: number) => layout.getVerticalOffsetForLineNumber(row) }, viewModel: { getAllOverviewRulerDecorations: () => (rows.length > 0 ? [{ color: 'red', zIndex: 0, data }] : []) } },
    _domNode: { domNode: canvas.domNode, setDisplay() {} },
  });
  ruler.onCursorStateChanged({ selections: cursors.map((line) => new Selection(line, 1, line, 1)) });
  ruler._actualShouldRender = 2;
  ruler._render();
  return canvas.marks;
}

const next = counter(4711);
const some = <Result>(count: number, make: () => Result): Result[] => Array.from({ length: count }, make);

function view() {
  const rowCount = 1 + next(next(3) === 0 ? 20_000 : 200);
  const zones = some(next(4), (): Zone => [next(rowCount + 1), 1 + next(300)]);
  const height = 60 + next(900);
  const content = Math.max(rowCount * ROW_HEIGHT + zones.reduce((sum, [, size]) => sum + size, 0), height);
  return { rowCount, zones, content, height, ratio: [1, 1.25, 1.5, 2][next(4)] };
}

export default {
  'ruler-changes': { call: changes, inputs: some(60, () => {
    const { rowCount, zones, content, height, ratio } = view();
    const rows = some(1 + next(12), (): [number, number] => { const first = 1 + next(rowCount); return [first, Math.min(first + next(next(4) === 0 ? 60 : 4), rowCount + 1)]; });
    return [rowCount, zones, content, height, ratio, rows.sort((one, other) => one[0] - other[0] || one[1] - other[1])] as const;
  }) },
  // The cursor at both ends of a long text comes last.
  'ruler-decorations': { call: decorations, inputs: [...some(60, () => {
    const { rowCount, zones, content, height, ratio } = view();
    const rows = some(next(12), (): [number, number] => { const first = 1 + next(rowCount); return [first, Math.min(first + next(3), rowCount)]; });
    return [rowCount, zones, content, height, ratio, rows.sort((one, other) => one[0] - other[0] || one[1] - other[1]), some(1 + next(3) * next(5), () => 1 + next(rowCount))] as const;
  }), ...[[20_000], [1, 20_000]].map((cursors) => [20_000, [] as Zone[], 360_000, 400, 2, [] as [number, number][], cursors] as const)] },
};
