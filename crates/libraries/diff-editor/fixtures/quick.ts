// The box over a text in which a line to go to is typed, and the one with a list to choose from, as monaco-editor draws them.
import './monaco-languages';
import { modelFor } from './layout';
import { counter } from './samples';
import { onPage, type PlainElement, PlainMouseEvent, type PlainPage, whileOnPage } from './markup';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error the same
import { QuickInputEditorContribution, StandaloneQuickInputService } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/quickInput/standaloneQuickInputService.js';
// @ts-expect-error the same
import { IInstantiationService } from '../../../../node_modules/monaco-editor/esm/vs/platform/instantiation/common/instantiation.js';
// @ts-expect-error the same
import { ServiceCollection } from '../../../../node_modules/monaco-editor/esm/vs/platform/instantiation/common/serviceCollection.js';
// @ts-expect-error the same
import { ICodeEditorService } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/services/codeEditorService.js';
// @ts-expect-error the same
import { IQuickInputService, QuickPickFocus } from '../../../../node_modules/monaco-editor/esm/vs/platform/quickinput/common/quickInput.js';
// @ts-expect-error the same
import { setARIAContainer } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/aria/aria.js';
// @ts-expect-error the same
import { ShowExcludeOptions } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/unicodeHighlighter/browser/unicodeHighlighter.js';
// @ts-expect-error the same
import { InMemoryStorageService, IStorageService } from '../../../../node_modules/monaco-editor/esm/vs/platform/storage/common/storage.js';
// @ts-expect-error the same
import { StandaloneGotoLineQuickAccessProvider } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/quickAccess/standaloneGotoLineQuickAccess.js';
// @ts-expect-error the same
import { matchesFuzzy } from '../../../../node_modules/monaco-editor/esm/vs/base/common/filters.js';

const { Emitter } = monaco;
interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }
const numbersOf = (range: PlainRange) => [range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn];

/** What is free below the rows, inside the highest a list can be: the page sizes an element with its padding. */
const BELOW_ROWS = 7;
/** The room for the rows of a list. It is as high as they are, up to its highest. */
function heightOfList(element: PlainElement): number | null {
  if (!element.classes.includes('monaco-list')) return null;
  const rows = parseFloat(element.querySelector('.monaco-list-rows')?.styles.get('height') ?? '0');
  return Math.min(rows, Math.max(0, parseFloat(element.styles.get('max-height') ?? '440') - BELOW_ROWS));
}

/** What the box has and never shows: bars and buttons nothing is in, and what is only for a tree. */
const NEVER_SEEN = /sticky-container|monaco-toolbar|scrollbar|shadow|quick-input-tree|monaco-tl-indent|monaco-tl-twistie|quick-input-html-widget|quick-input-count/;

const EMPTY_DESCRIPTION = '<span class="monaco-icon-description-container"><span class="label-description"><span class="monaco-highlighted-label"></span></span></span>';

