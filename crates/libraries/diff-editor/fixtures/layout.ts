// How monaco-editor lays two texts out: rows, heights, folds, and the zones that align both sides.
import './monaco-languages';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { EditorOptions } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';
// @ts-expect-error the same
import { MonospaceLineBreaksComputerFactory } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/monospaceLineBreaksComputer.js';
// @ts-expect-error the same
import { ViewModelLinesFromProjectedModel } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/viewModelLines.js';
// @ts-expect-error the same
import { LinesLayout } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewLayout/linesLayout.js';
// @ts-expect-error the same
import { DefaultLinesDiffComputer } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/diff/defaultLinesDiffComputer/defaultLinesDiffComputer.js';
// @ts-expect-error the same
import { DetailedLineRangeMapping, RangeMapping } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/diff/rangeMapping.js';
// @ts-expect-error the same
import { LineRange } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/core/ranges/lineRange.js';
// @ts-expect-error the same
import { DiffEditorViewModel } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/diffEditorViewModel.js';
// @ts-expect-error the same
import { DiffEditorViewZones } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/components/diffEditorViewZones/diffEditorViewZones.js';
// @ts-expect-error the same
import { applyViewZones } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/utils.js';
// @ts-expect-error the same
import { Emitter } from '../../../../node_modules/monaco-editor/esm/vs/base/common/event.js';
// @ts-expect-error the same
import { FindWidgetViewZone } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findWidget.js';
// @ts-expect-error the same
import { derived } from '../../../../node_modules/monaco-editor/esm/vs/base/common/observableInternal/observables/derived.js';
// @ts-expect-error the same
import { WhitespaceOverlay } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/whitespace/whitespace.js';
// @ts-expect-error the same
import { observableValue } from '../../../../node_modules/monaco-editor/esm/vs/base/common/observableInternal/observables/observableValue.js';

const { Range } = monaco;
const HALF = 7;
const ROW_HEIGHT = 18;
const nothing = { dispose() {} };
interface Place { lineNumber: number; column: number }
interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }
const placeOf = ({ lineNumber, column }: Place) => [lineNumber, column];
const placesOf = (range: PlainRange) => [range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn];

// Never disposed: the checks of the JSON language would start a worker for each model that goes.
export const modelOf = (text: string, language = 'plaintext') => monaco.editor.createModel(text, language);
const models = new Map<string, ReturnType<typeof modelOf>>();
/** One model for each text, because monaco stops when there are 500. Whoever marks it takes the marks away again. */
export function modelFor(text: string, language = 'plaintext') {
  const model = models.get(`${language}:${text}`) ?? modelOf(text, language);
  models.set(`${language}:${text}`, model);
  return model;
}
const factory = new MonospaceLineBreaksComputerFactory(EditorOptions.wordWrapBreakBeforeCharacters.defaultValue, EditorOptions.wordWrapBreakAfterCharacters.defaultValue);
export const FONT = { typicalHalfwidthCharacterWidth: HALF, typicalFullwidthCharacterWidth: 2 * HALF, fontSize: 12, isMonospace: true, spaceWidth: HALF, middotWidth: HALF, wsmiddotWidth: 3, canUseHalfwidthRightwardsArrow: true, getMassagedFontFamily: () => '' };
export const rowsOf = (model: unknown, tabSize: number, column: number | null) => new ViewModelLinesFromProjectedModel(1, model, null, factory, FONT, tabSize, 'simple', column ?? -1, 1, 'normal', false, false);

function readText(text: string, places: [number, number][]) {
  const model = modelFor(text);
  const valid = places.map(([lineNumber, column]) => placeOf(model.validatePosition({ lineNumber, column })));
  const ranges = places.map(([line, column], index) => {
    const [otherLine, otherColumn] = places[(index * 7 + 3) % places.length];
    const range = Range.fromPositions(...[{ lineNumber: line, column }, { lineNumber: otherLine, column: otherColumn }].sort((left, right) => left.lineNumber - right.lineNumber || left.column - right.column));
    return [...placesOf(model.validateRange(range)), model.getValueInRange(range, 1)];
  });
  const answer = { lines: model.getLinesContent(), tabSize: model.getOptions().tabSize, valid, ranges };
  return answer;
}

export const authors = (model: { deltaDecorations(old: string[], next: unknown[]): string[] }, lines: number[]) => model.deltaDecorations([], lines.map((line) => ({
  range: new Range(line, 1, line, 1), options: { description: 'author', before: { content: 'a1b2c3d  Some Author', inlineClassName: 'blame' }, showIfCollapsed: true },
})));

