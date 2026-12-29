// How the cursor of monaco-editor goes through a text, by keys and by the mouse, and what a copy takes.
import './monaco-languages';
import { FONT, authors, code, modelOf, rowsOf } from './layout';
import { counter, samplesFor } from './samples';
import { grammarLanguages } from './monaco-languages';
import { bracketTreeOf, open } from './tokens';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { ViewModel } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/viewModelImpl.js';
// @ts-expect-error the same
import { CursorsController } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/cursor/cursor.js';
// @ts-expect-error the same
import { CursorConfiguration, CursorState } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/cursorCommon.js';
// @ts-expect-error the same
import { CoreNavigationCommands } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/coreCommands.js';
// @ts-expect-error the same
import { ViewController } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/view/viewController.js';
// @ts-expect-error the same
import { CursorWordEndRight, CursorWordEndRightSelect, CursorWordLeft, CursorWordLeftSelect } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/wordOperations/browser/wordOperations.js';
// @ts-expect-error the same
import { ExpandLineSelectionAction } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/lineSelection/browser/lineSelection.js';
// @ts-expect-error the same
import { BracketMatchingController } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/bracketMatching/browser/bracketMatching.js';
// @ts-expect-error the same
import { LeftRightDragScrollingOperation, TopBottomDragScrollingOperation } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/controller/dragScrolling.js';
// @ts-expect-error the same
import { EditorOptions } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';
// @ts-expect-error the same
import { SelectionHighlighter } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/multicursor/browser/multicursor.js';
// @ts-expect-error the same
import { TextualDocumentHighlightProvider } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/wordHighlighter/browser/textualHighlightProvider.js';

const { Range, Selection } = monaco;
const PAGE_SIZE = 5;
export const SEPARATORS = EditorOptions.wordSeparators.defaultValue as string;

interface Place { lineNumber: number; column: number }
interface PlainSelection { selectionStartLineNumber: number; selectionStartColumn: number; positionLineNumber: number; positionColumn: number }
export const placesOf = (selection: PlainSelection) => [selection.selectionStartLineNumber, selection.selectionStartColumn, selection.positionLineNumber, selection.positionColumn];

/** A view of a text with a cursor in it, and nothing that draws. */
export function viewOf(model: ReturnType<typeof modelOf>, column: number | null, language: string) {
  const rows = rowsOf(model, model.getOptions().tabSize, column);
  const shown: boolean[] = [];
  const options: Record<number, unknown> = { 59: { ...FONT, fontFamily: 'ui-monospace, "Courier New", monospace', fontWeight: 'normal', lineHeight: 18 } };
  const view = Object.assign(Object.create(ViewModel.prototype), {
    model, _lines: rows, coordinatesConverter: rows.createCoordinatesConverter(), _configuration: { options: { get: (id: number) => options[id] } },
    cursorConfig: Object.assign(Object.create(CursorConfiguration.prototype), { tabSize: model.getOptions().tabSize, pageSize: PAGE_SIZE, wordSeparators: SEPARATORS, wordSegmenterLocales: [], stickyTabStops: false, multiCursorLimit: 10000, multiCursorMergeOverlapping: true, _languageId: language }),
    _withViewEventsCollector: (callback: (collector: unknown) => unknown) => callback({ emitViewEvent() {}, emitOutgoingEvent() {} }),
    getTextDirection: () => 0, // Only a decoration can turn a line around.
    revealAllCursors: (_source: string, horizontal: boolean) => { shown.push(horizontal); },
  });
  view._cursor = new CursorsController(model, view, view.coordinatesConverter, view.cursorConfig);
  return { view, rows, shown };
}

export type Key = 'left' | 'right' | 'up' | 'down' | 'pageUp' | 'pageDown' | 'home' | 'end' | 'lineStart' | 'lineEnd' | 'top' | 'bottom' | 'wordLeft' | 'wordRight';
export const KEYS: Partial<Record<Key, string>> = { left: 'CursorLeft', right: 'CursorRight', up: 'CursorUp', down: 'CursorDown', pageUp: 'CursorPageUp', pageDown: 'CursorPageDown', home: 'CursorHome', end: 'CursorEnd', lineStart: 'CursorLineStart', lineEnd: 'CursorLineEnd', top: 'CursorTop', bottom: 'CursorBottom' };
type Step =
  | ['key', Key, boolean] | ['all' | 'nextLine' | 'letGo' | 'bracket'] | ['hide', [number, number][]] | ['select', number, number, number, number]
  /** Row, column, which press it is, on the line numbers, and whether it goes on. */
  | ['press', number, number, number, boolean, boolean];

