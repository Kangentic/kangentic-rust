// Asks the routes of the original inspection server, with a window made of a script, and writes down each
// answer as it goes over the wire and every command the window got.
//
// The recorder refuses `http`, so a route is called the way `handleRequest` calls it. What `handleRequest`
// does itself (the order of the routes and their gates) is proven with the cases of the original's tests,
// and so are the screenshots, which ask Electron for the window of a page.
import { mock } from 'node:test';
import type { BrowserWindow } from 'electron';
import { attachDebugger } from '../../../../src/devtools/main/cdp';
import { closeNativeContextMenu, showNativeContextMenu } from '../../../../src/main/native-context-menu';
// @ts-expect-error The recorder exports it too.
import { ring } from '../../../../src/main/pty/terminal-trace';

type Json = null | boolean | number | string | Json[] | { [key: string]: Json | undefined };

/** How the window answers a command. The first rule that fits and has turns left wins. The rest get `{}`, and an
 * expression `{ result: {} }`, which is `undefined`. */
interface Rule {
  on: string;
  /** Text the parameters have to hold. */
  holds?: string;
  value?: Json;
  refuse?: string;
  never?: boolean;
  afterMs?: number;
  times?: number;
}

interface Sessions {
  rows?: Json[];
  raw?: Record<string, string>;
  /** `null` for one that cannot be read. */
  frames?: Record<string, string | null>;
  pipeline?: Json[];
  activity?: Record<string, Json>;
  /** Reads that fail: `dimensions`, `raw`, `pipeline`. */
  broken?: string[];
}

interface Scene {
  ask: string;
  /** The text of the request's body. */
  body?: string;
  rules?: Rule[];
  noWindow?: boolean;
  isUnsafe?: boolean;
  sessions?: Sessions;
  /** The ids of the projects the app knows. No context at all without it. */
  projects?: string[];
  projectId?: string;
  root?: string;
  /** Lines the page wrote, a time after the one before. */
  console?: Array<{ afterMs: number; message: Json }>;
  trace?: Json[];
  /** Opens a native menu a time after the mouse does this, or before anything with `before`. */
  menu?: { on: string; afterMs: number; kind: 'image' | 'edit'; labels: string[] };
  files?: Record<string, string>;
}

const START = Date.parse('2026-01-01T00:00:00.000Z');
/** No scene takes longer. */
const LONGEST_MS = 70_000;

type Route = (options: object, window: BrowserWindow | null, url: URL, response: object) => unknown;
/** The original server. It looks for files while it loads, so it loads inside a case, where files are in memory. */
let routes: Record<string, (...values: unknown[]) => unknown>;
const ofApp = (name: string): Route => (options, _window, url, response) => routes[name](options, url, response);
const ofAppAlone = (name: string): Route => (options, _window, _url, response) => routes[name](options, response);
const ofWindow = (name: string): Route => (_options, window, url, response) => routes[name](window, url, response);
const GET: Record<string, Route> = {
  '/pty-pipeline': ofAppAlone('respondPtyPipeline'),
  '/terminal-state': ofAppAlone('respondTerminalState'),
  '/terminal-forensics': ofApp('respondTerminalForensics'),
  '/logs': ofApp('respondLogs'),
  '/crashes': ofApp('respondCrashes'),
  '/ipc-log': ofApp('respondIpcLog'),
  '/engine-state': ofApp('respondEngineState'),
  '/renderer-state': ofAppAlone('respondRendererState'),
  '/store-state': ofApp('respondStoreState'),
  '/console': ofApp('respondConsole'),
  '/dom': ofWindow('respondDom'),
  '/computed-style': ofWindow('respondComputedStyle'),
  '/bounding-box': ofWindow('respondBoundingBox'),
  '/query-all': ofWindow('respondQueryAll'),
  '/bounding-box-all': ofWindow('respondBoundingBoxAll'),
  '/react-component': ofWindow('respondReactComponent'),
  '/react-tree': ofWindow('respondReactTree'),
  '/react-recent-renders': ofWindow('respondReactRecentRenders'),
  '/mutations': ofWindow('respondMutations'),
};

const drain = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

