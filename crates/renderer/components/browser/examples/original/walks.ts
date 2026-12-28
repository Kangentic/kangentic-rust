// What `scripts/port-walk.ts` goes through, in the original and in the port: the Browser pane, with the clicks and keys
// of its tests in `tests/ui/`.
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';

/** What the page inside the pane does by itself, or answers from now on. */
export interface GuestState {
  /** It tells this. `dom-ready` makes it a page that answers. */
  event?: 'dom-ready' | 'did-navigate' | 'did-navigate-in-page' | 'did-stop-loading' | 'render-process-gone' | 'close' | 'destroyed';
  reason?: string;
  url?: string;
  id?: number;
  back?: boolean;
  forward?: boolean;
  /** So many of its next pictures are empty. */
  noPixels?: number;
  /** What the next clicks in Mark mode find. */
  picks?: Array<Record<string, unknown> | null>;
  pickError?: string | null;
  /** Which annotations it finds, as the layer says it. */
  onPage?: Record<string, { onPage: boolean; inViewport: boolean }>;
}

/** What the main process tells every window. The members of `given` are in the order of the listener's parameters. */
export interface Push { name: string; given: Record<string, unknown> }

const ok = (value: unknown) => ({ ok: value });
const PAGE = 'http://localhost:5173/shop';
const urls = (taskOverride: string | null, projectDefault: string | null = null) => ok({ projectDefault, taskOverride });
const main: Answers = {
  'browser.ensureJar': ok(null),
  'browser.getUrls': urls(PAGE),
  'browser.loadAnnotations': ok(null),
  'browser.saveAnnotations': ok(null),
  'browser.saveAnnotationCapture': ok('capture-1'),
  'browser.discardAnnotations': ok(null),
  'browser.setTaskUrl': ok(null),
  'browser.clearTaskUrl': ok(null),
  'browser.registerPane': ok(null),
  'browser.unregisterPane': ok(null),
  'browser.setPaneVisibility': ok(null),
  'browser.setPaneWidgetSize': ok(null),
  'browser.getViewportOverride': ok(null),
  'browser.clearViewportOverride': ok(true),
  'browser.closePaneByUser': ok(null),
  'browser.closeOffscreenSurface': ok(true),
  'browser.captureAndSend': ok({ filePath: 'shot.png' }),
  'config.getProjectOverrides': ok(null),
  'config.setProjectOverrides': ok({ persisted: true }),
};

