// Runs steps through the original terminal and writes down its whole state as text.
import { Terminal } from '@xterm/headless';
import { activateUnicode11 } from '../../../../src/shared/terminal/xterm-unicode11';
import { TERMINAL_VT_EXTENSIONS, swallowXtversionQuery } from '../../../../src/renderer/utils/terminal-query-replies';

/** Text to write, a new size, lines to scroll the view by, how much history to keep, or the cursor in the settings. */
export type Step = string | { size: [number, number] } | { scroll: number } | { history: number } | { cursor: [style: 'block' | 'underline' | 'bar', blink: boolean] };

interface OriginalLine {
  length: number;
  isWrapped: boolean;
  _data: Uint32Array;
  _combined: Record<number, string>;
  _extendedAttrs: Record<number, { _ext: number; _urlId: number } | undefined>;
}

interface OriginalBuffer {
  x: number;
  y: number;
  ybase: number;
  ydisp: number;
  scrollTop: number;
  scrollBottom: number;
  savedX: number;
  savedY: number;
  lines: { length: number; get(index: number): OriginalLine | undefined };
}

interface OriginalCore {
  writeSync(text: string): void;
  scrollLines(count: number): void;
  coreService: { decPrivateModes: Record<string, unknown>; modes: { insertMode: boolean }; isCursorHidden: boolean };
  mouseStateService: { activeProtocol: string; activeEncoding: string };
  _bufferService: { buffers: { normal: OriginalBuffer; alt: OriginalBuffer; active: OriginalBuffer } };
  _oscLinkService: { registerLink(link: OriginalLink): number };
}

interface OriginalLink {
  id?: string;
  uri: string;
}

const IS_COMBINED = 0x200000;
const CODE_POINT = 0x1fffff;
const HAS_EXTENDED = 0x10000000;

// A cell reads as its text. ␀ is an empty cell. A cell that is not one column wide has its width after
// it, and `+` follows a joined one. The attributes stand in braces where they change.
function lineText(line: OriginalLine | undefined, columns: number, links: Map<number, OriginalLink>): string {
  if (!line) return '(none)';
  let text = `${line.isWrapped ? '>' : ' '}${line.length === columns ? '' : `(${line.length})`}|`;
  let last = '0 0';
  for (let column = 0; column < line.length; column += 1) {
    const content = line._data[column * 3];
    const fg = line._data[column * 3 + 1];
    const bg = line._data[column * 3 + 2];
    let attributes = `${fg.toString(16)} ${bg.toString(16)}`;
    if (bg & HAS_EXTENDED) {
      const extended = line._extendedAttrs[column];
      const link = extended && extended._urlId !== 0 ? links.get(extended._urlId) : undefined;
      attributes += ` ${((extended?._ext ?? 0) >>> 0).toString(16)}`;
      if (extended && extended._urlId !== 0) attributes += ` ${link?.id ?? ''}@${link?.uri ?? ''}`;
    }
    if (attributes !== last) text += `{${attributes}}`;
    last = attributes;
    const code = content & CODE_POINT;
    const width = content >>> 22;
    if (content & IS_COMBINED) text += `${line._combined[column]}+`;
    else text += code === 0 ? '␀' : String.fromCodePoint(code);
    if (width !== 1) text += width;
  }
  return text.replace(/␀+$/, '');
}

interface BufferText {
  lines: string[];
  [name: string]: unknown;
}

function bufferText(buffer: OriginalBuffer, columns: number, links: Map<number, OriginalLink>, [from, to]: [number, number]): BufferText {
  return {
    cursor: [buffer.x, buffer.y],
    saved: [buffer.savedX, buffer.savedY],
    base: buffer.ybase,
    top: buffer.ydisp,
    margins: [buffer.scrollTop, buffer.scrollBottom],
    lines: Array.from({ length: to - from }, (_, index) => lineText(buffer.lines.get(from + index), columns, links)),
  };
}

interface Driven {
  play(step: Step): void;
  /** Everything it holds, and what it said since it was asked last. */
  state(): TerminalState;
  /** One number for all but the lines of the history, and what it said since it was asked last. */
  screenDigest(): string;
}

interface TerminalState {
  normal: BufferText;
  alternate: BufferText | null;
  [name: string]: unknown;
}