async function answer(scene: Scene): Promise<object> {
  routes = (await import('../../../../src/devtools/main/inspection-server')) as unknown as typeof routes;
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START });
  try {
    const at = (): number => Date.now() - START;
    let commands: Json[] = [];
    const written: Json[] = [];
    const ingested: Json[] = [];
    const listeners: Array<(...args: unknown[]) => void> = [];
    const rules = (scene.rules ?? []).map((rule) => ({ ...rule, left: rule.times ?? Number.POSITIVE_INFINITY }));
    const advance = async (milliseconds: number): Promise<void> => {
      for (let elapsed = 0; elapsed < milliseconds; elapsed += 1) {
        await drain();
        mock.timers.tick(1);
      }
      await drain();
    };
    const openMenu = (): void => {
      const { kind, labels } = scene.menu!;
      const items = labels.flatMap((label) => [{ type: 'normal', label }, { type: 'separator', label: '' }]);
      showNativeContextMenu({ items, popup: () => {}, closePopup: () => {} } as never, kind);
    };
    const send = async (method: string, params: Json): Promise<unknown> => {
      const text = JSON.stringify(params ?? null);
      const rule = rules.find((candidate) => candidate.left > 0 && candidate.on === method && text.includes(candidate.holds ?? ''));
      if (!rule) return method === 'Runtime.evaluate' ? { result: {} } : {};
      rule.left -= 1;
      if (rule.never) return new Promise(() => {});
      if (rule.afterMs !== undefined) await new Promise((resolve) => setTimeout(resolve, rule.afterMs));
      if (rule.refuse !== undefined) throw new Error(rule.refuse);
      return rule.value ?? {};
    };
    const window = {
      isDestroyed: () => false,
      webContents: {
        isDestroyed: () => false,
        getZoomFactor: () => 1,
        isLoadingMainFrame: () => false,
        on: () => {},
        off: () => {},
        debugger: {
          attach: () => {},
          detach: () => {},
          on: (event: string, listener: (...args: unknown[]) => void) => { if (event === 'message') listeners.push(listener); },
          removeListener: () => {},
          sendCommand: (method: string, params?: Json) => {
            commands.push([method, params ?? null]);
            if (method === 'Input.dispatchMouseEvent' && (params as { type: string }).type === scene.menu?.on) {
              setTimeout(openMenu, scene.menu.afterMs);
            }
            return send(method, params ?? null);
          },
        },
      },
    } as unknown as BrowserWindow;
    attachDebugger(window);
    await drain();
    commands = [];
    for (const line of scene.console ?? []) {
      await advance(line.afterMs);
      for (const listener of listeners) listener({}, 'Console.messageAdded', { message: line.message }, '');
    }
    if (scene.menu?.on === 'before') {
      openMenu();
      await advance(scene.menu.afterMs);
    }
    ring.splice(0, ring.length, ...(scene.trace ?? []));

    const held = scene.sessions;
    const read = <Value>(name: string, value: Value): Value => {
      if (held?.broken?.includes(name)) throw new Error('pty host restarting');
      return value;
    };
    const sessions = held && {
      listSessions: () => Object.keys(held.activity ?? {}).map((id) => ({ id })),
      getTerminalDimensions: async () => read('dimensions', held.rows ?? []),
      getRawScrollback: async (id: string) => read('raw', held.raw?.[id] ?? ''),
      getSerializedFrame: async (id: string) => {
        const frame = held.frames?.[id];
        if (typeof frame !== 'string') throw new Error(`no frame of ${id}`);
        return frame;
      },
      getPipelineStats: async () => read('pipeline', held.pipeline ?? []),
      write: (id: string, data: string) => { written.push([id, data]); },
      telemetry: {
        activityEngine: { getStatsSnapshot: (id: string) => held.activity?.[id] ?? null },
        ingestEvents: (id: string, events: Json[]) => { ingested.push([id, events]); },
      },
    };
    const known = scene.projects && { projectRepo: { getById: (id: string) => (scene.projects!.includes(id) ? { id, path: '/repo' } : undefined) } };
    const options = {
      getMainWindow: () => (scene.noWindow ? null : window),
      getEvalEnabled: () => scene.isUnsafe ?? false,
      getSessionManager: () => sessions ?? null,
      getProjectRoot: () => scene.root ?? null,
      getIpcContext: () => known ?? null,
      getProjectId: () => scene.projectId ?? null,
    };

    let reply: { at: number; status: number; text: string } | undefined;
    const response = {
      statusCode: 0,
      setHeader: () => {},
      end(text?: string) { reply = { at: at(), status: this.statusCode, text: text ?? '' }; },
    };
    const [method, target] = scene.ask.split(' ');
    const url = new URL(target, 'http://127.0.0.1');
    const request = {
      on: (event: string, listener: (chunk?: Buffer) => void) => {
        if (event === 'data' && scene.body) listener(Buffer.from(scene.body));
        if (event === 'end') setImmediate(listener);
      },
    };
    const run = async (): Promise<unknown> => (method === 'GET'
      ? GET[url.pathname](options, window, url, response)
      : routes.handlePostRequest(`${method} ${url.pathname}`, options, window, request, response));
    run().catch((error: Error) => routes.respondError(response, 500, 'internal-error', error.message));
    for (let elapsed = 0; reply === undefined && elapsed < LONGEST_MS; elapsed += 1) {
      await drain();
      if (reply === undefined) mock.timers.tick(1);
    }
    if (reply === undefined) throw new Error(`port-record: no answer to ${scene.ask}`);
    // How long a step took is this computer's own.
    const text = reply.text.replace(/"durationMs":[\d.e-]+/g, '"durationMs":0');
    return { ...reply, text, commands, written, ingested };
  } finally {
    closeNativeContextMenu();
    mock.timers.reset();
  }
}