/** Hides lines in turn, and reads every place after each step. `authored` lines have a text before them. */
function mapRows(text: string, column: number | null, authored: number[], steps: [number, number][][]) {
  const model = modelOf(text);
  authors(model, authored);
  const rows = rowsOf(model, model.getOptions().tabSize, column);
  const result = steps.map((hidden) => {
    const changed = rows.setHiddenAreas(hidden.map(([start, end]) => new Range(start, 1, end - 1, 1)));
    const count = rows.getViewLineCount();
    const all = Array.from({ length: count }, (_, index) => index + 1);
    const lines = Array.from({ length: model.getLineCount() }, (_, index) => index + 1);
    const inRow = (row: number) => Array.from({ length: rows.getViewLineMaxColumn(row) }, (_, index) => index + 1);
    const inLine = (line: number) => Array.from({ length: model.getLineMaxColumn(line) }, (_, index) => index + 1);
    const ends = lines.map((line) => new Range(line, 1, Math.min(line + 2, lines.length), 3));
    return {
      changed,
      count,
      hidden: rows.getHiddenAreas().map((range: PlainRange) => [range.startLineNumber, range.endLineNumber + 1]),
      columns: all.map((row) => [rows.getViewLineMinColumn(row), rows.getViewLineMaxColumn(row)]),
      shown: lines.map((line) => [rows.modelPositionIsVisible(line, 1), rows.getModelLineViewLineCount(line)]),
      toText: all.map((row) => inRow(row).map((place) => placeOf(rows.convertViewPositionToModelPosition(row, place)))),
      toRows: lines.map((line) => inLine(line).map((place) => [0, 1, 2].map((side) => placeOf(rows.convertModelPositionToViewPosition(line, place, side))))),
      found: lines.map((line) => rows.convertModelPositionToViewPosition(line, 1, 2, true).lineNumber),
      ranges: ends.map((range) => placesOf(rows.convertModelRangeToViewRange(range))),
      settled: all.map((row) => inRow(row).map((place) => [0, 1].map((side) => placeOf(rows.normalizePosition({ lineNumber: row, column: place }, side))))),
    };
  });
  return result;
}

/** After a row, which first, height, least width. */
type Zone = [after: number, ordinal: number, height: number, minWidth: number];
interface PlacedZone { afterLineNumber: number; ordinal: number; height: number; verticalOffset: number }

function layOut(rowCount: number, rowHeight: number, zones: Zone[], heights: number[], parts: [number, number][]) {
  const layout = new LinesLayout(rowCount, rowHeight, 0, 0, []);
  layout.changeWhitespace((accessor: { insertWhitespace(...zone: Zone): string }) => zones.forEach((zone) => accessor.insertWhitespace(...zone)));
  const rows = [1, 2, 3, 5, 9, rowCount - 1, rowCount].filter((row) => row >= 1 && row <= rowCount);
  const placed = (zone: PlacedZone | null) => zone && [zone.afterLineNumber, zone.height, zone.verticalOffset];
  return {
    height: layout.getLinesTotalHeight(),
    minWidth: layout.getWhitespaceMinWidth(),
    rows: rows.map((row) => [row, layout.getVerticalOffsetForLineNumber(row), layout.getVerticalOffsetForLineNumber(row, true), layout.getVerticalOffsetAfterLineNumber(row)]),
    at: heights.map((height) => [height, layout.getLineNumberAtOrAfterVerticalOffset(height), placed(layout.getWhitespaceAtVerticalOffset(height))]),
    parts: parts.map(([from, to]) => {
      const part = layout.getLinesViewportData(from, to);
      return {
        rows: [part.startLineNumber, part.endLineNumber, part.centeredLineNumber, part.completelyVisibleStartLineNumber, part.completelyVisibleEndLineNumber],
        shift: part.bigNumbersDelta,
        tops: part.relativeVerticalOffset,
        zones: layout.getWhitespaceViewportData(from, to).map(placed),
      };
    }),
  };
}

type Inner = [number, number, number, number, number, number, number, number];
type PlainChange = [originalStart: number, originalEnd: number, modifiedStart: number, modifiedEnd: number, inner: Inner[] | null];
interface Change { original: { startLineNumber: number; endLineNumberExclusive: number }; modified: { startLineNumber: number; endLineNumberExclusive: number }; innerChanges?: { originalRange: PlainRange; modifiedRange: PlainRange }[] }