/** Works the cursor, and reads it in the text and in its rows after each step. */
async function moveCursor(text: string, language: string, column: number | null, authored: number[], steps: Step[]) {
  const model = modelOf(text, language);
  if (language !== 'plaintext') {
    await open(language);
    const tree = bracketTreeOf(model);
    Object.assign(model.bracketPairs, { bracketPairsTree: { value: { object: tree } }, updateBracketPairsTree() {} });
  }
  authors(model, authored);
  const { view, rows, shown } = viewOf(model, column, language);
  const editor = {
    hasModel: () => true, getModel: () => model, getOption: (id: number) => (id === 151 ? SEPARATORS : []), getSelections: () => view.getSelections(), _getViewModel: () => view, revealPosition() {}, revealRange() {},
    setSelections: (selections: unknown[]) => view.setSelections('api', selections),
  };
  const mouse: Record<number, unknown> = { 87: 'altKey', 123: false, 28: false, 175: false, 177: true };
  const controller = new ViewController({ options: { get: (id: number) => mouse[id] } }, view, null, null);
  return steps.map((step) => {
    shown.length = 0;
    if (step[0] === 'key') {
      const [, key, selects] = step;
      if (key === 'wordLeft') new (selects ? CursorWordLeftSelect : CursorWordLeft)().runEditorCommand(null, editor);
      else if (key === 'wordRight') new (selects ? CursorWordEndRightSelect : CursorWordEndRight)().runEditorCommand(null, editor);
      else CoreNavigationCommands[`${KEYS[key]}${selects ? 'Select' : ''}`].runCoreEditorCommand(view, { source: 'keyboard' });
    } else if (step[0] === 'press') {
      const [, row, wanted, mouseDownCount, startedOnLineNumbers, inSelectionMode] = step;
      const lineNumber = Math.min(row, rows.getViewLineCount());
      const position = new monaco.Position(lineNumber, Math.min(wanted, rows.getViewLineMaxColumn(lineNumber)));
      controller.dispatchMouse({ position, mouseColumn: position.column, revealType: 0, startedOnLineNumbers, mouseDownCount, inSelectionMode, altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, leftButton: true, middleButton: false, onInjectedText: rows.getInjectedTextAt(position) !== null });
      return [placesOf(view.getSelection()), placesOf(view.getPrimaryCursorState().viewState.selection), shown[0] ?? null];
    } else if (step[0] === 'hide') {
      if (rows.setHiddenAreas(step[1].map(([start, end]) => new Range(start, 1, end - 1, 1)))) view._cursor.onLineMappingChanged({ emitViewEvent() {}, emitOutgoingEvent() {} });
    } else if (step[0] === 'select') {
      view.setCursorStates('api', 0, [CursorState.fromModelSelection(new Selection(...step.slice(1)))]);
    } else if (step[0] === 'bracket') {
      BracketMatchingController.prototype.jumpToBracket.call({ _editor: editor });
    } else if (step[0] === 'nextLine') {
      new ExpandLineSelectionAction().run(null, editor, { source: 'keyboard' });
    } else {
      CoreNavigationCommands[step[0] === 'all' ? 'SelectAll' : 'CancelSelection'].runCoreEditorCommand(view, { source: 'keyboard' });
    }
    return [placesOf(view.getSelection()), placesOf(view.getPrimaryCursorState().viewState.selection)];
  });
}