const post = (path: string, body: Json, more: Partial<Scene> = {}): Scene => ({ ask: `POST ${path}`, body: JSON.stringify(body), ...more });
const get = (target: string, more: Partial<Scene> = {}): Scene => ({ ask: `GET ${target}`, ...more });
/** What an expression that holds this text gives. */
const says = (holds: string, value?: Json, more: Partial<Rule> = {}): Rule => ({ on: 'Runtime.evaluate', holds, value: { result: { value } }, ...more });
const throws = (holds: string, text: string): Rule => ({ on: 'Runtime.evaluate', holds, value: { result: {}, exceptionDetails: { text: 'Uncaught', exception: { description: text } } } });

const box = (x: number, y: number): Json => ({ model: { content: [x, y, x + 40, y, x + 40, y + 20, x, y + 20], padding: [x, y], border: [], margin: [], width: 40, height: 20 } });
/** One element that any selector finds. */
const ELEMENT: Rule[] = [
  { on: 'DOM.getDocument', value: { root: { nodeId: 1 } } },
  { on: 'DOM.querySelector', value: { nodeId: 5 } },
  { on: 'DOM.querySelectorAll', value: { nodeIds: [5] } },
  { on: 'DOM.getOuterHTML', value: { outerHTML: '<p title="a">Ready &amp; <b>set</b></p>' } },
  { on: 'DOM.getBoxModel', value: box(10, 30.5) },
];
const NOTHING: Rule[] = [ELEMENT[0], { on: 'DOM.querySelector', value: { nodeId: 0 } }, { on: 'DOM.querySelectorAll', value: { nodeIds: [] } }];
const HIDDEN = says('document.visibilityState', 'hidden');
const VISIBLE = says('document.visibilityState', 'visible');
const on = (...rules: Rule[]): Partial<Scene> => ({ rules });
const found = (...rules: Rule[]): Partial<Scene> => ({ rules: [...rules, ...ELEMENT] });
const lost = (...rules: Rule[]): Partial<Scene> => ({ rules: [...rules, ...NOTHING] });

const PAGE: Scene[] = [
  get('/renderer-state', { noWindow: true }),
  get('/renderer-state', on(says('__kangenticPreviewSnapshot', { z: 1, a: ['é'] }))),
  get('/renderer-state', on(says('__kangenticPreviewSnapshot', null))),
  get('/renderer-state', on(throws('__kangenticPreviewSnapshot', 'Error: gone'))),
  get('/renderer-state', on({ on: 'Runtime.evaluate', refuse: 'target closed' })),
  get('/store-state'),
  get('/store-state?store='),
  get('/store-state?store=board', { noWindow: true }),
  get('/store-state?store=board', on(says('__kangenticPreviewStoreState', { tasks: [] }))),
  get('/store-state?store=it%27s%20%22x%22%5C&path=a.0.b%0A', on(says('__kangenticPreviewStoreState', 'text'))),
  get('/store-state?store=board&path=tasks', on(says('__kangenticPreviewStoreState', null))),
  ...['no store', 5, null, { a: 1 }].map((error) => get('/store-state?store=nope', on(says('__kangenticPreviewStoreState', { __error: error })))),
  get('/store-state?store=board', on(throws('__kangenticPreviewStoreState', 'TypeError: x'))),
  get('/dom', found()),
  get('/dom?selector=', lost()),
  get('/dom?selector=%23a&includeBox=true', found()),
  get('/dom?selector=text%3DSave&includeBox=yes', found()),
  get('/dom?selector=p&includeBox=true', found({ on: 'DOM.getBoxModel', refuse: 'Could not compute box model.' })),
  get('/dom?selector=p&includeBox=true', found({ on: 'DOM.getBoxModel', value: { model: { content: [40, 10, 0, 50.25, -40, 10, 0, -30], width: 1, height: 1 } } })),
  get('/dom?selector=.none', lost()),
  get('/dom?selector=p', { rules: [ELEMENT[0], ELEMENT[1], { on: 'DOM.getOuterHTML', value: {} }] }),
  get('/computed-style'),
  get('/computed-style?selector=p', found({ on: 'CSS.getComputedStyleForNode', value: { computedStyle: [{ name: 'z-index', value: 'auto' }, { name: 'color', value: 'red' }] } })),
  get('/computed-style?selector=p', lost()),
  get('/bounding-box?selector='),
  get('/bounding-box?selector=p', found()),
  get('/bounding-box?selector=p', lost()),
  get('/query-all?limit=5'),
  get('/query-all?selector=li', on(says('', { count: 0, elements: [] }))),
  ...['0', '-2', 'abc', '7px', '5000', '2.9'].map((limit) => get(`/query-all?selector=text*%3Dadd&includeHtml=true&limit=${limit}`, on(says('', { count: 1 })))),
  get('/query-all?selector=li', on(says('', null))),
  get('/query-all?selector=li', on(throws('', 'SyntaxError: bad selector'))),
  get('/bounding-box-all'),
  get('/bounding-box-all?selector=aria%3DClose', on(says('', { count: 2 }))),
  get('/react-component'),
  get('/react-component?selector=%23a', on(says('bridge.query', { name: 'Card' }))),
  get('/react-component?selector=%23a', on(says('bridge.query', null))),
  get('/react-component?selector=%23a', on(throws('bridge.query', 'Error: x'))),
  get('/react-tree', on(says('bridge.tree', [1]))),
  get('/react-tree?rootSelector=&maxDepth=50'),
  get('/react-tree?rootSelector=%23root&maxDepth=3', on(throws('bridge.tree', 'Error: x'))),
  get('/react-recent-renders', on(says('bridge.recentRenders', [{ at: 1 }]))),
  get('/react-recent-renders?limit=1000'),
  ...['', '?sinceMs=', '?sinceMs=250.9', '?sinceMs=-5', '?sinceMs=soon'].map((query) => get(`/mutations${query}`, on(says('__kangenticPreviewMutations', [])))),
  get('/mutations', on(throws('__kangenticPreviewMutations', 'Error: x'))),
];

