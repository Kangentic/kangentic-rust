/** The bottom panel's height, when a pane's terminal is built, and the pixels of the screen. */
import { endings, page, play, type Step } from './page';
import { mount, type Mounted } from './hooks';
import { agent, project, reset } from './panels';
import { resolveContentAction, useTerminalResize, type TerminalResizeState } from '../../../../../src/renderer/hooks/useTerminalResize';
import { useDeferredTerminalInit } from '../../../../../src/renderer/hooks/useDeferredTerminalInit';
// The original does not export the second one. The recorder takes it all the same.
// @ts-expect-error -- see above
import { subscribeToDevicePixelRatio, readDevicePixelRatio } from '../../../../../src/renderer/hooks/useDevicePixelRatio';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
// @ts-expect-error -- as above
import { arrivalClaim, claimArrivalFocus } from '../../../../../src/renderer/utils/terminal-arrival-focus';
import { resetTerminalInitQueue } from '../../../../../src/renderer/utils/terminal-init-queue';
import type { Session } from '../../../../../src/shared/types';

const globals = globalThis as unknown as Record<string, unknown>;
/** Puts these in the page until the scene ends. */
const lend = (names: Record<string, unknown>): void => {
  const before = Object.keys(names).map((name) => [name, globals[name]] as const);
  Object.assign(globals, names);
  endings.push(() => { for (const [name, value] of before) globals[name] = value; });
};

/** An element with a size. Whoever watches it hears of a new one. */
class Sized {
  offsetWidth = 0;
  offsetHeight = 0;
  height = 0;
  watchers: Array<(entries: unknown[]) => void> = [];
  moving: Array<Record<string, unknown>> = [];
  getBoundingClientRect(): { height: number } { return { height: this.height }; }
  getAnimations(): unknown[] { return this.moving; }
  tell(): void { for (const hear of [...this.watchers]) hear([{ contentRect: { height: this.height } }]); }
}
const observerFor = (note: (...line: unknown[]) => void) => class {
  private element: Sized | null = null;
  constructor(private readonly hear: (entries: unknown[]) => void) {}
  observe(element: Sized): void { note('watches'); this.element = element; element.watchers.push(this.hear); }
  disconnect(): void {
    if (this.element === null) return;
    note('watches no more');
    this.element.watchers = this.element.watchers.filter((hear) => hear !== this.hear);
    this.element = null;
  }
};

// ---- The panel ----

interface PanelProps { height: number; collapsed: boolean; force: boolean; key: string | null }
interface PanelStart extends PanelProps { loaded: boolean; column: number | null; container: boolean; sessions: Session[]; project: string | null }
const SHOWN: Array<keyof TerminalResizeState> = ['height', 'collapsed', 'isResizing', 'showContent', 'ready', 'suppressTransition'];
const CONTAINER = '[data-testid="terminal-panel-container"]';