/** `system` says how the lines of the plain text end. The colors are always as on Windows, where this is recorded. */
async function copySelection(text: string, language: string, theme: 'vs' | 'vs-dark', family: string, selections: [number, number, number, number][]) {
  const model = modelOf(text, language);
  if (language !== 'plaintext') await open(language);
  monaco.editor.setTheme(theme);
  model.tokenization.resetTokenization();
  model.tokenization.forceTokenization(model.getLineCount());
  const { view } = viewOf(model, null, language);
  const font = { fontFamily: family, fontWeight: 'normal', fontSize: 12, lineHeight: 18 };
  view._configuration = { options: { get: () => font } };
  return selections.map((numbers) => {
    const selection = new Selection(...numbers);
    return { windows: view.getPlainTextToCopy([selection], true, true).sourceText, linux: view.getPlainTextToCopy([selection], true, false).sourceText, html: view.getRichTextToCopy([selection], true)?.html ?? null };
  });
}

interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }
const numbersOf = (range: PlainRange) => [range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn];

/** One model for most texts, because monaco stops at 500. */
let shared: ReturnType<typeof modelOf> | null = null;

/** The word at every place of some lines, and where else each stands. */
async function readWords(text: string, language: string, lines: number[]) {
  const model = (shared ??= modelOf(''));
  if (language !== 'plaintext') await open(language);
  monaco.editor.setModelLanguage(model, language);
  model.setValue(text);
  model.tokenization.forceTokenization(model.getLineCount());
  const provider = new TextualDocumentHighlightProvider();
  const words = lines.map((lineNumber) => Array.from({ length: model.getLineMaxColumn(lineNumber) }, (_, index) => {
    const word = model.getWordAtPosition({ lineNumber, column: index + 1 });
    return word && [word.startColumn, word.endColumn];
  }));
  const marked = await Promise.all(lines.map(async (lineNumber, index) => {
    const column = 1 + words[index].findIndex((word) => word !== null);
    const found = column === 0 ? [] : await provider.provideDocumentHighlights(model, { lineNumber, column });
    return found.map((highlight: { range: PlainRange }) => numbersOf(highlight.range));
  }));
  return { words, marked };
}

/** Where the word of an older text stands in this one. The place it had can lie outside. */
async function readWordsBeyond(text: string, places: [number, number][]) {
  const model = modelOf(text);
  const provider = new TextualDocumentHighlightProvider();
  return Promise.all(places.map(async ([lineNumber, column]) => {
    const found = await provider.provideDocumentHighlights(model, { lineNumber, column });
    return found.map((highlight: { range: PlainRange }) => numbersOf(highlight.range));
  }));
}

type Numbers = [number, number, number, number];

/** The two brackets in a box for each group of cursors, and whether the ruler has them too. */
async function frameForSeveral(text: string, language: string, groups: Numbers[][]) {
  const model = modelOf(text, language);
  await open(language);
  const tree = bracketTreeOf(model);
  Object.assign(model.bracketPairs, { bracketPairsTree: { value: { object: tree } }, updateBracketPairsTree() {} });
  return groups.map((selections) => {
    let framed: [number[], boolean][] = [];
    const editor = { hasModel: () => true, hasWidgetFocus: () => true, getModel: () => model, getSelections: () => selections.map((numbers) => new Selection(...numbers)) };
    BracketMatchingController.prototype._updateBrackets.call({
      _editor: editor, _matchBrackets: 'always', _lastBracketsData: [], _lastVersionId: 0, _recomputeBrackets: BracketMatchingController.prototype._recomputeBrackets,
      _decorations: { set(decorations: { range: PlainRange; options: { overviewRuler: unknown } }[]) { framed = decorations.map(({ range, options }) => [numbersOf(range), Boolean(options.overviewRuler)]); } },
    });
    return framed;
  });
}

const frameBrackets = (text: string, language: string, selections: Numbers[]) => frameForSeveral(text, language, selections.map((numbers) => [numbers]));

/** How many rows or characters a held mouse scrolls in a second. All lengths are in pixels. */
function dragSpeed(isUpright: boolean, unit: number, view: number, outsideDistance: number) {
  const options: Record<number, unknown> = { 75: unit, 59: { typicalFullwidthCharacterWidth: unit }, 169: { height: view, contentWidth: view } };
  const operation = isUpright ? TopBottomDragScrollingOperation : LeftRightDragScrollingOperation;
  return operation.prototype._getScrollSpeed.call({ _context: { configuration: { options: { get: (id: number) => options[id] } } }, _position: { outsideDistance } });
}

