// What monaco-editor draws behind and beside its rows. Its own overlays run here, over rows as wide as their columns.
import './monaco-languages';
import { FONT, code, modelFor, rowsOf } from './layout';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { ViewLines } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/viewLines/viewLines.js';
// @ts-expect-error the same
import { FloatHorizontalRange } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/view/renderingContext.js';
// @ts-expect-error the same
import { RangeUtil } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/viewLines/rangeUtil.js';
// @ts-expect-error the same
import { ViewModelDecorations } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/viewModelDecorations.js';
// @ts-expect-error the same
import { CurrentLineHighlightOverlay, CurrentLineMarginHighlightOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/currentLineHighlight/currentLineHighlight.js';
// @ts-expect-error the same
import { SelectionsOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/selections/selections.js';
// @ts-expect-error the same
import { IndentGuidesOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/indentGuides/indentGuides.js';
// @ts-expect-error the same
import { DecorationsOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/decorations/decorations.js';
// @ts-expect-error the same
import { WordWrapIndicatorOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/wordWrapIndicator/wordWrapIndicator.js';
// @ts-expect-error the same
import { MarginViewLineDecorationsOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/marginDecorations/marginDecorations.js';
// @ts-expect-error the same
import { LinesDecorationsOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/linesDecorations/linesDecorations.js';
// @ts-expect-error the same
import { LineNumbersOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/lineNumbers/lineNumbers.js';

const { Range, Selection } = monaco;
const WIDTH = 6.6;
const ROW_HEIGHT = 18;

/** Line and column where it starts and ends, what is set, and which is on top. */
type Mark = [startLine: number, startColumn: number, endLine: number, endColumn: number, look: string, order: number];
/** The first and last row in view, and the selection: the place it started at, then the cursor. */
type View = [first: number, last: number, anchorLine: number, anchorColumn: number, line: number, column: number];

const LOOKS: Record<string, Record<string, unknown>> = {
  added: { isWholeLine: true, className: 'line-insert', marginClassName: 'gutter-insert', linesDecorationsClassName: 'insert-sign codicon' },
  changed: { className: 'char-insert', shouldFillLineOnLineBreak: true },
  empty: { className: 'char-insert diff-range-empty', showIfCollapsed: true },
  found: { className: 'findMatch', showIfCollapsed: true },
  numbered: { lineNumberClassName: 'picked', marginClassName: 'gutter-insert' },
};

async function drawOverlays(text: string, column: number | null, hidden: [number, number][], marks: Mark[], scrollWidth: number, views: View[], drawnTo: number | null = null, others: [number, number, number, number][] = [], isTold = true) {
  const model = modelFor(text);
  const marked = model.deltaDecorations([], marks.map(([startLine, startColumn, endLine, endColumn, look, zIndex]) => ({ range: new Range(startLine, startColumn, endLine, endColumn), options: { description: look, zIndex, ...LOOKS[look] } })));
  const rows = rowsOf(model, model.getOptions().tabSize, column);
  rows.setHiddenAreas(hidden.map(([start, end]) => new Range(start, 1, end - 1, 1)));
  const options: Record<number, unknown> = {
    22: { indentation: true, bracketPairs: false, highlightActiveIndentation: true }, 59: { ...FONT, typicalHalfwidthCharacterWidth: WIDTH, spaceWidth: WIDTH }, 75: ROW_HEIGHT, 76: { renderType: 1 }, 111: process.platform === 'linux' ? 'dimmed' : 'on', 112: 'line', 113: false, 117: true, 164: true,
    169: { contentLeft: 61, contentWidth: 500, isViewportWrapping: column !== null, lineNumbersLeft: 18, lineNumbersWidth: 33, decorationsLeft: 51, decorationsWidth: 10 }, 170: { wrappingColumn: column ?? -1 },
  };
  const get = (id: number) => options[id];
  const coordinatesConverter = rows.createCoordinatesConverter();
  const decorations = new ViewModelDecorations(1, model, { options: { get } }, rows, coordinatesConverter);
  let inView: unknown[] = [];
  const viewModel = {
    model, coordinatesConverter, getLineCount: () => rows.getViewLineCount(), getLineMaxColumn: (row: number) => rows.getViewLineMaxColumn(row), getLineLength: (row: number) => rows.getViewLineLength(row), getTextDirection: () => 0,
    getLinesIndentGuides: (first: number, last: number) => rows.getViewLinesIndentGuides(first, last), getActiveIndentGuide: (row: number, first: number, last: number) => rows.getActiveIndentGuide(row, first, last), getDecorationsInViewport: () => inView,
  };
  const context = { configuration: { options: { get } }, viewModel, addEventHandler() {} };
  const all = [CurrentLineHighlightOverlay, SelectionsOverlay, IndentGuidesOverlay, DecorationsOverlay, WordWrapIndicatorOverlay, CurrentLineMarginHighlightOverlay, MarginViewLineDecorationsOverlay, LinesDecorationsOverlay, LineNumbersOverlay].map((Overlay) => new Overlay(context));
  // Every eleventh row has its characters in two pieces, as one with words from right to left has. Every seventh begins further right.
  const pieces = (row: number, from: number, to: number) => {
    const [left, width] = [(from - 1) * WIDTH + (row % 7 === 0 ? 40 : 0), (to - from) * WIDTH];
    return row % 11 === 0 && to - from > 3 ? [new FloatHorizontalRange(left, width / 3), new FloatHorizontalRange(left + width / 2, width / 2)] : [new FloatHorizontalRange(left, width)];
  };
  const answers = views.map(([first, last, anchorLine, anchorColumn, line, column]) => {
    const lines = Object.assign(Object.create(ViewLines.prototype), {
      _context: context, _typicalHalfwidthCharacterWidth: WIDTH, domNode: {}, _updateLineWidthsSlowIfDomDidLayout() {},
      _lastRenderedData: { getCurrentVisibleRange: () => new Range(first, 1, last, rows.getViewLineMaxColumn(last)) },
      _visibleLines: { getStartLineNumber: () => first, getEndLineNumber: () => last, getVisibleLine: () => ({ getVisibleRangesForRange: (row: number, from: number, to: number) => (
        // As `viewLine.js` answers for what is past the part of a long line that is drawn.
        drawnTo !== null && from > drawnTo && to > drawnTo ? { outsideRenderedLine: true, ranges: [new FloatHorizontalRange(drawnTo * WIDTH, 0)] } : { outsideRenderedLine: false, ranges: pieces(row, from, to) }
      ) }) },
    });
    const visibleRange = new Range(first, rows.getViewLineMinColumn(first), last, rows.getViewLineMaxColumn(last));
    inView = decorations.getDecorationsViewportData(visibleRange).decorations;
    const selections = [[anchorLine, anchorColumn, line, column], ...others].map((numbers) => {
      const [anchor, cursor] = [[numbers[0], numbers[1]], [numbers[2], numbers[3]]].map(([lineNumber, place]) => rows.convertModelPositionToViewPosition(lineNumber, place));
      return new Selection(anchor.lineNumber, anchor.column, cursor.lineNumber, cursor.column);
    });
    const drawing = {
      visibleRange, scrollWidth, viewportData: { startLineNumber: first, endLineNumber: last, getViewLineContinuesWithWrappedLine: (row: number) => rows.getViewLineData(row).continuesWithWrappedLine },
      getDecorationsInViewport: () => inView, getLineHeightForLineNumber: () => ROW_HEIGHT,
      linesVisibleRangesForRange: (range: unknown, breaks: boolean) => lines.linesVisibleRangesForRange(range, breaks), visibleRangeForPosition: (place: unknown) => lines.visibleRangeForPosition(place),
    };
    for (const overlay of all) {
      if (isTold) overlay.onCursorStateChanged({ selections });
      overlay.prepareRender(drawing);
    }
    const read = (overlays: typeof all) => Array.from({ length: last - first + 1 }, (_, index) => overlays.map((overlay) => overlay.render(first, first + index)).join(''));
    return { content: read(all.slice(0, 5)), margin: read(all.slice(5)) };
  });
  model.deltaDecorations(marked, []);
  return answers;
}

const drawn = Array.from({ length: 48 }, (_, index) => {
  const next = counter(index + 300);
  const lines = code(index + 300, 16);
  const place = (): [number, number] => {
    const line = 1 + next(lines.length);
    return [line, 1 + next(lines[line - 1].length + 1)];
  };
  const column = [null, 20, 34][index % 3];
  const hidden: [number, number][] = index % 4 === 3 ? [[4, 7]] : [];
  const marks = Array.from({ length: next(8) }, (): Mark => {
    const [one, other] = [place(), place()].sort((left, right) => left[0] - right[0] || left[1] - right[1]);
    const look = Object.keys(LOOKS)[next(5)];
    const end: [number, number] = look === 'empty' || next(3) === 0 ? one : next(3) === 0 && other[0] > one[0] ? [other[0], 1] : other;
    return [...one, ...end, look, next(4) === 0 ? 1 : 0];
  });
  const views = Array.from({ length: 5 }, (): View => {
    const first = 1 + next(6);
    const [anchor, cursor] = [place(), place()];
    return [first, first + 1 + next(6), ...(next(3) === 0 ? cursor : anchor), ...cursor];
  });
  // The same selection again, scrolled by a row, keeps the corners at the edge.
  views.push([views[4][0] + 1, views[4][1] + 1, ...views[4].slice(2)] as View);
  return [lines.join('\n'), column, hidden, marks, index % 5 === 0 ? 20 : 700, views] as const;
});

// The same rows with more selections, which stand where they are while the first one goes elsewhere.
const several = drawn.slice(12, 24).map((input, index) => {
  const next = counter(index + 900);
  const lines = input[0].split('\n');
  const others = Array.from({ length: 1 + next(4) }, (): [number, number, number, number] => {
    const line = 1 + next(lines.length);
    const [from, to] = [1 + next(lines[line - 1].length + 1), 1 + next(lines[line - 1].length + 1)];
    const last = Math.min(line + next(3), lines.length);
    return index % 4 === 0 ? [line, to, line, to] : [line, from, last, Math.min(to, lines[last - 1].length + 1)];
  });
  const views = index % 4 === 0 ? input[5].map((view): View => [view[0], view[1], view[4], view[5], view[4], view[5]]) : input[5];
  return [...input.slice(0, 5), views, null, others] as unknown as Parameters<typeof drawOverlays>;
});
const cut = drawn.slice(0, 12).map((input) => [...input, 6] as const);
// The last line has no text, and is a row of its own.
const ended = [['a\nb\n', null], ['a\nb', null], ['a long line that wraps here\n', 20]].map(([text, column]) => [text as string, column as number | null, [], [[1, 1, 2, 1, 'numbered', 0]], 700, [[1, 2, 1, 1, 1, 1], [1, 3, 3, 1, 3, 1]].filter(([, last]) => last <= String(text).split('\n').length)] as unknown as Parameters<typeof drawOverlays>);

// Before the cursor was ever moved, which nobody is told of.
const untold = drawn.slice(24, 32).map((input) => [...input.slice(0, 5), input[5].map(([first, last]): View => [first, last, 1, 1, 1, 1]), null, [], false] as unknown as Parameters<typeof drawOverlays>);

/** The pieces a browser says a text is in, each with where it starts and its width. */
const joinPieces = (pieces: [number, number][]) => RangeUtil._mergeAdjacentRanges(pieces.map(([left, width]) => new FloatHorizontalRange(left, width))).map((piece: { left: number; width: number }) => [piece.left, piece.width]);
const inPieces = Array.from({ length: 60 }, (_, index) => {
  const next = counter(index + 1500);
  return [Array.from({ length: 1 + next(6) }, (): [number, number] => [next(400) / 8, next(80) / 8])] as const;
});
// Side by side, just near enough and just too far, one inside another, and with no width.
const edges = [[[0, 10], [10, 5]], [[0, 10], [10.9, 5]], [[0, 10], [10.95, 5]], [[0, 30], [5, 5]], [[20, 5], [0, 5]], [[4, 0], [4, 0]], [[4, 0], [5, 0]]].map((pieces) => [pieces as [number, number][]] as const);

export default {
  'joined-pieces': { call: joinPieces, inputs: [...edges, ...inPieces] },
  overlays: { call: drawOverlays, inputs: [...drawn, ...cut] },
  'overlays-of-several': { call: drawOverlays, inputs: several },
  'overlays-before-a-cursor': { call: drawOverlays, inputs: untold },
  'overlays-on-linux': { call: drawOverlays, inputs: [...drawn.slice(0, 3), ...ended], platform: 'linux' },
};
