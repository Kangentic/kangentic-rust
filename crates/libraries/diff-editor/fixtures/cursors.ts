// How several cursors of monaco-editor go through a text, by keys and by the mouse, what they copy and what goes back.
import { CODE, KEYS, SEPARATORS, SIGNS, placesOf, viewOf, type Key } from './cursor';
import { code, modelFor } from './layout';
import { counter } from './samples';
import { bracketTreeOf, open } from './tokens';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { CoreNavigationCommands } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/coreCommands.js';
// @ts-expect-error the same
import { ViewController } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/view/viewController.js';
// @ts-expect-error the same
import { CursorWordEndRight, CursorWordEndRightSelect, CursorWordLeft, CursorWordLeftSelect } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/wordOperations/browser/wordOperations.js';
// @ts-expect-error the same
import { WordPartOperations } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/cursor/cursorWordOperations.js';
// @ts-expect-error the same
import { getMapForWordSeparators } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/core/wordCharacterClassifier.js';
// @ts-expect-error the same
import { ExpandLineSelectionAction } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/lineSelection/browser/lineSelection.js';
// @ts-expect-error the same
import { BracketMatchingController } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/bracketMatching/browser/bracketMatching.js';
// @ts-expect-error the same
import { EditorExtensionsRegistry } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/editorExtensions.js';
// @ts-expect-error the same
import { CursorUndoRedoController } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/cursorUndo/browser/cursorUndo.js';

const { Range, Selection } = monaco;
type Numbers = [anchorLine: number, anchorColumn: number, line: number, column: number];
/** `a` for Alt, `s` for Shift, `c` for Ctrl, `m` for the middle button. */
interface Press { row: number; column: number; count: number; numbers: boolean; goesOn: boolean; held: string; across: number; injected?: boolean }
type Stretch = 'Left' | 'Right' | 'Up' | 'Down' | 'PageUp' | 'PageDown';
type Step = { key: Key; selects: boolean } | { select: Numbers[] } | { hide: [number, number][] } | { press: Press } | { stretch: Stretch } | { do: 'all' | 'nextLine' | 'letGo' | 'bracket' | 'lineEnds' | 'one' };

const wordCommands: Partial<Record<Key, new () => { runEditorCommand(accessor: null, editor: unknown): void }>> = { wordLeft: CursorWordLeft, wordRight: CursorWordEndRight };
const selectingWordCommands: typeof wordCommands = { wordLeft: CursorWordLeftSelect, wordRight: CursorWordEndRightSelect };

/** Works the cursors, and reads all of them in the text and in their rows after each step, and what was scrolled to. */
async function moveCursors(text: string, language: string, column: number | null, steps: Step[]) {
  const model = modelFor(text, language);
  if (language !== 'plaintext') {
    await open(language);
    const tree = bracketTreeOf(model);
    Object.assign(model.bracketPairs, { bracketPairsTree: { value: { object: tree } }, updateBracketPairsTree() {} });
  }
  const { view, rows } = viewOf(model, column, language);
  let shown: string | null = null;
  Object.assign(view, {
    revealAllCursors: (_source: string, across: boolean) => { shown = across ? 'all' : 'down'; },
    revealTopMostCursor: () => { shown = 'first'; }, revealBottomMostCursor: () => { shown = 'last'; },
  });
  const editor = {
    hasModel: () => true, getModel: () => model, getOption: (id: number) => (id === 151 ? SEPARATORS : []), getSelections: () => view.getSelections(), _getViewModel: () => view,
    revealPosition() { shown = 'all'; }, revealRange() { shown = 'main'; }, setSelections: (selections: unknown[]) => view.setSelections('api', selections),
  };
  const mouse: Record<number, unknown> = { 87: 'altKey', 123: false, 28: false, 175: false, 177: true };
  const controller = new ViewController({ options: { get: (id: number) => mouse[id] } }, view, null, null);
  return steps.map((step) => {
    shown = null;
    if ('key' in step) {
      const Word = (step.selects ? selectingWordCommands : wordCommands)[step.key];
      if (Word) new Word().runEditorCommand(null, editor);
      else CoreNavigationCommands[`${KEYS[step.key]}${step.selects ? 'Select' : ''}`].runCoreEditorCommand(view, { source: 'keyboard' });
    } else if ('stretch' in step) {
      CoreNavigationCommands[`CursorColumnSelect${step.stretch}`].runCoreEditorCommand(view, { source: 'keyboard' });
    } else if ('press' in step) {
      const { row, column: wanted, count, numbers, goesOn, held, across, injected } = step.press;
      const lineNumber = Math.min(row, rows.getViewLineCount());
      const position = new monaco.Position(lineNumber, Math.min(wanted, rows.getViewLineMaxColumn(lineNumber)));
      const has = (letter: string) => held.includes(letter);
      controller.dispatchMouse({ position, mouseColumn: across + 1, revealType: 0, startedOnLineNumbers: numbers, mouseDownCount: count, inSelectionMode: goesOn, altKey: has('a'), ctrlKey: has('c'), metaKey: false, shiftKey: has('s'), leftButton: !has('m'), middleButton: has('m'), onInjectedText: injected === true });
    } else if ('hide' in step) {
      if (rows.setHiddenAreas(step.hide.map(([start, end]) => new Range(start, 1, end - 1, 1)))) view._cursor.onLineMappingChanged({ emitViewEvent() {}, emitOutgoingEvent() {} });
    } else if ('select' in step) {
      editor.setSelections(step.select.map((numbers) => new Selection(...numbers)));
    } else if (step.do === 'bracket') {
      BracketMatchingController.prototype.jumpToBracket.call({ _editor: editor });
    } else if (step.do === 'nextLine') {
      new ExpandLineSelectionAction().run(null, editor, { source: 'keyboard' });
    } else if (step.do === 'lineEnds') {
      EditorExtensionsRegistry.getEditorActions().find((action: { id: string }) => action.id === 'editor.action.insertCursorAtEndOfEachLineSelected').run(null, editor);
    } else {
      CoreNavigationCommands[{ all: 'SelectAll', letGo: 'CancelSelection', one: 'RemoveSecondaryCursors' }[step.do]].runCoreEditorCommand(view, { source: 'keyboard' });
    }
    const states = view.getCursorStates();
    return [states.map((state: { modelState: { selection: Parameters<typeof placesOf>[0] } }) => placesOf(state.modelState.selection)), states.map((state: { viewState: { selection: Parameters<typeof placesOf>[0] } }) => placesOf(state.viewState.selection)), shown];
  });
}