const guest = (state: GuestState): Step => ({ set: { guest: state } });
const push = (name: string, given: Record<string, unknown>): Step => ({ set: { push: { name, given } } });
const ready: Step[] = [guest({ event: 'dom-ready', url: PAGE }), guest({ event: 'did-stop-loading' })];
const drive = (active: boolean, reason: string | null = null, webContentsId = 7) => push('onAgentInput', { webContentsId, active, reason });
const running: State = { sessions: [{ id: 's1', taskId: 't1', projectId: 'p1', status: 'running', pid: 1, shell: 'pwsh', cwd: 'C:\\Users\\dev\\shop', startedAt: '2026-11-02T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null }], activity: { s1: 'thinking' } };

const pane = (name: string, steps: Step[], more: Partial<Walk> = {}): Walk => ({
  name, draw: 'pane', steps, moves: true, ...more, answers: { ...main, ...more.answers },
});
/** On a page that has loaded. */
const loaded = (name: string, steps: Step[], more: Partial<Walk> = {}): Walk => pane(name, [...ready, ...steps], more);

const picked = (selector: string, accessibleName: string) => ({
  selector, tagName: 'BUTTON', classes: [], role: 'button', accessibleName, rect: { x: 10, y: 10, width: 80, height: 30 }, computedStyles: {}, outerHTML: '', ancestors: [],
});
const mark: Step = { click: 'browser-inspect-toggle' };
/** A press on the page that does not travel. */
const press: Step[] = [{ down: 'browser-overlay', button: 0 }, { up: true, on: 'browser-overlay' }];
const pick = (selector: string, name: string): Step[] => [guest({ picks: [picked(selector, name)] }), ...press];
const draw = (...points: Array<[number, number]>): Step[] => [
  { down: 'browser-overlay', button: 0 }, ...points.map((moveTo): Step => ({ moveTo, on: 'browser-overlay' })), { up: true, on: 'browser-overlay' },
];

const annotation = (id: string, note: string, items: unknown[] = [], url = PAGE, captureId: string | null = null) => ({ id, note, url, items, captureId });
const drawing = (id: string) => ({ id, kind: 'drawing', strokes: [[{ x: 10, y: 10 }, { x: 80, y: 40 }]] });
const element = (id: string, name: string) => ({ id, kind: 'element', element: picked(`#${id}`, name) });
const draft = (activeId: string, ...annotations: unknown[]): Answers => ({ 'browser.loadAnnotations': ok({ version: 1, activeId, annotations }) });

const opening: Walk[] = [
  pane('opens: waits for the address, for the sign-ins, for the page', [
    { answers: main }, { set: { props: { cwd: 'C:\\Users\\dev' } } }, guest({ event: 'dom-ready', url: PAGE }), guest({ event: 'did-stop-loading' }),
  ], { answers: { 'browser.getUrls': { ...urls(PAGE), after: 120 }, 'browser.ensureJar': { ...ok(null), after: 300 } } }),
  pane('opens: a sign-in that never comes', [{ wait: 3100 }, ...ready], { answers: { 'browser.ensureJar': { ...ok(null), after: 60_000 } } }),
  pane('opens: a page that never says it has loaded', [guest({ event: 'dom-ready', url: PAGE }), { wait: 2600 }]),
  pane('opens: a sign-in that fails', ready, { answers: { 'browser.ensureJar': { error: 'no jar' } } }),
  pane('opens: the address cannot be read', [], { answers: { 'browser.getUrls': { error: 'no file' } } }),
  pane('opens: on the address of the project', ready, { answers: { 'browser.getUrls': urls(null, PAGE) } }),
  pane('opens: on a clicked link', ready, { state: { link: { t1: { url: 'http://localhost:9999/clicked', id: 5 } } } }),
  pane('opens: learns its project late, and keeps it', [
    { set: { props: { projectId: 'p1' } } }, { set: { props: { projectId: 'p2' } } }, ...ready,
  ], { props: { projectId: null } }),
  pane('empty: types an address', [
    { focus: 'browser-empty-state-input' }, { click: 'browser-empty-state-open' }, { focus: 'browser-empty-state-input' }, { type: 'localhost:4000' }, { click: 'browser-empty-state-open' }, ...ready,
  ], { answers: { 'browser.getUrls': urls(null) } }),
  pane('empty: takes a quick pick', [{ click: 'css:[data-testid^="browser-quick-pick-"]' }], { answers: { 'browser.getUrls': urls(null) } }),
  pane('empty: takes a clicked link', [
    { set: { link: { t1: { url: 'http://localhost:9999/clicked', id: 6 } } } }, ...ready,
  ], { answers: { 'browser.getUrls': urls(null) } }),
];

const toolbar: Walk[] = [
  loaded('address: types one', [{ focus: 'browser-url-input' }, { type: 'localhost:4000/new' }, { key: 'Enter' }, guest({ event: 'did-navigate', url: 'http://localhost:4000/new' })]),
  loaded('address: no address', [{ focus: 'browser-url-input' }, { type: 'http://[' }, { key: 'Enter' }, { type: 'ftp://files' }, { key: 'Enter' }, { type: '' }, { key: 'Enter' }]),
  loaded('address: does not open', [{ focus: 'browser-url-input' }, { type: 'localhost:1' }, { key: 'Enter' }], { answers: { 'guest.loadURL': { error: 'ERR_CONNECTION_REFUSED' } } }),
  pane('address: before the page is there', [{ focus: 'browser-url-input' }, { type: 'localhost:4000' }, { key: 'Enter' }, ...ready]),
  loaded('address: another pane saved one for the task', [
    { answers: { 'browser.getUrls': urls('http://localhost:4000/saved', 'http://localhost:4000') } }, { set: { refreshTokens: { other: 1 } } }, { set: { refreshTokens: { t1: 1 } } },
  ]),
  loaded('history: goes back and forward', [
    { moveOn: 'css:[data-testid="browser-url-form"] button@1' }, { wait: 600 },
    guest({ event: 'did-navigate', url: `${PAGE}/2`, back: true }), { click: 'css:[data-testid="browser-url-form"] button@1' },
    guest({ event: 'did-navigate-in-page', url: PAGE, back: false, forward: true }), { click: 'css:[data-testid="browser-url-form"] button@2' },
    { click: 'css:[data-testid="browser-url-form"] button@3' },
  ]),
  loaded('history: a page that is no web page is not kept', [guest({ event: 'did-navigate', url: 'about:blank' })]),
  loaded('pin: saves the address for the project', [
    { moveOn: 'browser-pin-project' }, { wait: 600 }, { click: 'browser-pin-project' }, guest({ event: 'did-navigate', url: `${PAGE}/2` }),
  ], { answers: { 'config.getProjectOverrides': ok({ theme: 'light', browser: { defaultUrl: 'http://localhost:1' } }) } }),
  loaded('pin: is the project address already', [{ moveOn: 'browser-pin-project' }, { wait: 600 }], { answers: { 'browser.getUrls': urls(PAGE, PAGE) } }),
  loaded('pin: cannot be saved', [
    { click: 'browser-pin-project' }, { answers: { 'config.getProjectOverrides': { error: 'no file' } } }, { click: 'browser-pin-project' },
  ], { answers: { 'config.setProjectOverrides': { error: 'The disk is full.' } } }),
  pane('zoom: before the page is there', [{ click: 'browser-zoom-in' }, { click: 'browser-zoom-reset' }, ...ready, { click: 'browser-zoom-in' }]),
  loaded('zoom: steps, and goes back to 100%', [
    { click: 'browser-zoom-in' }, { click: 'browser-zoom-in' }, { click: 'browser-zoom-reset' }, { click: 'browser-zoom-out' }, { moveOn: 'browser-zoom-in' }, { wait: 600 },
  ]),
  loaded('zoom: at its ends', [
    push('onZoomChanged', { factor: 5, webContentsId: 7 }), { moveOn: 'browser-zoom-in' }, { wait: 600 }, { click: 'browser-zoom-in' },
    push('onZoomChanged', { factor: 0.25, webContentsId: 7 }), { moveOn: 'browser-zoom-out' }, { wait: 600 },
    push('onZoomChanged', { factor: 2, webContentsId: 8 }),
  ]),
  loaded('viewport: an agent sets one, and the user takes it back', [
    push('onViewportOverride', { webContentsId: 8, override: { mechanism: 'device-emulation', requested: { width: 320, height: 600 }, measured: { width: 320, height: 600 }, deviceScaleFactor: 1, appliedAt: '2026-11-02T09:00:00.000Z' } }),
    push('onViewportOverride', { webContentsId: 7, override: { mechanism: 'device-emulation', requested: { width: 390, height: 844 }, measured: { width: 391, height: 845 }, deviceScaleFactor: 2, appliedAt: '2026-11-02T09:00:00.000Z' } }),
    { moveOn: 'browser-viewport-chip' }, { wait: 600 }, { click: 'browser-viewport-reset' }, push('onViewportOverride', { webContentsId: 7, override: null }),
  ]),
  loaded('viewport: was there before the pane', [], {
    answers: { 'browser.getViewportOverride': ok({ mechanism: 'window-resize', requested: { width: 800, height: 600 }, measured: { width: 800, height: 600 }, deviceScaleFactor: 1, appliedAt: '2026-11-02T09:00:00.000Z' }) },
  }),
  loaded('viewport: on a page that is zoomed', [
    push('onZoomChanged', { factor: 1.5, webContentsId: 7 }),
    push('onViewportOverride', { webContentsId: 7, override: { mechanism: 'device-emulation', requested: { width: 390, height: 844 }, measured: { width: 390, height: 844 }, deviceScaleFactor: 1, appliedAt: '2026-11-02T09:00:00.000Z' } }),
    { moveOn: 'browser-viewport-chip' }, { wait: 600 },
  ]),
  loaded('viewport: the answer comes after the news', [
    push('onViewportOverride', { webContentsId: 7, override: { mechanism: 'device-emulation', requested: { width: 390, height: 844 }, measured: { width: 390, height: 844 }, deviceScaleFactor: 1, appliedAt: '2026-11-02T09:00:00.000Z' } }), { wait: 600 },
  ], { answers: { 'browser.getViewportOverride': { ...ok(null), after: 500 } } }),
  loaded('closes: by its button', [{ moveOn: 'browser-close' }, { wait: 600 }, { click: 'browser-close' }]),
  loaded('closes: the main process refuses', [{ click: 'browser-close' }], { answers: { 'browser.closePaneByUser': { error: 'gone' } } }),
  pane('narrow', ready, { width: 320 }),
  pane('wide', ready, { width: 1100 }),
];

const page: Walk[] = [
  loaded('page: another page in the same pane', [guest({ id: 9, event: 'dom-ready' }), guest({ event: 'dom-ready' })]),
  loaded('page: another session keeps it', [{ set: { props: { sessionId: 's2' } } }, { set: { props: { visibility: 'hidden' } } }, { set: { props: { visibility: 'showing' } } }]),
  loaded('page: stays while its window shows another project', [
    { answers: { 'browser.getUrls': urls(null) } }, { set: { props: { projectId: 'p2' } } }, { set: { props: { projectId: 'p1' } } },
  ]),
  loaded('page: crashes and comes back', [
    guest({ event: 'render-process-gone', reason: 'oom' }), { click: 'browser-pane-crashed-reload' }, guest({ event: 'dom-ready' }),
    guest({ event: 'render-process-gone', reason: 'crashed' }),
  ]),
  loaded('page: closes itself', [guest({ event: 'close' }), guest({ event: 'destroyed' })]),
  loaded('page: ends', [guest({ event: 'destroyed' }), guest({ event: 'destroyed' })]),
  pane('page: closes itself before it was there', [guest({ event: 'close' }), guest({ event: 'destroyed' })]),
  loaded('page: a link clicked in the terminal', [
    { set: { link: { t1: { url: 'http://localhost:9999/clicked', id: 5 } } } }, { set: { link: { other: { url: PAGE, id: 6 } } } },
  ]),
  loaded('page: a link that does not open', [{ set: { link: { t1: { url: 'http://localhost:1', id: 5 } } } }], { answers: { 'guest.loadURL': { error: 'ERR_CONNECTION_REFUSED' } } }),
];

const keys: Walk[] = [
  loaded('keys: reload', [{ focus: 'browser-url-input' }, { key: 'F5' }, { press: 'page' }, { key: 'F5' }]),
  loaded('keys: only while the pointer or the focus is in the pane', [
    { key: 'Mod+=' }, { key: 'Mod+Shift+C' }, { focus: 'browser-zoom-reset' }, { key: 'Mod+=' }, { key: 'Mod+-' }, { key: 'Mod+-' }, { key: 'Mod+0' }, { key: 'Mod+Shift+C' },
    { press: 'page' }, { hover: 'browser-pane' }, { key: 'Mod+=' },
  ]),
  loaded('keys: not in a field, but Mark is in a note', [
    { focus: 'browser-url-input' }, { key: 'Mod+Shift+C' }, { key: 'Mod+=' }, { focus: 'browser-note-input' }, { key: 'Mod+Shift+C' }, { key: 'Mod+Shift+C' },
  ]),
  loaded('keys: Escape ends Mark', [mark, { key: 'Escape' }, { key: 'Escape' }]),
  loaded('keys: Escape while the user is elsewhere', [mark, { press: 'page' }, { key: 'Escape' }]),
  loaded('keys: Mark pressed in the page', [
    push('onPaneShortcut', { webContentsId: 8, actionId: 'browser.inspect' }), push('onPaneShortcut', { webContentsId: 7, actionId: 'browser.inspect' }),
  ]),
];

const marking: Walk[] = [
  loaded('mark: elements and strokes join one annotation, and Enter starts the next', [
    mark, ...pick('#save', 'Save'), ...pick('#cancel', 'Cancel'), ...draw([30, 10], [60, 25], [90, 40]), { type: 'Swap these two' }, { key: 'Enter' }, { wait: 500 },
  ]),
  loaded('mark: nothing under the point', [mark, ...press]),
  loaded('mark: the page fails', [mark, guest({ pickError: 'Script failed' }), ...press]),
  loaded('mark: a picture that is empty at first', [guest({ noPixels: 2 }), mark, ...pick('#save', 'Save'), { wait: 1500 }]),
  loaded('mark: the pointer over the page', [
    mark, { moveTo: [10, 20], on: 'browser-overlay', isFree: true }, { moveTo: [30, 40], on: 'browser-overlay', isFree: true }, mark,
  ]),
  loaded('mark: the wheel and the middle button', [
    mark, { wheel: [0, 120], on: 'browser-overlay' }, { wheel: [40, -30], on: 'browser-overlay' }, { wheel: [0, -100], on: 'browser-overlay', mod: true },
    { wheel: [0, 100], on: 'browser-overlay', mod: true }, { down: 'browser-overlay', button: 1 }, { moveTo: [0, 10], on: 'browser-overlay' },
    { moveTo: [5, 30], on: 'browser-overlay' }, { up: true, on: 'browser-overlay' },
  ]),
  loaded('mark: a pixel is a click, and more is a stroke', [
    mark, guest({ picks: [picked('#save', 'Save')] }), ...draw([1, 0]), ...draw([20, 5], [40, 30]),
  ]),
  loaded('mark: on a page that is zoomed', [push('onZoomChanged', { factor: 2, webContentsId: 7 }), mark, ...pick('#save', 'Save'), ...draw([20, 5], [40, 30])]),
  loaded('mark: the pointer over a page that is zoomed', [
    push('onZoomChanged', { factor: 2, webContentsId: 7 }), mark, { moveTo: [10, 20], on: 'browser-overlay', isFree: true }, { moveTo: [31, 45], on: 'browser-overlay', isFree: true },
  ]),
  loaded('mark: a stroke that Mark ends', [mark, { down: 'browser-overlay', button: 0 }, { moveTo: [30, 10], on: 'browser-overlay' }, { key: 'Escape' }, { up: true, on: 'browser-overlay' }]),
  loaded('mark: a note that was there', [{ focus: 'browser-note-input' }, { type: 'The header is too tall' }, mark, ...draw([30, 10], [60, 25])]),
  loaded('mark: undo with the button', [mark, ...pick('#a', 'A'), ...pick('#b', 'B'), { click: 'annotation-undo' }, { click: 'annotation-undo' }]),
  loaded('mark: undo with the key, not in a note with text', [
    mark, ...pick('#a', 'A'), ...pick('#b', 'B'), { type: 'keep' }, { key: 'Mod+z' }, { type: '' }, { key: 'Mod+z' },
  ]),
  loaded('bar: goes to another corner', [mark, { down: 'annotation-bar-grip' }, { moveTo: [-400, 60] }, { moveTo: [-500, 420] }, { up: true }]),
  loaded('bar: is where it was left', [mark], { state: { corner: ['kng-annotation-bar-corner:p1', 'bottom-left'] } }),
  loaded('bar: is not where a broken setting says', [mark], { state: { corner: ['kng-annotation-bar-corner:p1', 'middle'] } }),
  loaded('bar: without a project', [mark, { down: 'annotation-bar-grip' }, { moveTo: [-400, 60] }, { moveTo: [-500, 420] }, { up: true }], { props: { projectId: null } }),
  loaded('bar: its tips', [{ moveOn: 'browser-inspect-toggle' }, { wait: 600 }, { moveOn: 'annotation-bar-grip' }, { wait: 600 }]),
];

const three = draft('r2', annotation('r0', 'row 0', [element('save', 'Save')]), annotation('r1', 'row 1', [drawing('d1')]), annotation('r2', 'row 2'));
const full = draft('a19', ...Array.from({ length: 20 }, (_, index) => annotation(`a${index}`, `note ${index}`, [drawing(`i${index}`)])));
const named = (id: string, role?: string, accessibleName?: string) => ({ id, kind: 'element', element: { ...picked(`#${id}`, ''), role, accessibleName } });
const list: Walk[] = [
  loaded('list: comes back, and leaves the focus', [], { answers: draft('kept', annotation('kept', 'From before the restart')) }),
  loaded('list: opens its items, and one goes', [
    { click: 'annotation-items-1' }, { hover: 'annotation-row-1' }, { hover: 'annotation-item-save' }, { click: 'annotation-item-remove-save' }, { click: 'annotation-items-1' },
  ], { answers: draft('one', annotation('one', 'Both', [element('save', 'Save'), element('cancel', 'Cancel'), drawing('d1')])) }),
  loaded('list: its open items are a part of its row and its pane', [
    { click: 'annotation-items-1' }, { hover: 'annotation-item-list-1' }, { click: 'annotation-item-remove-save' }, { key: 'Mod+=' },
  ], { answers: draft('two', annotation('one', 'Both', [element('save', 'Save'), drawing('d1')]), annotation('two', 'Next')) }),
  loaded('list: what its items are called', [{ click: 'annotation-items-1' }], {
    answers: draft('one', annotation('one', '', [
      named('long', 'link', 'A name that goes on for more than the forty letters there is room for'), named('blank', 'button', '  '), named('none'),
      { id: 'two', kind: 'drawing', strokes: [[{ x: 10, y: 10 }], [{ x: 80, y: 40 }]] },
    ])),
  }),
  loaded('list: its items close', [
    { click: 'annotation-items-1' }, { hover: 'annotation-item-list-1' }, { hover: 'annotation-item-save' }, { key: 'Escape' }, { wait: 300 }, { click: 'annotation-items-1' }, { press: 'browser-pane' }, { wait: 300 },
  ], { answers: three }),
  loaded('list: a removed one closes up the numbers', [
    { hover: 'annotation-row-2' }, { hover: 'annotation-row-1' }, { moveOn: 'annotation-remove-1' }, { wait: 600 }, { click: 'annotation-remove-1' }, { click: 'annotation-remove-1' }, { click: 'annotation-remove-1' },
  ], { answers: three }),
  loaded('list: folds and clears', [{ click: 'annotation-header' }, { click: 'annotation-header' }, { click: 'annotation-new' }, { click: 'annotation-clear' }], { answers: three }),
  loaded('list: folded while Mark is on', [mark, { click: 'annotation-header' }, mark], { answers: three }),
  loaded('list: goes to another row', [{ click: 'annotation-number-1' }, { focus: 'annotation-note-2' }, { type: 'changed' }, { key: 'Enter' }, { wait: 500 }], { answers: three }),
  loaded('list: 20 is the most', [{ focus: 'annotation-note-20' }, { key: 'Enter' }, { moveOn: 'annotation-header' }, { wait: 600 }], { answers: full }),
  loaded('list: not on this page', [guest({ onPage: { save: { onPage: true, inViewport: false }, d1: { onPage: false, inViewport: false } } }), guest({ event: 'did-navigate', url: `${PAGE}/2` }), guest({ event: 'dom-ready' })], { answers: three }),
  loaded('list: the page no longer has it, and then has it', [
    guest({ onPage: { save: { onPage: false, inViewport: false } } }), guest({ event: 'dom-ready' }), guest({ onPage: { save: { onPage: true, inViewport: true } } }), guest({ event: 'dom-ready' }),
    { click: 'browser-send' },
  ], { answers: three }),
  loaded('list: in a short pane', [{ set: { props: { height: 330 } } }, { set: { props: { height: 700 } } }], { answers: three }),
  loaded('list: cannot be read', [], { answers: { 'browser.loadAnnotations': { error: 'no file' } } }),
];

const sending: Walk[] = [
  loaded('send: a note alone', [{ focus: 'browser-note-input' }, { type: 'Look at this' }, { key: 'Shift+Enter' }, { key: 'Enter' }]),
  loaded('send: nothing typed', [{ click: 'browser-send' }]),
  loaded('send: fails and keeps all, then lands', [
    mark, ...pick('#save', 'Save'), { type: 'Make this primary' }, { click: 'browser-send' }, { answers: { 'browser.captureAndSend': ok({ filePath: 'shot.png' }) } }, { click: 'browser-send' },
  ], { answers: { 'browser.captureAndSend': { error: "The agent's terminal is not running." } } }),
  loaded('send: with the key, and plain Enter sends nothing', [
    mark, ...pick('#save', 'Save'), { type: 'Make this primary' }, { key: 'Enter' }, { focus: 'annotation-note-1' }, { key: 'Mod+Enter' },
  ]),
  loaded('send: what is added meanwhile stays', [
    mark, ...pick('#first', 'First'), { type: 'Sent one' }, { click: 'browser-send' }, { click: 'annotation-new' }, ...pick('#second', 'Second'), { wait: 900 },
  ], { answers: { 'browser.captureAndSend': { ...ok({ filePath: 'shot.png' }), after: 900 } } }),
  loaded('send: with strokes on the picture', [mark, ...draw([30, 10], [60, 25], [90, 40]), { click: 'browser-send' }]),
  loaded('send: with what is selected in the page', [{ focus: 'browser-note-input' }, { type: 'This' }, { key: 'Enter' }], { answers: { 'guest.selection': ok(' the \n cart ') } }),
  loaded('send: the page fails when asked what is selected', [{ focus: 'browser-note-input' }, { type: 'This' }, { key: 'Enter' }], { answers: { 'guest.selection': { error: 'Script failed' } } }),
  loaded('send: the page never says what is selected', [{ focus: 'browser-note-input' }, { type: 'This' }, { key: 'Enter' }, { wait: 6000 }], { answers: { 'guest.selection': { ...ok('late'), after: 60_000 } } }),
  loaded('send: the page has no picture', [guest({ noPixels: 99 }), { focus: 'browser-note-input' }, { type: 'See' }, { key: 'Enter' }, { wait: 12_000 }]),
];

const agent: Walk[] = [
  loaded('agent: drives, and stops by itself', [drive(true, 'checking the cart'), drive(false), { wait: 1500 }, drive(true, 'checking the cart'), drive(false), { wait: 5200 }], { state: running }),
  loaded('agent: gives no reason, and the user stops it', [drive(true), { set: { interrupted: 's1' } }], { state: running }),
  loaded('agent: gives an empty reason', [drive(true, '')], { state: running }),
  loaded('agent: goes idle', [drive(true, 'checking'), { set: { activity: { s1: 'idle' } } }], { state: running }),
  loaded('agent: drives another page', [drive(true, 'checking', 8)], { state: running }),
  loaded('agent: while the user marks', [mark, ...draw([30, 10], [60, 25]), drive(true, 'checking'), drive(false), { wait: 5200 }], { state: running }),
  loaded('agent: with the bar in a bottom corner', [drive(true, 'filling in the longest form there is on this page, field by field')], { state: { ...running, corner: ['kng-annotation-bar-corner:p1', 'bottom-right'] } }),
];

export const walks: Walk[] = [...opening, ...toolbar, ...page, ...keys, ...marking, ...list, ...sending, ...agent];
