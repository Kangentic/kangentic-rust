/**
 * Monaco's diff editor by itself, set up as `DiffViewer.tsx` sets it up. TypeScript, because monaco is.
 * `node scripts/port-page-tests.mjs --record diff-editor` plays the tests of `tests/page` on it. `window.stage` has the same functions
 * here and on our page (`examples/page.rs`), and `window.__monaco` is monaco.
 */
import * as monaco from 'monaco-editor';
import '../../../../../src/renderer/monacoConfig';
import { readAttachedViewModel, type DisposableViewModel } from '../../../../../src/renderer/monaco-diff-view-model';

export type Side = 'original' | 'modified';

/** What is not named stays as it is. The app's own choices are the ones to begin with. */
export interface Options {
  sideBySide?: boolean;
  inlineWhenNarrow?: boolean;
  wraps?: boolean;
  ignoreTrimWhitespace?: boolean;
  /** As in the app, only once the texts were compared: monaco hides nothing when it is on from the start. */
  hideUnchanged?: boolean;
  stickyLines?: boolean;
  /** The way of comparing that the app takes for large files. */
  legacy?: boolean;
  light?: boolean;
  font?: string;
}

export interface Stage {
  open(original: string, modified: string, language: string, options: Options): void;
  close(): void;
  size(width: number, height: number): void;
  configure(options: Options): void;
  /** Other texts in the same viewer, as the app swaps them. */
  replace(original: string, modified: string, language: string): void;
  /** Both texts are side by side again after the viewer was made wider by hand. */
  rearm(): void;
  /** Takes the size of its box now. */
  fit(): void;
  /** Colors all of a text at once. */
  colorNow(side: Side): void;
  /** Makes the lines between the lines anew. */
  alignAgain(): void;
  /** Whether the texts were compared and all lines have their colors. */
  isReady(): boolean;
  /** What was told since this was asked last. */
  events(): string[];
  changeCount(): number;
  scrollTo(side: Side, across: number, down: number): void;
  showInCenter(side: Side, line: number): void;
  focus(side: Side): void;
  hasFocus(side: Side): boolean;
  select(side: Side, line: number, column: number, toLine: number, toColumn: number): void;
  selectAll(side: Side): void;
  selectedText(side: Side): string;
  /** The line and column it began at, and those of the cursor. */
  selection(side: Side): number[];
  text(side: Side): string;
  lineCount(side: Side): number;
  /** Marks lines as the app marks those that are picked. None without a first line. */
  mark(side: Side, first: number, last: number): void;
  /** Writes a text before each line from the first on, as blame does. */
  annotate(side: Side, texts: string[], hasHints: boolean): void;
  save(): void;
  restore(): void;
  /** Hides the lines again that were hidden when it was saved, and goes nowhere. */
  restoreFolds(): void;
  /** Whether there is a bar for hidden lines, as `DiffViewer.tsx` asks it. */
  isFolded(): boolean;
  /** The line and the column of the cursor. */
  cursor(side: Side): number[];
  fontFamily(): string;
  /** The element of one text. */
  element(side: Side): HTMLElement | null;
  /** `[top, height]` of a line, from the top of what is seen. */
  place(side: Side, line: number): number[];
  /** How far down a line is from the top of all of its text. */
  lineTop(side: Side, line: number): number;
  /** `[width, height, width left of the text, across, down, height of all]` */
  sizes(side: Side): number[];
  /** The first and last line of each range that is seen whole. */
  visibleLines(side: Side): number[];
  /** `number 3`, `zone 3` or `elsewhere` */
  spot(side: Side, across: number, down: number): string;
}

declare global {
  interface Window { stage: Stage }
}

type Shown = monaco.editor.IStandaloneDiffEditor;

/** monaco's types leave this one out. `DiffViewer.tsx` has the same words for it. */
type WithWrapOverride = monaco.editor.IEditorOptions & { wordWrapOverride2: 'inherit' };
const INHERITS_WRAPPING: WithWrapOverride = { wordWrapOverride2: 'inherit' };

const APP_OPTIONS: monaco.editor.IStandaloneDiffEditorConstructionOptions = {
  readOnly: true,
  originalEditable: false,
  renderSideBySide: true,
  automaticLayout: true,
  scrollBeyondLastLine: false,
  minimap: { enabled: false },
  renderWhitespace: 'boundary',
  wordWrap: 'off',
  wordWrapIndicator: true,
  useInlineViewWhenSpaceIsLimited: true,
  renderSideBySideInlineBreakpoint: 900,
  stickyScroll: { enabled: true },
  fontSize: 12,
  lineHeight: 18,
  contextmenu: false,
  ignoreTrimWhitespace: false,
  diffAlgorithm: 'advanced',
};