const plain = (changes: Change[]): PlainChange[] => changes.map(({ original, modified, innerChanges }) => [
  original.startLineNumber, original.endLineNumberExclusive, modified.startLineNumber, modified.endLineNumberExclusive,
  innerChanges?.map((inner) => [...placesOf(inner.originalRange), ...placesOf(inner.modifiedRange)] as Inner) ?? null,
]);
const changesFrom = (changes: PlainChange[]) => changes.map(([start, end, modifiedStart, modifiedEnd, inner]) => new DetailedLineRangeMapping(
  new LineRange(start, end), new LineRange(modifiedStart, modifiedEnd),
  inner?.map((numbers) => new RangeMapping(new Range(...numbers.slice(0, 4)), new Range(...numbers.slice(4)))),
));
const compare = (original: string, modified: string, ignoreTrimWhitespace: boolean): PlainChange[] => plain(new DefaultLinesDiffComputer().computeDiff(original.split('\n'), modified.split('\n'), { ignoreTrimWhitespace, maxComputationTimeMs: 0, computeMoves: false }).changes);

type Step =
  | ['compare', PlainChange[]] | ['collapse'] | ['save'] | ['restore']
  | ['above' | 'below' | 'dragTop' | 'dragBottom', number, number] | ['drop' | 'all', number] | ['modified' | 'original', number, number];

/** Works the folds of a comparison, and reads them after each step. */
async function fold(original: string, modified: string, context: number, fewest: number, steps: Step[]) {
  const model = { original: modelOf(original), modified: modelOf(modified) };
  let changes: PlainChange[] = [];
  const option = (value: unknown) => observableValue('option', value);
  const again = observableValue('ignoreTrimWhitespace', 0);
  const options = {
    hideUnchangedRegions: option(true), hideUnchangedRegionsMinimumLineCount: option(fewest), hideUnchangedRegionsContextLineCount: option(context),
    diffAlgorithm: option('advanced'), ignoreTrimWhitespace: again, maxComputationTimeMs: option(0), showMoves: option(false),
  };
  const provider = { onDidChange: () => nothing, computeDiff: async () => ({ changes: changesFrom(changes), moves: [], identical: false, quitEarly: false }) };
  const first = steps[0];
  if (first[0] === 'compare') changes = first[1];
  const view = new DiffEditorViewModel(model, options, { createDiffProvider: () => provider });
  let saved: unknown;
  const answers = [];
  for (const [index, step] of steps.entries()) {
    const folds = () => view.unchangedRegions.get();
    if (step[0] === 'compare' && index > 0) {
      changes = step[1];
      again.set(index, undefined);
      await view.waitForDiff();
    } else if (step[0] === 'compare') {
      await view.waitForDiff();
    } else if (step[0] === 'collapse') {
      options.hideUnchangedRegions.set(false, undefined);
      folds();
      options.hideUnchangedRegions.set(true, undefined);
    } else if (step[0] === 'save') {
      saved = view.serializeState();
    } else if (step[0] === 'restore') {
      view.restoreSerializedState(saved);
    } else if (step[0] === 'modified') {
      view.ensureModifiedLineIsVisible(step[1], step[2], undefined);
    } else if (step[0] === 'original') {
      view.ensureOriginalLineIsVisible(step[1], step[2], undefined);
    } else {
      const region = folds()[step[1]];
      if (region) {
        if (step[0] === 'above') region.showMoreAbove(step[2], undefined);
        if (step[0] === 'below') region.showMoreBelow(step[2], undefined);
        if (step[0] === 'all') region.showAll(undefined);
        if (step[0] === 'drop') region.isDragged.set(undefined, undefined);
        if (step[0] === 'dragTop') {
          region.isDragged.set('top', undefined);
          region._visibleLineCountTop.set(Math.min(step[2], region.getMaxVisibleLineCountTop()), undefined);
        }
        if (step[0] === 'dragBottom') {
          region.isDragged.set('bottom', undefined);
          region._visibleLineCountBottom.set(Math.min(step[2], region.getMaxVisibleLineCountBottom()), undefined);
        }
      }
    }
    interface Region { originalLineNumber: number; modifiedLineNumber: number; lineCount: number; visibleLineCountTop: { get(): number }; visibleLineCountBottom: { get(): number }; shouldHideControls(reader: undefined): boolean }
    answers.push({
      folds: (folds() as Region[]).map((region) => [region.originalLineNumber, region.modifiedLineNumber, region.lineCount, region.visibleLineCountTop.get(), region.visibleLineCountBottom.get(), region.shouldHideControls(undefined)]),
      changes: plain(view.diff.get().mappings.map((mapping: { lineRangeMapping: Change }) => mapping.lineRangeMapping)),
    });
  }
  view.dispose();
  return answers;
}

