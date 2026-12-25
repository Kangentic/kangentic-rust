// How monaco-editor finds a text: what its find controller, its state and its marks are after each step.
import './monaco-languages';
import { modelOf } from './layout';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { EditorOptions } from '../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';
// @ts-expect-error the same
import * as find from '../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findController.js';
// @ts-expect-error the same
import { FindWidget } from '../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findWidget.js';
// @ts-expect-error the same
import { MultiCursorSelectionController, SelectionHighlighter } from '../../../node_modules/monaco-editor/esm/vs/editor/contrib/multicursor/browser/multicursor.js';

const { Range, Selection } = monaco;
const SEPARATORS = EditorOptions.wordSeparators.defaultValue as string;
const OWNER = 7;

interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }
interface PlainSelection { selectionStartLineNumber: number; selectionStartColumn: number; positionLineNumber: number; positionColumn: number }
interface Mark { range: PlainRange; options: { description: string } }
const numbersOf = (range: PlainRange) => [range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn];
const placesOf = (selection: PlainSelection) => [selection.selectionStartLineNumber, selection.selectionStartColumn, selection.positionLineNumber, selection.positionColumn];

const inOrder = (one: number[], other: number[]) => one.map((number, index) => number - other[index]).find((difference) => difference !== 0) ?? 0;

type Step =
  | ['find' | 'findSelected' | 'next' | 'previous' | 'nextSelection' | 'previousSelection' | 'close' | 'case' | 'words' | 'pattern' | 'scope' | 'pressScope' | 'focus']
  /** Typed into the field. */
  | ['type', string]
  | ['select', number, number, number, number]
  /** The reader moves the cursor. */
  | ['move', number, number]
  | ['swap', string];

/** One model for each text. Monaco warns of too many, and lets go of one only where it has a worker. */
const models = new Map<string, ReturnType<typeof modelOf>>();
function kept(text: string) {
  const model = models.get(text) ?? modelOf(text);
  models.set(text, model);
  return model;
}