const LINES = [
  { afterMs: 5, message: { level: 'log', text: 'one' } },
  { afterMs: 10, message: { level: 'error', text: 'two', url: 'app://index.html', line: 4 } },
  { afterMs: 10, message: { level: 'warning', text: 'three' } },
];
const CONSOLE: Scene[] = [
  get('/console', { noWindow: true }),
  ...['', '?limit=600'].map((query) => get(`/console${query}`, { console: Array.from({ length: 510 }, (_, index) => ({ afterMs: 0, message: { level: 'log', text: String(index) } })) })),
  ...['', '?limit=1', '?limit=0', '?level=all', '?level=error', '?level=', '?since=2026-01-01T00:00:00.015Z', '?since=2027'].map((query) => get(`/console${query}`, { console: LINES })),
];

const FORM = found(VISIBLE);
const mouse = (on: string, afterMs: number): Partial<Scene> => ({ menu: { on, afterMs, kind: 'image', labels: ['Copy Image'] } });
const INPUT: Scene[] = [
  ...['', ' \n', '{', 'null', '5', '[]', '"text"'].map((body) => ({ ask: 'POST /click', body })),
  { ask: 'POST /nothing', body: '{}' },
  post('/click', { selector: '#a' }, FORM),
  post('/click', { selector: '#a' }, found(HIDDEN)),
  post('/click', { selector: '#a' }, found({ on: 'Runtime.evaluate', holds: 'visibilityState', refuse: 'gone' })),
  post('/click', { selector: '' }, lost(HIDDEN)),
  post('/click', { selector: '#a', button: 'middle' }, FORM),
  ...['up', null, 1].map((button) => post('/click', { selector: '#a', button }, FORM)),
  post('/click', { selector: '#a', button: 'right' }, FORM),
  post('/click', { selector: '#a', button: 'right' }, { ...FORM, ...mouse('mouseReleased', 20) }),
  post('/click', { selector: '#a', button: 'right' }, { ...FORM, ...mouse('mousePressed', 1) }),
  post('/click', { selector: '#a', button: 'right' }, { ...FORM, ...mouse('before', 40) }),
  post('/click', { selector: '#a', button: 'right' }, { ...found({ on: 'DOM.querySelector', value: { nodeId: 5 }, afterMs: 400 }), ...mouse('mouseReleased', 30) }),
  post('/click', { x: 10, y: 20.5 }, on(VISIBLE)),
  post('/click', { x: 10, y: 20.5, coordSpace: null }, on(HIDDEN)),
  post('/click', { x: 10, y: 20.5, coordSpace: 'viewport', button: 'right' }, { ...on(HIDDEN), ...mouse('mouseReleased', 2) }),
  ...['image', 'else', 5].map((coordSpace) => post('/click', { x: 10, y: 21, coordSpace }, on(VISIBLE, says('devicePixelRatio', 1.5), { on: 'Page.getLayoutMetrics', value: { cssVisualViewport: { clientWidth: 800, clientHeight: 600 }, cssLayoutViewport: { clientWidth: 800, clientHeight: 600 }, cssContentSize: { width: 800, height: 600 } } }))),
  post('/click', { x: 10, y: 21, coordSpace: 'image' }, on({ on: 'Page.getLayoutMetrics', refuse: 'gone' }, { on: 'Runtime.evaluate', refuse: 'gone' })),
  post('/click', { x: 10 }),
  post('/click', { x: '1', y: 2 }),
  post('/type', { text: 5 }),
  post('/type', { text: 'aé' }, on(VISIBLE)),
  post('/type', { text: '' }, on(HIDDEN)),
  ...[true, 1, 'no', 0, '', null, []].map((clearFirst) => post('/type', { text: 'a', selector: '#a', clearFirst }, FORM)),
  post('/type', { text: 'a', selector: '#a' }, lost()),
  post('/keypress', {}),
  post('/keypress', { keys: 'Ctrl+Shift+K' }, on(VISIBLE)),
  post('/keypress', { keys: 'Escape' }, on(HIDDEN)),
  ...['', 'Hyper+K'].map((keys) => post('/keypress', { keys })),
  post('/drag', { fromSelector: '#a' }),
  post('/drag', { fromSelector: '#a', toSelector: '#b' }, FORM),
  ...[1, 3].map((steps) => post('/drag', { fromSelector: '#a', toSelector: '#b', steps }, found(HIDDEN))),
  post('/drag', { fromSelector: '#a', toSelector: '#b' }, lost()),
  post('/drop-files', { paths: ['/a'] }),
  ...[undefined, [], ['/files/a.png', ''], ['/files/a.png', 5], '/files/a.png'].map((paths) => post('/drop-files', { selector: '#a', paths })),
  post('/drop-files', { selector: '#a', paths: ['files/a.png', '/files/a.png', '/files/none.png'] }, { files: { '/files/a.png': 'x' } }),
  post('/drop-files', { selector: '#a', paths: ['/files/a.png', '/files'] }, { ...found(HIDDEN), files: { '/files/a.png': 'x' } }),
  post('/drop-files', { selector: '#a', paths: ['/files/a.png'] }, { ...lost(), files: { '/files/a.png': 'x' } }),
  post('/wait', {}),
  post('/wait', { selector: '', domText: '' }),
  post('/wait', { selector: '#a' }, FORM),
  post('/wait', { selector: '#a', domText: 'set' }, FORM),
  post('/wait', { domText: 'title="a"' }, FORM),
  post('/wait', { domText: 'later', intervalMs: 20 }, found({ on: 'DOM.getOuterHTML', value: { outerHTML: 'now' }, times: 3 }, { on: 'DOM.getOuterHTML', value: { outerHTML: 'later' } })),
  post('/wait', { selector: '#a', timeoutMs: 250 }, lost()),
  post('/wait', { selector: '#a', domText: 'never', timeoutMs: 12.5, intervalMs: 0 }, FORM),
  post('/wait', { selector: '#a', timeoutMs: 5, intervalMs: 0.5 }, lost()),
  // The defaults, and the most a request gets.
  post('/wait', { selector: '#a', intervalMs: 5000 }, lost()),
  post('/wait', { selector: '#a', timeoutMs: 600_000, intervalMs: 5000 }, lost()),
  // Values of another type. Each counts for what it says, except where the page needs text.
  ...[{ domText: 5 }, { domText: ['set'] }, { selector: 5 }, { selector: 0, domText: false }, { selector: '#a', domText: 0 }].map((body) => post('/wait', { ...body, timeoutMs: 150 }, FORM)),
  ...['5', true, [], null].map((steps) => post('/drag', { fromSelector: '#a', toSelector: '#b', steps }, FORM)),
];