function open(size: [number, number], scrollback: number): Driven {
  const terminal = new Terminal({ cols: size[0], rows: size[1], scrollback, allowProposedApi: true, logLevel: 'off', vtExtensions: TERMINAL_VT_EXTENSIONS });
  activateUnicode11(terminal);
  swallowXtversionQuery(terminal);
  let replies = '';
  const titles: string[] = [];
  let bells = 0;
  const clipboard: string[] = [];
  terminal.onData((data) => { replies += data; });
  terminal.onTitleChange((title) => { titles.push(title); });
  terminal.onBell(() => { bells += 1; });
  // As the app reads a program's copies.
  terminal.parser.registerOscHandler(52, (data) => { clipboard.push(data); return true; });
  const core = (terminal as unknown as { _core: OriginalCore })._core;
  // The original forgets a link once the rows it was printed on are gone, even while the program goes on
  // printing it. The port keeps it, so the recording says which link a cell was given.
  const links = new Map<number, OriginalLink>();
  const registerLink = core._oscLinkService.registerLink.bind(core._oscLinkService);
  core._oscLinkService.registerLink = (link) => {
    const id = registerLink(link);
    links.set(id, link);
    return id;
  };
  const play = (step: Step): void => {
    if (typeof step === 'string') core.writeSync(step);
    else if ('size' in step) terminal.resize(step.size[0], step.size[1]);
    else if ('scroll' in step) core.scrollLines(step.scroll);
    else if ('cursor' in step) [terminal.options.cursorStyle, terminal.options.cursorBlink] = step.cursor;
    else terminal.options.scrollback = step.history;
  };
  const read = (linesOf: (buffer: OriginalBuffer) => [number, number]): TerminalState => {
    const { buffers } = core._bufferService;
    const { decPrivateModes: modes } = core.coreService;
    const onAlternate = buffers.active === buffers.alt;
    const on = Object.entries({
      insert: core.coreService.modes.insertMode,
      cursorKeys: modes.applicationCursorKeys,
      keypad: modes.applicationKeypad,
      paste: modes.bracketedPasteMode,
      origin: modes.origin,
      reverseWrap: modes.reverseWraparound,
      focus: modes.sendFocus,
      sync: modes.synchronizedOutput,
      wrap: modes.wraparound,
      hidden: core.coreService.isCursorHidden,
    }).filter(([, value]) => value).map(([name]) => name).join(' ');
    const answer: TerminalState = {
      size: [terminal.cols, terminal.rows],
      modes: on,
      cursorStyle: `${modes.cursorStyle ?? ''} ${modes.cursorBlink ?? ''}`,
      mouse: `${core.mouseStateService.activeProtocol} ${core.mouseStateService.activeEncoding}`,
      replies,
      titles: [...titles],
      bells,
      normal: bufferText(buffers.normal, terminal.cols, links, linesOf(buffers.normal)),
      alternate: onAlternate ? bufferText(buffers.alt, terminal.cols, links, linesOf(buffers.alt)) : null,
      ...(clipboard.length > 0 ? { clipboard: [...clipboard] } : {}),
    };
    replies = '';
    bells = 0;
    titles.length = 0;
    clipboard.length = 0;
    return answer;
  };
  return {
    play,
    state: () => read((buffer) => [0, buffer.lines.length]),
    screenDigest: () => digest(stateText(read((buffer) => [buffer.ybase, buffer.lines.length]))),
  };
}

export function drive(size: [number, number], scrollback: number, steps: Step[]): object {
  const driven = open(size, scrollback);
  for (const step of steps) driven.play(step);
  return driven.state();
}

/** One session after the other in one terminal. After each piece of its output comes a number for the screen, and after
 *  each session one for the whole history. */
export function driveLong(scrollback: number, pieces: number, sessions: Step[][]): object {
  const driven = open([80, 24], scrollback);
  return sessions.map((steps) => {
    const screens: string[] = [];
    steps.forEach((step, index) => {
      driven.play(step);
      if ((index + 1) % pieces === 0) screens.push(driven.screenDigest());
    });
    const { normal, alternate } = driven.state();
    return { screens: screens.join(' '), lines: normal.lines.length, normal: digest(normal.lines.join('\n')), alternate: alternate && digest(alternate.lines.join('\n')) };
  });
}

/** The same text `state_text` in `tests/grid.rs` writes. */
function stateText({ normal, alternate, ...rest }: TerminalState): string {
  const parts = Object.keys(rest).sort().map((name) => `${name} ${String(rest[name])}`);
  for (const buffer of [normal, alternate]) {
    if (buffer) parts.push([buffer.cursor, buffer.saved, buffer.base, buffer.top, buffer.margins].join(' '), ...buffer.lines);
  }
  return parts.join('\n');
}

/** FNV-1a over the UTF-16 units. */
function digest(text: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) hash = Math.imul(hash ^ text.charCodeAt(index), 0x01000193);
  return (hash >>> 0).toString(16);
}