/** An editor of a size that notes what is asked of it, and the box over it. */
function boxOver(page: PlainPage, model: unknown, size: { width: number; height: number }) {
  const done: unknown[] = [];
  const none = () => ({ dispose() {} });
  let box: PlainElement | null = null;
  const frame = page.createElement('div');
  const input = page.createElement('textarea');
  const elsewhere = page.createElement('button');
  page.body.append(frame, input, elsewhere);
  input.focus();
  input.addEventListener('focus', () => { done.push(['in the text']); });
  const moved = new Emitter();
  let views = 1;
  // Each topic keeps the mark it made. A number tells whose is moved or taken away.
  let marksMade = 0;
  const editor: Record<string, unknown> = {
    getEditorType: () => 'vs.editor.ICodeEditor', getModel: () => model, hasModel: () => true, getContainerDomNode: () => frame,
    getOptions: () => ({ get: () => ({ renderType: 1 }) }), getLayoutInfo: () => size,
    onDidLayoutChange: none, onDidDispose: none, onDidChangeCursorPosition: moved.event,
    addOverlayWidget: (widget: { getDomNode(): PlainElement }) => { box = widget.getDomNode(); frame.appendChild(box); }, removeOverlayWidget() {},
    getContribution: () => contribution,
    saveViewState: () => { done.push(['saved', views]); return views++; }, restoreViewState: (view: number) => { done.push(['restored', view]); },
    setSelection: (range: PlainRange) => { done.push(['selected', ...numbersOf(range)]); moved.fire(); },
    revealRangeInCenter: (range: PlainRange) => { done.push(['shown', ...numbersOf(range)]); },
    focus: () => { done.push(['focused']); input.focus(); },
    changeDecorations: (run: (accessor: unknown) => void) => run({ deltaDecorations: (old: string[], marks: { range: PlainRange; options: { className?: string } }[]) => {
      const own = old[0] ?? String(marksMade++);
      done.push(marks.length ? ['marked', Number(own), ...numbersOf(marks[0].range)] : ['unmarked', Number(own)]);
      return marks.map(() => own);
    } }),
  };
  const contribution = new QuickInputEditorContribution(editor);
  const editors = { getFocusedCodeEditor: () => (page.activeElement === input || frame.contains(page.activeElement) ? editor : null), onCodeEditorAdd: none, onCodeEditorRemove: none, listCodeEditors: () => [editor] };
  const services = new ServiceCollection([ICodeEditorService, editors], [IStorageService, new InMemoryStorageService()]);
  const child = StandaloneServices.get(IInstantiationService).createChild(services);
  const service = new StandaloneQuickInputService(child, editors);
  services.set(IQuickInputService, service);
  const field = () => (box as unknown as PlainElement).querySelector('input') as PlainElement;
  const isOpen = () => (box as unknown as PlainElement).firstElementChild?.styles.get('display') !== 'none';
  return {
    service, done, field, isOpen,
    leave: (isFar: boolean) => (isFar ? elsewhere : input).focus(), move: () => moved.fire(),
    box: () => (box as unknown as PlainElement).firstElementChild as PlainElement,
    /** Its markup. Each list has another number, which only its own rules need. A row that is drawn again keeps an empty description and the name of a key that is gone. */
    drawn: () => ((box as unknown as PlainElement).firstElementChild as PlainElement).seen(NEVER_SEEN).replace(/list_id_\d+/g, 'list_id').replace(/ data-keybinding-context="\d+"/g, '').replaceAll(EMPTY_DESCRIPTION, '').replace(/ aria-label="[^"]*"(?= class="monaco-keybinding"><\/div>)/g, ''),
    /** What the box says now. */
    said: () => {
      const rows = (box as unknown as PlainElement).querySelector('.monaco-list-rows')?.children as PlainElement[];
      const zeroBased = (box as unknown as PlainElement).querySelector('.codicon-index-zero');
      return {
        isOpen: isOpen(), value: field().value, selected: [...field().selected], isIn: page.activeElement === field(),
        rows: rows.map((row) => [row.textContent, row.getAttribute('aria-label'), row.classes.includes('focused')]),
        top: (box as unknown as PlainElement).querySelector('.monaco-list-rows')?.styles.get('top'),
        bold: rows.map((row) => [...row.html.matchAll(/<span class="highlight">([^<]*)</g)].map((match) => match[1])),
        button: zeroBased && zeroBased.getAttribute('aria-checked'), done: done.splice(0),
      };
    },
  };
}

type Focus = 'First' | 'Last' | 'Next' | 'Previous' | 'NextPage' | 'PreviousPage' | 'NextSeparator' | 'PreviousSeparator';
type Step = ['type' | 'ask', string] | ['focus', Focus] | ['press' | 'pressMiddle' | 'pressRight', number] | ['accept' | 'stay' | 'hide' | 'leave' | 'leaveFar' | 'moved' | 'zeroBased'];
const settled = () => new Promise((resolve) => { setTimeout(resolve, 0); });

type Over = ReturnType<typeof boxOver>;
function play({ service, box, field, leave, move }: Over, step: Step) {
  const rowAt = (index: number) => box().querySelector('.monaco-list-rows')?.children[index] as PlainElement | undefined;
  if (step[0] === 'type') {
    field().value = step[1];
    field().tell('input');
  } else if (step[0] === 'ask') service.quickAccess.show(step[1]);
  else if (step[0] === 'focus') service.currentQuickInput?.focus(QuickPickFocus[step[1]]);
  else if (step[0] === 'press') rowAt(step[1])?.tell('click', new PlainMouseEvent(0));
  else if (step[0] === 'pressMiddle') rowAt(step[1])?.tell('auxclick', new PlainMouseEvent(1));
  else if (step[0] === 'pressRight') rowAt(step[1])?.tell('contextmenu', new PlainMouseEvent(2));
  else if (step[0] === 'accept') service.currentQuickInput?.accept();
  else if (step[0] === 'stay') service.currentQuickInput?.accept(true);
  else if (step[0] === 'hide') service.currentQuickInput?.hide();
  else if (step[0] === 'leave' || step[0] === 'leaveFar') leave(step[0] === 'leaveFar');
  else if (step[0] === 'moved') move();
  else box().querySelector('.codicon-index-zero')?.tell('click');
}