const playPanel = (start: PanelStart, steps: Step[]) => play(steps.flatMap((step): Step[] => [step, ['look']]), ({ note, send }) => {
  reset();
  claimArrivalFocus(null);
  const column = new Sized();
  column.height = start.column ?? 0;
  const container = new Sized();
  lend({ ResizeObserver: observerFor(note), dispatchEvent: (event: Event) => note('page hears', event.type) });
  Object.assign(page, { body: { style: {} }, querySelector: (selector: string) => { note('looks for', selector === CONTAINER); return null; } });
  endings.push(() => Object.assign(page, { querySelector: () => null }));
  useConfigStore.setState({ configLoaded: start.loaded });
  useSessionStore.setState({ sessions: start.sessions });
  useProjectStore.setState({ currentProject: start.project === null ? null : project(start.project) });
  let props: PanelProps = start;
  const columnRef = { current: start.column === null ? null : column };
  const containerRef = { current: start.container ? container : null };
  const mounted = mount(({ height, collapsed, force, key }: PanelProps) => useTerminalResize(
    { terminal: { panelHeight: height, panelCollapsed: collapsed } } as never, columnRef as never, containerRef as never, force, key,
  ), props);
  let settle: { finished: () => void; cancelled: () => void } | null = null;
  return {
    given: (change: Partial<PanelProps>) => { props = { ...props, ...change }; mounted.update(props); },
    loaded: (change: Partial<PanelProps>) => { props = { ...props, ...change }; useConfigStore.setState({ configLoaded: true }); mounted.update(props); },
    toggle: () => mounted.result().onToggleCollapse(),
    press: (clientY: number) => mounted.result().onResizeStart({ clientY, preventDefault: () => undefined } as never),
    move: (clientY: number) => send('mousemove', { clientX: 0, clientY }),
    up: () => send('mouseup', {}),
    column: (height: number) => { column.height = height; column.tell(); },
    // What the element's styles do is the page's own, so a scene says what moves.
    moves: (property: string | null) => {
      const finished = new Promise<void>((resolve, reject) => { settle = { finished: resolve, cancelled: () => reject(new Error('cancelled')) }; });
      finished.catch(() => undefined);
      container.moving = property === null ? [] : [{ finished: Promise.resolve() }, { transitionProperty: property, finished }];
    },
    settles: (how: 'finished' | 'cancelled') => { container.moving = []; settle?.[how](); },
    sessions: (sessions: Session[]) => useSessionStore.setState({ sessions }),
    unmount: () => mounted.unmount(),
    look: () => note('panel', Object.fromEntries(SHOWN.map((name) => [name, mounted.result()[name]])), (arrivalClaim as { sessionId: string } | null)?.sessionId ?? null),
  };
});