/** The guides of rows, and the one each row makes the active one. */
function guide(text: string, language: string, column: number | null, hidden: [number, number][], windows: [number, number][]) {
  const model = modelFor(text, language);
  const rows = rowsOf(model, model.getOptions().tabSize, column);
  rows.setHiddenAreas(hidden.map(([start, end]) => new Range(start, 1, end - 1, 1)));
  const count = rows.getViewLineCount();
  const all = Array.from({ length: count }, (_, index) => index + 1);
  return windows.map(([from, to]) => [Math.min(from, count), Math.min(to, count)]).map(([from, to]) => ({
    levels: rows.getViewLinesIndentGuides(from, to),
    active: all.map((row) => {
      const { startLineNumber, endLineNumber, indent } = rows.getActiveIndentGuide(row, from, to);
      return [startLineNumber, endLineNumber, indent];
    }),
  }));
}

/** An element that keeps what is written into it. */
class Kept {
  className = '';
  innerHTML = '';
  style: Record<string, string> = { setProperty: '' };
  attributes: Record<string, string> = {};
  children: Kept[] = [];
  ownerDocument = document;
  classList = { add: (...names: string[]) => { this.className = [this.className, ...names].filter(Boolean).join(' '); } };
  constructor() { Object.assign(this.style, { setProperty() {} }); }
  appendChild(child: Kept) { this.children.push(child); return child; }
  setAttribute(name: string, value: string) { this.attributes[name] = value; }
  addEventListener() {}
  removeEventListener() {}
}

/** A zone that stands there for another reason: after which row, and how high. */
type OtherZone = [after: number, height: number];

function alignTexts(original: string, modified: string, changes: PlainChange[], sideBySide: boolean, column: number | null, hidden: [number, number][][], others: [OtherZone[], OtherZone[]]) {
  const model = { original: modelOf(original), modified: modelOf(modified) };
  const side = (text: ReturnType<typeof modelOf>, which: 0 | 1) => {
    const wraps = sideBySide || which === 1 ? column : null;
    const rows = rowsOf(text, text.getOptions().tabSize, wraps);
    rows.setHiddenAreas((hidden[which] ?? []).map(([start, end]) => new Range(start, 1, end - 1, 1)));
    const options: Record<number, unknown> = {
      59: FONT, 75: ROW_HEIGHT, 170: { wrappingColumn: wraps ?? -1 }, 169: { decorationsWidth: 10 }, 40: false, 120: 4, 136: 10000, 115: 'boundary', 110: true, 60: '"liga" off, "calt" off', 119: { verticalScrollbarSize: 14 }, 179: 'auto', 147: false,
    };
    const get = (id: number) => options[id];
    const event = () => nothing;
    return {
      getModel: () => text, getOption: get, getOptions: () => ({ get }), _getViewModel: () => ({ coordinatesConverter: rows.createCoordinatesConverter(), createLineBreaksComputer: (context: unknown) => rows.createLineBreaksComputer(context) }),
      getWhitespaces: () => others[which].map(([afterLineNumber, height], id) => ({ id, afterLineNumber, height })),
      onDidChangeViewZones: event, onDidChangeConfiguration: event, onDidScrollChange: event, onMouseMove: event, getScrollTop: () => 0, setScrollTop() {}, hasTextFocus: () => false,
    };
  };
  const off = observableValue('off', false);
  const mappings = changesFrom(changes).map((lineRangeMapping: unknown) => ({ lineRangeMapping }));
  const diffModel = observableValue('model', { model, diff: observableValue('diff', { mappings }), movedTextToCompare: observableValue('moved', undefined) });
  const options = { renderSideBySide: observableValue('sideBySide', sideBySide), useTrueInlineDiffRendering: off, shouldRenderOldRevertArrows: off, renderIndicators: observableValue('indicators', true) };
  const realElement = document.createElement;
  Object.assign(document, { createElement: () => new Kept() });
  try {
    const zones = new DiffEditorViewZones(window, { original: side(model.original, 0), modified: side(model.modified, 1) }, diffModel, options, null, () => false, new Set(), new Set(), null, null);
    interface ViewZone { afterLineNumber: number; heightInPx: number; minWidthInPx?: number; domNode: Kept; marginDomNode?: Kept }
    const { orig, mod } = zones.viewZones.get() as { orig: ViewZone[]; mod: ViewZone[] };
    const read = (zone: ViewZone) => [zone.afterLineNumber, zone.heightInPx, zone.minWidthInPx ?? null, zone.domNode.className, zone.marginDomNode?.className ?? null, zone.domNode.innerHTML];
    const answer = { original: orig.map(read), modified: mod.map(read) };
    zones.dispose();
    return answer;
  } finally {
    Object.assign(document, { createElement: realElement });
  }
}