const script = (steps: Json, more: Partial<Scene> = {}, members: { [key: string]: Json } = {}): Scene => post('/script', { steps, ...members }, more);
const SCRIPT: Scene[] = [
  ...[undefined, 'x', []].map((steps) => script(steps as Json)),
  script([{ type: 'click', selector: '#a' }, { type: 'type', selector: '#b', text: 'x' }, { type: 'type', text: '' }, { type: 'keypress', keys: 'Enter' }, { type: 'drag', fromSelector: '#a', toSelector: '#b' }, { type: 'wait', ms: 5 }, { type: 'wait' }], found(HIDDEN)),
  script([{ type: 'click', selector: '#a' }, { type: 'wait', ms: 0.4 }], FORM),
  script([
    { type: 'click' }, { type: 'click', selector: '#a', button: 'up' }, { type: 'click', selector: '#a' }, { type: 'type' }, { type: 'type', selector: '#a', text: 'x' },
    { type: 'keypress' }, { type: 'keypress', keys: 'Hyper+K' }, { type: 'drag', fromSelector: '#a' }, { type: 'drag', fromSelector: '#a', toSelector: '#b' },
    { type: 'eval', expression: '1' }, { type: 'jump' }, {}, { type: 5 }, { type: null }, 7, { type: 'wait', ms: 1 },
  ], lost(HIDDEN), { abortOnError: false }),
  ...[true, null, 0].map((abortOnError) => script([{ type: 'jump' }, { type: 'wait', ms: 1 }], {}, { abortOnError })),
  script([{ type: 'wait', ms: 1 }, null]),
  script([
    { type: 'click', selector: 5 }, { type: 'click', selector: '' }, { type: 'click', selector: [], button: 'up' }, { type: 'type', selector: 5, text: 'x' }, { type: 'type', selector: 0, text: 'x' },
    { type: 'type', selector: '#a', text: 5 }, { type: 'keypress', keys: 5 }, { type: 'keypress', keys: '' }, { type: 'keypress', keys: 0 }, { type: 'drag', fromSelector: 5, toSelector: '#b' },
    { type: 'drag', fromSelector: '#a', toSelector: '' }, { type: { a: 1 } }, { type: [1, 2] }, { type: true },
  ], found(HIDDEN), { abortOnError: false }),
  script([{ type: 'wait', ms: 60_000 }]),
  script([{ type: 'click', selector: '#a', button: 'right' }, { type: 'click', selector: '#a', button: 'middle' }], { ...found(HIDDEN), ...mouse('mouseReleased', 3) }),
  script([{ type: 'eval' }, { type: 'eval', expression: 'a' }, { type: 'eval', expression: 'b' }, { type: 'eval', expression: 'c' }], { ...on(says('"a"', { x: 1 }), says('"b"', null), throws('"c"', 'Error: no')), isUnsafe: true }, { abortOnError: false }),
];