const [A1, A2, B1] = [agent('a', 'one'), agent('a', 'two'), agent('b', 'one')];
const panel = (change: Partial<PanelStart> = {}): PanelStart => ({
  height: 250, collapsed: false, force: false, key: 'a:settled', loaded: true, column: 900, container: true, sessions: [A1, A2, B1], project: 'a', ...change,
});
const frame: Step = ['wait', 16];
const panels: [PanelStart, Step[]][] = [
  // At rest: the first frame, and what each start shows.
  [panel(), [['column', 900], frame, ['wait', 1000]]],
  [panel({ collapsed: true }), [frame, ['wait', 1000]]],
  [panel({ force: true }), [frame, ['wait', 1000]]],
  [panel({ column: null, container: false, key: null }), [frame, ['wait', 1000]]],
  // The user collapses, then expands while nothing moves.
  [panel(), [frame, ['toggle'], ['wait', 199], ['wait', 1], ['toggle'], ['wait', 500]]],
  [panel(), [frame, ['toggle'], ['wait', 100], ['toggle'], ['wait', 500]]],
  [panel({ container: false }), [frame, ['toggle'], ['wait', 300], ['toggle']]],
  // It expands while the height moves, and the terminal waits for the end of it.
  [panel({ collapsed: true }), [frame, ['moves', 'height'], ['toggle'], ['wait', 200], ['settles', 'finished']]],
  [panel({ collapsed: true }), [frame, ['moves', 'height'], ['toggle'], ['wait', 50], ['settles', 'cancelled']]],
  [panel({ collapsed: true }), [frame, ['moves', 'opacity'], ['toggle'], ['settles', 'finished']]],
  [panel({ collapsed: true }), [frame, ['moves', null], ['toggle']]],
  // Collapsed again before the end of it: the terminal never comes.
  [panel({ collapsed: true }), [frame, ['moves', 'height'], ['toggle'], ['wait', 50], ['toggle'], ['settles', 'cancelled'], ['wait', 300]]],
  [panel({ collapsed: true }), [frame, ['moves', 'height'], ['toggle'], ['given', { force: true }], ['settles', 'finished'], ['wait', 300], ['given', { force: false }]]],
  [panel({ collapsed: true }), [frame, ['moves', 'height'], ['toggle'], ['unmount'], ['settles', 'finished']]],
  // A second toggle in the middle of the first one's move.
  [panel(), [frame, ['toggle'], ['wait', 100], ['moves', 'height'], ['toggle'], ['wait', 300], ['settles', 'finished']]],
  // Held collapsed: the user's own choice stays, and a toggle claims no keyboard.
  [panel(), [frame, ['given', { force: true }], ['wait', 300], ['toggle'], ['given', { force: false }], ['toggle']]],
  [panel({ collapsed: true }), [frame, ['given', { force: true }], ['toggle'], ['wait', 300], ['given', { force: false }]]],
  [panel(), [frame, ['given', { force: true }], ['given', { force: false }], ['wait', 300]]],
  // Which terminal takes the keyboard.
  [panel({ collapsed: true, sessions: [] }), [['toggle']]],
  [panel({ collapsed: true, project: 'b' }), [['toggle'], ['toggle'], ['toggle']]],
  [panel({ collapsed: true }), [['toggle'], ['toggle'], ['sessions', []], ['toggle']]],
  [panel({ collapsed: true, project: null }), [['toggle']]],
  // Another project: the height is there at once for a while, and a second switch starts the while again.
  [panel(), [frame, ['given', { key: 'b:settled' }], ['wait', 249], ['wait', 1]]],
  [panel(), [frame, ['given', { key: 'b:settled' }], ['wait', 200], ['given', { key: 'c:settled' }], ['wait', 200], ['wait', 50]]],
  [panel(), [frame, ['given', { key: 'b:settled', force: true }], ['wait', 100], ['given', { key: 'b:restored', force: false }], ['wait', 250]]],
  [panel(), [frame, ['given', { key: null }], ['wait', 250], ['given', { key: null }]]],
  [panel(), [frame, ['given', { key: 'b:settled' }], ['unmount'], ['wait', 300]]],
  // The saved choice counts once, when the settings are first read.
  [panel({ loaded: false }), [frame, ['loaded', { collapsed: true, height: 400 }], ['wait', 250], ['given', { collapsed: false }]]],
  [panel({ loaded: false }), [frame, ['loaded', {}], ['given', { collapsed: true }]]],
  [panel({ loaded: false }), [frame, ['toggle'], ['loaded', { collapsed: true }]]],
  [panel({ loaded: false }), [frame, ['toggle'], ['loaded', { collapsed: false }], ['wait', 300]]],
  [panel(), [frame, ['given', { collapsed: true }], ['toggle']]],
  // The saved height counts when it is another one, and not too small.
  [panel(), [['given', { height: 320 }], ['given', { height: 99 }], ['given', { height: 100 }], ['given', { height: 100 }]]],
  [panel({ height: 60 }), [frame, ['press', 500], ['move', 500], ['up']]],
  [panel(), [['column', 900], ['given', { height: 600 }]]],
  // A drag of the edge, inside the column.
  [panel(), [frame, ['press', 600], ['move', 560], ['move', 500], ['up'], ['move', 400], ['up'], ['given', {}], ['given', { height: 250 }], ['toggle']]],
  [panel(), [frame, ['press', 600], ['move', 0], ['move', 599.5], ['move', 900], ['up']]],
  [panel({ column: 901 }), [frame, ['press', 600], ['move', 0], ['up']]],
  [panel({ column: null }), [frame, ['press', 600], ['move', 0], ['move', 900], ['up']]],
  [panel({ column: 0 }), [frame, ['press', 600], ['move', 0], ['up']]],
  [panel(), [frame, ['press', 600], ['up'], ['press', 100], ['move', 90], ['up']]],
  [panel(), [frame, ['press', 600], ['move', 550], ['given', { height: 200 }], ['move', 540], ['up']]],
  // The column shrinks and grows.
  [panel({ height: 400 }), [['column', 900], ['column', 600], ['column', 600], ['column', 900], ['column', 200], ['column', 100], ['column', 0]]],
  [panel({ height: 400 }), [['column', 600], ['press', 500], ['move', 0], ['up'], ['unmount'], ['column', 300]]],
  // It goes during a drag, which still ends when the button is let go.
  [panel(), [frame, ['press', 600], ['move', 550], ['unmount'], ['column', 300], ['up'], ['wait', 1000]]],
  [panel({ height: 400, column: 500 }), [['column', 500], ['column', 501]]],
];

