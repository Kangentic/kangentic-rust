// How the cursor of monaco-editor goes through a text, by keys and by the mouse, and what a copy takes.
import './monaco-languages';
import { FONT, authors, code, modelOf, rowsOf } from './layout';
import { counter } from './samples';
import { bracketTreeOf, open } from './tokens';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { ViewModel } from '../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/viewModelImpl.js';
// @ts-expect-error the same
import { CursorsController } from '../../../node_modules/monaco-editor/esm/vs/editor/common/cursor/cursor.js';
// @ts-expect-error the same
import { CursorConfiguration, CursorState } from '../../../node_modules/monaco-editor/esm/vs/editor/common/cursorCommon.js';
// @ts-expect-error the same
import { CoreNavigationCommands } from '../../../node_modules/monaco-editor/esm/vs/editor/browser/coreCommands.js';
// @ts-expect-error the same
import { ViewController } from '../../../node_modules/monaco-editor/esm/vs/editor/browser/view/viewController.js';
// @ts-expect-error the same
import { CursorWordEndRight, CursorWordEndRightSelect, CursorWordLeft, CursorWordLeftSelect } from '../../../node_modules/monaco-editor/esm/vs/editor/contrib/wordOperations/browser/wordOperations.js';
// @ts-expect-error the same
import { ExpandLineSelectionAction } from '../../../node_modules/monaco-editor/esm/vs/editor/contrib/lineSelection/browser/lineSelection.js';
// @ts-expect-error the same
import { BracketMatchingController } from '../../../node_modules/monaco-editor/esm/vs/editor/contrib/bracketMatching/browser/bracketMatching.js';
// @ts-expect-error the same
import { EditorOptions } from '../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';

const { Range, Selection } = monaco;
const PAGE_SIZE = 5;
const SEPARATORS = EditorOptions.wordSeparators.defaultValue as string;

interface Place { lineNumber: number; column: number }
interface PlainSelection { selectionStartLineNumber: number; selectionStartColumn: number; positionLineNumber: number; positionColumn: number }
const placesOf = (selection: PlainSelection) => [selection.selectionStartLineNumber, selection.selectionStartColumn, selection.positionLineNumber, selection.positionColumn];

/** A view of a text with a cursor in it, and nothing that draws. */
function viewOf(model: ReturnType<typeof modelOf>, column: number | null, language: string) {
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

type Key = 'left' | 'right' | 'up' | 'down' | 'pageUp' | 'pageDown' | 'home' | 'end' | 'lineStart' | 'lineEnd' | 'top' | 'bottom' | 'wordLeft' | 'wordRight';
const KEYS: Partial<Record<Key, string>> = { left: 'CursorLeft', right: 'CursorRight', up: 'CursorUp', down: 'CursorDown', pageUp: 'CursorPageUp', pageDown: 'CursorPageDown', home: 'CursorHome', end: 'CursorEnd', lineStart: 'CursorLineStart', lineEnd: 'CursorLineEnd', top: 'CursorTop', bottom: 'CursorBottom' };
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

const CODE = 'import { first, second as other } from "./some-module";\n\n/** What it does. */\nexport function call(value: string[]) {\n\tif (value.length > 0 && other(value[0])) {\n\t\treturn `a ${first(\'b c\')} d` + "" + \'x\';\n\t}\n  // (a comment)  with -> signs\n\treturn { a: [1, 2], b: "c)" };\n}\n';
const SIGNS = 'e\u0301te\u0301 a\u200db \u{1F468}\u200d\u{1F469}\u200d\u{1F467} x\n\t\u{1F1E6}\u{1F1F9}\u{1F1E9}\u{1F1EA}\u{1F1EB} flags\n\ud55c\uad6d\uc5b4 \u1112\u1161\u11ab\u1100\u1161 \u65e5\u672c\u8a9e word\n  \u2764\ufe0f \u{1F44D}\u{1F3FD} \u0e01\u0e33 \u0915\u094d\u0937\u093f end\n\u0600a \u200b \u0301x alone\n\n\t\t\n  a\tb\tc';
const moved = Array.from({ length: 90 }, (_, index) => {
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
  return [text, kind === 1 ? 'typescript' : 'plaintext', [null, 20, 34][Math.floor(index / 3) % 3], index % 4 === 1 ? [1, 5, 7] : [], steps] as const;
});

// Every place of a text, pressed twice.
const pressed = [CODE, 'a ("b" \'c\' `d`) \'\' "e\nf" [g] {h} <i> ((j)) "\u05d0" )x( "k\\"l"'].map((text) => [text, 'typescript', null, [], text.split('\n').flatMap((line, index): Step[] => Array.from(`${line} `, (_character, offset) => [['press', index + 1, offset + 1, 1, false, false], ['press', index + 1, offset + 1, 2, false, false], ['select', index + 1, offset + 1, index + 1, offset + 1], ['bracket']] as Step[]).flat())] as const);

const copies = [
  ...(['vs', 'vs-dark'] as const).map((theme) => [CODE, 'typescript', theme, 'ui-monospace, SFMono-Regular, "Courier New", monospace', [[1, 1, 11, 1], [4, 1, 4, 1], [5, 3, 6, 12], [6, 25, 6, 20], [2, 1, 2, 1], [8, 1, 9, 1]]] as const),
  ['a\tb  c   d\r\n\t\t& <x>\u0085\r\n\t \u65e5\tz \u2028', 'markdown', 'vs-dark', 'Some Font', [[1, 1, 3, 9], [1, 3, 2, 4], [2, 2, 2, 5], [3, 4, 1, 2]]] as const,
  ['**a** *b*\nc\r', 'markdown', 'vs', 'Plain', [[1, 1, 2, 2], [2, 1, 2, 1]]] as const,
  ['a\rb', 'plaintext', 'vs', 'a/b', [[1, 1, 2, 2]]] as const, ['# a', 'markdown', 'vs', 'a/b', [[1, 1, 1, 4]]] as const,
].map(([text, language, theme, family, selections]) => [text, language, theme, family, selections as [number, number, number, number][]] as const);

export default {
  'moved-cursor': { call: moveCursor, inputs: [...moved, ...pressed] },
  'copied': { call: copySelection, inputs: copies },
};