const row = (sessionId: string, more: { [key: string]: Json } = {}): Json => ({
  sessionId, taskId: `task-${sessionId}`, status: 'running', ptyCols: 120, ptyRows: 30, lastCols: 120, lastRows: 30, lastDesktopCols: 120, lastDesktopRows: 30,
  pendingResizeCols: null, pendingResizeRows: null, pendingRepaintAt: null, pendingRepaintStacked: false, inAltScreen: true, geometryChangedAtRingIndex: null, ...more,
});
const PIPELINE: Json = { sessionId: 'a', taskId: 'task-a', status: 'running', focused: true, pendingBytes: 1, scrollbackBytes: 2, paused: false, inFlightBytes: 3 };
/** Full lines of this width, as an agent draws them. */
const drawn = (columns: number): string => Array.from({ length: 30 }, (_, line) => `\x1b[${line + 1};1H${'─'.repeat(columns)}`).join('\r\n');
const event = (ts: number, sessionId: string, name: string, detail?: Json): Json => ({ ts, source: 'main', process: 'main', sessionId, event: name, detail });
const grid = (sessionId: Json, cols: Json, more: { [key: string]: Json } = {}): Json => ({ handle: 'term-1', sessionId, surface: 'board-window', cols, rows: 30, ...more });
const TERMINALS: Scene[] = [
  get('/pty-pipeline'),
  get('/pty-pipeline', { sessions: { pipeline: [PIPELINE] } }),
  get('/engine-state'),
  get('/engine-state', { sessions: { activity: { b: { reason: 'x', pendingToolCount: 0 }, a: null } } }),
  get('/engine-state?sessionId=a', { sessions: { activity: { a: { z: 1, a: 2 } } } }),
  get('/engine-state?sessionId=none', { sessions: {} }),
  get('/engine-state?sessionId=', { sessions: {} }),
  get('/terminal-state'),
  get('/terminal-state', { sessions: {}, noWindow: true }),
  get('/terminal-state', { sessions: {} }),
  get('/terminal-state', { sessions: { rows: [row('a')] }, ...on(throws('__kangenticTerminalGrids', 'Error: x')) }),
  get('/terminal-state', { sessions: { rows: [row('a')] }, ...on(says('__kangenticTerminalGrids', { error: 'x' })) }),
  get('/terminal-state', {
    sessions: {
      rows: [row('a'), row('b', { ptyCols: 100 }), row('c', { inAltScreen: false }), row('d', { ptyCols: null, ptyRows: null, status: 'suspended' }), row('e', { ptyCols: 122 }), row('f')],
      raw: { a: drawn(120), b: drawn(120), c: drawn(120), d: drawn(90), e: drawn(120), f: 'nothing to measure' },
      pipeline: [PIPELINE],
    },
    trace: [event(5, 'a', 'resize', { cols: 120 }), event(9, 'b', 'repaint')],
    ...on(says('__kangenticTerminalGrids', {
      grids: [grid('a', 120, { pty: 'its own' }), grid('b', 120), grid('c', 80.5), grid('d', 90), grid('gone', 80), grid(null, 80), grid('f', null)],
      trace: [{ ts: 7, source: 'renderer', event: 'mount' }, { event: 'no time' }, { ts: 5, source: 'renderer', event: 'same time' }],
    })),
  }),
  get('/terminal-state', { sessions: {}, ...on(says('__kangenticTerminalGrids', { grids: [grid('a', 80), null] })) }),
  get('/terminal-forensics'),
  get('/terminal-forensics', { sessions: {}, noWindow: true }),
  get('/terminal-forensics?sessionId=', { sessions: {} }),
  get('/terminal-forensics?sessionId=a', { sessions: {}, ...on(throws('__kangenticTerminalGridRows', 'Error: x')) }),
  get('/terminal-forensics?sessionId=a', {
    sessions: { rows: [row('b'), row('a', { ptyCols: 10, ptyRows: 4 })], raw: { a: 'a\x1b[1m\r\n\t\x00\x7fé\u009b' }, frames: { a: 'first line that wraps  \r\nsecond' } },
    trace: [event(5, 'a', 'resize'), event(6, 'b', 'resize')],
    ...on(says('__kangenticTerminalGridRows', { dumps: [{ handle: 'term-1', viewportRows: ['x'] }] })),
  }),
  get('/terminal-forensics?sessionId=it%27s%20%22a%22', { sessions: { frames: { 'it\'s "a"': 'x'.repeat(85) } } }),
  get('/terminal-forensics?sessionId=a', { sessions: { rows: [row('a', { ptyCols: null, ptyRows: null })], frames: { a: '' } } }),
  get('/pty-pipeline', { sessions: { broken: ['pipeline'] } }),
  ...['dimensions', 'raw', 'pipeline'].flatMap((name) => ['/terminal-state', '/terminal-forensics?sessionId=a'].map((path) => get(path, { sessions: { rows: [row('a')], frames: { a: '' }, broken: [name] } }))),
  get('/terminal-forensics?sessionId=a', { sessions: { rows: [row('a')], raw: { a: 'x' }, frames: { a: null } } }),
  get('/terminal-forensics?sessionId=a', { sessions: { rows: [row('a', { ptyCols: 10, ptyRows: 2 })], frames: { a: 'one\r\ntwo\r\nthree\r\nfour' } } }),
  ...['4', '5', '6', '0', '9999999'].map((units) => get(`/terminal-forensics?sessionId=a&rawTailBytes=${units}`, { sessions: { raw: { a: 'start🙂end🙂🙂' }, frames: { a: '🙂' } } })),
];

