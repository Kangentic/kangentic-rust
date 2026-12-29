// What monaco-editor tells who types into a text that cannot be changed: the box, when it goes, and where it stands.
import './monaco-languages';
import { onPage, type PlainElement, PlainText } from './markup';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { MessageController } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/message/browser/messageController.js';
// @ts-expect-error the same
import { ReadOnlyMessageController } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/readOnlyMessage/browser/contribution.js';
// @ts-expect-error the same
import { ViewContentWidgets } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/contentWidgets/contentWidgets.js';
// @ts-expect-error the same
import purify from '../../../../node_modules/monaco-editor/esm/vs/base/browser/dompurify/dompurify.js';
// @ts-expect-error the same
import { setARIAContainer } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/aria/aria.js';

// It cleans nothing outside a browser, and the texts here have nothing to clean.
Object.assign(purify, { addHook() {}, removeAllHooks() {}, sanitize: (markup: string) => new PlainText(markup, true) });
const { Emitter, Position } = monaco;

type Step = ['type'] | ['move', number, number] | ['moveBeside'] | ['cursor'] | ['escape'];

/** Types at a place, and reads after each step whether the box is there. Then its markup, and what is told aloud. */
function tellReadOnly(line: number, column: number, steps: Step[]) {
  return onPage({ width: 1000, height: 800 }, (page) => {
    const events = Object.fromEntries(['onDidBlurEditorText', 'onDidChangeCursorPosition', 'onDidDispose', 'onDidChangeModel', 'onMouseMove', 'onDidAttemptReadOnlyEdit'].map((name) => [name, new Emitter()]));
    setARIAContainer(page.body);
    let shown: { getDomNode(): PlainElement } | null = null;
    const editor = {
      ...Object.fromEntries(Object.entries(events).map(([name, emitter]) => [name, emitter.event])),
      hasModel: () => true, getPosition: () => new Position(line, column), getOptions: () => ({ get: () => undefined }), getOption: () => ({}),
      revealLinesInCenterIfOutsideViewport() {}, addContentWidget: (widget: typeof shown) => { shown = widget; }, removeContentWidget: () => { shown = null; },
      getContribution: () => controller,
    };
    let isTold = false;
    const controller = new MessageController(editor, { createKey: () => ({ set: (value: boolean) => { isTold = value; }, reset: () => { isTold = false; } }) }, null);
    const readOnly = new ReadOnlyMessageController(editor);
    events.onDidAttemptReadOnlyEdit.fire();
    const markup = (shown as unknown as { getDomNode(): PlainElement }).getDomNode().html;
    const aloud = page.body.html;
    const seen = steps.map((step) => {
      if (step[0] === 'type') events.onDidAttemptReadOnlyEdit.fire();
      else if (step[0] === 'move') events.onMouseMove.fire({ target: { position: new Position(step[1], step[2]) } });
      else if (step[0] === 'moveBeside') events.onMouseMove.fire({ target: { position: null } });
      else if (step[0] === 'cursor') events.onDidChangeCursorPosition.fire({});
      else controller.closeMessage();
      return isTold;
    });
    controller.dispose();
    readOnly.dispose();
    return { markup, aloud, seen };
  });
}

interface Box { left: number; top: number; width: number; height: number }
/**
 * Where a box of a size stands for a row: `row` is its place from the corner of the text and its height. `scrolled` is how
 * far the text is scrolled across, and `margin` how wide its margin is.
 */