/** What happens to the zones of the text on a side: the find widget opens, gets another height or closes, or there are other changes or folds. */
type ZoneStep = ['open' | 'higher' | 'close', 0 | 1] | ['compare', PlainChange[]] | ['fold', number[]];

/** The zones after each step, as after which line and whose. They are put together as `DiffEditorWidget` does. */
async function orderZones(original: string, modified: string, sideBySide: boolean, steps: ZoneStep[]) {
  const model = { original: modelFor(original), modified: modelFor(modified) };
  interface Zone { afterLineNumber: number; heightInPx: number; ordinal?: number; afterColumn?: number }
  const editorOf = (text: ReturnType<typeof modelOf>) => {
    const layout = new LinesLayout(text.getLineCount(), ROW_HEIGHT, 0, 0, []);
    const rows = rowsOf(text, text.getOptions().tabSize, null);
    const changed = new Emitter();
    const zones = new Map<string, Zone>();
    const options: Record<number, unknown> = { 59: FONT, 75: ROW_HEIGHT, 170: { wrappingColumn: -1 }, 169: { decorationsWidth: 10 }, 40: false, 120: 4, 136: 10000, 115: 'boundary', 110: true, 60: '"liga" off, "calt" off', 119: { verticalScrollbarSize: 14 }, 179: 'auto', 147: false };
    const get = (id: number) => options[id];
    const event = () => nothing;
    return {
      zones, find: undefined as { id: string; zone: Zone } | undefined,
      getModel: () => text, getOption: get, getOptions: () => ({ get }), _getViewModel: () => ({ coordinatesConverter: rows.createCoordinatesConverter(), createLineBreaksComputer: (context: unknown) => rows.createLineBreaksComputer(context) }),
      getWhitespaces: () => layout.getWhitespaces(),
      changeViewZones(change: (accessor: unknown) => void) {
        const hasChanged = layout.changeWhitespace((accessor: { insertWhitespace(after: number, ordinal: number, height: number, width: number): string; removeWhitespace(id: string): void; changeOneWhitespace(id: string, after: number, height: number): void }) => change({
          addZone: (zone: Zone) => { const id = accessor.insertWhitespace(zone.afterLineNumber, zone.ordinal ?? zone.afterColumn ?? 10000, zone.heightInPx, 0); zones.set(id, zone); return id; },
          removeZone: (id: string) => { accessor.removeWhitespace(id); zones.delete(id); },
          layoutZone: (id: string) => { const zone = zones.get(id); if (zone) accessor.changeOneWhitespace(id, zone.afterLineNumber, zone.heightInPx); },
        }));
        if (hasChanged) changed.fire(undefined);
      },
      onDidChangeViewZones: changed.event, onDidChangeConfiguration: event, onDidScrollChange: event, onMouseMove: event, getScrollTop: () => 0, setScrollTop() {}, hasTextFocus: () => false,
    };
  };
  const mappingsOf = (changes: PlainChange[]) => ({ mappings: changesFrom(changes).map((lineRangeMapping: unknown) => ({ lineRangeMapping })) });
  const off = observableValue('off', false);
  const diff = observableValue('diff', mappingsOf([]));
  const folds = observableValue('folds', [] as Zone[]);
  const diffModel = observableValue('model', { model, diff, movedTextToCompare: observableValue('moved', undefined) });
  const options = { renderSideBySide: observableValue('sideBySide', sideBySide), useTrueInlineDiffRendering: off, shouldRenderOldRevertArrows: off, renderIndicators: observableValue('indicators', true) };
  const realElement = document.createElement;
  Object.assign(document, { createElement: () => new Kept() });
  try {
    const editors = [editorOf(model.original), editorOf(model.modified)];
    const ignored = [new Set(), new Set()];
    let isUpdating = false;
    const zones = new DiffEditorViewZones(window, { original: editors[0], modified: editors[1] }, diffModel, options, null, () => isUpdating, ...ignored, null, null);
    const applied = editors.map((editor, side) => applyViewZones(editor, derived((reader: unknown) => {
      const own = zones.viewZones.read(reader);
      return (side === 0 ? own.orig : own.mod).concat(folds.read(reader));
    }), (value: boolean) => { isUpdating = value; }, ignored[side]));
    const answers = [];
    for (const step of steps) {
      if (step[0] === 'compare') diff.set(mappingsOf(step[1]), undefined);
      else if (step[0] === 'fold') folds.set(step[1].map((afterLineNumber) => ({ afterLineNumber, heightInPx: 24, isFold: true })), undefined);
      else {
        const editor = editors[step[1]];
        editor.changeViewZones((accessor) => {
          const { addZone, removeZone, layoutZone } = accessor as { addZone(zone: Zone): string; removeZone(id: string): void; layoutZone(id: string): void };
          if (step[0] === 'open') {
            const zone = new FindWidgetViewZone(0);
            editor.find = { id: addZone(zone), zone };
          } else if (editor.find && step[0] === 'higher') {
            editor.find.zone.heightInPx += 20;
            layoutZone(editor.find.id);
          } else if (editor.find) removeZone(editor.find.id);
        });
      }
      await new Promise((resolve) => { setTimeout(resolve, 5); });
      answers.push(editors.map((editor) => editor.getWhitespaces().map(({ id, afterLineNumber }: { id: string; afterLineNumber: number }) => {
        const zone = editor.zones.get(id);
        const other = zone && 'isFold' in zone ? 'Folds' : 'Changes';
        return [afterLineNumber, zone instanceof FindWidgetViewZone ? 'Find' : other];
      })));
    }
    applied.forEach((store) => store.dispose());
    zones.dispose();
    return answers;
  } finally {
    Object.assign(document, { createElement: realElement });
  }
}

