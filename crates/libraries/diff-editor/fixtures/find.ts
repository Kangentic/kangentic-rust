// How monaco-editor finds a text: what its find controller, its state and its marks are after each step.
import './monaco-languages';
import { viewOf } from './cursor';
import { modelOf } from './layout';
import { onPage } from './markup';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { EditorOptions } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';
// @ts-expect-error the same
import * as find from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findController.js';
// @ts-expect-error the same
import { FindDecorations } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findDecorations.js';
// @ts-expect-error the same
import { FindWidget } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findWidget.js';
// @ts-expect-error the same
import { AddSelectionToNextFindMatchAction, MultiCursorSelectionController, SelectHighlightsAction, SelectionHighlighter } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/multicursor/browser/multicursor.js';

// @ts-expect-error the same
import { setARIAContainer } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/aria/aria.js';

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
  | ['find' | 'findSelected' | 'next' | 'previous' | 'nextSelection' | 'previousSelection' | 'close' | 'case' | 'words' | 'pattern' | 'scope' | 'pressScope' | 'focus' | 'addNext' | 'selectSame' | 'selectMatches']
  | ['selects', [number, number, number, number][]]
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
async function findIn(text: string, height: number, steps: Step[], several = false) {
  let model = kept(text);
  const clean = () => model.deltaDecorations(model.getAllDecorations(OWNER).map(({ id }: { id: string }) => id), [], OWNER);
  let selection = new Selection(1, 1, 1, 1);
  // With several cursors monaco's own say which of them become one.
  const { view } = several ? viewOf(model, null, 'typescript') : { view: null };
  const selectionsNow = () => (several ? view.getSelections() : [selection]);
  const reselected: (() => void)[] = [];
  const blurred: (() => void)[] = [];
  const select = (wanted: Selection[]) => {
    const before = selectionsNow().map(placesOf).join(';');
    if (several) view.setSelections('api', wanted);
    selection = several ? view.getSelection() : wanted[0];
    if (selectionsNow().map(placesOf).join(';') !== before) for (const run of [...reselected]) run();
  };
  let lit = 0;
  let told: string | null = null;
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
    hasModel: () => true, getModel: () => model, getSelection: () => selection, getSelections: selectionsNow, getPosition: () => selection.getPosition(),
    getOption: (id: number) => (id === 151 ? SEPARATORS : id === 50 ? EditorOptions.find.defaultValue : id === 127 ? EditorOptions.selectedTextMatchMode.defaultValue : undefined),
    hasTextFocus: () => inText,
    getConfiguredWordAtPosition: (position: unknown) => model.getWordAtPosition(position),
    changeDecorations: (run: unknown) => model.changeDecorations(run, OWNER),
    removeDecorations: (ids: string[]) => model.deltaDecorations(ids, [], OWNER),
    setSelection: (range: PlainRange) => select([new Selection(range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn)]),
    setSelections: select, _getViewModel: () => view,
    onDidChangeCursorSelection: listen(reselected), onDidBlurEditorText: listen(blurred), onDidChangeConfiguration: () => ({ dispose() {} }),
    revealRangeInCenterIfOutsideViewport: (range: PlainRange) => { revealed = numbersOf(range); },
    getLayoutInfo: () => ({ height }), focus() {}, pushUndoStop() {},
    onDidChangeCursorPosition: listen(moved), onDidChangeModelContent: () => ({ dispose() {} }), onDidChangeModel: listen(swapped),
    getContribution: (id: string) => (id === MultiCursorSelectionController.ID ? adding : controller),
  };
  const keys = { createKey: (_name: string, usual: unknown) => ({ value: usual, set(value: unknown) { this.value = value; }, reset() { this.value = usual; }, get() { return this.value; } }) };
  const stored = new Map<string, boolean>();
  const storage = { getBoolean: (key: string, _scope: number, usual: boolean) => stored.get(key) ?? usual, store: (key: string, value: boolean) => void stored.set(key, value) };
  const controller = new find.CommonFindController(editor, keys, storage, null, null, null);
  const state = controller.getState();
  const adding = several ? new MultiCursorSelectionController(editor) : { getSession: () => null };
  /** Runs a key for several cursors, and reads what a screen reader is told. */
  const tellAfter = (Action: new () => { run(accessor: null, editor: unknown): void }) => () => onPage({ width: 1000, height: 800 }, (page) => {
    setARIAContainer(page.body);
    new Action().run(null, editor);
    told = [...page.body.html.matchAll(/aria-live="polite"[^>]*>([^<]*)</g)].map((match) => match[1]).join('') || null;
  });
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
    addNext: tellAfter(AddSelectionToNextFindMatchAction), selectSame: tellAfter(SelectHighlightsAction), selectMatches: () => controller.selectAllMatches(),
    pressScope: () => {
      toggle.checked = !toggle.checked;
      if (!toggle.checked) return state.change({ searchScope: null }, true);
      if (several) {
        const scopes = selectionsNow().map(lines).filter((range: Selection) => !range.isEmpty());
        return scopes.length ? state.change({ searchScope: scopes }, true) : null;
      }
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
  controller.highlightFindOptions = () => { lit += 1; };
  const answers = [];
  for (const step of steps) {
    revealed = null;
    told = null;
    lit = 0;
    if (step[0] === 'type') state.change({ searchString: step[1] }, true);
    else if (step[0] === 'select') {
      const [start, end] = [[step[1], step[2]], [step[3], step[4]]].map(([lineNumber, column]) => model.validatePosition({ lineNumber, column }));
      select([new Selection(start.lineNumber, start.column, end.lineNumber, end.column)]);
    }
    else if (step[0] === 'selects') select(step[1].map((numbers) => new Selection(...numbers)));
    else if (step[0] === 'move') {
      const { lineNumber, column } = model.validatePosition({ lineNumber: step[1], column: step[2] });
      select([new Selection(lineNumber, column, lineNumber, column)]);
      for (const run of [...moved]) run({ reason: 3 });
    } else if (step[0] === 'swap') {
      clean();
      model = kept(step[1]);
      selection = new Selection(1, 1, 1, 1);
      for (const run of [...swapped]) run();
    } else await act[step[0]]();
    if (['find', 'type', 'focus', 'pressScope'].includes(step[0])) {
      if (inText) for (const run of [...blurred]) run();
      inText = false;
    } else if (['close', 'move', 'swap', 'selectMatches'].includes(step[0])) inText = true;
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
      ...(several ? { scopes: (state.searchScope ?? []).map(numbersOf), selections: selectionsNow().map(placesOf), own: [state.actualMatchCase, state.actualWholeWord, state.actualIsRegex], lit: lit > 0, told } : {}),
    });
  }
  controller.dispose();
  if (several) adding.dispose();
  clean();
  return answers;
}

