// Opens the original terminal on the stand-in page, hands it keys, clicks, the wheel, an input method
// and searches, and writes down what it sent and what was selected after each one.
import { type PageElement, type PageEvent, clearPage, dispatch, page, wait } from './page';
import { SearchAddon } from '@xterm/addon-search';
import { Terminal } from '@xterm/xterm';
import { activateUnicode11 } from '../../../../src/shared/terminal/xterm-unicode11';
import { TERMINAL_VT_EXTENSIONS, swallowXtversionQuery } from '../../../../src/renderer/utils/terminal-query-replies';

/** The keys held during a key press or a click: any of `s`hift, `a`lt, `c`trl, `m`eta and alt`g`raph. */
type Held = string;

export type Act =
  | { write: string }
  | { size: [number, number] }
  | { wait: number }
  | { key: 'keydown' | 'keyup'; name: string; code: string; number: number; held: Held }
  | { press: number; held: Held }
  | { insert: string; composed: boolean }
  | { compose: 'compositionstart' | 'compositionupdate' | 'compositionend'; text: string }
  | { box: [text: string, start: number, end: number] }
  | { mouse: 'mousedown' | 'mousemove' | 'mouseup'; at: [number, number]; button: number; buttons: number; clicks: number; held: Held; time: number; outside: boolean }
  | { wheel: number; mode: number; at: [number, number]; held: Held; sideways?: number }
  | { beside: [number, number] }
  | { hidden: boolean }
  | { history: number }
  | { menu: [number, number] }
  | { over: boolean }
  | { bar: 'pointerdown' | 'pointermove' | 'pointerup'; at: [number, number]; button: number }
  | { fingers: 'touchstart' | 'touchmove' | 'touchend'; at: [id: number, x: number, y: number][]; outside: boolean }
  | { paste: string }
  | { focus: boolean }
  | { call: 'selectAll' | 'clearSelection' | 'scrollToBottom' | 'reset' }
  | { closeFind: true }
  | { scroll: number }
  | { line: number }
  | { keeps: boolean }
  | { slow: boolean }
  | { release: 'first' | 'last' }
  | { select: [column: number, row: number, length: number] }
  | { find: string; older: boolean }
  | { links: [row: number, provider: number, links: [x1: number, y1: number, x2: number, y2: number, text: string][]][] };

interface OriginalCore {
  element: PageElement;
  screenElement: PageElement;
  textarea: PageElement;
  _compositionView: PageElement;
  _selectionService: { selectionStart?: [number, number]; selectionEnd?: [number, number]; _activeSelectionMode: number };
  _renderService: { _handleIntersectionChange(entry: { isIntersecting: boolean }): void };
  _decorationService: { decorations: Iterable<{ marker: { line: number }; options: { x: number; width: number; layer: string } }> };
  _viewport: { _scrollableElement: { _verticalScrollbar: { slider: { domNode: PageElement; getTop?(): number }; domNode: { domNode: PageElement } } } };
}

const DECORATIONS = { matchBackground: '#111111', matchOverviewRuler: '#111111', activeMatchBackground: '#222222', activeMatchBorder: '#333333', activeMatchColorOverviewRuler: '#222222' };

function held(keys: Held): Record<string, boolean> {
  return { shiftKey: keys.includes('s'), altKey: keys.includes('a'), ctrlKey: keys.includes('c'), metaKey: keys.includes('m'), altGraph: keys.includes('g') };
}

/** `p` when the browser was told not to do its own thing, and `s` when nothing around the terminal hears of it. */
function outcome(event: PageEvent): string {
  return `${event.defaultPrevented ? 'p' : ''}${event.isStopped ? 's' : ''}`;
}

/** After these the original's marks move with the lines, and the port's wait for the next search. */
function movesLines(step: Act): boolean {
  return 'size' in step || ('write' in step && ['\x1bM', '\x1b[M', '\x1b[2J', '\x1b[3J'].some((code) => step.write.includes(code)));
}