/** `lefts` are the distances of the characters from the left, or null for one that is not drawn. */
function drawSpaces(content: string, firstColumn: number, continuesWithWrappedLine: boolean, longest: number, spaceWidth: number, rowHeight: number, lefts: (number | null)[]) {
  const overlay = Object.create(WhitespaceOverlay.prototype);
  overlay._options = { renderWhitespace: 'boundary', renderWithSVG: true, spaceWidth, middotWidth: 7, wsmiddotWidth: 7, stopRenderingLineAfter: longest };
  overlay._context = { theme: { getColor: () => 'rgba(227, 228, 226, 0.16)' } };
  const context = { getLineHeightForLineNumber: () => rowHeight, visibleRangeForPosition: ({ column }: Place) => (lefts[column - 1] === null ? null : { left: lefts[column - 1] }) };
  return overlay._applyRenderWhitespace(context, 1, null, { content, continuesWithWrappedLine, minColumn: firstColumn });
}

const TEXTS = [
  '', 'a', '\n', 'a\r\nb\rc\nd\r\n', '\ufeffa\n\ufeffb', 'emoji \u{1F600}\u{1F680} end\n\u{1F600}\nlast', '\r\r\n\n\r', 'a\n\tb\n\t\tc\n\td', 'a\n  b\n    c\n  d', 'a\n    b\n        c\n    d', 'a\n   b\n      c',
  'a\n        b\n                c', 'const a = b + c,\n      d = b - c;\nconst e = 1,\n      f = 2;', 'const a = b,\n    d = c;', 'a\n \tb\n\t c\n  \t d', 'a {\n  b {\n    c\n      d\n  }\n}', 'a\n     b\n     c\n          d', '  \n    \n\t\n x', 'a\n    b\n      c\n        d\n    e\n  f\n    g',
  '\ta\n  b\n\tc\n    d\n\t\te', ' * a\n * b\n  c\n * d', 'a\n      b\na\n      c\n  d',
];

const PLACES = [[0, 1], [1, 0], [1, 1], [1, 2], [1, 3], [1, 7], [1, 8], [1, 9], [1, 10], [1, 11], [1, 99], [2, 1], [2, 2], [2, 3], [2, 5], [3, 1], [3, 4], [9, 9]] as [number, number][];

