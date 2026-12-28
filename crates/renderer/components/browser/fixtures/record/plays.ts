// Plays steps on the hooks of the Browser pane: `play` of ui-hooks says how. A step's answer is what was written down
// during it. tests/plays.rs plays the same steps on the port.
//
// The page inside the pane answers like the main process does, when a step says so. Its calls are `guest.<name>`.
import { endings, page, play, replaceGlobals, type Scene, type Step } from '../../../../hooks/fixtures/record/page';
import { mount } from '../../../../hooks/fixtures/record/hooks';
import { element, line, OTHER_PAGE, PAGE } from './model';
import { useBrowserAnnotations } from '../../../../../../src/renderer/components/browser/annotations/useBrowserAnnotations';
import type { AnnotationLayerStatus } from '../../../../../../src/renderer/components/browser/annotations/annotationLayerScript';
import { compositeCapture } from '../../../../../../src/renderer/components/browser/captureComposite';
import { closeBrowserForDeadGuest, closeBrowserForTask, forgetUrlOfClosedPage } from '../../../../../../src/renderer/components/browser/close-browser';
import { captureGuestFrameWithRetry, withinTimeout } from '../../../../../../src/renderer/components/browser/guest-capture';
import { MARK_CAPTURE_HOLD_SCRIPT, MARK_CAPTURE_RELEASE_SCRIPT } from '../../../../../../src/renderer/components/browser/inspectScript';
import { chordedStrokeChange, useDrawingOverlay, type Stroke } from '../../../../../../src/renderer/components/browser/useDrawingOverlay';
import { useBrowserUrl } from '../../../../../../src/renderer/components/browser/useBrowserUrl';
import type { WebviewElement } from '../../../../../../src/renderer/components/browser/webview-types';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';

type Calls = Record<string, Record<string, (...values: unknown[]) => Promise<unknown>>>;
const calls = () => (window as unknown as { electronAPI: Calls }).electronAPI;

/** The page inside the pane. The three scripts nobody reads an answer of are over at once, unless a step hangs them. */
function openGuest({ note }: Scene) {
  const listeners: Array<[string, () => void]> = [];
  const hangs = new Set<string>();
  const run = (script: string): Promise<unknown> => {
    const layer = /^(?:window\.__kangenticAnnotations && )?window\.__kangenticAnnotations\.(\w+)\((.*)\);$/.exec(script.trim().split('\n').at(-1) as string);
    // Only the hover leaves a page without a layer as it is. Every other call puts the layer in first.
    if (layer?.[1] === 'hover' ? !script.startsWith('window.') : layer && !script.startsWith('\n')) throw new Error(`${layer?.[1]} does not begin as it should`);
    const name = script === MARK_CAPTURE_HOLD_SCRIPT ? 'hold' : script === MARK_CAPTURE_RELEASE_SCRIPT ? 'release' : layer?.[1] as string;
    if (!['hold', 'release', 'afterPaint'].includes(name)) return calls().guest[name](...(layer?.[2] ? [JSON.parse(layer[2])] : []));
    note('script', name);
    return hangs.has(name) ? new Promise(() => {}) : Promise.resolve(null);
  };
  const webview = {
    addEventListener: (name: string, listener: () => void) => { listeners.push([name, listener]); },
    removeEventListener: (name: string, listener: () => void) => { listeners.splice(listeners.findIndex((known) => known[0] === name && known[1] === listener), 1); },
    executeJavaScript: run,
    capturePage: async () => {
      const dataUrl = await calls().guest.capturePage();
      return { toDataURL: () => dataUrl, getSize: () => ({ width: 800, height: 900 }) };
    },
  };
  return {
    webview: webview as unknown as WebviewElement,
    steps: {
      hang: (name: string) => { hangs.add(name); },
      event: (name: string) => { for (const [known, listener] of [...listeners]) if (known === name) listener(); },
    },
  };
}

/** Writes failures down, and counts the ids. */
function openScene({ note }: Scene) {
  let ids = 0;
  replaceGlobals({ crypto: { randomUUID: () => `id-${(ids += 1)}` } });
  resetRendererFailureReports();
  setRendererFailureSink((_error, tags) => { note('report', tags.area, tags.op); });
  endings.push(() => setRendererFailureSink(null));
}

type AnnotationsProps = Parameters<typeof useBrowserAnnotations>[0];