/** Asks for a line, and reads after each step what the box says and what the text did. */
function goToLine(text: string, size: { width: number; height: number }, steps: Step[]) {
  return whileOnPage({ width: 1000, height: 800 }, async (page) => {
    setARIAContainer(page.body);
    page.heightOf = heightOfList;
    const over = boxOver(page, modelFor(text, 'plaintext'), size);
    const { service, box, said, drawn } = over;
    service.quickAccess.show(':');
    page.draw();
    const kindOf = () => `${box().querySelector('.codicon-index-zero') !== null} ${box().querySelector('.monaco-list-rows')?.children.length}`;
    const kinds = new Set([kindOf()]);
    const views = [drawn()];
    const answers: unknown[] = [said()];
    for (const step of steps) {
      play(over, step);
      await settled();
      page.draw();
      const told = [...page.body.html.matchAll(/aria-live="polite" class="monaco-status"[^>]*>([^<]*)</g)].map((match) => match[1]).join('');
      answers.push({ ...said(), told });
      // One of each kind is enough.
      if (kinds.size < kinds.add(kindOf()).size) views.push(drawn());
    }
    return { drawn: views, answers };
  });
}

/** The rules the box makes for itself, for any list. */
export function rulesOfBox(): string {
  return onPage({ width: 1000, height: 800 }, (page) => {
    setARIAContainer(page.body);
    page.heightOf = heightOfList;
    const { service, box } = boxOver(page, modelFor('one', 'plaintext'), { width: 1200, height: 700 });
    service.quickAccess.show(':');
    const rulesIn = (element: PlainElement): string[] => (element.tagName === 'STYLE' ? [element.textContent] : (element.children as PlainElement[]).flatMap(rulesIn));
    return [...rulesIn(page.head), ...rulesIn(box())].filter((rules) => /list_id_|quick-input/.test(rules)).join('\n').replace(/\.list_id_\d+/g, '');
  });
}

/** Asks what is to be done about a character with a box around it. */
function adjust(inputs: unknown, size: { width: number; height: number }, steps: Step[]) {
  return whileOnPage({ width: 1000, height: 800 }, async (page) => {
    setARIAContainer(page.body);
    page.heightOf = heightOfList;
    const over = boxOver(page, modelFor('one', 'plaintext'), size);
    const settings = { getValue: () => undefined, inspect: () => ({}), updateValue: async () => {} };
    void new ShowExcludeOptions().run({ get: (id: unknown) => (id === IQuickInputService ? over.service : settings) }, inputs);
    await settled();
    page.draw();
    const drawn = [over.drawn()];
    const answers: unknown[] = [over.said()];
    for (const step of steps) {
      play(over, step);
      await settled();
      page.draw();
      answers.push(over.said());
      if (step[0] === 'type') drawn.push(over.drawn());
    }
    return { drawn, answers };
  });
}

