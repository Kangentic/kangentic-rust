/** xterm.js as the app sets it up, with the functions that our example page (`examples/page.rs`) has too. */
import { SearchAddon } from '@xterm/addon-search';
import { WebglAddon } from '@xterm/addon-webgl';
import { type ILink, type ITerminalOptions, type ITheme, Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import { TERMINAL_VT_EXTENSIONS, swallowXtversionQuery } from '../../../../../src/renderer/utils/terminal-query-replies';
import { activateUnicode11 } from '../../../../../src/shared/terminal/xterm-unicode11';

/** What a test can choose. What it leaves out is as xterm has it. */
export interface Options {
  font?: string; size?: number; weight?: string; boldWeight?: string; lineHeight?: number; letterSpacing?: number;
  cursor?: 'block' | 'underline' | 'bar';
  blink?: boolean;
  /** The cursor while the keyboard is elsewhere. */
  resting?: 'outline' | 'block' | 'bar' | 'underline' | 'none';
  scrollback?: number;
  theme?: 'usual' | 'paper';
}

/** What happened: its name, and what came with it. */
export type Told = (name: string, value: string) => void;

const THEMES: Record<NonNullable<Options['theme']>, ITheme> = {
  usual: {},
  paper: {
    foreground: '#304050', background: '#f0e8e0', cursor: '#00a040', cursorAccent: '#ffffff',
    selectionBackground: '#4080c0', selectionInactiveBackground: '#a0a0a0', selectionForeground: '#102030',
  },
};
const MARKS = { matchBackground: '#5a4f1d', matchOverviewRuler: '#5a4f1d', activeMatchBackground: '#8c7a2b', activeMatchBorder: '#d9b83f', activeMatchColorOverviewRuler: '#8c7a2b' };

function optionsOf({ font, size, weight, boldWeight, lineHeight, letterSpacing, cursor, blink, resting, scrollback, theme }: Options): ITerminalOptions {
  const options: ITerminalOptions = {
    fontFamily: font, fontSize: size, fontWeight: weight as ITerminalOptions['fontWeight'], fontWeightBold: boldWeight as ITerminalOptions['fontWeightBold'],
    lineHeight, letterSpacing, cursorStyle: cursor, cursorBlink: blink, cursorInactiveStyle: resting, scrollback, theme: theme && THEMES[theme],
  };
  return Object.fromEntries(Object.entries(options).filter(([, value]) => value !== undefined));
}

export class Shown {
  private readonly terminal: Terminal;
  private search = new SearchAddon();
  private webgl?: WebglAddon;
  private isSlow = false;
  private asked: (() => void)[] = [];

  constructor(parent: HTMLElement, columns: number, rows: number, options: Options, private readonly told: Told) {
    const terminal = new Terminal({ cols: columns, rows, allowProposedApi: true, logLevel: 'off', vtExtensions: TERMINAL_VT_EXTENSIONS, ...optionsOf(options) });
    this.terminal = terminal;
    activateUnicode11(terminal);
    swallowXtversionQuery(terminal);
    this.loadSearch();
    terminal.onData((text) => told('send', text));
    terminal.onBinary((bytes) => told('bytes', [...bytes].map((byte) => byte.charCodeAt(0)).join(' ')));
    terminal.onBell(() => told('bell', ''));
    terminal.onTitleChange((title) => told('title', title));
    terminal.parser.registerOscHandler(52, (data) => { told('clipboard', data); return true; });
    terminal.onResize(({ cols, rows: height }) => told('resized', `${cols} ${height}`));
    terminal.buffer.onBufferChange(() => told('screen', ''));
    terminal.onScroll(() => told('scrolled', ''));
    terminal.onSelectionChange(() => told('selection', ''));
    const links = {
      activate: (event: MouseEvent, text: string) => told('open', `${text} at ${event.clientX}`),
      hover: (event: MouseEvent, text: string) => told('enter', `${text} at ${event.clientX}`),
      leave: (_event: MouseEvent, text: string) => told('leave', text),
    };
    terminal.options.linkHandler = links;
    terminal.registerLinkProvider({
      provideLinks: (row, callback) => {
        const answer = (): void => {
          const found = [...(this.line(row - 1) ?? '').matchAll(/link-[^ ]*/g)].map(({ 0: text, index }): ILink => (
            { text, range: { start: { x: index + 1, y: row }, end: { x: index + text.length, y: row } }, ...links }));
          callback(found.length > 0 ? found : undefined);
        };
        if (this.isSlow) this.asked.push(answer);
        else answer();
      },
    });
    terminal.open(parent);
  }

  private loadSearch(): void {
    this.terminal.loadAddon(this.search);
    this.search.onDidChangeResults(({ resultIndex, resultCount }) => this.told('found', `${resultIndex} of ${resultCount}`));
  }

  /** `done` runs once all of it was read. */
  write(text: string, done?: () => void): void { this.terminal.write(text, done); }

  reset(): void { this.terminal.reset(); }

  resize(columns: number, rows: number): void { this.terminal.resize(columns, rows); }

  configure(options: Options): void { Object.assign(this.terminal.options, optionsOf(options)); }

  setTheme(name: NonNullable<Options['theme']>): void { this.terminal.options.theme = { ...THEMES[name] }; }

  /** What the app does when a font has come. */
  refreshFont(): void {
    const { fontFamily } = this.terminal.options;
    this.terminal.options.fontFamily = `${fontFamily}, monospace`;
    this.terminal.options.fontFamily = fontFamily;
    this.terminal.clearTextureAtlas();
  }

  useWebgl(isWanted: boolean): void {
    this.webgl?.dispose();
    this.webgl = undefined;
    if (!isWanted) return;
    const webgl = new WebglAddon();
    // The app draws without it as well then, and tries again later.
    webgl.onContextLoss(() => {
      webgl.dispose();
      this.webgl = undefined;
      this.told('webgl lost', '');
    });
    this.terminal.loadAddon(webgl);
    this.webgl = webgl;
  }

  isWebgl(): boolean { return this.webgl !== undefined; }

  size(): number[] { return [this.terminal.cols, this.terminal.rows]; }

  cellSize(): number[] | undefined {
    const cell = this.terminal.dimensions?.css.cell;
    return cell && cell.width > 0 ? [cell.width, cell.height] : undefined;
  }

  /** The text of a line, counted from the top of the history. */
  line(index: number): string | undefined { return this.terminal.buffer.active.getLine(index)?.translateToString(true); }

  focus(): void { this.terminal.focus(); }

  blur(): void { this.terminal.blur(); }

  isFocused(): boolean { return this.terminal.element?.classList.contains('focus') ?? false; }

  paste(text: string): void { this.terminal.paste(text); }

  /** The terminal takes every key but this one. */
  leaveKey(name: string): void { this.terminal.attachCustomKeyEventHandler(({ key }) => key !== name); }

  selectedText(): string { return this.terminal.getSelection(); }

  hasSelection(): boolean { return this.terminal.hasSelection(); }

  selectAll(): void { this.terminal.selectAll(); }

  select(column: number, line: number, length: number): void { this.terminal.select(column, line, length); }

  clearSelection(): void { this.terminal.clearSelection(); }

  scrollLines(count: number): void { this.terminal.scrollLines(count); }

  scrollToLine(line: number): void { this.terminal.scrollToLine(line); }

  scrollToBottom(): void { this.terminal.scrollToBottom(); }

  topLine(): number { return this.terminal.buffer.active.viewportY; }

  find(term: string, isOlder: boolean): void {
    if (isOlder) this.search.findPrevious(term, { decorations: MARKS });
    else this.search.findNext(term, { decorations: MARKS });
  }

  /** As the app does it. Only without the addon does its timer end, which would search again. */
  closeFind(): void {
    this.search.dispose();
    this.terminal.clearSelection();
    this.search = new SearchAddon();
    this.loadSearch();
  }

  /** From now on the page's links are found only when `answer` is called. */
  findLinksLater(): void { this.isSlow = true; }

  answer(): void { for (const answer of this.asked.splice(0)) answer(); }

  /** The elements the app reads: all of it, the text, what the scrollbar keeps free, and the box with the keyboard. */
  elements(): (Element | null | undefined)[] {
    const { element, textarea } = this.terminal;
    return [element, element?.querySelector('.xterm-screen'), element?.querySelector('.xterm-viewport'), textarea];
  }

  close(): void { this.terminal.dispose(); }
}

Object.assign(window, { part: { Shown } });
document.documentElement.dataset.started = 'yes';