export function interact(size: [number, number], scrollback: number, acts: Act[]): object[] {
  clearPage();
  const terminal = new Terminal({ cols: size[0], rows: size[1], scrollback, allowProposedApi: true, logLevel: 'off', vtExtensions: TERMINAL_VT_EXTENSIONS });
  activateUnicode11(terminal);
  swallowXtversionQuery(terminal);
  terminal.open(page.createElement('div') as unknown as HTMLElement);
  const core = (terminal as unknown as { _core: OriginalCore })._core;
  const search = new SearchAddon({ highlightLimit: 20 });
  terminal.loadAddon(search);
  const outside = page.createElement('div');
  let log: string[] = [];
  let hasMovedLines = false;
  terminal.onData((data) => { log.push(`data ${data}`); });
  terminal.onBinary((data) => { log.push(`binary ${data}`); });
  terminal.onSelectionChange(() => { log.push('selection'); });
  search.onDidChangeResults(({ resultIndex, resultCount }) => { log.push(`found ${resultIndex} of ${resultCount}`); hasMovedLines = false; });
  /** Whether the page keeps its keys to itself, and whether its link finders take their time. */
  let [keepsKeys, isSlow] = [false, false];
  const waiting: (() => void)[] = [];
  terminal.attachCustomKeyEventHandler(() => !keepsKeys);
  let answers = new Map<string, [number, number, number, number, string][]>();
  for (const provider of [0, 1]) {
    terminal.registerLinkProvider({
      provideLinks(row, callback) {
        const links = answers.get(`${row} ${provider}`);
        log.push(`links ${provider} on ${row}`);
        const answer = (): void => callback(links?.map(([x1, y1, x2, y2, text]) => ({
          text,
          range: { start: { x: x1, y: y1 }, end: { x: x2, y: y2 } },
          activate: () => { log.push(`open ${text}`); },
          hover: () => { log.push(`enter ${text}`); },
          leave: () => { log.push(`leave ${text}`); },
        })));
        if (isSlow) waiting.push(answer);
        else answer();
      },
    });
  }
  terminal.options.linkHandler = {
    activate: (_event, uri) => { log.push(`open ${uri}`); },
    hover: (_event, uri, range) => { log.push(`enter ${uri} ${range.start.x},${range.start.y} to ${range.end.x},${range.end.y}`); },
    leave: (_event, uri) => { log.push(`leave ${uri}`); },
  };
  wait(100);
  log = [];

  function act(step: Act): string {
    const { slider, domNode: track } = core._viewport._scrollableElement._verticalScrollbar;
    if ('write' in step) {
      // Otherwise the original writes ahead of what waits, when the user typed something just before.
      wait(0);
      terminal.write(step.write);
      wait(0);
    }
    else if ('size' in step) terminal.resize(...step.size);
    else if ('wait' in step) wait(step.wait);
    else if ('key' in step) return outcome(dispatch(core.textarea, step.key, { key: step.name, code: step.code, keyCode: step.number, ...held(step.held) }));
    else if ('press' in step) return outcome(dispatch(core.textarea, 'keypress', { charCode: step.press, which: step.press, keyCode: step.press, key: String.fromCharCode(step.press), ...held(step.held) }));
    else if ('insert' in step) return outcome(dispatch(core.textarea, 'input', { data: step.insert, inputType: 'insertText', composed: step.composed }));
    else if ('compose' in step) return outcome(dispatch(core.textarea, step.compose, { data: step.text }));
    else if ('box' in step) [core.textarea.value, core.textarea.selectionStart, core.textarea.selectionEnd] = step.box;
    else if ('mouse' in step) {
      const [clientX, clientY] = step.at;
      return outcome(dispatch(step.outside ? page : core.screenElement, step.mouse, { clientX, clientY, button: step.button, buttons: step.buttons, detail: step.clicks, timeStamp: step.time, ...held(step.held) }));
    } else if ('wheel' in step) {
      const [clientX, clientY] = step.at;
      const deltaX = step.sideways ?? 0;
      return outcome(dispatch(core.screenElement, 'wheel', { clientX, clientY, deltaX, deltaY: step.wheel, deltaMode: step.mode, wheelDeltaX: deltaX * -1.2, wheelDeltaY: step.wheel * -1.2, DOM_DELTA_LINE: 1, ...held(step.held) }));
    } else if ('beside' in step) return outcome(dispatch(core.element, 'mousemove', { clientX: step.beside[0], clientY: step.beside[1], button: 0, buttons: 0, ...held('') }));
    else if ('hidden' in step) core._renderService._handleIntersectionChange({ isIntersecting: !step.hidden });
    else if ('history' in step) terminal.options.scrollback = step.history;
    else if ('closeFind' in step) search.clearDecorations(); else if ('menu' in step) return outcome(dispatch(core.screenElement, 'contextmenu', { clientX: step.menu[0], clientY: step.menu[1], button: 2 }));
    else if ('over' in step) dispatch(core.screenElement, step.over ? 'mouseover' : 'mouseleave', { pageX: 0, pageY: 0 });
    else if ('bar' in step) {
      const [pageX, pageY] = step.at;
      const [top, height] = [slider.domNode.style.top, slider.domNode.style.height].map((side) => Number.parseInt(String(side), 10));
      const target = step.bar !== 'pointerdown' ? page : pageY >= top && pageY < top + height ? slider.domNode : track.domNode;
      return outcome(dispatch(target, step.bar, { pageX, pageY, offsetX: pageX, offsetY: pageY, button: step.button, buttons: 1, pointerId: 1 }));
    } else if ('fingers' in step) {
      const target = step.outside ? outside : core.screenElement;
      const touches = step.at.map(([identifier, x, y]) => ({ identifier, target, clientX: x, clientY: y, pageX: x, pageY: y }));
      const list = { length: touches.length, item: (index: number) => touches[index] };
      return outcome(dispatch(target, step.fingers, { touches: list, targetTouches: list, changedTouches: list }));
    } else if ('paste' in step) return outcome(dispatch(core.textarea, 'paste', { clipboardData: { getData: () => step.paste } }));
    else if ('focus' in step) core.textarea[step.focus ? 'focus' : 'blur']();
    else if ('call' in step) terminal[step.call]();
    else if ('scroll' in step) terminal.scrollLines(step.scroll);
    else if ('line' in step) terminal.scrollToLine(step.line);
    else if ('keeps' in step) keepsKeys = step.keeps;
    else if ('slow' in step) isSlow = step.slow;
    else if ('release' in step) (step.release === 'first' ? waiting.shift() : waiting.pop())?.();
    else if ('select' in step) terminal.select(...step.select);
    else if ('find' in step) search[step.older ? 'findPrevious' : 'findNext'](step.find, { decorations: DECORATIONS });
    else answers = new Map(step.links.map(([row, provider, links]) => [`${row} ${provider}`, links]));
    return '';
  }

  // Each answer holds only what the step changed.
  let last: Record<string, unknown> = {};
  return acts.map((step) => {
    log = [];
    hasMovedLines ||= movesLines(step);
    const kept = act(step);
    const { selectionStart: start, selectionEnd: end, _activeSelectionMode: mode } = core._selectionService;
    const { slider, domNode: bar } = core._viewport._scrollableElement._verticalScrollbar;
    const names = [...core.element.classList.names].filter((name) => !/^(terminal|xterm|xterm-dom-renderer-owner-\d+)$/.test(name)).sort();
    const pointer = core.screenElement.classList.contains('xterm-cursor-pointer');
    const now: Record<string, unknown> = {
      top: terminal.buffer.active.viewportY,
      selected: start && end && terminal.hasSelection() ? `${start} to ${end}${mode === 3 ? ' columns' : ''}` : '',
      text: terminal.getSelection(),
      box: `${core.textarea.selectionStart} ${core.textarea.selectionEnd} ${core.textarea.value}`,
      look: [...names, ...(pointer ? ['pointer'] : []), ...(core._compositionView.classList.contains('active') ? [`composing ${core._compositionView.textContent}`] : [])].join(' '),
      slider: `${slider.domNode.style.top} ${slider.domNode.style.height} ${bar.domNode.classList.contains('xterm-visible') ? 'shown' : ''}`,
      // A mark that is gone stays in xterm's list at line -1, where nothing draws it.
      marks: hasMovedLines ? 'moved' : [...core._decorationService.decorations].filter(({ marker }) => marker.line >= 0).map(({ marker, options }) => `${marker.line}:${options.x}+${options.width}${options.layer === 'top' ? '*' : ''}`).sort().join(' '),
    };
    const changed = Object.fromEntries(Object.entries(now).filter(([name, value]) => last[name] !== value));
    last = now;
    return { ...(kept && { kept }), ...(log.length > 0 && { log }), ...changed };
  });
}