/** Does the steps, and reads what is looked for, what was found and how it is marked after each. */
async function findIn(text: string, height: number, steps: Step[]) {
  let model = kept(text);
  const clean = () => model.deltaDecorations(model.getAllDecorations(OWNER).map(({ id }: { id: string }) => id), [], OWNER);
  let selection = new Selection(1, 1, 1, 1);
  let revealed: number[] | null = null;
  // Whether the cursor is in the text, and not in the field.
  let inText = true;
  const moved: ((event: { reason: number }) => void)[] = [];
  const swapped: (() => void)[] = [];
  const listen = <T>(list: T[]) => (run: T) => {
    list.push(run);
    return { dispose: () => void list.splice(list.indexOf(run), 1) };
  };
  const editor = {
    hasModel: () => true, getModel: () => model, getSelection: () => selection, getSelections: () => [selection], getPosition: () => selection.getPosition(),
    getOption: (id: number) => (id === 151 ? SEPARATORS : id === 50 ? EditorOptions.find.defaultValue : id === 127 ? EditorOptions.selectedTextMatchMode.defaultValue : undefined),
    hasTextFocus: () => inText,
    getConfiguredWordAtPosition: (position: unknown) => model.getWordAtPosition(position),
    changeDecorations: (run: unknown) => model.changeDecorations(run, OWNER),
    removeDecorations: (ids: string[]) => model.deltaDecorations(ids, [], OWNER),
    setSelection: (range: PlainRange) => { selection = new Selection(range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn); },
    revealRangeInCenterIfOutsideViewport: (range: PlainRange) => { revealed = numbersOf(range); },
    getLayoutInfo: () => ({ height }), focus() {}, pushUndoStop() {},
    onDidChangeCursorPosition: listen(moved), onDidChangeModelContent: () => ({ dispose() {} }), onDidChangeModel: listen(swapped),
    getContribution: (id: string) => (id === MultiCursorSelectionController.ID ? { getSession: () => null } : controller),
  };
  const keys = { createKey: (_name: string, usual: unknown) => ({ value: usual, set(value: unknown) { this.value = value; }, reset() { this.value = usual; }, get() { return this.value; } }) };
  const stored = new Map<string, boolean>();
  const storage = { getBoolean: (key: string, _scope: number, usual: boolean) => stored.get(key) ?? usual, store: (key: string, value: boolean) => void stored.set(key, value) };
  const controller = new find.CommonFindController(editor, keys, storage, null, null, null);
  const state = controller.getState();
  // What the widget has: the button for the selection, and what it does when the field gets the focus.
  const toggle = { checked: false };
  state.onFindReplaceStateChange((event: { searchScope: boolean; isRevealed: boolean }) => {
    if (event.isRevealed && state.isRevealed) toggle.checked = false;
    if (event.searchScope) toggle.checked = state.searchScope !== null;
  });
  const lines = (range: Selection) => (range.endColumn === 1 && range.endLineNumber > range.startLineNumber ? range.setEndPosition(range.endLineNumber - 1, model.getLineMaxColumn(range.endLineNumber - 1)) : range);
  const act: Record<string, () => unknown> = {
    find: () => find.StartFindAction.run(null, editor), findSelected: () => new find.StartFindWithSelectionAction().run(null, editor),
    next: () => find.NextMatchFindAction.run(null, editor), previous: () => find.PreviousMatchFindAction.run(null, editor),
    nextSelection: () => new find.NextSelectionMatchFindAction().run(null, editor), previousSelection: () => new find.PreviousSelectionMatchFindAction().run(null, editor),
    close: () => controller.closeFindWidget(), case: () => controller.toggleCaseSensitive(), words: () => controller.toggleWholeWords(), pattern: () => controller.toggleRegex(), scope: () => controller.toggleSearchScope(),
    focus: () => FindWidget.prototype._updateSearchScope.call({ _codeEditor: editor, _toggleSelectionFind: toggle, _state: state }),
    pressScope: () => {
      toggle.checked = !toggle.checked;
      if (!toggle.checked) return state.change({ searchScope: null }, true);
      return selection.isEmpty() || lines(selection).isEmpty() ? null : state.change({ searchScope: [lines(selection)] }, true);
    },
  };
  /** The other places of the selected text, as they are marked now. */
  const sameTexts = () => {
    let same: number[][] = [];
    const set = (marks: { range: PlainRange }[]) => { same = marks.map(({ range }) => numbersOf(range)); };
    const highlighter = { editor, _languageFeaturesService: { documentHighlightProvider: { has: () => false } }, _decorations: { clear: () => set([]), set }, state: null };
    SelectionHighlighter.prototype._setState.call(highlighter, SelectionHighlighter._createState(null, true, false, EditorOptions.selectionHighlightMaxLength.defaultValue, editor));
    return [same.length, ...same.slice(0, 20)];
  };
  controller.highlightFindOptions = () => {};
  const answers = [];
  for (const step of steps) {
    revealed = null;
    if (step[0] === 'type') state.change({ searchString: step[1] }, true);
    else if (step[0] === 'select') {
      const [start, end] = [[step[1], step[2]], [step[3], step[4]]].map(([lineNumber, column]) => model.validatePosition({ lineNumber, column }));
      selection = new Selection(start.lineNumber, start.column, end.lineNumber, end.column);
    }
    else if (step[0] === 'move') {
      const { lineNumber, column } = model.validatePosition({ lineNumber: step[1], column: step[2] });
      selection = new Selection(lineNumber, column, lineNumber, column);
      for (const run of [...moved]) run({ reason: 3 });
    } else if (step[0] === 'swap') {
      clean();
      model = kept(step[1]);
      selection = new Selection(1, 1, 1, 1);
      for (const run of [...swapped]) run();
    } else await act[step[0]]();
    if (['find', 'type', 'focus', 'pressScope'].includes(step[0])) inText = false;
    else if (['close', 'move', 'swap'].includes(step[0])) inText = true;
    // Starting waits for nothing, but goes on in a later turn.
    for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    const marks: Mark[] = model.getAllDecorations(OWNER).filter(({ options }: Mark) => options.description.includes('find'));
    const named = (names: string[]) => marks.filter(({ options }) => names.includes(options.description)).map(({ range, options }) => [...numbersOf(range), names.indexOf(options.description)]).sort(inOrder);
    const all = named(['find-match', 'current-find-match', 'find-match-no-overview']);
    answers.push({
      text: state.searchString, open: state.isRevealed, flags: [state.matchCase, state.wholeWord, state.isRegex], scope: state.searchScope && numbersOf(state.searchScope[0]), pressed: toggle.checked,
      place: [state.matchesPosition, state.matchesCount], current: state.currentMatch && numbersOf(state.currentMatch), selection: placesOf(selection), revealed,
      inText, same: sameTexts(),
      // Of many, only the ones that are not marked like the rest.
      marks: all.length > 60 ? all.filter((mark) => mark[4] !== 2).slice(0, 60) : all, others: named(['find-range-highlight', 'find-scope', 'find-match-only-overview']),
    });
  }
  controller.dispose();
  clean();
  return answers;
}