export const annotations = (steps: Step[]) => play(steps, (scene) => {
  const { note } = scene;
  openScene(scene);
  const guest = openGuest(scene);
  let bar: ReturnType<AnnotationsProps['getBarRect']> = null;
  let props: AnnotationsProps = {
    taskId: 'task', projectId: 'project', webviewRef: { current: guest.webview }, currentUrl: PAGE, zoomFactor: 1, hidden: false, getBarRect: () => bar,
  };
  const mounted = mount(useBrowserAnnotations, props);
  const now = () => mounted.result();
  // A Send goes on with what it was made with, whatever is drawn meanwhile.
  let held = now().refreshStatus;
  return {
    ...guest.steps,
    draw: (change: Partial<AnnotationsProps>) => { props = { ...props, ...change }; mounted.update(props); },
    bar: (rect: typeof bar) => { bar = rect; },
    unmount: mounted.unmount,
    add: (selector: string, pendingNote: string) => now().addElement(element(selector), pendingNote),
    stroke: (stroke: Stroke, pendingNote: string) => now().addOverlayStroke(stroke, () => { note('takes the note'); return pendingNote; }),
    undo: () => now().undo(),
    next: () => now().next(),
    select: (id: string) => now().select(id),
    note: (id: string, text: string) => now().changeNote(id, text),
    remove: (id: string) => now().remove(id),
    'remove-item': (id: string, item: string) => now().removeOne(id, item),
    'hover-annotation': (id: string | null) => now().setHoveredAnnotationId(id),
    'hover-item': (id: string | null) => now().setHoveredItemId(id),
    clear: () => now().clearAll(),
    'clear-sent': (ids: string[]) => now().clearSent(new Set(ids)),
    send: (latest: AnnotationLayerStatus | null) => note('sends', now().sendInputs(latest), now().viewportOf(latest)),
    refresh: () => now().refreshStatus().then((status) => note('refreshed', status)),
    hold: () => { held = now().refreshStatus; },
    'refresh-held': () => held().then((status) => note('refreshed', status)),
    show: () => note('shows', now().rows, now().session.activeId, [...now().currentAnnotationIds()], now().hasAnnotations, now().sendableCount),
  };
});

type Items = AnnotationLayerStatus['items'];
const status = (items: Items = {}, change: Partial<AnnotationLayerStatus> = {}): AnnotationLayerStatus => ({ scrollX: 0, scrollY: 0, width: 800, height: 600, url: PAGE, items, ...change });
const seen = { onPage: true, inViewport: true };
const gone = { onPage: false, inViewport: false };

const annotated = (id: string, change = {}) => ({ id, note: `Note ${id}`, url: PAGE, items: [{ id: `${id}-item`, kind: 'element' as const, element: element(`#${id}`) }], captureId: null, ...change });
const draft = { version: 1, annotations: [annotated('a'), annotated('b', { url: OTHER_PAGE })], activeId: 'a' };

const start: Step = ['wait', 0];
const show: Step = ['show'];
const loads = (value: unknown): Step => ['answer', 'browser.loadAnnotations', value];
const answer = (name: string, value: unknown): Step => ['answer', `guest.${name}`, value];
const draws = (value: unknown): Step => answer('render', value);
const captures = (picture = 'AAAA'): Step => answer('capturePage', `data:image/png;base64,${picture}`);
const saved: Step = ['answer', 'browser.saveAnnotations', undefined];
const keeps = (id: string): Step => ['answer', 'browser.saveAnnotationCapture', id];
/** Nothing on disk, and one annotation with an element. */
const one: Step[] = [start, loads(null), ['add', '#a', 'first']];

