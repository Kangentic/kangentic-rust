// A pane's terminal from its first size to its last byte, over a stand-in for xterm that writes down what it is told.
import { page, play, replaceGlobals, type Scene, type Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { withUnhandled } from './unhandled';
import { savedScrollPositions, useTerminal } from '../../../../../src/renderer/hooks/useTerminal';
import { useAgentDriveStore } from '../../../../../src/renderer/stores/agent-drive-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { syncFocusedTerminals } from '../../../../../src/renderer/utils/focused-terminals';
import { syncParkedTerminals } from '../../../../../src/renderer/utils/parked-terminals';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../src/renderer/utils/renderer-failure';
import { captureTerminalScrollback } from '../../../../../src/renderer/utils/terminal-capture-registry';
import { runTerminalLayoutChange } from '../../../../../src/renderer/utils/terminal-layout-transition';
import type { PastedImageCapability, TerminalColorOverrides } from '../../../../../src/shared/types';

// The packages as the bundle has them, so that the original makes the stand-ins below.
declare const require: (name: string) => Record<string, unknown>;

type Hear = (...values: never[]) => void;
type Fields = Record<string, unknown>;

/** What the pane is given. A field that is left out has no value. */
interface Props {
  session?: string | null; family?: string; size?: number; line?: number; cursor?: 'block' | 'underline' | 'bar'; colors?: TerminalColorOverrides;
  shell?: string; releases?: boolean; capability?: PastedImageCapability; may?: boolean; settles?: boolean; browser?: boolean;
}

let scene: Scene;
/** The page around the terminal. */
let around: { width: number; height: number; isHidden: boolean; isHovered: boolean; isMeasurable: boolean; hasWebgl: boolean; active: unknown };
let terminal: FakeTerminal | null = null;

/** A style whose changes are written down. */
const styled = (name: string): Fields => new Proxy({} as Fields, {
  get: (known, key) => known[String(key)] ?? '',
  set: (known, key, value) => {
    if ((known[String(key)] ?? '') !== value) scene.note('style', name, key, value);
    known[String(key)] = value;
    return true;
  },
});

class FakeInput {}
const findField = new FakeInput();

class FakeTerminal {
  cols = 80;
  rows = 24;
  isGone = false;
  isWebgl = false;
  heard: Record<string, Hear[]> = {};
  addons: Array<{ activate: (terminal: unknown) => void; dispose: () => void }> = [];
  linkHandler: { hover: Hear; leave: Hear; activate: Hear };
  keyHandler: (event: object) => boolean = () => true;
  presses: Hear[] = [];
  selection = '';
  text: string[] = [];
  place = { type: 'normal', viewportY: 0, baseY: 0, cursorY: 0 };
  private known: Fields;
  private live: Fields;
  element: unknown;
  textarea = { addEventListener: () => undefined };
  unicode = { register: () => undefined, activeVersion: '6' };
  parser = { registerCsiHandler: () => ({ dispose: () => undefined }), registerOscHandler: () => ({ dispose: () => undefined }) };
  buffer: Fields;

  constructor(options: Fields) {
    terminal = this;
    this.known = options;
    this.linkHandler = options.linkHandler as never;
    const { fontFamily, fontSize, lineHeight, cursorStyle, scrollback, theme } = options;
    scene.note('new', { fontFamily, fontSize, lineHeight, cursorStyle, scrollback, theme });
    this.live = new Proxy(options, {
      set: (known, key, value) => {
        known[String(key)] = value;
        scene.note(String(key), value);
        return true;
      },
    });
    const line = (row: number) => (this.text[row] === undefined ? undefined : { translateToString: () => this.text[row] });
    this.buffer = {
      active: Object.defineProperties({ getLine: line }, Object.fromEntries((['type', 'viewportY', 'baseY', 'cursorY'] as const).map((name) => [name, { get: () => this.place[name] }]))),
      onBufferChange: (hear: Hear) => this.hear('buffer', hear),
    };
  }

  get options(): Fields { return this.live; }
  set options(options: Fields) { Object.assign(this.known, options); scene.note('look', options); }
  get dimensions(): unknown {
    if (!around.isMeasurable) return undefined;
    const size = this.known.fontSize as number;
    const width = this.isWebgl ? Math.round(size * 0.6) : Math.round(size * 0.6 * 4) / 4;
    return { css: { cell: { width, height: Math.round(size * 1.2 * (this.known.lineHeight as number)) } } };
  }

  hear(name: string, hear: Hear): { dispose: () => void } {
    (this.heard[name] ??= []).push(hear);
    return { dispose: () => undefined };
  }
  tell(name: string, ...values: unknown[]): void { for (const hear of [...this.heard[name] ?? []]) hear(...values as never[]); }
  onScroll(hear: Hear): unknown { return this.hear('scroll', hear); }
  onData(hear: Hear): unknown { return this.hear('data', hear); }
  onResize(hear: Hear): unknown { return this.hear('resize', hear); }

  open(pane: Fields): void {
    const host = {
      setAttribute: (name: string) => scene.note('host', name, true),
      removeAttribute: (name: string) => scene.note('host', name, false),
      contains: (other: unknown) => other === findField,
    };
    const self = this;
    this.element = {
      parentElement: pane,
      style: styled('terminal'),
      isConnected: false,
      ownerDocument: { get activeElement() { return around.active; } },
      get offsetWidth() { return around.width; },
      querySelector: (selector: string) => (selector === '.xterm-screen' ? pane.screen : selector === '.xterm-viewport' ? { offsetWidth: 100, clientWidth: 92 } : null),
      closest: (selector: string) => (selector === '[data-terminal-host]' ? host : selector === '[aria-hidden="true"]' && around.isHidden ? {} : null),
      contains: (other: unknown) => other === self.textarea,
      addEventListener: (name: string, hear: Hear) => { if (name === 'mousedown') self.presses.push(hear); },
    };
  }
  loadAddon(addon: FakeTerminal['addons'][number]): void { this.addons.push(addon); addon.activate(this); }
  attachCustomKeyEventHandler(handler: (event: object) => boolean): void { this.keyHandler = handler; }
  registerLinkProvider(): void { /* Its own recording plays the links. */ }

  write(text: string, done?: () => void): void {
    scene.note('write', text.length > 60 ? text.length : text);
    setTimeout(() => {
      if (this.isGone) return;
      if (text.includes('\x1b[?1049h')) this.show('alternate');
      if (text.includes('\x1b[?1049l')) this.show('normal');
      done?.();
    }, 1);
  }
  show(type: string): void {
    if (this.place.type !== type) this.begin(type);
  }
  private begin(type: string): void {
    this.place = { type, viewportY: 0, baseY: 0, cursorY: 0 };
    this.tell('buffer');
  }
  // xterm tells of the normal screen on every reset, also when it was shown already.
  reset(): void { scene.note('reset'); this.begin('normal'); }
  resize(cols: number, rows: number): void {
    if (cols === this.cols && rows === this.rows) return;
    this.cols = cols;
    this.rows = rows;
    scene.note('size', cols, rows);
    this.tell('resize', { cols, rows });
  }
  scrollTo(viewportY: number): void {
    const before = this.place.viewportY;
    this.place.viewportY = Math.max(0, Math.min(viewportY, this.place.baseY));
    if (before !== this.place.viewportY) this.tell('scroll', this.place.viewportY);
  }
  scrollToBottom(): void { scene.note('bottom'); this.scrollTo(this.place.baseY); }
  scrollToLine(line: number): void { scene.note('line', line); this.scrollTo(line); }
  focus(): void { scene.note('focus'); }
  paste(text: string): void { scene.note('paste', text); }
  selectAll(): void { scene.note('selects all'); }
  clearSelection(): void { scene.note('selects nothing'); }
  hasSelection(): boolean { return this.selection !== ''; }
  getSelection(): string { return this.selection; }
  dispose(): void {
    this.isGone = true;
    for (const addon of this.addons) addon.dispose();
    scene.note('gone');
  }
}

class FakeWebgl {
  private lost: () => void = () => undefined;
  private isDisposed = false;
  constructor() { if (!around.hasWebgl) throw new Error('no WebGL'); }
  activate(of: FakeTerminal): void { of.isWebgl = true; scene.note('webgl', true); }
  onContextLoss(hear: () => void): void { this.lost = hear; }
  lose(): void { this.lost(); }
  clearTextureAtlas(): void { scene.note('forgets glyphs'); }
  dispose(): void {
    if (this.isDisposed || !terminal) return;
    this.isDisposed = true;
    terminal.isWebgl = false;
    if (!terminal.isGone) scene.note('webgl', false);
  }
}

class FakeSearch {
  private hears: Hear[] = [];
  private isDisposed = false;
  constructor(options: object) { scene.note('search', options); }
  activate(): void { /* Nothing to look through. */ }
  onDidChangeResults(hear: Hear): void { this.hears.push(hear); }
  find(direction: string, query: string, options: object): void { scene.note('finds', direction, query, options); }
  findPrevious(query: string, options: object): void { this.find('older', query, options); }
  findNext(query: string, options: object): void { this.find('newer', query, options); }
  results(resultIndex: number, resultCount: number): void { if (!this.isDisposed) for (const hear of this.hears) hear({ resultIndex, resultCount } as never); }
  dispose(): void {
    if (!this.isDisposed && !terminal?.isGone) scene.note('search ends');
    this.isDisposed = true;
  }
}

/** What a step lets fail. */
const GONE = 'The host is gone';

require('@xterm/xterm').Terminal = FakeTerminal;
require('@xterm/addon-webgl').WebglAddon = FakeWebgl;
require('@xterm/addon-search').SearchAddon = FakeSearch;

function pane(first: Props, steps: Step[]): Promise<unknown[]> {
  return withUnhandled(() => play(steps, (begun) => {
    scene = begun;
    around = { width: 816, height: 616, isHidden: false, isHovered: true, isMeasurable: true, hasWebgl: true, active: null };
    terminal = null;
    const main = (window as unknown as { electronAPI: Record<string, Record<string, (...values: unknown[]) => Promise<never>>> }).electronAPI;
    const on = globalThis.addEventListener as unknown as (name: string, hear: Hear, capture: boolean) => void;
    const off = globalThis.removeEventListener as unknown as typeof on;
    const first_ = (options?: boolean | { capture?: boolean }): boolean => (typeof options === 'object' ? options.capture === true : options === true);
    const box = { querySelector: (selector: string) => (selector === '.xterm-screen' ? box.screen : null), matches: () => around.isHovered,
      getBoundingClientRect: () => ({ left: 100, top: 50, right: 100 + around.width, bottom: 50 + around.height }),
      screen: { style: styled('screen'), addEventListener: () => undefined, animate: (frames: object, how: object) => scene.note('fades', frames, how) } };
    replaceGlobals({
      HTMLInputElement: FakeInput,
      matchMedia: () => ({ matches: false }),
      getComputedStyle: (of: unknown) => ({ getPropertyValue: (name: string) => (name === '--kng-warning' ? ' #d9b83f' : name.startsWith('padding') ? '8px' : of === box ? `${name === 'width' ? around.width : around.height}px` : '') }),
      navigator: { clipboard: { readText: () => main.test.readText() }, platform: 'Win32' },
      addEventListener: (name: string, hear: Hear, options?: never) => { on(name, hear, first_(options)); },
      removeEventListener: (name: string, hear: Hear, options?: never) => { off(name, hear, first_(options)); },
    });
    Object.assign(page, { visibilityState: 'visible', documentElement: { classList: { contains: () => false } }, fonts: { load: (font: string) => main.test.loadFont(font) } });
    Object.defineProperty(page, 'activeElement', { configurable: true, get: () => around.active, set: () => undefined });
    savedScrollPositions.clear();
    syncParkedTerminals(new Set());
    syncFocusedTerminals(new Set());
    resetRendererFailureReports();
    setRendererFailureSink((_error, tags, contexts) => { scene.note('failure', tags.area, tags.op, contexts); });
    useAgentDriveStore.setState({ noteUserInterrupt: (session: string) => scene.note('interrupts', session) } as never);
    useConfigStore.setState((state) => ({ config: { ...state.config, linkClickTarget: 'default' }, globalConfig: { ...state.globalConfig, hotkeyOverrides: { 'terminal.reset': 'Mod+Shift+K' } } }) as never);

    // A window that is out of sight draws no frame.
    const frame = globalThis.requestAnimationFrame;
    let isOutOfSight = false;
    replaceGlobals({ requestAnimationFrame: (run: FrameRequestCallback) => (isOutOfSight ? 0 : frame(run)) });
    const settled = (): void => scene.note('settled');
    const use = (props: Props): ReturnType<typeof useTerminal> => {
      const given = useTerminal({
        sessionId: props.session === undefined ? 's1' : props.session, fontFamily: props.family, fontSize: props.size, lineHeight: props.line, cursorStyle: props.cursor,
        colors: props.colors, shellName: props.shell, releaseEscapeWhenPointerOutside: props.releases, pasteImageCapability: props.capability,
        onScrollbackSettled: props.settles ? settled : undefined,
        mayTakeArrivalFocus: props.may === undefined ? undefined : (site, element) => { scene.note('may focus', site, element !== null); return props.may === true; },
        linkBrowser: props.browser ? { open: (url) => scene.note('browser', url) } : null,
      });
      (given.terminalRef as { current: unknown }).current = box;
      return given;
    };
    let mounted: ReturnType<typeof mount<Props, ReturnType<typeof useTerminal>>> | undefined;
    const given = () => (mounted as NonNullable<typeof mounted>).result();
    const shown = () => terminal as FakeTerminal;
    const event = (fields: object) => ({ button: 0, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, clientX: 0, clientY: 0, ...fields });
    const leaves: Array<() => void> = [];
    return {
      mount: () => { mounted = mount(use, first); },
      init: () => { given().initTerminal(); },
      props: (props: Props) => { mounted?.update({ ...first, ...props }); },
      unmount: () => { mounted?.unmount(); },
      // What the pane's host calls.
      fit: () => { given().fit(); },
      flush: () => { given().flushResize(); },
      reload: (options?: object) => { given().reloadScrollback(options); },
      focuses: () => { given().focus(); },
      pastes: (text: string) => { scene.note('took', given().paste(text)); },
      suppress: (is: boolean) => { given().suppressDataRef.current = is; },
      state: () => { scene.note('state', given().scrollbackPending.current, given().getDimensions(), given().find.readReach()); },
      capture: () => { scene.note('capture', captureTerminalScrollback('s1') ?? null); },
      find: (query: string, direction: 'older' | 'newer') => { given().find.find(query, direction); },
      clears: () => { given().find.clear(); },
      opens: () => { void given().find.openHistory().then((is) => scene.note('opened', is)); },
      closes: () => { given().find.closeHistory(); },
      returns: () => { given().find.focusTerminal(); },
      listens: () => { leaves.push(given().find.onResults((results) => scene.note('results', results)), given().find.onBufferChange(() => scene.note('changed'))); },
      leaves: () => { for (const leave of leaves.splice(0)) leave(); },
      results: (index: number, count: number) => { for (const addon of shown().addons) if (addon instanceof FakeSearch) addon.results(index, count); },
      // What the main process and the rest of the app say.
      data: (session: string, text: string) => { scene.push('sessions.onData', session, text); },
      resized: (...values: unknown[]) => { scene.push('sessions.onPtyResized', ...values); },
      parked: (...ids: string[]) => { syncParkedTerminals(new Set(ids)); },
      watched: (...ids: string[]) => { syncFocusedTerminals(new Set(ids)); },
      // One that is open when a scene ends stays open, so it counts for its own scene alone.
      landing: () => { runTerminalLayoutChange({ isConnected: true, dataset: {}, contains: () => scene === begun, querySelectorAll: () => [] } as unknown as HTMLElement, () => undefined); },
      page: (name: string, x?: number, y?: number) => { scene.send(name, { detail: x === undefined ? undefined : { x, y } }); },
      // What the user and the program in the terminal do.
      box: (width: number, height: number) => { around.width = width; around.height = height; },
      around: (fields: object) => { Object.assign(around, fields); },
      outOfSight: (is: boolean) => { isOutOfSight = is; },
      visible: (state: string) => { page.visibilityState = state; },
      active: (what: string | null) => { around.active = what === 'terminal' ? shown().textarea : what === 'find' ? findField : what; },
      scroll: (baseY: number, viewportY: number, cursorY = 0) => { Object.assign(shown().place, { baseY, viewportY, cursorY }); shown().tell('scroll', viewportY); },
      lines: (...text: string[]) => { shown().text = text; },
      type: (text: string) => { shown().tell('data', text); },
      selection: (text: string) => { shown().selection = text; },
      key: (fields: object) => { scene.note('takes', shown().keyHandler({ type: 'keydown', ...event(fields), stopPropagation: () => scene.note('stopped') })); },
      windowKey: (fields: object) => { scene.send('keydown', { code: '', repeat: false, ...event(fields) }); },
      hover: (url: string | null) => { if (url === null) shown().linkHandler.leave(); else shown().linkHandler.hover(...[event({}), url, { start: { x: 1, y: 1 }, end: { x: 4, y: 1 } }] as never[]); },
      press: (fields: object) => { for (const hear of shown().presses) hear(event(fields) as never); },
      move: (clientX: number, clientY: number) => { scene.send('mousemove', event({ clientX, clientY })); },
      release: (url: string, fields: object = {}) => { scene.send('mouseup', event(fields)); shown().linkHandler.activate(...[event(fields), url] as never[]); },
      loses: () => { for (const addon of [...shown().addons]) if (addon instanceof FakeWebgl) addon.lose(); },
    };
  }));
}

const wait = (milliseconds: number): Step => ['wait', milliseconds];
const [go, init, unmount, fit, flush, reload, state, landing]: Step[] = [['mount'], ['init'], ['unmount'], ['fit'], ['flush'], ['reload'], ['state'], ['landing']];
const box = (width: number, height: number): Step => ['box', width, height];
const data = (text: string, session = 's1'): Step => ['data', session, text];
const resized = (cols: number, rows: number, origin = 'desktop', session = 's1'): Step => ['resized', session, cols, rows, origin];
const sized = (more: object = {}): Step => ['answer', 'sessions.resize', { colsChanged: true, ...more }];
const held = (cols: number, rows: number): Step => sized({ held: { cols, rows } });
const refused = sized({ refused: true });
const screen = (text: string | null): Step => ['answer', 'sessions.getScrollback', text];
const noSize: Step = ['fail', 'sessions.resize', GONE];
const noScreen: Step = ['fail', 'sessions.getScrollback', GONE];
/** A terminal that shows its first screen, while the size it took is still to be sent. */
const fresh: Step[] = [go, init, sized(), screen('hello'), wait(20)];
/** One that has nothing left to do. */
const shown: Step[] = [...fresh, wait(230), sized()];
const alternate = '\x1b[?1049h';
const agentFrame = '\x1b[?2026hframe\x1b[?2026l';

/** The first screen, and what comes meanwhile. */
const mounts: Array<[Props, Step[]]> = [
  [{ may: true, settles: true }, [go, state, ['pastes', 'x'], ['focuses'], fit, flush, reload, data('early'), init, state, data('held'), data('other', 's2'), sized(), screen('hello'), data('more'), wait(1), state, wait(16), wait(5), data(''), data('last'), wait(1), init, ['focuses'], ['pastes', 'text'], ['capture'], unmount, wait(100), data('gone'), state]],
  [{ may: false }, shown],
  [{}, [...shown, ['active', 'find'], reload, sized(), screen('again'), wait(20), ['active', null], reload, sized(), screen('again'), wait(20)]],
  [{ session: null, settles: true }, [go, init, state, ['type', 'x'], box(400, 300), fit, wait(300), reload, flush, wait(1), ['pastes', 'x'], unmount]],
  [{ settles: true }, [go, init, sized(), screen(null), wait(20), data('x'), wait(1), unmount]],
  [{ settles: true, may: true }, [go, init, noSize, wait(20), state, data('after'), wait(5), reload, sized(), noScreen, wait(20), reload, sized(), screen('ok'), wait(20)]],
  // Held back while another pane of the session has the output, and written by none.
  [{}, [go, ['suppress', true], init, sized(), wait(20), data('dropped'), wait(1), ['suppress', false], data('kept'), wait(1)]],
  [{}, [go, init, sized(), screen(`a\x1b]52;c;aGk=\x07b${'x'.repeat(70_000)}`), wait(1), wait(1), wait(20)]],
  // A pane with no room, one before its cells can be measured, and one that WebGL is refused to.
  [{}, [go, box(0, 0), init, sized(), screen('hello'), wait(20), state, box(816, 616), fit, wait(200)]],
  [{}, [go, ['around', { isMeasurable: false }], init, sized(), screen('hello'), wait(20), ['around', { isMeasurable: true }], fit, wait(200)]],
  [{}, [go, ['around', { hasWebgl: false }], init, sized(), screen('hello'), wait(20), ['around', { hasWebgl: true }], wait(2000), fit, wait(200)]],
  [{ family: 'Fira Code', size: 3, line: 0.5, cursor: 'underline', colors: { background: '#101010', foreground: '#eeeeee', cursor: '#ff0000' } }, shown],
  [{ size: 16, line: 1.5 }, [go, init, unmount, sized(), screen('late'), wait(6000)]],
  [{ settles: true }, [go, init, unmount, noSize, wait(6000)]],
  [{ settles: true }, [go, init, unmount, sized(), noScreen, wait(6000)]],
  [{ session: '', settles: true }, [go, init, state, ['type', 'x'], box(400, 300), fit, wait(300), reload, flush, wait(1), unmount]],
];

/** The first screen that does not come, and screens that overtake each other. */
const watchdogs: Array<[Props, Step[]]> = [
  [{ may: true, settles: true }, [go, init, sized(), data('held'), wait(4999), wait(1), wait(16), screen('late'), wait(20), screen('second'), wait(20), state]],
  [{ may: true, settles: true }, [go, init, wait(5000), wait(5000), wait(5000), state, sized(), screen('late'), screen('later'), wait(20)]],
  [{ may: true }, [go, init, wait(5000), screen('second'), wait(2), reload, wait(5000), sized(), sized(), screen('third'), wait(20), reload, wait(5000), wait(100)]],
  [{ may: true }, [go, init, sized(), reload, sized(), screen('first'), wait(5), screen('second'), wait(20)]],
  [{ may: true }, [go, init, sized(), screen('first'), reload, wait(1), sized(), screen('second'), wait(20)]],
  [{ may: true }, [go, init, sized(), screen('y'.repeat(140_000)), wait(1), reload, wait(5), sized(), screen('second'), wait(20)]],
  [{ may: true }, [...shown, ['reload', { skipFocus: true }], sized(), noScreen, wait(20), ['reload', { skipResize: true }], noScreen, wait(20)]],
  [{ may: true }, [go, init, ['reload', { skipResize: true, skipFocus: true }], sized(), screen('stale'), screen('new'), wait(20), reload, sized(), noScreen, wait(20)]],
];

/** Sizes the user makes, and those the main process keeps instead. */
const sizes: Array<[Props, Step[]]> = [
  [{}, [...shown, box(600, 400), fit, wait(199), wait(1), sized(), fit, box(500, 400), fit, flush, wait(300), flush, sized(), box(400, 300), fit, box(300, 200), fit, wait(200), unmount]],
  [{}, [...shown, ['scroll', 100, 100], box(600, 400), fit, ['scroll', 100, 40], box(500, 400), fit, wait(200)]],
  // The grid it has to show is wider than the pane, so the text shrinks to it.
  [{}, [go, init, held(160, 40), screen('hello'), wait(20), fit, held(160, 40), box(900, 700), fit, held(160, 40), box(1600, 900), fit, sized(), wait(300), state]],
  [{}, [...shown, box(600, 400), fit, wait(200), held(100, 30), fit, held(110, 30), fit, held(110, 30), fit, refused, reload, held(110, 30), screen('again'), wait(20), unmount]],
  // One that is smaller than the pane keeps the font.
  [{}, [...shown, box(600, 400), fit, wait(200), held(40, 10), fit, sized(), state, wait(200)]],
  // Far too large, and one that cannot be measured.
  [{}, [...shown, box(300, 200), fit, wait(200), held(400, 200), state, fit, wait(200)]],
  [{}, [...shown, box(300, 200), fit, wait(200), ['around', { isMeasurable: false }], held(60, 20), ['around', { isMeasurable: true }], fit, wait(300)]],
  [{}, [...shown, box(600, 400), fit, wait(200), held(100, 30), ['scroll', 50, 50], box(300, 100), fit, box(100, 30), fit, held(100, 30), wait(300)]],
  // An answer that a newer question overtook.
  [{}, [...shown, box(600, 400), fit, wait(200), box(500, 400), fit, wait(200), held(100, 30), sized(), state]],
  [{}, [...shown, box(600, 400), fit, wait(200), noSize, box(500, 400), fit, wait(200), sized(), state]],
  [{ size: 9 }, [...shown, box(300, 200), fit, wait(200), held(70, 20), state, ['props', { size: 20 }], wait(20), sized(), state]],
  [{}, [...shown, box(600, 400), fit, wait(200), unmount, noSize, wait(300)]],
  [{}, [...shown, box(600, 400), fit, wait(200), unmount, held(100, 30), wait(300)]],
  // WebGL goes and comes back, and its cells are narrower.
  [{}, [...shown, ['loses'], wait(300), box(600, 400), fit, wait(200), held(100, 30), wait(2000), fit, sized(), ['loses'], state, unmount]],
];

/** While a layout lands, a new size waits out of sight until the program has painted for it. */
const holds: Array<[Props, Step[]]> = [
  [{}, [...fresh, landing, box(600, 400), fit, wait(16), sized(), wait(400), sized(), state]],
  // The agent paints its frame, and then the terminal takes the size.
  [{}, [...shown, landing, box(600, 400), fit, fit, data('kept back'), wait(16), sized(), wait(100), data(agentFrame), wait(20), wait(200), state]],
  [{}, [...shown, landing, box(1000, 800), fit, wait(16), sized(), wait(300), wait(200), state, wait(300)]],
  // The pane moves on while the hold is open.
  [{}, [...shown, landing, box(600, 400), fit, wait(16), box(1000, 700), fit, wait(16), sized(), sized(), wait(700), state]],
  [{}, [...shown, landing, box(600, 400), fit, wait(16), sized(), box(700, 400), fit, box(600, 400), fit, wait(900), state]],
  [{}, [...shown, landing, box(600, 400), fit, box(816, 616), fit, wait(20), state]],
  [{}, [...shown, landing, box(600, 400), fit, wait(16), sized(), wait(195), box(700, 400), fit, box(600, 400), fit, wait(400), state]],
  // Answers that keep another size, that fail, and that never come.
  [{}, [...shown, landing, box(600, 400), fit, wait(16), held(90, 30), wait(300), state, fit, sized(), wait(300)]],
  [{}, [...shown, landing, box(600, 400), fit, wait(16), refused, wait(300), state, wait(300)]],
  [{}, [...shown, landing, box(600, 400), fit, wait(16), noSize, wait(300), state]],
  [{}, [...shown, landing, box(600, 400), fit, wait(16), wait(999), wait(100), state, sized(), wait(100)]],
  // What ends a hold: a new screen, another session's pane, a hidden page.
  [{}, [...shown, landing, box(600, 400), fit, wait(16), reload, sized(), sized(), screen('again'), wait(500), state]],
  [{}, [...shown, landing, box(600, 400), fit, data('x'), unmount, wait(3000)]],
  [{}, [...shown, landing, ['visible', 'hidden'], box(600, 400), fit, ['visible', 'visible'], ['around', { isHidden: true }], box(610, 400), fit, ['around', { isHidden: false }], ['parked', 's1'], box(620, 400), fit, ['suppress', true], ['parked'], box(630, 400), fit, wait(300)]],
  [{}, [go, init, landing, box(600, 400), fit, sized(), screen('hello'), wait(300), state]],
  [{}, [...shown, ['scroll', 100, 100], landing, box(600, 400), fit, ['scroll', 100, 20], wait(16), sized(), wait(400)]],
  [{}, [...shown, landing, box(600, 400), fit, data('z'.repeat(200_000)), wait(16), sized(), wait(700), state]],
  // A window that draws no frame never sends the size.
  [{}, [...shown, landing, ['outOfSight', true], box(600, 400), fit, data('kept back'), wait(1999), state, wait(1), state, ['outOfSight', false], fit, wait(300), sized(), state]],
  [{}, [...shown, landing, ['outOfSight', true], box(1000, 800), fit, wait(1000), box(900, 700), fit, wait(1999), wait(1), wait(300), state]],
  // The program says another size meanwhile.
  [{}, [...shown, landing, box(600, 400), fit, resized(80, 24), wait(16), sized(), wait(400), resized(80, 24), wait(150), sized(), screen('again'), wait(20)]],
  [{}, [...shown, resized(80, 24), landing, box(600, 400), fit, wait(150), sized(), wait(400), state]],
];

/** What the main process says of the program's size. */
const echoes: Array<[Props, Step[]]> = [
  [{}, [...shown, resized(97, 34), resized(80, 24, 'desktop', 's2'), resized(80, 24, 'mobile'), resized(80, 24, 'park'), wait(500), resized(80, 24), wait(149), wait(1), sized(), screen('again'), wait(20), resized(80, 24, 'spawn'), wait(150), sized(), screen('again'), wait(20), resized(80, 24), wait(500), wait(10_000), resized(80, 24), wait(150)]],
  [{}, [...shown, resized(80, 24), wait(100), resized(81, 24), wait(149), wait(1), refused, resized(80, 24), wait(500), wait(9500), resized(80, 24), wait(150), noSize, wait(20)]],
  [{}, [go, init, resized(80, 24), sized(), screen('hello'), wait(1), wait(150), wait(49), wait(300)]],
  [{}, [go, init, resized(80, 24), resized(97, 34), sized(), screen('hello'), wait(300)]],
  [{}, [...shown, ['parked', 's1'], resized(80, 24), wait(300), ['parked'], screen('back'), wait(1), wait(150), sized(), screen('again'), wait(20)]],
  // Something else began in the moment before it asks again.
  [{}, [...shown, resized(80, 24), wait(100), ['parked', 's1'], wait(100), ['parked'], screen('back'), wait(200), sized(), screen('again'), wait(20)]],
  [{}, [...shown, resized(80, 24), wait(100), reload, wait(100), sized(), screen('hello'), wait(200), sized(), screen('again'), wait(20)]],
  [{}, [...shown, resized(80, 24), wait(150), ['parked', 's1'], sized(), wait(20)]],
  [{}, [...shown, resized(80, 24), wait(150), reload, sized(), sized(), screen('one'), wait(20)]],
  [{}, [...shown, box(600, 400), fit, resized(80, 24), wait(200), sized(), resized(80, 24), wait(150), sized(), screen('again'), wait(20)]],
  [{}, [...shown, resized(80, 24), box(600, 400), fit, wait(150), wait(50), sized(), wait(300)]],
  [{}, [...shown, box(600, 400), fit, wait(200), held(100, 30), wait(200), held(100, 30), resized(100, 30), wait(200), resized(90, 30), wait(150), held(90, 30), screen('again'), wait(20), state]],
  [{}, [...shown, resized(80, 24), unmount, wait(300)]],
  [{}, [...shown, resized(80, 24), wait(150), unmount, noSize, wait(300)]],
  [{}, [...shown, ['scroll', 100, 40], resized(80, 24), wait(150), sized(), screen('again'), wait(20), state]],
  [{ session: null }, [go, init, resized(80, 24), wait(300)]],
];

/** A screen that is written again. */
const reloads: Array<[Props, Step[]]> = [
  [{ may: true, settles: true }, [...shown, data('a'), wait(1), reload, data('held'), sized(), data('held too'), screen('whole'), data('new'), wait(1), wait(20)]],
  [{ may: true }, [...shown, reload, sized(), screen(null), wait(20), reload, sized(), screen(''), wait(20)]],
  // An agent's screen of another width is asked for once more.
  [{ may: true, settles: true }, [...shown, reload, sized(), screen(alternate), box(600, 400), wait(1), wait(20), sized(), screen(alternate), box(500, 400), wait(1), wait(20), wait(200)]],
  [{ may: true }, [...shown, reload, sized(), screen('plain'), box(600, 400), wait(1), wait(300)]],
  [{ may: true }, [...shown, ['reload', { skipFocus: true }], sized(), screen(alternate), box(600, 400), wait(1), sized(), screen(alternate), wait(20), reload, sized(), screen(alternate), box(500, 400), wait(1), sized(), screen(alternate), wait(20)]],
  [{ may: true }, [...shown, ['parked', 's1', 's2'], data('dropped'), wait(1), ['parked', 's2'], screen('back'), wait(20), ['parked', 's1'], ['parked', 's1'], ['parked'], ['watched', 's1'], screen('back'), wait(20)]],
  [{ may: true }, [...shown, ['watched', 's1'], screen('back'), wait(20), ['watched', 's1', 's2'], ['watched'], wait(20), reload, ['watched', 's1'], sized(), screen('whole'), wait(20)]],
  // Its place took another size while nobody saw it, so the program is told as soon as it shows.
  [{ may: true }, [...shown, ['parked', 's1'], box(600, 400), wait(300), ['parked'], screen('back'), wait(20), wait(230), sized(), state]],
  // Where the user had scrolled to.
  [{}, [...shown, ['scroll', 100, 30], unmount, go, init, ['scroll', 100, 100], sized(), screen('hello'), wait(20), ['scroll', 100, 100], unmount, go, init, sized(), screen('hello'), wait(20)]],
  [{}, [...shown, ['scroll', 100, 30], reload, sized(), screen('again'), wait(20), fit, state]],
  // The key that resets it.
  [{ may: true }, [...shown, ['windowKey', { key: 'k', ctrlKey: true, shiftKey: true }], ['active', 'terminal'], ['windowKey', { key: 'k', ctrlKey: true, shiftKey: true, repeat: true }], ['windowKey', { key: 'k', ctrlKey: true, shiftKey: true }], ['answer', 'sessions.resetTerminal', null], screen('clean'), wait(20), ['windowKey', { key: 'k', ctrlKey: true, shiftKey: true }], ['fail', 'sessions.resetTerminal', GONE], wait(20)]],
  [{ session: null }, [go, init, ['active', 'terminal'], ['windowKey', { key: 'k', ctrlKey: true, shiftKey: true }]]],
];

/** Another look, for a terminal that is there. */
const blue = { background: '#000080' };
const loaded: Step = ['answer', 'test.loadFont', null];
const looks: Array<[Props, Step[]]> = [
  [{}, [['mount'], ['props', { size: 16 }], init, sized(), screen('hello'), wait(20), ['props', { size: 16, line: 1.2, cursor: 'block', colors: { background: '#222222' } }], ['props', { size: 16, line: 1.2, cursor: 'block', colors: { background: '#222222' } }], ['props', { size: 18, colors: { cursor: '#ffffff' } }], wait(300), loaded, wait(200)]],
  [{}, [...shown, ['props', { family: 'Fira Code' }], ['props', { family: 'Fira Mono' }], loaded, loaded, wait(200), ['props', { size: 20 }], ['fail', 'test.loadFont', GONE], ['props', { size: 10 }], unmount, loaded, wait(200)]],
  [{}, [...shown, box(600, 400), fit, wait(200), held(100, 30), ['props', { colors: { background: '#333333' } }], sized(), ['props', { size: 30, colors: { background: '#333333' } }], loaded, wait(200), sized(), state]],
  [{}, [...shown, box(600, 400), fit, wait(200), held(100, 30), ['props', { family: 'Fira Code' }], loaded, held(100, 30), state]],
  // One part of the look at a time.
  [{}, [...shown, ['props', { cursor: 'bar' }], ['props', { cursor: 'bar', colors: blue }], ['props', { cursor: 'bar', colors: { ...blue } }], ['props', { cursor: 'bar', colors: { ...blue, foreground: '#eeeeee' } }],
    ['props', { cursor: 'bar', colors: { ...blue, foreground: '#eeeeee', cursor: '#ff0000' } }], ['props', { cursor: 'bar', line: 1.4, colors: { ...blue, foreground: '#eeeeee', cursor: '#ff0000' } }], wait(200), sized(), ['props', {}], wait(200), sized(), state]],
];

/** The keyboard, the mouse and the clipboard. */
const url = 'https://example.com/';
const [press, release]: Step[] = [['press', {}], ['release', url]];
const inputs: Array<[Props, Step[]]> = [
  [{ shell: 'bash' }, [...shown, ['type', 'a'], ['type', 'b'], ['key', { key: 'a' }], ['key', { key: 'c', ctrlKey: true }], ['selection', 'some text  \n'], ['key', { key: 'c', ctrlKey: true }], ['key', { key: 'v', ctrlKey: true }], ['answer', 'test.readText', 'pasted'],
    ['key', { key: 'v', metaKey: true }], ['answer', 'test.readText', ''], ['answer', 'clipboard.readImage', '/tmp/my shot.png'], ['answer', 'sessions.copyFileToHost', null], ['key', { key: 'Enter', ctrlKey: true }], ['key', { key: 'Escape' }], ['type', 'end'], unmount]],
  [{ releases: true }, [...shown, ['key', { key: 'Escape' }], ['around', { isHovered: false }], ['key', { key: 'Escape' }]]],
  [{ capability: { pastedImageReferenceTemplate: 'Look at {path}' } }, [...shown, ['props', { capability: { pastedImageReferenceTemplate: 'See {path}' } }], ['key', { key: 'v', ctrlKey: true }], ['fail', 'test.readText', GONE], ['answer', 'clipboard.readImage', '/tmp/shot.png'], ['answer', 'sessions.copyFileToHost', null]]],
  [{ session: null }, [go, init, ['key', { key: 'c', ctrlKey: true }], ['key', { key: 'Enter', ctrlKey: true }]]],
  // The page's own menu.
  [{}, [go, ['page', 'terminal-copy', 200, 100], init, ['selection', 'copied'], ['page', 'terminal-copy', 200, 100], ['page', 'terminal-copy', 99, 100], ['page', 'terminal-copy', 100, 50], ['page', 'terminal-copy', 916, 666], ['page', 'terminal-copy', 917, 666], ['page', 'terminal-copy'], ['page', 'terminal-select-all', 200, 100], ['page', 'terminal-select-all', 200, 1000],
    ['page', 'terminal-paste', 200, 100], ['answer', 'test.readText', 'pasted'], ['page', 'terminal-paste', 200, 100], ['answer', 'test.readText', ''], ['page', 'terminal-paste', 200, 100], ['fail', 'test.readText', GONE], ['page', 'terminal-paste', 0, 0], ['page', 'terminal-paste', 200, 100], unmount, ['answer', 'test.readText', 'late'], ['page', 'terminal-copy', 200, 100]]],
  // A click on a link is not the program's too, unless it becomes a drag.
  [{}, [...shown, ['active', 'terminal'], ['hover', url], press, ['type', '\x1b[<0;1;1M'], release, ['type', '\x1b[<0;1;1m'], wait(0), press, ['type', '\x1b[<0;2;1M'], ['move', 3, 0], ['move', 9, 0], ['type', '\x1b[<32;3;1M'], release, ['type', '\x1b[<0;3;1m'], wait(0), ['hover', null], wait(0), press, ['type', '\x1b[<0;4;1M'], ['type', '\x1b[<64;4;1M'], release]],
  [{ browser: true }, [...shown, ['hover', url], press, ['type', '\x1b[<0;1;1M'], release, wait(0), ['press', { ctrlKey: true }], ['type', '\x1b[<16;1;1M'], ['release', url, { ctrlKey: true }], wait(0), ['props', { browser: false }], ['press', { ctrlKey: true }], ['release', url, { ctrlKey: true }]]],
];

/** The find bar, and an agent's whole conversation. */
const finds: Array<[Props, Step[]]> = [
  [{}, [go, ['find', 'x', 'older'], ['clears'], ['opens'], ['closes'], ['returns'], ['listens'], init, ['find', 'x', 'older'], ['find', 'x', 'newer'], ['results', 2, 5], sized(), screen(alternate), wait(20), ['scroll', 30, 30, 7], state, ['clears'], ['results', -1, 9], ['leaves'], ['results', 1, 2], ['returns']]],
  [{ colors: { background: 'tomato' } }, [...shown, ['find', 'y', 'older'], ['opens'], data(alternate), wait(1), ['opens'], ['answer', 'sessions.openHistoryView', 'opened'], data('\x1b[?1049l'), wait(1), ['props', { colors: { background: '#111111' } }], ['closes'], ['answer', 'sessions.closeHistoryView', null], data(alternate), wait(1), ['closes'], ['props', {}]]],
  [{}, [...shown, data(alternate), wait(1), ['opens'], ['answer', 'sessions.openHistoryView', 'unsupported'], ['closes'], ['opens'], ['fail', 'sessions.openHistoryView', GONE], ['opens'], data(`\x1b[?1049l`), wait(1), data(alternate), wait(1), ['answer', 'sessions.openHistoryView', 'did-not-open'], ['opens'], unmount, ['answer', 'sessions.openHistoryView', 'opened']]],
  [{ session: null }, [go, init, ['opens'], ['closes'], ['find', 'z', 'older']]],
  // Closed, and opened again.
  [{}, [...shown, ['listens'], ['find', 'x', 'older'], ['results', 2, 5], ['clears'], ['results', -1, 0], ['find', 'x', 'older'], ['results', 2, 5], ['find', 'x', 'older'], ['find', 'x', 'newer'], ['results', 1, 5], ['leaves']]],
];

export default {
  'terminal-mount': { call: pane, inputs: mounts },
  'terminal-watchdog': { call: pane, inputs: watchdogs },
  'terminal-size': { call: pane, inputs: sizes },
  'terminal-frame-hold': { call: pane, inputs: holds },
  'terminal-echo': { call: pane, inputs: echoes },
  'terminal-reload': { call: pane, inputs: reloads },
  'terminal-look': { call: pane, inputs: looks },
  'terminal-input': { call: pane, inputs: inputs },
  'terminal-history': { call: pane, inputs: finds },
};
