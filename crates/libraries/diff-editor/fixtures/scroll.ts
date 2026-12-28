// How monaco-editor scrolls: its scrollbars, the wheel, and how far it goes for a place to be seen.
import './monaco-languages';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { ScrollbarState } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/scrollbar/scrollbarState.js';
// @ts-expect-error the same
import { ScrollableElement } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/scrollbar/scrollableElement.js';
// @ts-expect-error the same
import { Scrollable } from '../../../../node_modules/monaco-editor/esm/vs/base/common/scrollable.js';
// @ts-expect-error the same
import { ViewLines } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/viewLines/viewLines.js';

const ROW_HEIGHT = 18;

/** Sizes one direction and scrolls it, one step after the other. */
function moveAxis(steps: ['size' | 'to', number, number][]) {
  const scrollable = new Scrollable({ forceIntegerValues: true, smoothScrollDuration: 0, scheduleAtNextAnimationFrame: () => ({ dispose() {} }) });
  return steps.map(([kind, first, second]) => {
    if (kind === 'size') scrollable.setScrollDimensions({ height: first, scrollHeight: second }, true);
    else scrollable.setScrollPositionNow({ scrollTop: first });
    return scrollable.getCurrentScrollPosition().scrollTop;
  });
}

function bar(opposite: number, size: number, content: number, position: number, places: number[]) {
  const state = new ScrollbarState(0, 14, opposite, size, content, position);
  return {
    length: state.getRectangleLargeSize(), isNeeded: state.isNeeded(), slider: state.getSliderSize(), sliderAt: state.getSliderPosition(),
    at: places.map((place) => state.getDesiredScrollPositionFromOffset(place)), after: places.map((place) => state.getDesiredScrollPositionFromDelta(place)),
  };
}

/** How far one turn of the wheel goes in the middle of a large area. */
function turnWheel(deltaX: number, deltaY: number, shiftKey: boolean, altKey: boolean) {
  const start = 1_000_000;
  const moved = [0, 0];
  const write = (axis: 0 | 1) => ({ isNeeded: () => true, writeScrollPosition: (_: unknown, position: number) => { moved[axis] = position - start; } });
  ScrollableElement.prototype._onMouseWheel.call({
    _options: { mouseWheelScrollSensitivity: 1, scrollPredominantAxis: true, fastScrollSensitivity: 5, alwaysConsumeMouseWheel: true },
    _scrollable: { getFutureScrollPosition: () => ({ scrollLeft: start, scrollTop: start }), validateScrollPosition: () => ({ scrollLeft: start, scrollTop: start }) },
    _horizontalScrollbar: write(0), _verticalScrollbar: write(1),
  }, { deltaX, deltaY, browserEvent: { shiftKey, altKey }, preventDefault() {}, stopPropagation() {} });
  return moved;
}

const HOW = { near: 0, center: 1, centerIfOutside: 2 };

function revealRows(top: number, height: number, first: number, last: number, how: keyof typeof HOW, byMouse: boolean, hasStickyLines: boolean) {
  const lines = Object.assign(Object.create(ViewLines.prototype), {
    _context: { viewLayout: { getVerticalOffsetForLineNumber: (row: number) => (row - 1) * ROW_HEIGHT } },
    _lineHeight: ROW_HEIGHT, _cursorSurroundingLinesStyle: 'default', _cursorSurroundingLines: 0, _stickyScrollEnabled: hasStickyLines, _maxNumberStickyLines: 5,
  });
  return lines._computeScrollTopToRevealRange({ top, height }, byMouse ? 'mouse' : 'api', byMouse, { startLineNumber: first, endLineNumber: last }, null, HOW[how]);
}

/** How far down several cursors are scrolled to, by the first and the last row of each. -1 is not at all. */
function revealRowsOfSeveral(top: number, height: number, pieces: [number, number][], hasStickyLines: boolean) {
  const lines = Object.assign(Object.create(ViewLines.prototype), {
    _context: { viewLayout: { getVerticalOffsetForLineNumber: (row: number) => (row - 1) * ROW_HEIGHT } },
    _lineHeight: ROW_HEIGHT, _cursorSurroundingLinesStyle: 'default', _cursorSurroundingLines: 0, _stickyScrollEnabled: hasStickyLines, _maxNumberStickyLines: 5,
  });
  return lines._computeScrollTopToRevealRange({ top, height }, 'keyboard', false, null, pieces.map(([startLineNumber, endLineNumber]) => ({ startLineNumber, endLineNumber })), 0);
}