export const annotationPlays: [Step[]][] = [
  // What was read is not written back. A change is saved half a second after the last one.
  [[start, show, loads(draft), show, draws(status({ 'a-item': gone })), show, ['wait', 600], ['note', 'a', 'x'], ['wait', 499], ['note', 'a', 'xy'], ['wait', 499], ['wait', 1], saved, show]],
  [[start, loads(null), ['wait', 600], ['add', '#a', 'typed before'], ['wait', 500], show]],
  [[start, loads({ version: 1, annotations: [], activeId: null }), ['wait', 600], ['add', '#a', ''], ['wait', 500], ['undo'], ['wait', 500], ['answer', 'browser.discardAnnotations', undefined]]],
  // A draft that cannot be read stays on the disk.
  [[start, ['fail', 'browser.loadAnnotations', 'unreadable'], ['wait', 600], ['add', '#a', ''], ['wait', 500], ['fail', 'browser.saveAnnotations', 'the disk is full'], ['clear'], ['fail', 'browser.discardAnnotations', 'gone']]],
  // What the user did first wins over the draft.
  [[start, ['add', '#mine', ''], ['wait', 600], loads(draft), show, ['wait', 500]]],
  // The pane goes, or gets another task, while a save waits.
  [[...one, ['wait', 100], ['unmount'], ['wait', 1000]]],
  [[...one, ['wait', 100], ['draw', { taskId: 'other' }], show, ['wait', 1000], loads(draft), show, ['draw', { projectId: null }], show, loads(null), ['add', '#b', ''], ['wait', 500]]],
  [[start, ['draw', { taskId: 'other' }], loads(draft), show, loads(null), show]],
  // One picture for each item, and one for all that came while the last was taken.
  [[
    ...one, draws(status()), ['next'], ['add', '#b', ''], draws(status()), draws(status()), ['next'], ['add', '#c', ''], draws(status()), draws(status()), captures(), keeps('first'), show,
    captures('BBBB'), keeps('second'), show, ['wait', 500],
  ]],
  // The next picture takes the place of the last one only when the page did not move.
  [[
    ...one, draws(status()), captures(), keeps('first'), ['next'], ['add', '#b', ''], draws(status()), draws(status({}, { scrollY: 0.4 })), captures(), keeps('second'), show,
    ['next'], ['add', '#c', ''], draws(status()), draws(status({}, { scrollY: 0.5 })), captures(), keeps('third'), show, ['add', '#d', ''], draws(null), show,
  ]],
  [[...one, draws(status()), captures(), ['fail', 'browser.saveAnnotationCapture', 'no disk'], show, ['add', '#b', ''], draws(status()), captures(), keeps('first'), show]],
  // Four tries, half a second apart.
  [[...one, draws(status()), captures(''), ['wait', 499], ['wait', 1], ['fail', 'guest.capturePage', 'gone'], ['wait', 500], ['wait', 3000], ['wait', 500], captures(''), ['wait', 5000], show]],
  [[...one, ['hang', 'hold'], ['hang', 'afterPaint'], draws(status()), ['wait', 2999], ['wait', 1], ['wait', 499], ['wait', 1], captures(), keeps('first'), show]],
  // Another page, another width and a scroll to the side are other views too.
  ...[{ url: OTHER_PAGE }, { width: 801 }, { height: 601 }, { scrollX: 1 }].map((change): [Step[]] => [[
    ...one, draws(status()), captures(), keeps('first'), ['next'], ['add', '#b', ''], draws(status()), draws(status({}, change)), captures(), keeps('second'), show,
  ]]),
  // Clear, and another task, while a picture is taken or kept.
  [[...one, draws(status()), ['add', '#b', ''], draws(status()), ['clear'], show, captures(), ['wait', 5000], ['add', '#c', ''], show, draws(status()), captures(), ['clear'], keeps('late'), show]],
  [[...one, draws(status()), captures(''), ['clear'], ['wait', 1000]]],
  [[...one, draws(status()), ['draw', { taskId: 'other' }], captures(), show]],
  // An answer that comes after the marks changed again shows nothing, and the item gets its picture from the next.
  [[...one, ['add', '#b', ''], draws(status({ 'id-2': gone })), show, draws(status({ 'id-2': seen, 'id-3': gone })), show]],
  // A click on a badge.
  [[
    start, loads({ ...draft, annotations: [annotated('a'), annotated('b')] }), answer('nextBadgeClick', { activate: 2 }), show, answer('nextBadgeClick', { activate: 9 }), answer('nextBadgeClick', { activate: 1 }), show,
    answer('nextBadgeClick', null), ['event', 'dom-ready'], ['fail', 'guest.nextBadgeClick', 'navigated'], ['event', 'did-navigate-in-page'], ['event', 'did-navigate'], ['remove', 'a'], answer('nextBadgeClick', { activate: 1 }),
    ['unmount'],
  ]],
  // The pointer in the list. The marks are sent again only for what the page draws.
  [[
    start, ['hover-annotation', 'a'], loads(draft), ['hover-annotation', 'b'], ['hover-item', 'a-item'], ['note', 'a', 'typing'], ['bar', { x: 10, y: 20, width: 100, height: 31 }], ['draw', { zoomFactor: 1.25 }],
    ['draw', { hidden: true }], ['draw', { currentUrl: OTHER_PAGE }], ['draw', { hidden: false, zoomFactor: 0 }], ['remove-item', 'a', 'a-item'], ['hover-annotation', null], ['hover-annotation', 'missing'], show,
  ]],
  // A stroke, in the page's own pixels.
  [[
    start, loads(null), ['stroke', [], 'not used'], ['stroke', line(10, 20, 30, 41), 'typed'], answer('scroll', { x: 10, y: 20.26 }), show, ['draw', { zoomFactor: 1.5 }], ['stroke', line(10, 20, 30, 41), 'not used'], answer('scroll', { x: 0, y: 100 }),
    show, ['stroke', line(-1, -0.25, 3.35, 4), ''], ['fail', 'guest.scroll', 'gone'], ['stroke', line(1, 2, 3, 4), ''], answer('scroll', null), show, ['wait', 500],
  ]],
  [[start, loads(null), ['next'], show, ['next'], ['add', '#a', ''], ['next'], show, ['select', 'id-1'], show, ['undo'], show, ['wait', 500]]],
  // What was sent goes, and what came meanwhile stays.
  [[...one, ['wait', 500], ['clear-sent', ['missing']], ['next'], ['add', '#b', ''], ['clear-sent', ['id-1']], show, ['wait', 500], ['clear-sent', ['id-3']], show, ['wait', 500]]],
  [[start, loads(draft), ['select', 'a'], ['clear-sent', ['b']], show, ['wait', 500]]],
  // The active one was sent, so the last that stays is active.
  [[start, loads({ ...draft, annotations: [annotated('a'), annotated('b'), annotated('c')] }), ['clear-sent', ['a']], show, ['wait', 500]]],
  // Send. Numbers stay as the badges have them.
  [[
    start, loads({ version: 1, annotations: [annotated('a'), { ...annotated('b'), note: ' ', items: [] }, annotated('c'), annotated('d', { url: OTHER_PAGE }), annotated('e', { items: [], captureId: 'kept' })], activeId: 'a' }),
    ['send', null], ['send', status({ 'a-item': seen, 'c-item': gone, 'd-item': seen }, { scrollY: 12.5 })], ['refresh'], draws(status()), draws(status({ 'a-item': seen })), ['refresh'], ['wait', 2999], ['wait', 1], ['refresh'], ['fail', 'guest.render', 'gone'], show,
  ]],
  [[start, loads(null), ['refresh'], ['send', null]]],
  // What is marked after a Send began is not in its picture. The zoom, the hover and the bar are those of now.
  [[
    start, loads(draft), ['hold'], ['add', '#late', ''], ['draw', { hidden: true, zoomFactor: 2, currentUrl: OTHER_PAGE }], ['hover-annotation', 'a'], ['bar', { x: 10, y: 20, width: 100, height: 31 }], ['refresh-held'],
    ['clear'], ['refresh-held'],
  ]],
  [[start, loads(null), ['hold'], ['add', '#late', ''], ['refresh-held']]],
];

