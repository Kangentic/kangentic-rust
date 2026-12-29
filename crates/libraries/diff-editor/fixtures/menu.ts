// The menu that monaco-editor opens beside deleted lines. It has one for the lines that stay at the top too, which closes in the event that opens it.
import { mock } from 'node:test';
import './monaco-languages';
import { FONT, rowsOf } from './layout';
import { onPage, type PlainElement, PlainMouseEvent, whileOnPage } from './markup';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error the same
import { InlineDiffDeletedCodeMargin } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/components/diffEditorViewZones/inlineDiffDeletedCodeMargin.js';
// @ts-expect-error the same
import { enableCopySelection } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/components/diffEditorViewZones/copySelection.js';
// @ts-expect-error the same
import { LineSource, RenderOptions, renderLines } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/components/diffEditorViewZones/renderLines.js';
// @ts-expect-error the same
import { ContextMenuHandler } from '../../../../node_modules/monaco-editor/esm/vs/platform/contextview/browser/contextMenuHandler.js';
// @ts-expect-error the same
import { ContextMenuMenuDelegate } from '../../../../node_modules/monaco-editor/esm/vs/platform/contextview/browser/contextMenuService.js';
// @ts-expect-error the same
import { IMenuService } from '../../../../node_modules/monaco-editor/esm/vs/platform/actions/common/actions.js';
// @ts-expect-error the same
import { IContextKeyService } from '../../../../node_modules/monaco-editor/esm/vs/platform/contextkey/common/contextkey.js';
// @ts-expect-error the same
import { IKeybindingService } from '../../../../node_modules/monaco-editor/esm/vs/platform/keybinding/common/keybinding.js';
// @ts-expect-error the same
import { TextModel } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/model/textModel.js';
// @ts-expect-error the same
import { IInstantiationService } from '../../../../node_modules/monaco-editor/esm/vs/platform/instantiation/common/instantiation.js';
// @ts-expect-error the same
import { LineRange } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/core/ranges/lineRange.js';
// @ts-expect-error the same
import { ContextView, alignViewToDevicePixels } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/contextview/contextview.js';
// @ts-expect-error the same
import { getMenuWidgetCSS } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/menu/menu.js';
// @ts-expect-error the same
import { defaultMenuStyles } from '../../../../node_modules/monaco-editor/esm/vs/platform/theme/browser/defaultStyles.js';
// @ts-expect-error the same
import { layout2d } from '../../../../node_modules/monaco-editor/esm/vs/base/common/layout.js';

const { Emitter } = monaco;
const KEYS: Record<string, number> = { Enter: 13, Escape: 27, Space: 32, PageUp: 33, PageDown: 34, End: 35, Home: 36, ArrowUp: 38, ArrowDown: 40, KeyA: 65, Tab: 9 };
/** Until a menu hears that a button goes up, and a bit more. */
const LISTENS_AFTER = 130;
// The menu goes by its timers, and on a busy computer a step takes longer than one of them. So the clock of those is held, and
// moves only between the steps. What the menu puts off with `window.setTimeout` is not held: each of those runs before the
// timer that is waited for here, because it is due first.
const later = setTimeout;
const wait = async (time: number) => {
  mock.timers.tick(time);
  await new Promise((resolve) => { later(resolve, 1); });
};

type Step =
  /** The pointer on the zone of the lines or beside it, this far down the window. */
  | ['move', boolean, number]
  /** A press of a button on the sign. */
  | ['sign', number]
  | ['key' | 'withShift', string] | ['over' | 'down' | 'up' | 'soonUp', number] | ['out' | 'leave'];

interface Delegate { getAnchor(): unknown; render(view: PlainElement): { dispose(): void }; focus?(): void; onHide?(data: unknown): void }