/** Where the keys for the parts of a name go from each place of a text. */
function moveByParts(text: string) {
  const model = modelFor(text);
  const separators = getMapForWordSeparators(SEPARATORS, []);
  return text.split('\n').map((line, index) => Array.from({ length: line.length + 1 }, (_, offset) => {
    const place = new monaco.Position(index + 1, offset + 1);
    const [left, right] = [WordPartOperations.moveWordPartLeft(separators, model, place, false), WordPartOperations.moveWordPartRight(separators, model, place)];
    return [left.lineNumber, left.column, right.lineNumber, right.column];
  }));
}

function copySelections(text: string, selections: Numbers[][]) {
  const model = modelFor(text);
  const { view } = viewOf(model, null, 'typescript');
  return selections.map((several) => {
    const ranges = several.map((numbers) => new Selection(...numbers));
    const read = (isWindows: boolean) => {
      const { sourceText } = view.getPlainTextToCopy(ranges, true, isWindows);
      return Array.isArray(sourceText) ? sourceText.join(model.getEOL()) : sourceText;
    };
    return { windows: read(true), linux: read(false), html: view.getRichTextToCopy(ranges, true)?.html ?? null };
  });
}

type Undo = { select: Numbers[] } | { scroll: [down: number, across: number] } | 'undo';

/** Goes back through what was selected. Reads the selections, and where the text is scrolled to. */
function undoCursors(steps: Undo[]) {
  let [selections, down, across] = [[new Selection(1, 1, 1, 1)], 0, 0];
  let hear: (event: unknown) => void = () => {};
  const nothing = () => ({ dispose() {} });
  const editor = {
    hasModel: () => true, onDidChangeModel: nothing, onDidChangeModelContent: nothing, onDidChangeCursorSelection: (listener: typeof hear) => { hear = listener; return { dispose() {} }; },
    getSelections: () => selections, getScrollTop: () => down, getScrollLeft: () => across,
    setSelections(wanted: typeof selections) {
      const oldSelections = selections;
      const isSame = wanted.length === oldSelections.length && wanted.every((selection, index) => selection.equalsSelection(oldSelections[index]));
      selections = wanted;
      if (!isSame) hear({ oldSelections, oldModelVersionId: 1, modelVersionId: 1 });
    },
    setScrollPosition(position: { scrollTop: number; scrollLeft: number }) { [down, across] = [position.scrollTop, position.scrollLeft]; },
  };
  const controller = new CursorUndoRedoController(editor);
  return steps.map((step) => {
    if (step === 'undo') controller.cursorUndo();
    else if ('select' in step) editor.setSelections(step.select.map((numbers) => new Selection(...numbers)));
    else [down, across] = step.scroll;
    return [selections.map(placesOf), down, across];
  });
}