type UrlProps = { taskId: string; projectId: string | null; refreshToken: number };
export const urls = (steps: Step[]) => play(steps, ({ note }) => {
  let props: UrlProps = { taskId: 'task', projectId: 'project', refreshToken: 0 };
  const mounted = mount(({ taskId, projectId, refreshToken }: UrlProps) => useBrowserUrl(taskId, projectId, refreshToken), props);
  const says = (work: Promise<void>) => { void work.then(() => note('done'), (error: Error) => note('failed', error.message)); };
  return {
    draw: (change: Partial<UrlProps>) => { props = { ...props, ...change }; mounted.update(props); },
    unmount: mounted.unmount,
    'for-task': (url: string) => says(mounted.result().saveForTask(url)),
    'for-project': (url: string) => says(mounted.result().saveForProject(url)),
    'clear-task': () => says(mounted.result().clearTaskOverride()),
    record: (url: string) => mounted.result().recordNavigation(url),
    show: () => {
      const { loading, effectiveUrl, source, projectDefault, taskOverride } = mounted.result();
      note('shows', { loading, effectiveUrl, source, projectDefault, taskOverride });
    },
  };
});

const found = (projectDefault: string | null, taskOverride: string | null): Step => ['answer', 'browser.getUrls', { projectDefault, taskOverride }];
export const urlPlays: [Step[]][] = [
  [[start, show, found('http://project/', null), show, ['record', 'http://a/'], show, ['answer', 'browser.setTaskUrl', undefined], show, ['record', 'http://a/'], ['record', ''], ['record', 'http://b/'], ['fail', 'browser.setTaskUrl', 'x'], show, ['record', 'http://b/']]],
  // Reading again never shows the waiting screen, and finding nothing changes nothing.
  [[start, found(null, 'http://task/'), ['draw', { refreshToken: 1 }], show, found(null, null), show, ['draw', { projectId: null }], show, ['fail', 'browser.getUrls', 'x'], show, ['draw', { taskId: 'other' }], found('http://p/', ''), show]],
  // The first one can find nothing, or fail.
  [[start, found(null, null), show, ['draw', { refreshToken: 1 }], show, found('http://p/', null), show]],
  [[start, ['fail', 'browser.getUrls', 'x'], show, ['draw', { refreshToken: 1 }], show, ['draw', { refreshToken: 2 }], found('http://late/', null), show, found('http://p/', null), show]],
  [[start, ['unmount'], found('http://p/', null), show]],
  [[
    start, found('http://p/', 'http://t/'), ['clear-task'], show, ['answer', 'browser.clearTaskUrl', undefined], show, ['clear-task'], ['fail', 'browser.clearTaskUrl', 'x'], ['for-task', 'http://n/'], ['answer', 'browser.setTaskUrl', undefined], show,
    ['for-task', 'http://m/'], ['fail', 'browser.setTaskUrl', 'x'], show,
  ]],
  // Another task: what is saved from here on is its own.
  [[start, found('http://p/', 'http://t/'), ['draw', { taskId: 'other', projectId: 'second' }], ['for-task', 'http://n/'], ['clear-task'], ['record', 'http://o/']]],
  [[
    start, found(null, null), ['for-project', 'http://p/'], ['answer', 'config.getProjectOverrides', null], ['answer', 'config.setProjectOverrides', { persisted: true }], show,
    ['for-project', 'http://q/'], ['answer', 'config.getProjectOverrides', { browser: { zoom: 2, defaultUrl: 'http://p/' }, agent: { a: 1 } }], ['fail', 'config.setProjectOverrides', 'x'], show, ['for-project', 'http://r/'], ['fail', 'config.getProjectOverrides', 'y'],
  ]],
  // A setting somebody wrote by hand.
  ...['ab', ['a', { b: 1 }], 7, null].map((browser): [Step[]] => [[
    start, found(null, null), ['for-project', 'http://p/'], ['answer', 'config.getProjectOverrides', { agent: 1, browser, theme: 'dark' }], ['answer', 'config.setProjectOverrides', { persisted: true }],
  ]]),
];