/** Where else a selected text stands, as the find widget compares texts. */
function markSame(text: string, matchCase: boolean, wholeWord: boolean, selections: [number, number, number, number][]) {
  const model = modelOf(text);
  return selections.map((numbers) => {
    const selection = new Selection(...numbers);
    let marks: number[][] = [];
    const parts: Record<string, unknown> = {
      'editor.contrib.multiCursorController': { getSession: () => null },
      'editor.contrib.findController': { getState: () => ({ matchCase, wholeWord, isRevealed: false, searchString: '' }) },
    };
    const editor = { hasModel: () => true, hasTextFocus: () => true, getModel: () => model, getSelection: () => selection, getSelections: () => [selection], getOption: (id: number) => (id === 151 ? SEPARATORS : id === 127 ? 'findOptions' : 'singleFile'), getConfiguredWordAtPosition: () => null, getContribution: (id: string) => parts[id] ?? null };
    const highlighter = Object.assign(Object.create(SelectionHighlighter.prototype), {
      editor, _languageFeaturesService: { documentHighlightProvider: { has: () => true } },
      _decorations: { clear() { marks = []; }, set(decorations: { range: PlainRange }[]) { marks = decorations.map((decoration) => numbersOf(decoration.range)); } },
    });
    highlighter._setState(SelectionHighlighter._createState(null, true, false, 200, editor));
    return marks;
  });
}

export const CODE = 'import { first, second as other } from "./some-module";\n\n/** What it does. */\nexport function call(value: string[]) {\n\tif (value.length > 0 && other(value[0])) {\n\t\treturn `a ${first(\'b c\')} d` + "" + \'x\';\n\t}\n  // (a comment)  with -> signs\n\treturn { a: [1, 2], b: "c)" };\n}\n';
export const SIGNS = 'e\u0301te\u0301 a\u200db \u{1F468}\u200d\u{1F469}\u200d\u{1F467} x\n\t\u{1F1E6}\u{1F1F9}\u{1F1E9}\u{1F1EA}\u{1F1EB} flags\n\ud55c\uad6d\uc5b4 \u1112\u1161\u11ab\u1100\u1161 \u65e5\u672c\u8a9e word\n  \u2764\ufe0f \u{1F44D}\u{1F3FD} \u0e01\u0e33 \u0915\u094d\u0937\u093f end\n\u0600a \u200b \u0301x alone\n\n\t\t\n  a\tb\tc';
const moved = Array.from({ length: 140 }, (_, index) => {
  const next = counter(index + 700);
  const kind = index % 3;
  const text = [code(index + 700, 12).join('\n'), CODE, SIGNS][kind];
  const lines = text.split('\n');
  const place = (): [number, number] => {
    const line = 1 + next(lines.length);
    return [line, 1 + next(lines[line - 1].length + 1)];
  };
  let count = 1;
  const steps = Array.from({ length: 40 }, (): Step => {
    const which = next(20);
    if (which < 11) return ['key', (['left', 'right', 'up', 'down', 'up', 'down', 'pageUp', 'pageDown', 'home', 'end', 'wordLeft', 'wordRight', 'wordLeft', 'wordRight', 'left', 'right', 'top', 'bottom', 'lineStart', 'lineEnd'] as const)[next(20)], next(3) === 0];
    if (which < 17) {
      const goesOn = next(2) === 0;
      if (!goesOn) count = [1, 1, 2, 2, 3, 4][next(6)];
      return ['press', 1 + next(24), 1 + next(30), count, next(8) === 0, goesOn];
    }
    if (which === 17) return [(['all', 'nextLine', 'letGo', 'letGo'] as const)[next(4)]];
    if (which === 18) return ['select', ...place(), ...place()];
    return next(2) === 0 ? ['bracket'] : ['hide', next(3) === 0 ? [] : [[2, 4], ...(next(2) ? [[6, 8]] : [])] as [number, number][]];
  });
  return [text, kind === 1 ? 'typescript' : 'plaintext', index < 90 ? [null, 20, 34][Math.floor(index / 3) % 3] : [8, 10, 12][index % 3], index % 4 === 1 || index >= 90 ? [1, 5, 7] : [], steps] as const;
});