// ---- A pane's terminal ----

interface PaneProps { made: string; callbacks: string | null }
const playPanes = (steps: Step[]) => play([...steps, ['wait', 200]], ({ note }) => {
  resetTerminalInitQueue();
  lend({ ResizeObserver: observerFor(note) });
  const panes = new Map<string, { element: Sized; props: PaneProps; mounted: Mounted<PaneProps, { initializedRef: { current: boolean } }> }>();
  const paneOf = (name: string) => panes.get(name) as NonNullable<ReturnType<typeof panes.get>>;
  // What the hook is given to build with is one function for as long as it is made from the same.
  const builders = new Map<string, () => void>();
  const builder = (name: string, made: string) => {
    const key = `${name} ${made}`;
    if (!builders.has(key)) builders.set(key, () => note('builds', name, made, panes.get(name)?.mounted.result().initializedRef.current));
    return builders.get(key) as () => void;
  };
  const size = (element: Sized, width: number, height: number) => { element.offsetWidth = width; element.offsetHeight = height; element.height = height; };
  return {
    open: (name: string, width: number, height: number, isThere = true) => {
      const element = new Sized();
      size(element, width, height);
      const props: PaneProps = { made: 'one', callbacks: 'first' };
      const mounted = mount(({ made, callbacks }: PaneProps) => useDeferredTerminalInit({
        terminalRef: { current: isThere ? element : null } as never,
        initTerminal: builder(name, made),
        ...(callbacks === null ? {} : { onInit: () => note('built', name, callbacks), onCleanup: () => note('cleaned', name, callbacks) }),
      }), props);
      panes.set(name, { element, props, mounted });
    },
    size: (name: string, width: number, height: number) => { const { element } = paneOf(name); size(element, width, height); element.tell(); },
    given: (name: string, change: Partial<PaneProps>) => { const pane = paneOf(name); pane.props = { ...pane.props, ...change }; pane.mounted.update(pane.props); },
    close: (name: string) => paneOf(name).mounted.unmount(),
    look: (name: string) => note('is built', name, paneOf(name).mounted.result().initializedRef.current),
  };
});
// A pane's ref is one object for as long as it lives, so a scene draws a pane again only to build it anew.
const panes: [Step[]][] = [
  [[['open', 'a', 800, 300], ['look', 'a'], frame, ['look', 'a'], ['size', 'a', 700, 300], frame, ['close', 'a'], ['look', 'a']]],
  [[['open', 'a', 800, 300], ['close', 'a'], frame, ['look', 'a']]],
  [[['open', 'a', 800, 300], ['close', 'a'], ['open', 'a', 800, 300], frame, ['look', 'a']]],
  // No room: it waits for a size.
  [[['open', 'a', 0, 0], frame, ['look', 'a'], ['size', 'a', 800, 0], frame, ['size', 'a', 0, 300], frame, ['size', 'a', 800, 300], ['size', 'a', 801, 300], frame, ['look', 'a']]],
  [[['open', 'a', 0, 0], ['size', 'a', 800, 300], frame, ['look', 'a'], ['close', 'a']]],
  [[['open', 'a', 800, 300], ['size', 'a', 0, 0], frame, ['look', 'a']]],
  // One for each frame, and a pane with no room takes no turn from the next one.
  [[['open', 'a', 800, 300], ['open', 'b', 800, 300], ['open', 'c', 800, 300], frame, frame, frame]],
  // A new size while it waits leaves it its place.
  [[['open', 'a', 800, 300], ['open', 'b', 800, 300], ['size', 'a', 700, 300], frame, frame]],
  [[['open', 'a', 800, 300], ['open', 'b', 800, 300], ['close', 'a'], frame]],
  [[['open', 'a', 0, 0], ['open', 'b', 800, 300], frame, frame]],
  // Built anew, before and after the first one was there.
  [[['open', 'a', 800, 300], frame, ['given', 'a', { made: 'two' }], ['look', 'a'], frame, ['look', 'a']]],
  [[['open', 'a', 800, 300], ['given', 'a', { made: 'two' }], frame, frame]],
  // The newest callbacks run.
  [[['open', 'a', 800, 300], ['given', 'a', { made: 'two', callbacks: 'second' }], frame, ['given', 'a', { made: 'three', callbacks: null }], frame, ['close', 'a']]],
  // No element: nothing is ever built.
  [[['open', 'a', 800, 300, false], frame, ['look', 'a'], ['close', 'a']]],
];