/** Shows menus in a page and reads them after each step. */
function play(openers: (services: { showContextMenu(delegate: unknown): void }, page: Page, clipboard: { writeText(text: string): Promise<void> }) => { sign: PlainElement; move(isOn: boolean, down: number): void }, steps: Step[]) {
  return whileOnPage({ width: 1000, height: 800 }, async (page) => {
    mock.timers.enable({ apis: ['setTimeout'] });
    const written: string[] = [];
    const input = page.createElement('textarea');
    page.body.append(input);
    input.focus();
    let open: { view: PlainElement; close(data?: unknown): void } | null = null;
    let anchor: unknown = null;
    const views = {
      showContextView(delegate: Delegate) {
        open?.close();
        const view = page.createElement('div');
        view.className = 'context-view monaco-component';
        page.body.append(view);
        const shown = delegate.render(view);
        const own = { view, close(data?: unknown) { if (open !== own) return; open = null; delegate.onHide?.(data); view.remove(); shown.dispose(); } };
        open = own;
        ({ x: anchor } = { x: delegate.getAnchor() });
        delegate.focus?.();
      },
      hideContextView: (data: unknown) => open?.close(data),
    };
    const handler = new ContextMenuHandler(views, { publicLog2() {} }, null, StandaloneServices.get(IKeybindingService));
    handler.configure({ blockMouse: false });
    const services = { showContextMenu: (delegate: unknown) => handler.showContextMenu(ContextMenuMenuDelegate.transform(delegate, StandaloneServices.get(IMenuService), StandaloneServices.get(IContextKeyService))) };
    const { sign, move } = openers(services, page, { writeText: async (text) => { written.push(text); } });
    const list = () => open?.view.querySelector('.actions-container') as PlainElement | undefined;
    const answers: unknown[] = [];
    for (const step of steps) {
      let handled: boolean | null = null;
      const row = (index: unknown) => list()?.children[index as number] as PlainElement | undefined;
      if (step[0] === 'move') move(step[1], step[2]);
      else if (step[0] === 'sign') sign.tell('mousedown', Object.assign(new PlainMouseEvent(step[1]), { pageX: 33, pageY: 44 }));
      else if (step[0] === 'key' || step[0] === 'withShift') {
        handled = false;
        (page.activeElement as PlainElement).tell('keydown', { keyCode: KEYS[step[1]], key: step[1], ctrlKey: false, shiftKey: step[0] === 'withShift', altKey: false, metaKey: false, preventDefault: () => { handled = true; } });
      } else if (step[0] === 'over') row(step[1])?.tell('mousemove', { movementX: 1, movementY: 1 });
      else if (step[0] === 'down') row(step[1])?.tell('mousedown', new PlainMouseEvent(0));
      else if (step[0] === 'up' || step[0] === 'soonUp') {
        if (step[0] === 'up') await wait(LISTENS_AFTER);
        row(step[1])?.tell('mouseup', new PlainMouseEvent(0));
      } else if (step[0] === 'out') list()?.tell('mouseout', { relatedTarget: null });
      else input.focus();
      await wait(1);
      answers.push({
        sign: sign.html, anchor: open ? anchor : null, handled, written: written.splice(0), hasFocus: page.activeElement === input,
        // Whether it is as wide as a bar of its own is only known in a real page.
        menu: open?.view.seen(/^(?:invisible )?scrollbar|shadow/) ?? null,
      });
    }
    open?.close();
    mock.timers.reset();
    return answers;
  });
}
type Page = Parameters<Parameters<typeof whileOnPage>[1]>[0];

/** The sign beside lines that were deleted, and its menu. The first line of the zone is 100 pixels down the window. */
async function besideDeleted(original: string, lines: [number, number], modified: [number, number], rows: number[], steps: Step[]) {
  // Monaco allows only so many texts at once.
  const model = StandaloneServices.get(IInstantiationService).createInstance(TextModel, original, 'plaintext', TextModel.DEFAULT_CREATION_OPTIONS, null);
  const answers = await play((services, page, clipboard) => {
    const moved = new Emitter();
    const margin = page.createElement('div');
    margin.box = { left: 0, top: 100, width: 40, height: 18 * rows.length };
    const dom = page.createElement('div');
    page.body.append(margin, dom);
    const options: Record<number, unknown> = { 75: 18, 106: true, 147: true };
    const editor = { getOption: (id: number) => options[id], getDomNode: () => dom, onMouseMove: moved.event };
    const diff = { original: new LineRange(...lines), modified: new LineRange(...modified) };
    void new InlineDiffDeletedCodeMargin(() => 'zone', margin, page.createElement('div'), editor, diff, null, { viewLineCounts: rows }, model, services, clipboard);
    const sign = margin.children[0] as PlainElement;
    return {
      sign,
      move: (isOn, down) => {
        moved.fire({ target: { type: isOn ? 5 : 6, detail: { viewZoneId: 'zone' } }, event: { browserEvent: { y: down } } });
        sign.box = { left: 26, top: 100 + parseFloat(sign.styles.get('top') ?? '0'), width: 14, height: 18 };
      },
    };
  }, steps);
  model.dispose();
  return answers;
}