/** The same across, by where each piece starts and ends. */
function revealPiecesOfSeveral(left: number, width: number, room: number, pieces: [number, number][]) {
  const lines = Object.assign(Object.create(ViewLines.prototype), {
    _context: { viewLayout: { getCurrentViewport: () => ({ left, width }) }, configuration: { options: { get: () => ({ verticalScrollbarWidth: 14 }) } } },
    _lineIsRenderedRTL: () => false, _visibleRangesForLineRange: (row: number) => ({ ranges: [{ left: pieces[row][0], width: pieces[row][1] - pieces[row][0] }] }), _revealHorizontalRightPadding: room,
  });
  return lines._computeScrollLeftToReveal({ type: 'selections', minimalReveal: false, selections: pieces.map((_, row) => ({ startLineNumber: row, endLineNumber: row })) })?.scrollLeft ?? null;
}

function revealPiece(left: number, width: number, room: number, from: number, to: number, byMouse: boolean) {
  const lines = Object.assign(Object.create(ViewLines.prototype), {
    _context: { viewLayout: { getCurrentViewport: () => ({ left, width }) }, configuration: { options: { get: () => ({ verticalScrollbarWidth: 14 }) } } },
    _lineIsRenderedRTL: () => false, _visibleRangesForLineRange: () => ({ ranges: [{ left: from, width: to - from }] }), _revealHorizontalRightPadding: room,
  });
  return lines._computeScrollLeftToReveal({ type: 'range', minimalReveal: byMouse }).scrollLeft;
}

const next = counter(77);
const some = <Result>(count: number, make: () => Result): Result[] => Array.from({ length: count }, make);

export default {
  'moved-axis': { call: moveAxis, inputs: some(20, () => [some(12, () => (next(3) === 0 ? ['size', next(500), next(3000)] : ['to', next(4000) - 500, 0]) as ['size' | 'to', number, number])] as const) },
  'scrollbars': { call: bar, inputs: [[0, 500, 400, 0, [0, 10]] as const, [0, 0, 0, 0, [5]] as const, ...some(40, () => {
    const [size, content] = [next(900), next(3) === 0 ? next(400_000) : next(3000)];
    return [next(2) * 14, size, content, next(Math.max(content - size, 1)), [0, 7, 100, 333, -20]] as const;
  })] },
  'wheel': { call: turnWheel, inputs: [[0, 1], [0, -1], [1, 0], [0.004, 0], [0, -0.004], [1, 1], [1, -1], [-2, 1.5], [0.3, 0.2], [0, 3]].flatMap(([across, down]) => [[false, false], [true, false], [false, true], [true, true]].map(([shift, alt]) => [across, down, shift, alt] as const)) },
  'revealed-rows': { call: revealRows, inputs: some(90, () => {
    const first = 1 + next(60);
    return [next(1200), 30 + next(700), first, first + (next(3) === 0 ? next(30) : 0), (['near', 'center', 'centerIfOutside'] as const)[next(3)], next(3) === 0, next(3) > 0] as const;
  }) },
  'revealed-pieces': { call: revealPiece, inputs: some(40, () => {
    const from = next(9000) / 10;
    return [next(700), 100 + next(600), next(2) ? 15 : 45, from, from + next(next(4) === 0 ? 9000 : 300) / 10, next(3) === 0] as const;
  }) },
  'revealed-rows-of-several': { call: revealRowsOfSeveral, inputs: some(90, () => {
    const pieces = some(2 + next(4), (): [number, number] => { const first = 1 + next(24); return [first, first + next(3)]; });
    return [next(500), 60 + next(700), pieces, next(3) > 0] as const;
  }) },
  'revealed-pieces-of-several': { call: revealPiecesOfSeveral, inputs: some(90, () => {
    const pieces = some(2 + next(4), (): [number, number] => { const from = next(5000) / 10; return [from, from + next(600) / 10]; });
    return [next(500), 100 + next(600), next(2) ? 15 : 45, pieces] as const;
  }) },
};