function monacoOptions(given: Options): monaco.editor.IDiffEditorOptions {
  const options: monaco.editor.IDiffEditorOptions = {};
  if (given.sideBySide !== undefined) options.renderSideBySide = given.sideBySide;
  if (given.inlineWhenNarrow !== undefined) options.useInlineViewWhenSpaceIsLimited = given.inlineWhenNarrow;
  if (given.wraps !== undefined) options.wordWrap = given.wraps ? 'on' : 'off';
  if (given.ignoreTrimWhitespace !== undefined) options.ignoreTrimWhitespace = given.ignoreTrimWhitespace;
  if (given.hideUnchanged !== undefined) options.hideUnchangedRegions = { enabled: given.hideUnchanged };
  if (given.stickyLines !== undefined) options.stickyScroll = { enabled: given.stickyLines };
  if (given.legacy !== undefined) Object.assign(options, given.legacy ? { diffAlgorithm: 'legacy', maxComputationTime: 2000 } : { diffAlgorithm: 'advanced', maxComputationTime: 5000 });
  if (given.font !== undefined) options.fontFamily = given.font;
  return options;
}

/** Reads what monaco keeps to itself, one name after the other. */
function within(start: unknown, ...names: string[]): unknown {
  return names.reduce<unknown>((found, name) => (typeof found === 'object' && found !== null ? Reflect.get(found, name) : undefined), start);
}

function answerOf(owner: unknown, name: string, ...given: unknown[]): unknown {
  const method = within(owner, name);
  return typeof method === 'function' ? method.apply(owner, given) : undefined;
}

/** A language is loaded when it is first met, and its lines are colored in pieces after that. */
function isColored(model: monaco.editor.ITextModel): boolean {
  if (model.getLanguageId() === 'plaintext') return true;
  const store = within(answerOf(within(model, 'tokenization', 'tokens'), 'get'), '_tokenizer', 'store');
  return answerOf(store, 'getFirstInvalidEndStateLineNumber') === null;
}

let box: HTMLElement | null = null;
let shown: Shown | null = null;
let viewModel: DisposableViewModel | null = null;
let saved: monaco.editor.IDiffEditorViewState | null = null;
let isCompared = false;
let told: string[] = [];
const marks = new Map<string, monaco.editor.IEditorDecorationsCollection>();

const editor = (): Shown => {
  if (!shown) throw new Error('no diff is open');
  return shown;
};
const sideOf = (side: Side) => (side === 'original' ? editor().getOriginalEditor() : editor().getModifiedEditor());
const modelOf = (side: Side) => {
  const model = sideOf(side).getModel();
  if (!model) throw new Error('the diff has no texts');
  return model;
};

function decorate(kind: string, side: Side, decorations: monaco.editor.IModelDeltaDecoration[]) {
  const key = `${kind} ${side}`;
  const known = marks.get(key);
  if (known) known.set(decorations);
  else marks.set(key, sideOf(side).createDecorationsCollection(decorations));
}

/** What `line-pick.ts` takes from what monaco says is under the pointer. */
function spotOf(target: monaco.editor.IMouseTarget | null): string {
  if (target?.type === monaco.editor.MouseTargetType.GUTTER_LINE_NUMBERS) return `number ${target.position.lineNumber}`;
  if (target?.type === monaco.editor.MouseTargetType.GUTTER_VIEW_ZONE) return `zone ${target.detail.afterLineNumber}`;
  return 'elsewhere';
}

/** Where a link leads outside, monaco opens a window. The app never lets that happen, and hands the address on. */
window.open = (address) => {
  told.push(`followed ${String(address)}`);
  return null;
};