// ---- The screen's pixels ----

const playRatio = (start: number, answers: boolean, steps: Step[]) => play(steps, ({ note }) => {
  let queries: Array<{ query: string; hear: () => void }> = [];
  lend({
    devicePixelRatio: start,
    matchMedia: answers ? (query: string) => ({
      addEventListener: (name: string, hear: () => void) => { note('asks', name, query); queries.push({ query, hear }); },
      removeEventListener: (_name: string, hear: () => void) => { note('asks no more', query); queries = queries.filter((known) => known.hear !== hear); },
    }) : undefined,
  });
  const leaves = new Map<string, () => void>();
  endings.push(() => { for (const leave of leaves.values()) leave(); });
  const enter = (name: string, leaver: string | null = null, joiner: string | null = null): void => {
    leaves.set(name, subscribeToDevicePixelRatio(() => {
      note('hears', name, readDevicePixelRatio());
      if (leaver !== null) leaves.get(leaver)?.();
      if (joiner !== null && !leaves.has(joiner)) enter(joiner);
    }));
  };
  return {
    enter,
    leave: (name: string) => leaves.get(name)?.(),
    ratio: (ratio: number) => { globals.devicePixelRatio = ratio; for (const { hear } of [...queries]) hear(); },
    look: () => note('is', readDevicePixelRatio()),
  };
});
const ratios: [number, boolean, Step[]][] = [
  [1, true, [['enter', 'a'], ['enter', 'b'], ['ratio', 1.5], ['ratio', 1.100000023841858], ['leave', 'a'], ['ratio', 2], ['leave', 'b'], ['ratio', 1], ['enter', 'c'], ['ratio', 3]]],
  [2, true, [['look'], ['enter', 'a'], ['leave', 'a'], ['leave', 'a']]],
  [0, true, [['look'], ['enter', 'a'], ['ratio', 0]]],
  [1.25, false, [['look'], ['enter', 'a'], ['enter', 'b'], ['ratio', 2], ['look'], ['leave', 'a'], ['leave', 'b']]],
  // One that leaves while the others hear of it.
  [1, true, [['enter', 'a', 'b'], ['enter', 'b'], ['enter', 'c'], ['ratio', 2], ['ratio', 3]]],
  [1, true, [['enter', 'a', 'a'], ['ratio', 2], ['ratio', 3]]],
  // One that comes while the others hear of it.
  [1, true, [['enter', 'a', null, 'c'], ['enter', 'b'], ['ratio', 2], ['ratio', 3]]],
  [1, true, [['enter', 'a', 'a', 'c'], ['ratio', 2], ['ratio', 3]]],
];

const bools = [false, true];
export default {
  'content-reveal': { call: resolveContentAction, inputs: bools.flatMap((was) => bools.flatMap((is) => bools.map((moves): [boolean, boolean, boolean] => [was, is, moves]))) },
  'terminal-panel': { call: playPanel, inputs: panels },
  'deferred-terminal': { call: playPanes, inputs: panes },
  'device-pixel-ratio': { call: playRatio, inputs: ratios },
};