const CODE = 'const value = one(Value);\n\n  if (value.size > 1) {\n    return value_of(value) + "value";\n  }\n// VALUE, values and value.\nconst \u00e4\u00c4 = "\u{1F600}\u{1F601} stra\u00dfe STRASSE K\u212a";\n\n';
const RETURNS = 'one two\r\ntwo one\r\n\r\none two\r\n  two\r\none';
const TEXTS = [CODE, RETURNS, 'aaaa aa\naaa\n', ''];
const TYPED = ['value', 'one', 'a', 'aa', '\n', 'two\n', '(', 'STRA\u00dfE', 'k', '\u{1F600}', '  ', 'x', ''];
const PATTERNS = ['^', '$', 'v.l', '^\\s*', 'a*', 'o|t', '\\n', 'two\\n', '\\bv', '(', '[a-z]+', '\\W', '.', '^$', 'e$', '\u00e4+'];
const random = Array.from({ length: 160 }, (_, index) => {
  const next = counter(index + 4100);
  const text = TEXTS[index % 8 === 7 ? 3 : index % 3];
  const lines = text.split(/\r?\n/);
  const place = (): [number, number] => {
    const line = 1 + next(lines.length);
    return [line, 1 + next(lines[line - 1].length + 1)];
  };
  let isPattern = false;
  const steps = Array.from({ length: 24 }, (_step, at): Step => {
    const which = at === 0 ? 0 : next(40);
    if (which < 3) return ['find'];
    if (which < 10) return ['next'];
    if (which < 15) return ['previous'];
    if (which < 21) return ['type', isPattern ? PATTERNS[next(PATTERNS.length)] : TYPED[next(TYPED.length)]];
    if (which < 24) return ['select', ...place(), ...place()];
    if (which < 26) return ['move', ...place()];
    if (which < 28) {
      isPattern = !isPattern;
      return ['pattern'];
    }
    return [(['case', 'words', 'scope', 'scope', 'pressScope', 'focus', 'focus', 'close', 'nextSelection', 'previousSelection', 'findSelected', 'scope'] as const)[which - 28]];
  });
  return [text, 400, steps] as const;
});
const LINES = ['a line', 'x', 'word and word', '', 'last word'];
const manyLines = (count: number) => Array.from({ length: count }, (_, index) => LINES[index % LINES.length]).join('\n');
const swaps: Step[] = [['select', 1, 7, 1, 12], ['find'], ['next'], ['words'], ['swap', RETURNS], ['type', 'one'], ['next'], ['swap', CODE], ['close'], ['swap', RETURNS], ['next'], ['case'], ['next']];
const many: Step[] = [['find'], ['type', 'word'], ['next'], ['next'], ['previous'], ['move', 50, 1], ['next'], ['type', 'wor'], ['next'], ['case'], ['type', 'line'], ['select', 4, 1, 900, 3], ['scope'], ['next'], ['previous'], ['previous']];
// Past 19,999 matches each step is a search of its own.
const past: Step[] = [
  ['find'], ['type', 'a'], ['next'], ['next'], ['previous'], ['previous'], ['previous'], ['words'], ['next'], ['move', 2, 3], ['next'], ['previous'], ['words'], ['pattern'], ['type', 'b*'], ['next'], ['next'], ['previous'], ['previous'],
  ['type', '^'], ['next'], ['next'], ['previous'], ['type', 'a\\n'], ['next'], ['next'], ['previous'], ['previous'], ['previous'], ['select', 2, 1, 6900, 3], ['scope'], ['type', 'a'], ['next'], ['previous'], ['previous'], ['next'], ['next'],
];
/** The same in a selection, before its start and behind its end. */
const pastInScope: Step[] = [['select', 2, 1, 20990, 3], ['scope'], ['type', 'a'], ['next'], ['move', 20995, 1], ['next'], ['move', 1, 1], ['previous'], ['move', 20990, 1], ['next'], ['next'], ['move', 2, 1], ['previous']];

export default {
  'finds': {
    call: findIn,
    inputs: [...random, [CODE, 400, swaps] as const, [manyLines(3000), 400, many] as const, [manyLines(1400), 900, many.slice(0, 9)] as const, [Array.from({ length: 21000 }, (_, index) => (index % 3 === 0 ? 'ab a' : 'a')).join('\n'), 400, past] as const, [Array.from({ length: 21000 }, (_, index) => (index % 3 === 0 ? 'ab a' : 'a')).join('\n'), 400, [['find'], ...pastInScope]] as const],
  },
};