// Every place of a text, pressed twice.
const pressed = [CODE, 'a ("b" \'c\' `d`) \'\' "e\nf" [g] {h} <i> ((j)) "\u05d0" )x( "k\\"l"'].map((text) => [text, 'typescript', null, [], text.split('\n').flatMap((line, index): Step[] => Array.from(`${line} `, (_character, offset) => [['press', index + 1, offset + 1, 1, false, false], ['press', index + 1, offset + 1, 2, false, false], ['select', index + 1, offset + 1, index + 1, offset + 1], ['bracket']] as Step[]).flat())] as const);
// The quote that ends a text stands alone on its line, so the selection goes from its end to its start.
pressed.push(['x = `b\n` + 1', 'typescript', null, [], [[1, 5], [1, 6], [2, 1], [2, 2], [2, 3]].flatMap(([row, column]): Step[] => [['press', row, column, 1, false, false], ['press', row, column, 2, false, false], ['key', 'right', true]])]);

const copies = [
  ...(['vs', 'vs-dark'] as const).map((theme) => [CODE, 'typescript', theme, 'ui-monospace, SFMono-Regular, "Courier New", monospace', [[1, 1, 11, 1], [4, 1, 4, 1], [5, 3, 6, 12], [6, 25, 6, 20], [2, 1, 2, 1], [8, 1, 9, 1]]] as const),
  ['a\tb  c   d\r\n\t\t& <x>\u0085\r\n\t \u65e5\tz \u2028', 'markdown', 'vs-dark', 'Some Font', [[1, 1, 3, 9], [1, 3, 2, 4], [2, 2, 2, 5], [3, 4, 1, 2]]] as const,
  ['**a** *b*\nc\r', 'markdown', 'vs', 'Plain', [[1, 1, 2, 2], [2, 1, 2, 1]]] as const,
  ['a\u0000b \u0000', 'markdown', 'vs', 'Plain', [[1, 1, 1, 6]]] as const,
  ['a\rb', 'plaintext', 'vs', 'a/b', [[1, 1, 2, 2]]] as const, ['# a', 'markdown', 'vs', 'a/b', [[1, 1, 1, 4]]] as const,
].map(([text, language, theme, family, selections]) => [text, language, theme, family, selections as [number, number, number, number][]] as const);

const lineNumbers = (text: string) => text.split('\n').map((_line, index) => index + 1);
const LONG = Array.from({ length: 420 }, (_, index) => ['value', '-1.5', 'some-name', '\u65e5\u672c', '\u{1F468}x', '$a', '==', '3.x'][index % 8] + (index % 5 === 0 ? '' : ' ')).join('');
const words = [
  ...['json', ...grammarLanguages()].map((language) => [[...samplesFor(language, null)[0], 'a-b $c @d #e 1.5 x_y z! 10px \u00fcn'].slice(0, 14).join('\n'), language] as const),
  [CODE, 'typescript'] as const, [SIGNS, 'plaintext'] as const, ['a -1.5.2 b_c d-e $f #g @h 1e5\n\n  \n.5 -.5 --5 5. x', 'plaintext'] as const,
  ['<p class="a-b">text-more</p><script>const a-b = $c;</script><style>.a-b { --c: d; }</style>', 'html'] as const,
  [`${LONG}\n<script>${LONG}</script>`, 'html'] as const, [LONG, 'plaintext'] as const,
  [`${'word'.repeat(300)} ${'word'.repeat(100)}`, 'plaintext'] as const,
].map(([text, language]) => [text, language, lineNumbers(text)] as const);
const REPEATED = 'word Word WORD words sword word_\nword.word (word) \u00e4\u00c4 stra\u00dfe STRASSE\n  aaaa aa a\ta  \nI\u0131\u0130i kK\u212a sS\u017f \u{1F468}\u{1F469}\u{1F468}';
const selected: [number, number, number, number][] = [
  [1, 1, 1, 5], [1, 5, 1, 1], [1, 6, 1, 10], [1, 2, 1, 4], [1, 1, 2, 5], [1, 1, 1, 1], [2, 1, 2, 5], [2, 5, 2, 6], [2, 18, 2, 19], [2, 21, 2, 27], [3, 3, 3, 4], [3, 3, 3, 5], [3, 4, 3, 6], [3, 1, 3, 3], [3, 11, 3, 12], [3, 1, 3, 4], [4, 1, 4, 2], [4, 4, 4, 5], [4, 6, 4, 7], [4, 10, 4, 11], [4, 14, 4, 16],
];
const same = [[false, false], [true, false], [false, true], [true, true]].map(([matchCase, wholeWord]) => [REPEATED, matchCase, wholeWord, selected] as const);
const everyPlace = (text: string) => text.split('\n').flatMap((line, index) => Array.from({ length: line.length + 1 }, (_, offset) => [index + 1, offset + 1, index + 1, offset + 1] as [number, number, number, number]));
const NESTED = 'f({ a: [1, (2)] })(x)\n  } "(" {\n[(\n)';
const NESTED_PLACES = everyPlace(NESTED);
/** Cursors in any order beside texts that are selected, and as many as get a box and one more. */
const groups: Numbers[][] = [[...NESTED_PLACES].reverse(), [[2, 4, 2, 4], [1, 1, 1, 3], [1, 9, 1, 9], [3, 2, 3, 1], [1, 5, 1, 5]], ...[100, 101].map((count) => Array.from({ length: count }, (_, index) => everyPlace(CODE)[index]))];
const speeds = [true, false].flatMap((isUpright) => [[18, 540], [18, 60], [14, 900]].flatMap(([unit, view]) => [0, 10, 1.5 * unit, 1.5 * unit + 1, 3 * unit, 3 * unit + 1, 400].map((distance) => [isUpright, unit, view, distance] as const)));
const REPEATS = Array.from({ length: 700 }, () => 'ab ab').join('\n');