export const drawing = (steps: Step[]) => play(steps, (scene) => {
  const { note } = scene;
  replaceGlobals({ ResizeObserver: class { observe() {} disconnect() {} } });
  const nothing = () => {};
  const context = { clearRect: nothing, beginPath: nothing, moveTo: nothing, lineTo: nothing, stroke: nothing };
  const canvas = {
    getContext: () => context, getBoundingClientRect: () => ({ left: 10, top: 20, width: 400, height: 300 }),
    setPointerCapture: (id: number) => note('captures', id), releasePointerCapture: (id: number) => note('releases', id),
  };
  const host = {
    onStrokeStart: () => note('starts'),
    onStrokeEnd: (stroke: Stroke) => calls().host.takes(stroke) as Promise<void>,
    onClick: (point: unknown) => note('clicks', point),
    onHover: (point: unknown) => note('hovers', point),
    onMiddleDrag: (...values: unknown[]) => note('drags', ...values),
  };
  const mounted = mount(useDrawingOverlay, { enabled: true, ...host });
  mounted.result().canvasRef.current = canvas as unknown as HTMLCanvasElement;
  return {
    enable: (enabled: boolean) => mounted.update({ enabled, ...host }),
    pointer: (type: string, button: number, buttons: number, x: number, y: number) => {
      const { onPointerDown, onPointerMove, onPointerUp, onPointerCancel, onPointerLeave } = mounted.result().handlers;
      const handlers: Record<string, unknown> = { pointerdown: onPointerDown, pointermove: onPointerMove, pointerup: onPointerUp, pointercancel: onPointerCancel, pointerleave: onPointerLeave };
      (handlers[type] as (event: object) => void)({ type, pointerId: 7, button, buttons, clientX: x, clientY: y });
    },
    show: () => note('shows', mounted.result().strokes),
  };
});