/** Lines that look like code, some of them long enough to wrap. */
export function code(seed: number, count: number): string[] {
  const next = counter(seed);
  const words = ['const', 'value', '=', 'other(first,', 'second);', 'return', '{', '}', 'if', '(ready)', '"a text"', '// words', '日本語', '\u{1F600}'];
  return Array.from({ length: count }, () => ' '.repeat(2 * next(4)) + Array.from({ length: next(9) }, () => words[next(words.length)]).join(next(7) === 0 ? '  ' : ' ') + (next(9) === 0 ? ' ' : ''));
}

function edited(seed: number, count: number, edits: number): [string, string] {
  const next = counter(seed + 500);
  const original = code(seed, count);
  const modified = [...original];
  for (let edit = 0; edit < edits; edit++) {
    const at = next(modified.length);
    const kind = next(5);
    if (kind === 0) modified.splice(at, 0, ...code(seed + edit + 900, 1 + next(4)));
    else if (kind === 1) modified.splice(at, 1 + next(4));
    else if (kind === 2) modified.splice(at, 1 + next(3), ...code(seed + edit + 700, 1 + next(3)));
    else if (kind === 3) modified[at] = `  ${modified[at]}`;
    else modified[at] = `${modified[at].slice(0, 6)}more ${modified[at].slice(6)}`;
  }
  return [original.join('\n'), modified.join('\n')];
}

const hiding: [number, number][][] = [[], [[3, 5]], [[3, 5]], [[6, 8], [3, 5], [5, 6]], [[1, 11]], [[1, 2], [8, 11]]];
const mapped = [1, 2, 3].flatMap((seed) => [null, 16, 30].flatMap((column) => [[], [1, 4, 8]].map((authored) => [code(seed, 10).join('\n'), column, authored, hiding])));

const laidOut = Array.from({ length: 24 }, (_, index) => {
  const next = counter(index + 1);
  const rowCount = index % 6 === 5 ? 200000 : 1 + next(40);
  const zones: Zone[] = Array.from({ length: index % 8 }, () => [index % 6 === 5 ? next(rowCount) : next(rowCount + 1), next(3), [0, 18, 24, 90, 7][next(5)], next(400)]);
  const total = rowCount * 18 + zones.reduce((sum, [, , height]) => sum + height, 0);
  const heights = [0, 1, 17, 18, total - 1, total, ...Array.from({ length: 12 }, () => next(total + 20))];
  const parts = [[0, 100], [0, 0], [total - 60, total], ...Array.from({ length: 8 }, () => { const from = next(total); return [from, from + next(400)]; })].map(([from, to]) => [Math.max(from, 0), Math.max(to, 0)] as [number, number]);
  return [rowCount, 18, zones, heights, parts] as const;
});

const folded = Array.from({ length: 30 }, (_, index) => {
  const next = counter(index + 40);
  const count = 30 + next(60);
  const [original, modified] = index === 0 ? ['a\nb\nc\nd\ne\nf\ng\nh', 'a\nb\nc\nd\ne\nf\ng\nh'] : edited(index + 40, count, index % 5);
  const first = compare(original, modified, false);
  const steps: Step[] = [['compare', first]];
  for (let step = 0; step < 14; step++) {
    const kind = next(13);
    const which = next(3);
    if (kind === 0) steps.push(['compare', compare(original, modified, step % 2 === 0)]);
    else if (kind === 1) steps.push(['compare', compare(original, modified, true).filter((_change, change) => change !== which)]);
    else if (kind === 2) steps.push(['collapse']);
    else if (kind === 3) steps.push(['save']);
    else if (kind === 4 && steps.some(([name]) => name === 'save')) steps.push(['restore']);
    else if (kind <= 6) steps.push([kind === 5 ? 'above' : 'below', which, [1, 3, 20][next(3)]]);
    else if (kind === 7) steps.push(['all', which]);
    else if (kind === 8) steps.push([next(2) ? 'dragTop' : 'dragBottom', which, next(30)], ['compare', first], ['drop', 0], ['drop', 1], ['drop', 2]);
    else if (kind <= 11) steps.push([kind === 9 ? 'original' : 'modified', 1 + next(count), kind === 11 ? 2 : 0]);
  }
  return [original, modified, 3, 3, steps] as const;
});
const numbered = (count: number) => Array.from({ length: count }, (_, index) => `l${index + 1}`).join('\n');
const foldedByHand: [string, string, number, number, Step[]][] = [
  // What was shown ends where the new fold starts in one text, and lies over the start of it in the other.
  [numbered(40), numbered(45), 3, 3, [['compare', [[5, 5, 5, 10, null]]], ['compare', [[4, 5, 4, 5, null], [30, 30, 30, 35, null]]]]],
  // Changed text that fills whole lines, in the middle of both texts, at the end of one of them, and of both.
  ['aaa\nbbb\nccc', 'aaa\nxx\nccc', 3, 3, [['compare', [[2, 3, 2, 3, [[2, 1, 2, 4, 2, 1, 2, 3]]]]]]],
  ['aaa\nbbb\nccc', 'aaa\nxx', 3, 3, [['compare', [[2, 4, 2, 3, [[2, 1, 2, 4, 2, 1, 2, 3]]]]]]],
  ['aaa\nbbb', 'aaa\nxx\nccc', 3, 3, [['compare', [[2, 3, 2, 4, [[2, 1, 2, 4, 2, 1, 2, 3]]]]]]],
  ['aaa\nbbb', 'aaa\nxx', 3, 3, [['compare', [[2, 3, 2, 3, [[2, 1, 2, 4, 2, 1, 2, 3]]]]]]],
];