const POSTED: Scene[] = [
  post('/command', {}),
  post('/command', { command: 'list_tasks' }),
  post('/command', { command: 'list_tasks' }, { projects: [] }),
  post('/command', { command: 'list_tasks', projectId: '' }, { projects: ['a'], projectId: 'a' }),
  post('/command', { command: 'list_tasks', projectId: null }, { projects: [], projectId: 'a' }),
  post('/command', { command: 'list_tasks', projectId: 'b' }, { projects: ['a'], projectId: 'a' }),
  ...[5, true, ['a'], 0, false].map((projectId) => post('/command', { command: 'list_tasks', projectId }, { projects: ['a'], projectId: 'a' })),
  post('/pty-input', { sessionId: 'a', keys: 'x' }),
  post('/pty-input', { keys: 'x' }, { sessions: {} }),
  post('/pty-input', { sessionId: 'a' }, { sessions: {} }),
  ...['Enter', 'Escape', 'Tab', 'Backspace', 'Ctrl+C', 'Ctrl+D', 'Up', 'Down', 'Left', 'Right', 'enter', '', 'é'].map((keys) => post('/pty-input', { sessionId: 'a', keys, bytes: 'eA==' }, { sessions: {} })),
  post('/pty-input', { sessionId: 'a', bytes: 'eA==' }, { sessions: {} }),
  ...['eA==', 'eA', 'e A\n=', 'G1tB', 'w6k', '_-8', '/+8=', 'eA==eA==', 'e', '', '!', '8J+Zgg'].map((bytes) => post('/pty-input', { sessionId: 'a', bytes }, { sessions: {}, isUnsafe: true })),
  post('/eval', { expression: '1' }),
  post('/eval', {}, { isUnsafe: true }),
  post('/eval', { expression: '1 + 1' }, { ...on(says('1 + 1', 2)), isUnsafe: true }),
  post('/eval', { expression: 'void 0' }, { ...on(says('void 0')), isUnsafe: true }),
  post('/eval', { expression: 'x' }, { ...on(throws('x', 'ReferenceError: x is not defined')), isUnsafe: true }),
  post('/inject-session-event', { sessionId: 'a', event: {} }, { sessions: {} }),
  post('/inject-session-event', { sessionId: 'a', event: {} }, { isUnsafe: true }),
  post('/inject-session-event', { sessionId: 'a' }, { sessions: {}, isUnsafe: true }),
  post('/inject-session-event', { sessionId: 5, event: {} }, { sessions: {}, isUnsafe: true }),
  ...[null, { type: 'tool_start', z: 1, a: 2 }].map((injected) => post('/inject-session-event', { sessionId: 'a', event: injected }, { sessions: {}, isUnsafe: true })),
  ...[undefined, '', 5, 'a/b', 'a\\b', 'a\0', '..', 'a'].map((sessionId) => post('/capture-trace', { sessionId })),
  post('/capture-trace', { sessionId: 'a' }, { root: '/repo' }),
  post('/capture-trace', { sessionId: 'a' }, { root: '/repo', sessions: {} }),
];