window.stage = {
  open(original, modified, language, options) {
    window.stage.close();
    box = document.createElement('div');
    box.id = 'stage';
    box.style.cssText = 'position: absolute; left: 20px; top: 40px; width: 940px; height: 560px;';
    document.body.append(box);
    monaco.editor.setTheme(options.light ? 'vs' : 'vs-dark');
    shown = monaco.editor.createDiffEditor(box, { ...APP_OPTIONS, ...monacoOptions(options) });
    shown.onDidUpdateDiff(() => {
      isCompared = true;
      told.push('compared');
    });
    shown.setModel({ original: monaco.editor.createModel(original, language), modified: monaco.editor.createModel(modified, language) });
    viewModel = readAttachedViewModel(shown);
    // monaco forbids the left text to wrap while both are in one, and forgets to allow it again.
    const left = shown.getOriginalEditor();
    const wrapping = monaco.editor.EditorOption.wordWrapOverride2;
    left.updateOptions(INHERITS_WRAPPING);
    left.onDidChangeConfiguration((event) => {
      if (event.hasChanged(wrapping) && left.getOption(wrapping) !== 'inherit') left.updateOptions(INHERITS_WRAPPING);
    });
    for (const side of ['original', 'modified'] as const) {
      const one = sideOf(side);
      one.onDidScrollChange(() => told.push(`scrolled ${side}`));
      one.onDidLayoutChange(() => told.push(`resized ${side}`));
      one.onMouseDown((event) => told.push(`pressed ${side} ${spotOf(event.target)}`));
    }
  },
  close() {
    const models = shown?.getModel();
    shown?.dispose();
    models?.original.dispose();
    models?.modified.dispose();
    box?.remove();
    marks.clear();
    [box, shown, viewModel, saved, isCompared, told] = [null, null, null, null, false, []];
  },
  size(width, height) {
    if (!box) throw new Error('no diff is open');
    box.style.width = `${width}px`;
    box.style.height = `${height}px`;
  },
  configure(options) {
    if (options.light !== undefined) monaco.editor.setTheme(options.light ? 'vs' : 'vs-dark');
    const others = monacoOptions(options);
    if (Object.keys(others).length > 0) editor().updateOptions(others);
  },
  replace(original, modified, language) {
    const models = editor().getModel();
    if (!models) throw new Error('the diff has no texts');
    isCompared = false;
    editor().setModel(null);
    viewModel?.dispose();
    if (models.original.getValue() !== original) models.original.setValue(original);
    if (models.modified.getValue() !== modified) models.modified.setValue(modified);
    monaco.editor.setModelLanguage(models.original, language);
    monaco.editor.setModelLanguage(models.modified, language);
    const next = editor().createViewModel(models);
    viewModel = next;
    editor().setModel(next);
  },
  rearm() {
    editor().updateOptions({ renderSideBySideInlineBreakpoint: 901 });
    editor().updateOptions({ renderSideBySideInlineBreakpoint: 900 });
  },
  fit: () => editor().layout(),
  colorNow(side) {
    const model = modelOf(side);
    answerOf(within(model, 'tokenization'), 'forceTokenization', model.getLineCount());
  },
  alignAgain() {
    sideOf('original').changeViewZones((zones) => {
      zones.removeZone(zones.addZone({ afterLineNumber: 0, heightInPx: 0, domNode: document.createElement('div') }));
    });
  },
  isReady: () => isCompared && isColored(modelOf('original')) && isColored(modelOf('modified')),
  events: () => told.splice(0),
  changeCount: () => editor().getLineChanges()?.length ?? 0,
  scrollTo: (side, across, down) => sideOf(side).setScrollPosition({ scrollLeft: across, scrollTop: down }),
  showInCenter: (side, line) => sideOf(side).revealLineInCenter(line, monaco.editor.ScrollType.Immediate),
  focus: (side) => sideOf(side).focus(),
  hasFocus: (side) => sideOf(side).hasTextFocus(),
  select: (side, line, column, toLine, toColumn) => sideOf(side).setSelection(new monaco.Selection(line, column, toLine, toColumn)),
  selectAll(side) {
    sideOf(side).focus();
    sideOf(side).setSelection(modelOf(side).getFullModelRange());
  },
  selectedText(side) {
    const selection = sideOf(side).getSelection();
    return selection ? modelOf(side).getValueInRange(selection) : '';
  },
  selection(side) {
    const selection = sideOf(side).getSelection();
    if (!selection) return [];
    return [selection.selectionStartLineNumber, selection.selectionStartColumn, selection.positionLineNumber, selection.positionColumn];
  },
  text: (side) => modelOf(side).getValue(),
  lineCount: (side) => modelOf(side).getLineCount(),
  mark(side, first, last) {
    const options = { isWholeLine: true, className: 'line-pick-line', lineNumberClassName: 'line-pick-number' };
    decorate('mark', side, first === 0 ? [] : [{ range: new monaco.Range(first, 1, last, 1), options }]);
  },
  annotate(side, texts, hasHints) {
    decorate('note', side, texts.map((text, index) => ({
      range: new monaco.Range(index + 1, 1, index + 1, 1),
      options: {
        showIfCollapsed: true,
        before: { content: text, inlineClassName: 'blame-gutter-annotation' },
        hoverMessage: hasHints ? { value: `\`${text.slice(0, 8)}\` ${text.slice(8).trim()} · 3 days ago` } : undefined,
      },
    })));
  },
  save() { saved = editor().saveViewState(); },
  restore() { if (saved) editor().restoreViewState(saved); },
  restoreFolds() {
    const now = editor().saveViewState();
    if (saved && now) editor().restoreViewState({ ...now, modelState: saved.modelState });
  },
  isFolded: () => editor().getContainerDomNode().querySelectorAll('.diff-hidden-lines').length > 0,
  cursor(side) {
    const place = sideOf(side).getPosition();
    return place ? [place.lineNumber, place.column] : [];
  },
  fontFamily: () => editor().getModifiedEditor().getOption(monaco.editor.EditorOption.fontFamily),
  element: (side) => sideOf(side).getDomNode(),
  place(side, line) {
    const place = sideOf(side).getScrolledVisiblePosition({ lineNumber: line, column: 1 });
    return place ? [place.top, place.height] : [];
  },
  lineTop: (side, line) => sideOf(side).getTopForLineNumber(line),
  sizes(side) {
    const one = sideOf(side);
    const { width, height, contentLeft } = one.getLayoutInfo();
    return [width, height, contentLeft, one.getScrollLeft(), one.getScrollTop(), one.getScrollHeight()];
  },
  visibleLines: (side) => sideOf(side).getVisibleRanges().flatMap((range) => [range.startLineNumber, range.endLineNumber]),
  spot: (side, across, down) => spotOf(sideOf(side).getTargetAtClientPoint(across, down)),
};

document.documentElement.dataset.started = 'yes';
