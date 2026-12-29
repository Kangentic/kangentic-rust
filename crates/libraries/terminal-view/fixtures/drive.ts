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

function bufferText(buffer: OriginalBuffer, columns: number, links: Map<number, OriginalLink>): object {
  return {
    cursor: [buffer.x, buffer.y],
    saved: [buffer.savedX, buffer.savedY],
    base: buffer.ybase,
    top: buffer.ydisp,
    margins: [buffer.scrollTop, buffer.scrollBottom],
    lines: Array.from({ length: buffer.lines.length }, (_, index) => lineText(buffer.lines.get(index), columns, links)),
  };
}

export function drive(size: [number, number], scrollback: number, steps: Step[]): object {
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
  for (const step of steps) {
    if (typeof step === 'string') core.writeSync(step);
    else if ('size' in step) terminal.resize(step.size[0], step.size[1]);
    else if ('scroll' in step) core.scrollLines(step.scroll);
    else if ('cursor' in step) [terminal.options.cursorStyle, terminal.options.cursorBlink] = step.cursor;
    else terminal.options.scrollback = step.history;
  }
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
  return {
    size: [terminal.cols, terminal.rows],
    modes: on,
    cursorStyle: `${modes.cursorStyle ?? ''} ${modes.cursorBlink ?? ''}`,
    mouse: `${core.mouseStateService.activeProtocol} ${core.mouseStateService.activeEncoding}`,
    replies,
    titles,
    bells,
    normal: bufferText(buffers.normal, terminal.cols, links),
    alternate: onAlternate ? bufferText(buffers.alt, terminal.cols, links) : null,
    ...(clipboard.length > 0 ? { clipboard } : {}),
  };
}