const alike = (codePoint: number, locales: string[], more = {}) => ({ codePoint, reason: { kind: 0, confusableWith: 'a', notAmbiguousInLocales: locales }, inComment: false, inString: false, ...more });
const LARGE = { width: 1200, height: 700 };
const LOW = { width: 500, height: 300 };
const LOCALES = ['_default', 'cs', 'de', 'es', 'fr', 'it', 'ja', 'ko', 'pl', 'pt-BR'];
const focused = (...steps: Focus[]): Step[] => steps.map((step) => ['focus', step]);
const adjusted: [unknown, { width: number; height: number }, Step[]][] = [
  [alike(0x430, LOCALES), LOW, focused('Next', 'Next', 'Next', 'Next', 'Next', 'Previous', 'Previous', 'Previous', 'Previous', 'Previous', 'Previous', 'Previous', 'Next')],
  [alike(0x430, LOCALES), LOW, [...focused('NextPage', 'NextPage', 'NextPage', 'NextPage', 'NextPage', 'Previous', 'PreviousPage', 'PreviousPage', 'Next', 'PreviousPage', 'Last', 'First', 'Last'), ['type', 'dis'], ['type', '']]],
  [alike(0x430, LOCALES), { width: 700, height: 60 }, focused('Next', 'NextPage', 'NextPage', 'PreviousPage', 'Last')],
  [alike(0x430, LOCALES), LOW, focused('Next', 'NextSeparator', 'NextSeparator', 'NextSeparator', 'PreviousSeparator', 'PreviousSeparator', 'Last', 'PreviousSeparator')],
  [alike(0x430, []), { width: 900, height: 340 }, []],
  [alike(0x430, ['ru', 'uk']), LARGE, [['type', 'dis'], ['type', 'exc'], ['type', 'zzz'], ['accept'], ['type', ''], ['focus', 'Next'], ['accept']]],
  [alike(0x430, ['_common', 'cs', 'zh-hant', 'zh-hans'], { inComment: true, inString: true }), LARGE, [['focus', 'Previous'], ['focus', 'Next'], ['focus', 'Last'], ['focus', 'First'], ['focus', 'NextPage'], ['focus', 'NextPage'], ['focus', 'PreviousPage'], ['type', 'char'], ['type', 'highl'], ['type', 'HC'], ['type', ' of  '], ['type', 'un ch'], ['type', '"c'], ['accept']]],
  [alike(0x430, [], { inString: true }), LARGE, [['type', 'dho'], ['type', 'd*c'], ['type', 'U+'], ['type', 'e'], ['focus', 'Next'], ['type', 'en'], ['hide']]],
  [{ codePoint: 0x200b, reason: { kind: 1 }, inComment: false, inString: false }, LARGE, [['stay'], ['type', 'inv'], ['leave']]],
  [alike(0x430, []), LARGE, [['pressMiddle', 1]]],
  [{ codePoint: 0xe9, reason: { kind: 2 }, inComment: true, inString: false }, LARGE, [['type', 'ascii'], ['accept']]],
  [alike(0x430, ['ru', 'uk', 'zh-hant', 'de'], { inComment: true }), LARGE, [['type', 'allow'], ['type', 'disable'], ['type', 'Allow unicode'], ['type', 'x']]],
  // Large letters count as they were typed.
  [alike(0x430, [], { inComment: true }), LARGE, [['type', 'DISABLE OF'], ['type', 'DisableHighlightingofCharactersinC'], ['type', 'disablehighlightingofcharactersinc'], ['type', 'DisableHighlightingOfCharactersInC'], ['type', 'DisABLE Of'], ['leaveFar']]],
];

/** Where a text leads that was typed after the first colon, and what the box says about it. */
function asked(text: string, typed: string, isZeroBased: boolean) {
  const model = modelFor(text, 'plaintext');
  const storage = new InMemoryStorageService();
  const provider = new StandaloneGotoLineQuickAccessProvider({ getFocusedCodeEditor: () => null }, storage);
  provider.useZeroBasedOffset = isZeroBased;
  const { inOffsetMode = false, lineNumber = null, column = null, label } = provider.parsePosition({ getEditorType: () => 'vs.editor.ICodeEditor', getModel: () => model }, typed);
  return [inOffsetMode, lineNumber, column, label];
}

const TEXT = 'one\n\ttwo\nthree and \u{1F600} more\n\t \tfour\n\u4E00\u4E8C';
const TYPED = [
  '', '1', '3', '6', '0', '-1', '-2', '-9', ' 2 ', '+3', '2x', 'x2', '99999999999999999999', '2:', '2:1', '2:2', '2:4', '2:5', '2:9', '2,3', '2#3', '2 : 3', '3:11', '3:12', '3:13', '3:99', '3:-1', '3:-4', '3:-99',
  '4:3', '4:5', '4:8', '4:9', '5:2', '5:3', '5:4', '3:0', '3:x', ':', ':x', ':0', ':1', ':2', ':4', ':5', ':6', ':9', ':12', ':20', ':21', ':25', ':999', ':-1', ':-2', ':-8', ':-999', ': 7', ':7x', '::7', '2:3:4', '1.5', '-', '3:1e2',
];
const askedFor = [TEXT, 'one\r\ntwo\r\n', ''].flatMap((text) => TYPED.flatMap((typed) => [[text, typed, false], ...(typed.startsWith(':') ? [[text, typed, true]] : [])] as [string, string, boolean][]));