const aligned = Array.from({ length: 36 }, (_, index) => {
  const [original, modified] = edited(index + 90, 16, 1 + (index % 6));
  const hidden: [number, number][][] = index % 4 === 3 ? [[[2, 5]], [[2, 5]]] : [[], []];
  const others: [OtherZone[], OtherZone[]] = index % 3 === 2 ? [[[0, 24], [6, 24]], [[0, 24], [3, 40], [3, 10], [9, 24]]] : [[], []];
  return [original, modified, compare(original, modified, false), index % 2 === 0, [null, 34][(index >> 1) % 2], hidden, others] as const;
});

const added = compare('a\nb\nc\nd', 'new\nb0\na\nb\nc\nd', false);
const removed = compare('old\na\nb\nc\nd', 'a\nb\nc\nd', false);
const ordered = [['a\nb\nc\nd', 'new\nb0\na\nb\nc\nd', added], ['old\na\nb\nc\nd', 'a\nb\nc\nd', removed]].flatMap(([original, modified, changes]) => [true, false].flatMap((sideBySide) => ([
  [['compare', changes], ['open', 0], ['open', 1], ['higher', 0], ['higher', 1], ['fold', [0, 2]], ['close', 1], ['open', 1]],
  [['fold', [0]], ['open', 1], ['open', 0], ['compare', changes], ['fold', [0, 3]], ['compare', []], ['higher', 1], ['compare', changes]],
] as ZoneStep[][]).map((steps) => [original, modified, sideBySide, steps] as [string, string, boolean, ZoneStep[]])));

const spaced = ['', ' ', 'a', 'a b  c', '  a\tb ', '\t\ta', '   ', 'a  ', 'a ', '日本  語 ', '    deep   text '].flatMap((text, index) => [false, true].flatMap((goesOn) => [1, 3].filter((first) => first === 1 || text.length > 4).map((first) => {
  const width = index % 2 === 0 ? 6.58984375 : 7;
  return [text, first, goesOn, index % 3 === 0 ? 4 : 10000, width, 18, Array.from(text, (_, offset) => (index === 10 && (offset === 6 || offset === 9) ? null : Math.round(offset * width)))] as const;
})));

const DEEP = 'a {\n  b {\n\n    c(\n      d,\n \n    )\n  }\n\n\n  e {\n    long line of words that wraps {\n      f\n    }\n\n  }\n\n}\n\n';
const guided = [...TEXTS, DEEP, DEEP.replaceAll('  ', '\t'), ...[5, 6, 7].map((seed) => code(seed, 14).join('\n'))].flatMap((text) => ['plaintext', 'typescript'].flatMap((language) => [
  [text, language, null, [], [[1, 99], [3, 6]]] as const, [text, language, 14, ([[4, 6], [9, 10]] as [number, number][]).filter(([, end]) => end < text.split(/\r\n|\r|\n/).length), [[1, 99], [2, 5], [4, 9]]] as const,
]));

export default {
  'guides': { call: guide, inputs: guided },
  'texts': { call: readText, inputs: TEXTS.map((text) => [text, PLACES] as const) },
  'rows': { call: mapRows, inputs: mapped },
  'heights': { call: layOut, inputs: laidOut },
  'folds': { call: fold, inputs: [...folded, ...foldedByHand] },
  'aligned-texts': { call: alignTexts, inputs: aligned },
  'ordered-zones': { call: orderZones, inputs: ordered },
  'drawn-spaces': { call: drawSpaces, inputs: spaced },
};