const at = (second: number): string => `2026-01-01T00:00:0${second}.000Z`;
const lines = (...entries: Json[]): string => entries.map((entry) => JSON.stringify(entry)).join('\r\n');
const LOGS = '/repo/.kangentic/logs';
const LOG_FILES = {
  [`${LOGS}/2026-01-01.log`]: `${lines({ ts: at(1), level: 'info', source: 'main', message: 'one' }, { ts: at(2), level: 'error', source: 'main' }, { ts: 3, level: 'info', source: 'pty' }, 5, 'text')}\n\n{"ts":\n`,
  [`${LOGS}/2025-12-31.log`]: lines({ ts: at(1) }, null),
  [`${LOGS}/ipc-2026-01-01.jsonl`]: lines({ ts: at(3), channel: 'task:move' }, { ts: at(4), channel: 'task:list' }),
  [`${LOGS}/ipc-2026-01-01.jsonl.1`]: lines({ ts: at(1), channel: 'task:move' }),
  [`${LOGS}/crashes/b.json`]: JSON.stringify({ ts: at(2), z: 1, a: 1 }),
  [`${LOGS}/crashes/a.json`]: JSON.stringify({ ts: at(5) }),
  [`${LOGS}/crashes/c.json`]: '{',
  [`${LOGS}/crashes/d.json`]: 'null',
  [`${LOGS}/crashes/e.json`]: JSON.stringify({ ts: '' }),
  [`${LOGS}/crashes/f.txt`]: '{}',
};
const logs = (target: string): Scene => get(target, { root: '/repo', files: LOG_FILES });
const LOG_SCENES: Scene[] = [
  ...['/logs', '/crashes', '/ipc-log'].flatMap((path) => [get(path), get(path, { root: '' }), get(path, { root: '/repo' })]),
  ...['', '?limit=2', `?since=${at(2)}`, '?level=info', '?level=info&source=pty', '?level=', '?date=2025-12-31', '?date=2025-12-31&level=info', '?date=2025-12-31&since=2020', '?date='].map((query) => logs(`/logs${query}`)),
  ...['', '?limit=1', '?channel=task:move', `?since=${at(3)}&channel=task:list`].map((query) => logs(`/ipc-log${query}`)),
  ...['', '?limit=2', `?since=${at(3)}`].map((query) => logs(`/crashes${query}`)),
];

// What the two files above do not hold: more lines than an answer takes, and values of another type.
const MANY = Array.from({ length: 2100 }, (_, index) => ({ n: index }));
LOG_SCENES.push(
  ...['', '?limit=5000'].map((query) => get(`/logs${query}`, { root: '/repo', files: { [`${LOGS}/2026-01-01.log`]: lines(...MANY.slice(0, query ? 2100 : 210)) } })),
  ...['', '?limit=51'].map((query) => get(`/crashes${query}`, { root: '/repo', files: Object.fromEntries(MANY.slice(0, 55).map((record, index) => [`${LOGS}/crashes/${100 + index}.json`, JSON.stringify(record)])) })),
  ...['?since=2026', '?since=soon'].map((query) => get(`/crashes${query}`, {
    root: '/repo', files: Object.fromEntries([5, 1e13, true, [2027], ['2025'], { at: 1 }, 0, null, '2027'].map((ts, index) => [`${LOGS}/crashes/${index}.json`, JSON.stringify({ ts, index })])),
  })),
);

const recording = (scenes: Scene[]): object => ({ call: answer, inputs: scenes.map((scene) => [scene]), files: (scene: Scene) => scene.files ?? {}, platform: 'linux' });

/** How JavaScript takes a value whose type nobody checked. JSON has no `NaN`, so the number is a text here. */
function looseValue(text: string, since: string): unknown {
  let value: any;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  return [String(Number(value)), Boolean(value), value < since, value];
}

export default {
  'loose-value': {
    call: looseValue,
    inputs: [
      ...['0x1F', '0b101', '0o17', '0x', '1e2', ' 5 ', '\n7\t', 'Infinity', '-Infinity', 'infinity', 'NaN', '', ' ', '1_0', '.', '.5', '5.', '-0x10', '+3', '--3', '5px', '2026', 'b'].map((value) => [JSON.stringify(value), '2026']),
      ...['5', '-1.5', '0', '-0', 'true', 'false', 'null', '[]', '[5]', '[1,2]', '["0x10"]', '[null]', '{}', '{"a":1}'].flatMap((text) => ['2026', '', 'soon', '[p'].map((since) => [text, since])),
      ...['"\\ud83d"', '{"a":"x\\ud83dy\\ud83d\\ude00","b":"\\\\ud83d"}', '["\\ud83d\\ud83d\\ude00","\\"\\\\\\udc00"]', '"\\ud83d', '"\\uZZZZ"', ''].map((text) => [text, '']),
    ],
  },
  'server-page': recording([...PAGE, ...CONSOLE]),
  'server-input': recording(INPUT),
  'server-script': recording(SCRIPT),
  'server-terminals': recording(TERMINALS),
  'server-sessions': recording(POSTED),
  'server-logs': recording(LOG_SCENES),
};