const steps: Step[][] = [
  [['type', ':2'], ['type', ':2:3'], ['accept']],
  [['type', ':3'], ['hide'], ['ask', ':'], ['type', ':4:2'], ['leave']],
  [['accept'], ['type', ':x'], ['accept'], ['type', ':9'], ['stay'], ['type', ':1'], ['hide']],
  [['type', ':3'], ['stay'], ['stay'], ['accept']],
  [['type', '::'], ['zeroBased'], ['type', '::5'], ['zeroBased'], ['accept'], ['ask', ':'], ['type', '::4'], ['type', ':4'], ['hide']],
  [['type', ':3'], ['type', '::3'], ['type', ':3'], ['hide']],
  [['type', ':3'], ['type', '3'], ['type', ''], ['accept'], ['type', ':2'], ['accept']],
  [['type', ':3:2'], ['ask', ':'], ['type', '::3'], ['ask', ':'], ['hide']],
  [['type', ' :2'], ['type', ':2 '], ['type', ' '], ['hide']],
  [['type', ''], ['focus', 'Next'], ['focus', 'Next'], ['accept'], ['type', ''], ['focus', 'Next'], ['accept'], ['accept'], ['type', ':1'], ['focus', 'Next'], ['accept']],
  [['type', ''], ['focus', 'Previous'], ['focus', 'Previous'], ['accept'], ['type', '@x'], ['accept'], ['type', '@:'], ['stay'], ['hide']],
  [['type', '3'], ['ask', ':'], ['type', 'x'], ['type', 'x:2'], ['type', 'x'], ['type', 'x::'], ['type', 'a@'], ['type', '\u2026'], ['accept'], ['type', 'x'], ['type', 'a@'], ['hide']],
  [['type', ':2'], ['press', 0], ['ask', ':'], ['type', ':3'], ['stay'], ['press', 0], ['type', ''], ['press', 2], ['type', ':4'], ['pressMiddle', 0], ['pressMiddle', 0], ['press', 0], ['type', ''], ['pressRight', 1], ['type', ':1'], ['pressRight', 0]],
  [['type', ':3'], ['moved'], ['leave']],
  [['type', ':3'], ['leaveFar']],
  [['moved'], ['type', '::4'], ['moved'], ['moved'], ['type', ':2'], ['leaveFar']],
  [['type', '::4'], ['moved'], ['hide'], ['moved']],
  [['type', ''], ['type', '\u{1F600}:2'], ['type', '*'], ['type', '\u4E00:2'], ['type', ''], ['moved'], ['leave']],
  [['type', ''], ['stay'], ['type', '\u2026'], ['type', ''], ['ask', ':'], ['leave'], ['ask', ':'], ['accept']],
  [['type', ''], ['press', 9], ['type', 'zz'], ['focus', 'Next'], ['accept'], ['press', 0], ['hide'], ['hide'], ['accept']],
];

const PARTS = ['Go', 'to', 'Line', 'A', 'b', 'HTML', 'camelCase', '42', '7', '(x)', '/', '\u00c4rger', 'of', 'Unicode', 'ABC', 'Z'];
/** Labels made of words, and what is typed made of pieces of them. The first ones lie on the limits of what counts as words. */
const fitted = [
  ['ad', 'ABC DEFGab'], ['ad', 'ABCDDEFGab'], ['a2', 'Abc1def2gh'], ['ae', 'Abc--=/ef.'], ['gl', 'Go to Line'], ['', 'Go'], ['x', ''], ['x', '  '],
  ...Array.from({ length: 300 }, (_, index) => {
    const next = counter(index + 9100);
    const label = Array.from({ length: 1 + next(6) }, () => PARTS[next(PARTS.length)]).join([' ', '', ' '][next(3)]);
    const start = next(label.length);
    const typed = next(3) === 0 ? label.slice(start, start + 1 + next(5)) : [...label].filter((letter) => (/[A-Z0-9]/.test(letter) ? next(3) > 0 : next(5) === 0)).join(['', '', '*'][next(3)]);
    return [next(2) === 0 ? typed.toLowerCase() : typed, label] as [string, string];
  }),
// The box has no label without a small letter.
].filter(([, label]) => label.trim() === '' || /[a-z]/.test(label)) as [string, string][];

export default {
  'fitting-labels': { call: (typed: string, label: string) => matchesFuzzy(typed, label), inputs: fitted },
  'go-to-line': { call: goToLine, inputs: [...steps.map((own) => [TEXT, LARGE, own] as [string, typeof LARGE, Step[]]), ['', { width: 500, height: 90 }, []] as [string, typeof LARGE, Step[]]] },
  'providers-on-a-mac': { call: goToLine, inputs: [[TEXT, LARGE, [['type', '']]]] as [string, typeof LARGE, Step[]][], platform: 'darwin' as const },
  'adjusted': { call: adjust, inputs: adjusted },
  'lines-asked-for': { call: asked, inputs: askedFor },
};