// Words from right to left between quotes, which a second press leaves alone.
pressed.push(['x = "\u05d0\u05d1"', 'typescript', null, [], [5, 6, 7, 8, 9].flatMap((column): Step[] => [['press', 1, column, 1, false, false], ['press', 1, column, 2, false, false]])]);

// Signs of two units, and characters that nothing is drawn for beside those that hold on to the next one.
pressed.push(['\u{1F680}\u{1F680} \u{1F1E9}\u0007\u0600\u0007x\u0600\u{1F680}', 'plaintext', null, [], (['right', 'left'] as const).flatMap((key) => Array.from({ length: 12 }, (): Step => ['key', key, false]))]);
// They are as wide as two columns on the way up and down.
pressed.push(['\u{1F680}\u{1F680} \u{1F6F0}abc\nabcdefghijkl\n\u{1F680}abcdefgh', 'plaintext', null, [], Array.from({ length: 9 }, (_, index): Step[] => [['press', 1 + (index % 2) * 2, index + 1, 1, false, false], ['key', index % 2 === 0 ? 'down' : 'up', false], ['key', 'down', false], ['key', 'up', false]]).flat()]);

export default {
  'words': { call: readWords, inputs: words },
  'words-beyond': { call: readWordsBeyond, inputs: ['', 'one', 'one two\nthree one', 'one\n', 'a \u{1F468}b one\n  one'].map((text) => [text, [1, 2, 3, 9].flatMap((line) => Array.from({ length: 14 }, (_, index) => [line, index + 1] as [number, number]))] as const) },
  'framed-brackets': { call: frameBrackets, inputs: [CODE, NESTED].map((text) => [text, 'typescript', [...everyPlace(text), [1, 1, 1, 4], [1, 3, 1, 2]]] as [string, string, [number, number, number, number][]]) },
  'framed-for-several': { call: frameForSeveral, inputs: [[NESTED, 'typescript', groups.slice(0, 2)], [CODE, 'typescript', groups.slice(2)]] as [string, string, Numbers[][]][] },
  'drag-speeds': { call: dragSpeed, inputs: speeds },
  'same-texts': { call: markSame, inputs: [...same, [REPEATS, false, false, [[1, 1, 1, 3], [600, 4, 600, 6]]] as const, [`${'x'.repeat(201)} ${'x'.repeat(201)}`, false, false, [[1, 1, 1, 201], [1, 1, 1, 202]]] as const] },
  'moved-cursor': { call: moveCursor, inputs: [...moved, ...pressed] },
  'copied': { call: copySelection, inputs: copies },
  'copied-on-a-mac': { call: copySelection, inputs: copies.slice(0, 1), platform: 'darwin' as const },
};
