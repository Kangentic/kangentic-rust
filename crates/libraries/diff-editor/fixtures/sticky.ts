// Which lines monaco keeps at the top of a text while it is scrolled, by the text's indentation.
import { settingsOf } from './monaco-languages';
import { code, modelOf, rowsOf } from './layout';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { computeRanges } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/folding/browser/indentRangeProvider.js';
// @ts-expect-error the same
import { StickyLineCandidateProvider } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/stickyScroll/browser/stickyScrollProvider.js';
// @ts-expect-error the same
import { StickyScrollController } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/stickyScroll/browser/stickyScrollController.js';
// @ts-expect-error the same
import { StickyModelProvider } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/stickyScroll/browser/stickyScrollModelProvider.js';
// @ts-expect-error the same
import { LinesLayout } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewLayout/linesLayout.js';

const ROW_HEIGHT = 18;

interface Regions { length: number; getStartLineNumber(index: number): number; getEndLineNumber(index: number): number }
interface Folding { offSide?: boolean; markers?: unknown }

function regionsOf(model: unknown, language: string): Regions {
  const { offSide, markers } = ((settingsOf(language) as { foldingRules?: Folding }).foldingRules ?? {});
  return computeRanges(model, Boolean(offSide), markers, { limit: 5000, update() {} });
}

/** The blocks of a text. A long text is one line many times, so that the recording stays small. */
function blocks(lines: string[], times: number, language: string) {
  const text = Array.from({ length: times }, () => lines.join('\n')).join('\n');
  const regions = regionsOf(modelOf(text, language), language);
  const all = Array.from({ length: regions.length }, (_, index) => [regions.getStartLineNumber(index), regions.getEndLineNumber(index)]);
  return all.length > 200 ? [all.length, all.slice(0, 5), all.slice(-5)] : all;
}

/** What stays at the top at each scroll position of a view, as the line of each block, the line after it, and the shift. */
function stay(text: string, language: string, column: number | null, height: number, positions: number[]) {
  const model = modelOf(text, language);
  const rows = rowsOf(model, model.getOptions().tabSize, column);
  const layout = new LinesLayout(rows.getViewLineCount(), ROW_HEIGHT, 0, 0, []);
  const folding = Object.getPrototypeOf(Object.getPrototypeOf(indentProvider(model))) as { _fromFoldingRegions(regions: Regions): unknown };
  let top = 0;
  const rowOf = (line: number, place: number) => rows.convertModelPositionToViewPosition(line, place).lineNumber;
  const editor = {
    getModel: () => model,
    getLineHeightForPosition: () => ROW_HEIGHT,
    _getViewModel: () => undefined,
    getOption: () => ({ maxLineCount: 5 }),
    getScrollTop: () => top,
    getVisibleRanges: () => {
      const { startLineNumber, endLineNumber } = layout.getLinesViewportData(top, top + height);
      const line = (row: number) => rows.convertViewPositionToModelPosition(row, 1).lineNumber;
      return [{ startLineNumber: line(startLineNumber), endLineNumber: line(endLineNumber) }];
    },
    getTopForLineNumber: (line: number) => layout.getVerticalOffsetForLineNumber(rowOf(line, 1)),
    getBottomForLineNumber: (line: number) => layout.getVerticalOffsetAfterLineNumber(rowOf(line, model.getLineMaxColumn(line))),
  };
  const provider = Object.assign(Object.create(StickyLineCandidateProvider.prototype), {
    _editor: editor, _model: { element: folding._fromFoldingRegions(regionsOf(model, language)) },
  });
  const controller = Object.assign(Object.create(StickyScrollController.prototype), {
    _editor: editor, _stickyLineCandidateProvider: provider, _maxStickyLines: Math.round((height / ROW_HEIGHT) * 0.25),
  });
  const most = Math.max(layout.getLinesTotalHeight() - height, 0);
  return positions.map((position) => {
    top = Math.min(position, most);
    const state = controller.findScrollWidgetState();
    return [top, state.startLineNumbers, state.endLineNumbers, state.lastLineRelativePosition];
  });
}

/** The same with a line more below all blocks, at the places where the text without it can be scrolled to. */
function stayAboveAnEnd(text: string, language: string, column: number | null, height: number, positions: number[]) {
  const tops = stay(text, language, column, height, positions).map(([top]) => top as number);
  return stay(`${text}\nend`, language, column, height, tops);
}

/** Monaco's own provider for the indentation, which is the last of the three it asks. */
function indentProvider(model: unknown): object {
  const editor = { getModel: () => model, getOption: () => ({ defaultModel: 'indentationModel' }), onDidChangeModel: () => ({ dispose() {} }) };
  const languages = { getLanguageConfiguration: settingsOf };
  return new StickyModelProvider(editor, () => {}, languages, { foldingRangeProvider: {}, documentSymbolProvider: {} })._modelProviders[0];
}

const REGIONS = 'a\n// #region one\nb {\n  c\n// #region two\n    d\n// #endregion\n}\n// #endregion\n\n// #region open\ne\n  f\n    g\n';
const PYTHON = 'class A:\n    def b(self):\n        return 1\n\n\n    def c(self):\n        # region x\n        if d:\n\n            e()\n        # endregion\n\nf()\n\n';
const NESTED = Array.from({ length: 9 }, (_, depth) => `${'  '.repeat(depth)}level ${depth} {`).concat(Array.from({ length: 30 }, (_, index) => `${' '.repeat(18)}line ${index} with words`), Array.from({ length: 9 }, (_, index) => `${'  '.repeat(8 - index)}}`), ['', 'end', '']).join('\n');
const TEXTS = ['', 'a', '\n\n', 'a\n b\n', 'a\n\tb\n\t\tc\n\n\td\ne', REGIONS, PYTHON, NESTED, ...[1, 2, 3, 4, 5, 6].map((seed) => code(seed, 40).join('\n'))];
const some = counter(12);
const VIEWS = TEXTS.flatMap((text) => ([['typescript', null, 200], ['python', 24, 500], ['typescript', 30, 130], ['typescript', null, 30]] as const).map(([language, column, height]) => (
  [text, language, column, height, [0, 1, 17, 18, 19, ...Array.from({ length: 24 }, () => some(900))]] as const
)));

export default {
  'blocks': {
    call: blocks,
    inputs: [
      ...TEXTS.flatMap((text) => ['typescript', 'python', 'plaintext', 'csharp'].map((language) => [text.split('\n'), 1, language] as const)),
      [['a', ' b', '  c', '   d'], 2000, 'typescript'] as const, [['a', ' b'], 5001, 'typescript'] as const, [['a', ' b', '  c'], 2501, 'plaintext'] as const,
    ],
  },
  'sticky-lines': { call: stay, inputs: VIEWS },
  'sticky-lines-above-an-end': { call: stayAboveAnEnd, inputs: VIEWS },
};