const pointer = (type: string, button: number, buttons: number, x: number, y: number): Step => ['pointer', `pointer${type}`, button, buttons, x, y];
const move = (x: number, y: number, buttons = 1): Step => pointer('move', -1, buttons, x, y);
const taken: Step = ['answer', 'host.takes', undefined];
export const drawingPlays: [Step[]][] = [
  // A click, and the ways a press is none.
  [[pointer('move', -1, 0, 60, 70.5), pointer('down', 0, 1, 60, 70), move(62, 72), pointer('up', 0, 0, 62, 72), pointer('down', 0, 1, 60, 70), pointer('cancel', 0, 0, 60, 70), pointer('down', 0, 1, 60, 70), pointer('leave', -1, 1, 60, 70), pointer('up', 0, 0, 60, 70), show]],
  // Strokes. Each shows until it is taken.
  [[
    pointer('down', 0, 1, 60, 70), move(64, 70), show, move(80, 90), move(81, 91), show, pointer('up', 0, 0, 81, 91), show, pointer('down', 0, 1, 10, 20), move(100, 100), show, taken, show, pointer('leave', -1, 1, 100, 100), move(120, 120, 0), show, taken, show,
  ]],
  [[pointer('down', 0, 1, 60, 70), move(80, 90), pointer('cancel', -1, 0, 80, 90), taken, show]],
  // The middle button scrolls, and wins over a press.
  [[pointer('down', 1, 4, 60, 70), move(65, 60, 4), move(66, 60, 4), pointer('up', 1, 0, 66, 60), move(70, 70, 0), pointer('down', 0, 1, 60, 70), pointer('down', 1, 5, 60, 70), move(90, 90, 5), pointer('up', 1, 1, 90, 90), move(91, 91), pointer('up', 0, 0, 91, 91), show]],
  [[pointer('down', 2, 2, 60, 70), move(65, 60, 2), pointer('up', 2, 0, 65, 60)]],
  // The left button beside another one goes down and up in moves.
  [[pointer('down', 3, 8, 60, 70), pointer('move', 0, 9, 60, 70), move(80, 90, 9), pointer('move', 0, 8, 81, 91), show, taken, pointer('move', 0, 9, 60, 70), pointer('move', 0, 8, 60, 70), pointer('up', 3, 0, 60, 70)]],
  // Off, also in the middle of a stroke, which then stays for good.
  [[
    ['enable', false], pointer('move', -1, 0, 60, 70), pointer('down', 0, 1, 60, 70), pointer('leave', -1, 0, 60, 70), ['enable', true], pointer('down', 0, 1, 60, 70), move(80, 90), ['enable', false], move(90, 95), pointer('up', 0, 0, 90, 95), show, ['enable', true],
    pointer('down', 0, 1, 30, 30), move(50, 50), pointer('up', 0, 0, 50, 50), taken, show,
  ]],
];

const LEFT = 1;
const BACK = 8;
type Chorded = Parameters<typeof chordedStrokeChange>;
export const chorded = (pressed: Chorded[0], button: number, buttons: number) => chordedStrokeChange(pressed, { button, buttons });
export const chordedInputs: Parameters<typeof chorded>[] = [false, true].flatMap((pressed) => [-1, 0, 1, 3].flatMap((button) => [0, LEFT, BACK, BACK | LEFT].map((buttons): Parameters<typeof chorded> => [pressed, button, buttons])));

export const picture = (steps: Step[]) => play(steps, (scene) => {
  const { note } = scene;
  const guest = openGuest(scene);
  replaceGlobals({ Image: class { onload = () => {}; set src(_dataUrl: string) { queueMicrotask(() => this.onload()); } } });
  page.createElement = () => {
    const strokes: Stroke[] = [];
    const context = {
      // What the port hands over when there is nothing to draw.
      lineWidth: 3,
      drawImage: () => {}, beginPath: () => strokes.push([]), stroke: () => {},
      moveTo: (x: number, y: number) => strokes.at(-1)?.push({ x, y }), lineTo: (x: number, y: number) => strokes.at(-1)?.push({ x, y }),
    };
    const canvas = { width: 0, height: 0, getContext: () => context, toDataURL: () => { note('draws', canvas.width, canvas.height, context.lineWidth, strokes); return 'data:image/png;base64,DRAWN'; } };
    return canvas;
  };
  const says = (work: Promise<unknown>) => { void work.then((value) => note('gives', value), (error: Error) => note('failed', error.message)); };
  return {
    ...guest.steps,
    capture: (attempts: number) => says(captureGuestFrameWithRetry(guest.webview, attempts).then((frame) => frame && frame.dataUrl)),
    within: (limit: number) => says(withinTimeout(calls().guest.works(), limit)),
    composite: (strokes: Stroke[], width: number, height: number) => says(compositeCapture({ webview: guest.webview, strokes, overlayWidth: width, overlayHeight: height })),
  };
});