const moved = Array.from({ length: 120 }, (_, index) => {
  const next = counter(index + 4100);
  const kind = index % 3;
  const text = [code((index % 8) + 4100, 12).join('\n'), CODE, SIGNS][kind];
  const lines = text.split('\n');
  const place = (): [number, number] => {
    const line = 1 + next(lines.length);
    return [line, 1 + next(lines[line - 1].length + 1)];
  };
  const selection = (): Numbers => {
    const [anchor, cursor] = [place(), place()];
    // Mostly short ones, or all would become one.
    if (next(3) === 0) return [...cursor, ...cursor];
    return next(4) === 0 ? [...anchor, ...cursor] : [cursor[0], 1 + next(cursor[1]), ...cursor];
  };
  let count = 1;
  let held = '';
  const keys = ['left', 'right', 'up', 'down', 'up', 'down', 'pageUp', 'pageDown', 'home', 'end', 'wordLeft', 'wordRight', 'wordLeft', 'wordRight', 'left', 'right', 'top', 'bottom', 'lineStart', 'lineEnd'] as const;
  const steps = Array.from({ length: 40 }, (): Step => {
    const which = next(24);
    if (which < 7) return { key: keys[next(20)], selects: next(3) === 0 };
    if (which < 14) {
      const goesOn = next(2) === 0;
      if (!goesOn) {
        count = [1, 1, 1, 2, 3, 4][next(6)];
        held = ['a', 'a', 'a', 'a', 'as', 'as', 'ac', 'm', '', 's'][next(10)];
      }
      return { press: { row: 1 + next(24), column: 1 + next(30), count, numbers: next(8) === 0, goesOn, held, across: next(34) } };
    }
    if (which < 19) return { stretch: (['Left', 'Right', 'Right', 'Right', 'Up', 'Down', 'Down', 'PageUp', 'PageDown'] as const)[next(9)] };
    if (which < 21) return { select: Array.from({ length: 2 + next(5) }, selection) };
    if (which === 21) return { do: (['all', 'nextLine', 'letGo', 'one'] as const)[next(4)] };
    if (which === 22) return { do: next(2) === 0 ? 'bracket' : 'lineEnds' };
    return { hide: next(3) === 0 ? [] : [[2, 4], ...(next(2) ? [[6, 8]] : [])] as [number, number][] };
  });
  return [text, kind === 1 ? 'typescript' : 'plaintext', [null, 20, 34][Math.floor(index / 3) % 3], steps] as const;
});

/** A press on a text that is not in the line, and a word that goes on by a single press. */
const press = (column: number, count: number, more: Partial<Press>): Step => ({ press: { row: 4, column, count, numbers: false, goesOn: false, held: 'a', across: column, ...more } });
const seldom: Step[] = [
  press(9, 1, {}), press(9, 2, {}), press(22, 1, { goesOn: true }), press(3, 1, { goesOn: true }), press(9, 1, { held: '' }), press(22, 1, {}), press(22, 2, { injected: true }),
  press(22, 2, { injected: true, held: '' }), press(22, 2, { injected: true, numbers: true }), press(9, 2, { held: '' }), press(22, 1, { goesOn: true }), press(9, 3, {}), press(12, 1, { goesOn: true }),
];

const NAMES = 'snake_case_name __two__ kebab-case-name --x-- camelCaseName HTMLElement aBC1Def v2Beta X\n\n  a_B-cD (theOther.oneHere) fooBAR\n_\n-aB';
const COPIED = 'first line\r\n\r\n  third (line)\r\nfourth';
const copied: Numbers[][] = [
  [[1, 1, 1, 6], [3, 3, 3, 8]], [[3, 3, 3, 8], [1, 6, 1, 1]], [[1, 3, 1, 3], [3, 1, 3, 1]], [[1, 3, 1, 3], [1, 5, 1, 5]], [[1, 1, 1, 6], [3, 4, 3, 4], [3, 5, 3, 8]],
  [[1, 1, 1, 2], [1, 4, 1, 4]], [[1, 4, 1, 4], [1, 6, 1, 8]], [[1, 1, 3, 2], [4, 1, 4, 3]], [[2, 1, 2, 1], [4, 7, 4, 7]],
];

const undone: Undo[][] = [
  ['undo', { select: [[1, 2, 1, 2]] }, 'undo', 'undo'],
  [{ select: [[2, 1, 2, 5]] }, { scroll: [90, 7] }, { select: [[2, 1, 2, 5], [3, 1, 3, 1]] }, { select: [[2, 1, 2, 5], [3, 1, 3, 1]] }, { scroll: [180, 0] }, { select: [[4, 4, 4, 4]] }, { scroll: [0, 0] }, 'undo', 'undo', { select: [[1, 2, 1, 2]] }, 'undo', 'undo', 'undo'],
  // Back where it was, it is not kept twice.
  [{ select: [[1, 2, 1, 2]] }, { select: [[1, 1, 1, 1]] }, 'undo', { select: [[1, 1, 1, 1]] }, { select: [[1, 2, 1, 2]] }, 'undo', 'undo', 'undo'],
  // Only the last fifty are kept.
  [...Array.from({ length: 60 }, (_, index): Undo => ({ select: [[1, index + 2, 1, index + 2]] })), ...Array.from({ length: 53 }, (): Undo => 'undo')],
];

export default {
  'moved-cursors': { call: moveCursors, inputs: [...moved, [CODE, 'typescript', null, seldom] as const] },
  'word-parts': { call: moveByParts, inputs: [[NAMES], [CODE]] as [string][] },
  'copied-by-several': { call: copySelections, inputs: [[COPIED, copied], [COPIED.replaceAll('\r', ''), copied]] as [string, Numbers[][]][] },
  'undone-cursors': { call: undoCursors, inputs: undone.map((steps) => [steps] as const) },
};