/** A place in the page: which row of the deleted lines, which piece of it or the row itself, and how many characters in. */
type PagePlace = [row: number, piece: number | null, characters: number];
interface PageNode { nodeType: number; textContent: string; parentElement: PageNode | null; previousSibling: PageNode | null; children: PageNode[]; classList: { contains(name: string): boolean }; querySelectorAll(): PageNode[] }

/** What the browser's own selection in deleted lines puts on the clipboard: `copySelection.js`. */
function copyDeleted(original: string, lines: [number, number], column: number | null, selected: [PagePlace, PagePlace]) {
  const model = StandaloneServices.get(IInstantiationService).createInstance(TextModel, original, 'plaintext', { ...TextModel.DEFAULT_CREATION_OPTIONS, detectIndentation: true }, null);
  const { tabSize } = model.getOptions();
  const range = new LineRange(...lines);
  const breaks = rowsOf(model, tabSize, column).createLineBreaksComputer({ getLineContent: (line: number) => model.getLineContent(line), getLineInjectedText: () => null });
  range.forEach((line: number) => breaks.addRequest(line, null));
  const written: string[] = [];
  let isPrevented = false;
  let copy: ((event: { preventDefault(): void }) => void) | undefined;
  const drawn = { innerHTML: '', style: {}, addEventListener: (_name: string, run: typeof copy) => { copy = run; }, removeEventListener() {}, ownerDocument: { getSelection: () => ({ rangeCount: 1, getRangeAt: () => ({ collapsed: false, startContainer: start.node, startOffset: start.offset, endContainer: end.node, endOffset: end.offset }) }) } };
  const result = renderLines(new LineSource(range.mapToLineArray((line: number) => model.tokenization.getLineTokens(line)), breaks.finalize()), new RenderOptions(tabSize, FONT, false, 7, 4, 18, 10, 10000, 'boundary', true, '"liga" off, "calt" off', 14), [], drawn);
  const node = (nodeType: number, className: string, textContent: string, children: PageNode[] = []): PageNode => {
    const own: PageNode = { nodeType, textContent, parentElement: null, previousSibling: null, children, classList: { contains: (name) => className.split(' ').includes(name) }, querySelectorAll: () => children };
    children.forEach((child, index) => Object.assign(child, { parentElement: own, previousSibling: children[index - 1] ?? null }));
    return own;
  };
  const rows = drawn.innerHTML.split('<div ').slice(1).map((row) => node(1, 'view-line', '', [node(1, '', '', [...row.matchAll(/<span(?: class="([^"]*)")?[^>]*>([^<]*)<\/span>/g)].map(([, className, text]) => node(1, className ?? '', text.replace(/&[^;]+;/g, ' '), [])))]));
  node(1, 'view-lines', '', rows);
  const placeOf = ([row, piece, offset]: PagePlace) => {
    if (piece === null) return { node: rows[row], offset };
    const parentElement = rows[row].children[0].children[piece];
    return { node: { nodeType: 3, parentElement }, offset };
  };
  const [start, end] = selected.map(placeOf);
  Object.assign(globalThis, { Node: { TEXT_NODE: 3 } });
  enableCopySelection({ domNode: drawn, renderLinesResult: result, diffEntry: { original: range }, originalModel: model, clipboardService: { writeText: (text: string) => { written.push(text); } } });
  copy?.({ preventDefault: () => { isPrevented = true; } });
  model.dispose();
  return { isPrevented, written };
}

/** The rules of a menu, which is in a part of the page that is shut off. */
export function rulesOfMenu(): string {
  return onPage({ width: 1000, height: 800 }, (page) => {
    const container = page.createElement('div');
    page.body.append(container);
    void new ContextView(container, 3);
    const rulesIn = (element: PlainElement): string[] => (element.tagName === 'STYLE' ? [element.textContent] : (element.children as PlainElement[]).flatMap(rulesIn));
    return [...rulesIn(container), getMenuWidgetCSS(defaultMenuStyles, true)].join('\n');
  });
}

interface Size { width: number; height: number }
/** Where a menu goes that is as large as the browser says in whole pixels, and as it is drawn: `ContextView.doLayout`. */
function placed(window: Size, view: Size, drawn: Size, anchor: { left: number; top: number; width: number; height: number }, ratio: number) {
  const viewport = { top: 0, left: 0, ...window };
  const laidOut = layout2d(viewport, view, anchor, {});
  const { top, left } = alignViewToDevicePixels(laidOut, view, drawn, anchor, viewport, ratio, undefined);
  return [top, left, laidOut.anchorPosition === 0 ? 'bottom' : 'top', laidOut.anchorAlignment === 0 ? 'left' : 'right'];
}

const WRAPPED = 'first\n\tif (ready) { value = other(first, second); }\n\n  a < b && c > d  \nlast one';
const copies: Parameters<typeof copyDeleted>[] = [];
for (const [column, last] of [[null, 1], [16, 0]] as [number | null, number][]) {
  for (const selected of [[[0, 0, 1], [0, 0, 7]], [[0, 0, 0], [1, 0, 0]], [[0, 1, 4], [2, 0, 3]], [[2, last, 2], [0, 1, 1]], [[0, null, 0], [2, null, 1]], [[1, 0, 0], [2, last, 1]]] as [PagePlace, PagePlace][]) {
    copies.push([WRAPPED, [2, 5], column, selected], [WRAPPED.replaceAll('\n', '\r\n'), [2, 5], column, selected]);
  }
}

const TEXT = 'one\ntwo\n\nfour\nfive';
const places: Parameters<typeof placed>[] = [];
for (const ratio of [1, 1.25, 1.5, 2]) {
  for (const [top, left, width, height] of [[100, 50, 1, 2], [560.4, 50.2, 1, 2], [590, 700, 1, 2], [300, 795.5, 2, 2], [30, 10, 2, 2], [598, 799, 2, 2], [555, 639.3, 2, 2], [40, 640, 1, 2]]) {
    places.push([{ width: 800, height: 600 }, { width: 162, height: 34 }, { width: 161.6, height: 34.4 }, { top, left, width, height }, ratio], [{ width: 800, height: 80 }, { width: 200, height: 58 }, { width: 200, height: 58 }, { top, left, width, height }, ratio]);
  }
}

// The next whole pixel is just inside the window, and just outside of it.
for (const height of [34, 34.4]) places.push([{ width: 800, height: 600 }, { width: 162, height: 34 }, { width: 162, height }, { top: 563.7, left: 50, width: 1, height: 2 }, 1]);

export default {
  'beside-deleted': {
    call: besideDeleted,
    inputs: [
      [TEXT, [2, 3], [2, 2], [1], [['move', false, 105], ['move', true, 105], ['sign', 2], ['sign', 0], ['up', 0], ['move', false, 5]]],
      [TEXT, [2, 5], [2, 2], [1, 1, 1], [['move', true, 100], ['move', true, 118], ['move', true, 135.9], ['sign', 0], ['key', 'ArrowDown'], ['key', 'Enter'], ['move', true, 140], ['sign', 0], ['over', 1], ['out'], ['over', 1], ['down', 1], ['soonUp', 1], ['up', 1]]],
      [TEXT.replaceAll('\n', '\r\n'), [2, 5], [2, 4], [1, 3, 1], [['move', true, 153], ['sign', 0], ['key', 'ArrowUp'], ['key', 'Enter'], ['move', true, 175], ['sign', 0], ['key', 'End'], ['key', 'Home'], ['key', 'ArrowUp'], ['key', 'Space'], ['key', 'Escape']]],
      [TEXT, [4, 6], [2, 4], [1, 1], [['move', true, 125], ['sign', 0], ['key', 'KeyA'], ['key', 'Tab'], ['withShift', 'Tab'], ['withShift', 'End'], ['key', 'PageUp'], ['key', 'PageDown'], ['leave'], ['sign', 0], ['key', 'End'], ['key', 'Enter']]],
      [TEXT, [1, 2], [1, 2], [1], [['move', true, 100], ['sign', 0], ['key', 'ArrowDown'], ['key', 'End'], ['key', 'ArrowUp'], ['key', 'Enter']]],
    ] as Parameters<typeof besideDeleted>[],
  },
  'copied-deleted': { call: copyDeleted, inputs: copies },
  'beside-deleted-on-linux': { call: besideDeleted, inputs: [[TEXT, [2, 5], [2, 2], [1, 1, 1], [['move', true, 100], ['sign', 0], ['key', 'PageDown'], ['key', 'PageUp'], ['key', 'End'], ['key', 'Home'], ['key', 'Space']]], [TEXT, [2, 3], [2, 2], [1], [['move', true, 100], ['sign', 0], ['key', 'PageUp'], ['key', 'End'], ['key', 'Space']]]] as Parameters<typeof besideDeleted>[], platform: 'linux' as const },
  'menu-places': { call: placed, inputs: places },
};