const blank = captures('');
export const picturePlays: [Step[]][] = [
  // The cases of the original's own test.
  [[['capture', 1], ['wait', 2999], ['wait', 1]]],
  [[['capture', 3], ['wait', 3000], ['wait', 500], ['wait', 3000], ['wait', 500], ['wait', 2999], ['wait', 1]]],
  [[['capture', 3], ['wait', 3500], captures(''), answer('capturePage', 'data:image/png;base64,'), ['wait', 500], answer('capturePage', 'data:image/png;base64,AAAA')]],
  [[['capture', 3], ['fail', 'guest.capturePage', 'guest went away'], ['wait', 5000]]],
  [[['within', 3000], answer('works', 'selected'), ['within', 3000], ['wait', 3000], ['within', 10], ['fail', 'guest.works', 'x']]],
  // An outline that cannot be held off holds up nothing for long.
  [[['hang', 'hold'], ['hang', 'release'], ['capture', 1], ['wait', 499], ['wait', 1], captures()]],
  // Send's picture.
  [[['composite', [], 400, 300], captures(), ['composite', [line(10, 20, 30, 40), [], [{ x: 1, y: 2 }]], 400, 300], captures(), ['composite', [line(10, 20, 30, 40)], 0, 300], captures(), ['composite', [line(10, 20, 30, 40)], 1000, 1000], captures()]],
  [[['composite', [], 400, 300], blank, ['wait', 500], blank, ['wait', 500], blank, ['composite', [], 1, 1], ['fail', 'guest.capturePage', 'gone']]],
];

export const closing = (steps: Step[]) => play(steps, ({ note }) => {
  const usual = useSessionStore.getState();
  endings.push(() => useSessionStore.setState(usual, true));
  const now = () => useSessionStore.getState();
  return {
    has: (open: string[], held: string[], guests: [string, number][], offscreen: string[]) => {
      useSessionStore.setState({ browserOpenTasks: new Set(open), browserHeldTasks: new Set(held), browserGuestTasks: new Map(guests), browserOffscreenTasks: new Set(offscreen) });
    },
    close: (taskId: string, projectId: string | null) => closeBrowserForTask(taskId, projectId).then(() => note('closed')),
    dead: (taskId: string) => closeBrowserForDeadGuest(taskId),
    forget: (taskId: string, projectId: string | null) => forgetUrlOfClosedPage(taskId, projectId).then(() => note('forgotten')),
    show: () => note('shows', [...now().browserOpenTasks], [...now().browserHeldTasks]),
  };
});

export const closingPlays: [Step[]][] = [
  [[['has', ['a', 'b'], [], [['a', 7]], []], ['close', 'a', 'project'], show, ['answer', 'browser.closePaneByUser', undefined], show]],
  [[['has', ['a'], [], [['a', 7]], []], ['close', 'a', 'project'], ['has', ['a'], [], [], ['a']], ['fail', 'browser.closePaneByUser', 'x'], show, ['fail', 'browser.closeOffscreenSurface', 'x'], show]],
  [[['has', [], ['a'], [], ['a']], ['close', 'a', null], ['answer', 'browser.closeOffscreenSurface', true], show]],
  [[['has', ['a'], ['b'], [], []], ['close', 'a', null], show, ['close', 'b', null], show, ['close', 'c', null], show]],
  [[['has', ['a'], ['b'], [['a', 7]], ['a']], ['dead', 'a'], show, ['dead', 'b'], show, ['forget', 'a', null], ['answer', 'browser.clearTaskUrl', undefined], ['forget', 'a', 'project'], ['fail', 'browser.clearTaskUrl', 'x']]],
];