/** What the widget says of a search, and what a screen reader is told of it. */
function count(text: string, searchString: string, matchesPosition: number, matchesCount: number, current: [number, number, number, number] | null) {
  return onPage({ width: 1000, height: 800 }, (page) => {
    setARIAContainer(page.body);
    const shown = document.createElement('div');
    const state = { searchString, matchesPosition, matchesCount, currentMatch: current && new Range(...current) };
    const widget = { _matchesCount: shown, _state: state, _codeEditor: { getModel: () => kept(text) }, _getAriaLabel: FindWidget.prototype._getAriaLabel };
    FindWidget.prototype._updateMatchesCount.call(widget);
    return { shown: shown.textContent, title: shown.title, told: [...page.body.html.matchAll(/role="alert"[^>]*>([^<]*)</g)].map((match) => match[1]).join('') };
  });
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
/** One of more than one line, with none before the cursor, and none at all. */
const pastOverLines: Step[] = [['find'], ['pattern'], ['type', 'a\\n'], ['move', 1, 1], ['previous'], ['type', 'q\\n'], ['previous'], ['next']];
/** The same in a selection, before its start and behind its end. */
const pastInScope: Step[] = [['select', 2, 1, 20990, 3], ['scope'], ['type', 'a'], ['next'], ['move', 20995, 1], ['next'], ['move', 1, 1], ['previous'], ['move', 20990, 1], ['next'], ['next'], ['move', 2, 1], ['previous']];

/** The same in two selections. */
const pastInScopes: Step[] = [
  ['find'], ['type', 'a'], ['selects', [[2, 1, 12000, 3], [12100, 1, 20990, 2]]], ['scope'], ['next'], ['next'], ['previous'], ['previous'], ['previous'],
  ['move', 12050, 1], ['next'], ['move', 12050, 1], ['previous'], ['move', 15000, 1], ['next'], ['move', 15000, 1], ['previous'], ['move', 20995, 1], ['next'], ['move', 1, 1], ['previous'],
];

const withSeveral = Array.from({ length: 120 }, (_, index) => {
  const next = counter(index + 7300);
  const text = TEXTS[index % 3];
  const lines = text.split(/\r?\n/);
  const place = (): [number, number] => {
    const line = 1 + next(lines.length);
    return [line, 1 + next(lines[line - 1].length + 1)];
  };
  // Half of them select a word, or more keys would find nothing to add.
  const selection = (): [number, number, number, number] => {
    const [line, column] = place();
    const words = [...lines[line - 1].matchAll(/\w+/g)];
    if (next(2) === 0 && words.length) {
      const word = words[next(words.length)];
      return [line, word.index + 1, line, word.index + 1 + word[0].length];
    }
    return next(3) === 0 ? [line, column, ...place()] : [line, column, line, column];
  };
  const steps = Array.from({ length: 24 }, (): Step => {
    const which = next(40);
    if (which < 11) return ['addNext'];
    if (which < 15) return ['selectSame'];
    if (which < 18) return ['selectMatches'];
    if (which < 22) return ['select', ...selection()];
    if (which < 26) return ['selects', Array.from({ length: 2 + next(3) }, selection)];
    if (which < 28) return ['type', TYPED[next(TYPED.length)]];
    return [(['find', 'find', 'close', 'close', 'case', 'words', 'pattern', 'scope', 'pressScope', 'focus', 'next', 'nextSelection'] as const)[which - 28]];
  });
  return [text, 400, steps, true] as const;
});

/** Several selections that touch each other, with what stands over their border. */
const touching: Step[] = [['find'], ['selects', [[1, 1, 1, 3], [1, 3, 1, 5], [2, 1, 2, 4]]], ['scope'], ['type', 'aa'], ['next'], ['next'], ['type', 'aaa'], ['next']];
/** One that is widened to whole lines, and another one in the last of them. A text in both is found once. */
const widened: Step[] = [['find'], ['selects', [[6, 12, 7, 31], [7, 33, 7, 34]]], ['scope'], ['type', 'k'], ['next'], ['next']];
/** Two empty matches in one line. A pattern that looks at the ends of lines goes on with the next line after the first. */
const twoInALine: Step[] = [['find'], ['pattern'], ['type', '^|$'], ['move', 1, 1], ...Array.from({ length: 5 }, (): Step => ['next']), ...Array.from({ length: 6 }, (): Step => ['previous'])];

/** Every match in one range of a text. */
function matchesIn(text: string, range: [number, number, number, number], searched: string, isPattern: boolean, inCase: boolean, wholeWords: boolean) {
  const found = kept(text).findMatches(searched, [new Range(...range)], isPattern, inCase, wholeWords ? SEPARATORS : null, false);
  return found.map((match: { range: PlainRange }) => numbersOf(match.range));
}
const inRanges = Array.from({ length: 600 }, (_, index) => {
  const next = counter(index + 9100);
  const text = TEXTS[index % 3];
  const lines = text.split(/\r?\n/);
  const place = (from: number): [number, number] => {
    const line = from + next(Math.min(2, lines.length - from + 1));
    return [line, 1 + next(lines[line - 1].length + 1)];
  };
  const start = place(1 + next(lines.length));
  const [first, last] = [start, place(start[0])].sort(inOrder);
  const isPattern = next(2) === 0;
  // Never one that starts or ends in the middle of a character, because no selection does.
  const range = numbersOf(kept(text).validateRange(new Range(...[...first, ...last] as [number, number, number, number]))) as [number, number, number, number];
  return [text, range, (isPattern ? PATTERNS : TYPED)[next(isPattern ? PATTERNS.length : TYPED.length)], isPattern, next(2) === 0, next(3) === 0] as const;
});

const counts: Parameters<typeof count>[] = [
  ['one two\n  two', '', 0, 0, null], ['one two\n  two', 'three', 0, 0, null], ['one two\n  two', 'three', 0, 0, [1, 5, 1, 8]],
  ['one two\n  two', 'two', 0, 2, null], ['one two\n  two', 'two', 1, 2, [1, 5, 1, 8]], ['one two\n  two', 'two', 2, 2, [2, 3, 2, 6]],
  ['one two\n  two', 'two', 2, 2, [3, 3, 3, 6]], ['a\n', '\n', 1, 1, [1, 2, 2, 1]],
  ['a', 'a', 1, 19998, [1, 1, 1, 2]], ['a', 'a', 0, 19999, null], ['a', 'a', 19999, 19999, [1, 1, 1, 2]],
];

/** How each kind of mark looks. */
function lookOf(name: string) {
  const { className, inlineClassName, isWholeLine, showIfCollapsed, zIndex, overviewRuler } = FindDecorations[name];
  return { class: className, inlineClass: inlineClassName, isWholeLine, showsEmpty: showIfCollapsed, order: zIndex, isInRuler: overviewRuler !== null };
}
const LOOKS = ['_FIND_MATCH_DECORATION', '_CURRENT_FIND_MATCH_DECORATION', '_FIND_MATCH_NO_OVERVIEW_DECORATION', '_RANGE_HIGHLIGHT_DECORATION', '_FIND_SCOPE_DECORATION', '_FIND_MATCH_ONLY_OVERVIEW_DECORATION'].map((name) => [name] as const);

export default {
  'find-looks': { call: lookOf, inputs: LOOKS },
  'matches-in-ranges': { call: matchesIn, inputs: inRanges },
  'told-counts': { call: count, inputs: counts },
  'finds-of-several': { call: findIn, inputs: [...withSeveral, [TEXTS[2], 400, touching, true] as const, [CODE, 400, widened, true] as const, [Array.from({ length: 21000 }, (_, index) => (index % 3 === 0 ? 'ab a' : 'a')).join('\n'), 400, pastInScopes, true] as const] },
  'finds': {
    call: findIn,
    inputs: [...random, [TEXTS[2], 400, twoInALine] as const, [CODE, 400, swaps] as const, [manyLines(3000), 400, many] as const, [manyLines(1400), 900, many.slice(0, 9)] as const, [Array.from({ length: 21000 }, (_, index) => (index % 3 === 0 ? 'ab a' : 'a')).join('\n'), 400, past] as const, [Array.from({ length: 21000 }, (_, index) => (index % 3 === 0 ? 'ab a' : 'a')).join('\n'), 400, [['find'], ...pastInScope]] as const, [Array.from({ length: 21000 }, () => 'a').join('\n'), 400, pastOverLines] as const],
  },
};