function placeBox(window: { width: number; height: number }, editor: Box, row: { left: number; top: number; height: number }, scrolled: number, margin: number, size: { width: number; height: number }, first: 'above' | 'below') {
  return onPage(window, (page) => {
    const view = page.createElement('div');
    view.box = editor;
    const options: Record<number, unknown> = { 169: { contentWidth: editor.width - margin, contentLeft: margin }, 4: true, 51: true };
    const context = {
      addEventHandler() {}, removeEventHandler() {},
      configuration: { options: { get: (id: number) => options[id] } },
      viewModel: { model: { validatePosition: (place: unknown) => place }, coordinatesConverter: { modelPositionIsVisible: () => true, convertModelPositionToViewPosition: (place: unknown) => place } },
    };
    const widgets = new ViewContentWidgets(context, { domNode: view });
    const node = page.createElement('div');
    node.box = { left: 0, top: 0, ...size };
    let side: number | null = null;
    const widget = { allowEditorOverflow: true, getId: () => 'box', getDomNode: () => node, afterRender: (position: number | null) => { side = position; } };
    widgets.addWidget(widget);
    widgets.setWidgetPosition(widget, new Position(1, 1), null, first === 'above' ? [1, 2] : [2, 1], 1);
    const drawing = { scrollLeft: scrolled, scrollTop: 0, bigNumbersDelta: 0, viewportHeight: editor.height, viewportWidth: editor.width - margin, visibleRangeForPosition: () => ({ left: row.left }), getVerticalOffsetForLineNumber: () => row.top, getLineHeightForLineNumber: () => row.height };
    widgets.prepareRender(drawing);
    widgets.render(drawing);
    return { left: node.styles.get('left'), top: node.styles.get('top'), isBelow: side === 2 };
  });
}

const WINDOW = { width: 1200, height: 700 };
const EDITOR = { left: 100, top: 50, width: 500, height: 400 };
const SIZE = { width: 190, height: 34 };
const row = (left: number, top: number) => ({ left, top, height: 18 });
const places = [
  [WINDOW, EDITOR, row(0, 90), 0, 62, SIZE, 'above'], [WINDOW, EDITOR, row(0, 0), 0, 62, SIZE, 'above'], [WINDOW, EDITOR, row(210.4, 180), 30, 62, SIZE, 'above'],
  [WINDOW, { ...EDITOR, top: 20 }, row(10, 0), 0, 62, SIZE, 'above'], [WINDOW, { ...EDITOR, top: 20 }, row(10, 30), 0, 62, SIZE, 'above'], [WINDOW, { ...EDITOR, top: 20 }, row(10, 36), 0, 62, SIZE, 'above'],
  [WINDOW, { ...EDITOR, left: 690 }, row(400, 90), 0, 62, SIZE, 'above'], [WINDOW, { ...EDITOR, left: 5 }, row(0, 90), 100, 62, SIZE, 'above'],
  [WINDOW, { ...EDITOR, left: 690 }, row(400, 90), 0, 62, { width: 1180, height: 34 }, 'above'], [WINDOW, EDITOR, row(900, 90), 0, 62, SIZE, 'above'],
  [{ width: 400, height: 60 }, { ...EDITOR, top: 10 }, row(4, 0), 0, 62, SIZE, 'above'], [WINDOW, EDITOR, row(0, 90), 0, 62, SIZE, 'below'], [WINDOW, { ...EDITOR, top: 300 }, row(0, 330), 0, 62, SIZE, 'below'],
  // The text is scrolled so far that the box would lie to the left of the whole editor.
  [WINDOW, { ...EDITOR, left: 400 }, row(0, 90), 300, 62, SIZE, 'above'],
] as const;

export default {
  'message': {
    call: tellReadOnly,
    inputs: [
      [5, 3, [['move', 6, 1], ['move', 9, 1], ['move', 9, 2]]],
      [5, 3, [['moveBeside'], ['move', 40, 1], ['move', 3, 1], ['move', 2, 1], ['move', 1, 9]]],
      [1, 1, [['cursor'], ['type'], ['escape'], ['type'], ['move', 2, 1], ['type'], ['move', 80, 1], ['move', 60, 1], ['move', 84, 1]]],
      [9, 1, [['move', 1, 1], ['move', 1, 1]]],
    ] as [number, number, Step[]][],
  },
  'message-places': { call: placeBox, inputs: places },
};
