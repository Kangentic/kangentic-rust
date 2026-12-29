// Runs the original's WebGL drawing on the stand-in page. Its graphics card does nothing, and its 2D
// canvas writes down what was drawn, so the port can be held against each line, box and letter.
import { type PageElement, clearPage, clock, contexts, dispatch, page, wait } from './page';
import { SearchAddon } from '@xterm/addon-search';
import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal } from '@xterm/xterm';
import { activateUnicode11 } from '../../../../src/shared/terminal/xterm-unicode11';
import { randomFrom } from './cases';

export interface Look {
  /** What a letter measures in CSS pixels. */
  letter: [width: number, height: number];
  size: number;
  ratio: number;
  lineHeight: number;
  spacing: number;
}
/** What every glyph looks like once drawn: a box, whose color is the background's plus `delta`. */
export type Picture = [left: number, top: number, width: number, height: number, delta: number];
export type Packed = [text: string, bg: number, fg: number, ext: number];

export const THEME = {
  background: '#0c0c0c', foreground: '#e4e4e7', cursor: '#f0e0d0', cursorAccent: '#0c0c0c', selectionBackground: 'rgba(58, 130, 246, 0.35)', selectionInactiveBackground: 'rgba(90, 90, 90, 0.5)',
  black: '#18181b', red: '#C50F1F', green: '#13A10E', yellow: '#C19C00', blue: '#0037DA', magenta: '#881798', cyan: '#3A96DD', white: '#CCCCCC',
  brightBlack: '#767676', brightRed: '#E74856', brightGreen: '#16C60C', brightYellow: '#F9F1A5', brightBlue: '#3B78FF', brightMagenta: '#B4009E', brightCyan: '#61D6D6', brightWhite: '#F2F2F2',
};

const hex = (channels: number[]): string => channels.map((channel) => channel.toString(16).padStart(2, '0')).join('');
/** Any color the original sets, as `rrggbbaa`. */
function colorOf(css: string): string {
  if (css.startsWith('#')) return css.slice(1).toLowerCase().padEnd(8, 'f');
  const [red, green, blue, alpha = 1] = css.slice(css.indexOf('(') + 1, -1).split(',').map(Number);
  return hex([red, green, blue, Math.round(alpha * 255)]);
}
/** The same color as a canvas gives it back. */
function asCanvas(color: string): string {
  const [red, green, blue, alpha] = [0, 2, 4, 6].map((start) => Number.parseInt(color.slice(start, start + 2), 16));
  return alpha === 255 ? `#${color.slice(0, 6)}` : `rgba(${red}, ${green}, ${blue}, ${Number((alpha / 255).toFixed(3))})`;
}

/** Thousandths, so both sides write a number the same way. */
const place = (...numbers: number[]): string => numbers.map((number) => Math.round(number * 1000) || 0).join(',');

class PixelImage {
  data: Uint8ClampedArray;
  constructor(readonly width: number, readonly height: number) { this.data = new Uint8ClampedArray(width * height * 4); }
}
class Shift {
  by = [0, 0];
  translateSelf(x: number, y: number): this { this.by = [x, y]; return this; }
}
class Dots {
  shift = new Shift();
  constructor(readonly image: PixelImage) {}
  setTransform(shift: Shift): void { this.shift = shift; }
  toString(): string {
    const { width, height, data } = this.image;
    const pixels = Array.from({ length: width * height }, (_, index) => (data[index * 4 + 3] === 0 ? '-' : hex([...data.subarray(index * 4, index * 4 + 4)])));
    return `dots${width}:${pixels.join('')}@${this.shift.by}`;
  }
}
class Region {
  steps: string[] = [];
  rect(...sides: number[]): void { this.steps.push(`R${place(...sides)}`); }
}
Object.assign(globalThis, { ImageData: PixelImage, DOMMatrix: Shift, Path2D: Region });

let picture: Picture = [0, 0, 0, 0, 0];
let letter: Look['letter'] = [10, 20];
let marks: string[] = [];

/** A 2D canvas that keeps a line for every mark: what was drawn, and the colors, widths and clip it had. */
class Canvas2d {
  private ink: string | Dots = '000000ff';
  private line: string | Dots = '000000ff';
  private state = { lineWidth: 1, lineCap: 'butt', dash: '', font: '', textBaseline: 'alphabetic', globalCompositeOperation: 'source-over', clips: '' };
  private saved: [string | Dots, string | Dots, Canvas2d['state']][] = [];
  private path: string[] = [];
  private lastClips = '';
  private behind = '000000ff';
  constructor(private readonly canvas: PageElement & { width?: number; height?: number }) {}

  get fillStyle(): string | Dots { return typeof this.ink === 'string' ? asCanvas(this.ink) : this.ink; }
  set fillStyle(style: string | Dots) { this.ink = typeof style === 'string' ? colorOf(style) : style; }
  get strokeStyle(): string | Dots { return typeof this.line === 'string' ? asCanvas(this.line) : this.line; }
  set strokeStyle(style: string | Dots) { this.line = typeof style === 'string' ? colorOf(style) : style; }
  get lineWidth(): number { return this.state.lineWidth; }
  set lineWidth(width: number) { this.state.lineWidth = width; }
  set lineCap(cap: string) { this.state.lineCap = cap; }
  set font(font: string) { this.state.font = font; }
  set textBaseline(baseline: string) { this.state.textBaseline = baseline; }
  set globalCompositeOperation(operation: string) { this.state.globalCompositeOperation = operation; }

  private mark(text: string): void {
    if (this.state.clips !== this.lastClips) marks.push(`in${this.state.clips}`);
    this.lastClips = this.state.clips;
    marks.push(text);
  }
  save(): void { this.saved.push([this.ink, this.line, { ...this.state }]); }
  restore(): void { const last = this.saved.pop(); if (last) [this.ink, this.line, this.state] = last; }
  setLineDash(lengths: number[]): void { this.state.dash = lengths.length > 0 ? ` dash${place(...lengths)}` : ''; }
  beginPath(): void { this.path = []; }
  closePath(): void { this.path.push('Z'); }
  moveTo(...to: number[]): void { this.path.push(`M${place(...to)}`); }
  lineTo(...to: number[]): void { this.path.push(`L${place(...to)}`); }
  quadraticCurveTo(...to: number[]): void { this.path.push(`Q${place(...to)}`); }
  bezierCurveTo(...to: number[]): void { this.path.push(`C${place(...to)}`); }
  rect(...sides: number[]): void { this.path.push(`R${place(...sides)}`); }
  arc(x: number, y: number, radius: number, start: number, end: number): void { this.path.push(`E${place(x, y, radius, radius, start, end)}`); }
  ellipse(x: number, y: number, across: number, down: number, _turn: number, start: number, end: number, isBackwards: boolean): void { this.path.push(`E${place(x, y, across, down, start, end)}${isBackwards ? 'b' : ''}`); }
  clip(region?: Region): void { this.state.clips += ` [${(region?.steps ?? this.path).join(' ')}]`; }
  private lines(): string { return `${String(this.line)} ${place(this.state.lineWidth)}${this.state.lineCap === 'square' ? ' square' : ''}${this.state.dash}`; }
  private letters(): string { return `${this.state.font.trim()} ${this.state.textBaseline}`; }
  fill(): void { this.mark(`fill ${String(this.ink)} ${this.path.join(' ')}`); }
  stroke(): void { this.mark(`stroke ${this.lines()} ${this.path.join(' ')}`); }
  fillRect(...sides: number[]): void {
    const isWhole = sides[0] === 0 && sides[1] === 0 && sides[2] === this.canvas.width && sides[3] === this.canvas.height;
    if (this.state.globalCompositeOperation === 'copy') this.behind = String(this.ink);
    this.mark(`${isWhole ? 'cover' : 'rect'} ${String(this.ink)}${isWhole ? '' : ` ${place(...sides)}`}`);
  }
  fillText(text: string, ...at: number[]): void { this.mark(`text ${String(this.ink)} ${this.letters()} ${place(...at)} ${text}`); }
  strokeText(text: string, ...at: number[]): void { this.mark(`edge ${this.lines()} ${this.letters()} ${place(...at)} ${text}`); }
  /** Letters with a tail are the ones that have one in Latin. */
  measureText(text: string): object {
    return { width: letter[0], fontBoundingBoxAscent: letter[1] - 4, fontBoundingBoxDescent: 4, actualBoundingBoxDescent: /[gjpqy_]/.test(text) ? 3 : 0 };
  }
  createPattern({ image }: { image: PixelImage }): Dots { return new Dots(image); }
  putImageData(image: PixelImage): void { Object.assign(this.canvas, { image }); }
  drawImage(): void {}
  clearRect(): void {}
  createLinearGradient(): object { return {}; }
  getImageData(left: number, top: number, width: number, height: number): PixelImage {
    const image = new PixelImage(width, height);
    const behind = [0, 2, 4].map((start) => Number.parseInt(this.behind.slice(start, start + 2), 16));
    const [boxLeft, boxTop, boxWidth, boxHeight, delta] = picture;
    for (let index = 0; index < width * height; index += 1) {
      const [x, y] = [left + (index % width), top + Math.floor(index / width)];
      const isInside = x >= boxLeft && x < boxLeft + boxWidth && y >= boxTop && y < boxTop + boxHeight;
      image.data.set([...behind.map((channel) => (isInside ? (channel + delta) & 255 : channel)), 255], index * 4);
    }
    return image;
  }
}

/** Answers yes to everything. */
const card = new Proxy({}, {
  get: (_, name) => {
    if (name === 'getParameter') return (what: string) => (what === 'MAX_TEXTURE_SIZE' ? 4096 : 16);
    if (name === 'getExtension') return () => null;
    return /^[A-Z][A-Z0-9_]+$/.test(String(name)) ? name : () => ({});
  },
});

interface Vertices { attributes: Float32Array; count: number }
interface Glyph { texturePage: number; texturePosition: { x: number; y: number }; texturePositionClipSpace: { x: number; y: number }; offset: { x: number; y: number }; size: { x: number; y: number }; sizeClipSpace: { x: number; y: number } }
interface Atlas {
  _drawToCache(text: string | number, bg: number, fg: number, ext: number, isShort: boolean, parent: undefined): Glyph;
  getRasterizedGlyph(code: number, bg: number, fg: number, ext: number): Glyph;
  getRasterizedGlyphCombinedChar(text: string, bg: number, fg: number, ext: number): Glyph;
}
interface Renderer {
  _charAtlas: Atlas;
  dimensions: { device: { canvas: Size; cell: Size; char: Size & { left: number; top: number } }; css: { canvas: Size; cell: Size } };
  _rectangleRenderer: { value: { _vertices: Vertices; _verticesCursor: Vertices } };
  _glyphRenderer: { value: { _vertices: Vertices } };
  _cursorBlinkStateManager: { value?: { isCursorVisible: boolean } };
}
interface Size { width: number; height: number }

type Options = ConstructorParameters<typeof Terminal>[0];

function open(look: Look, size: [number, number], options: Options): { terminal: Terminal; renderer: Renderer; textBox: PageElement } {
  clearPage();
  letter = look.letter;
  marks = [];
  contexts.make = (canvas, kind) => (kind === 'webgl2' ? card : new Canvas2d(canvas));
  Object.assign(globalThis.window, { devicePixelRatio: look.ratio });
  const terminal = new Terminal({
    cols: size[0], rows: size[1], allowProposedApi: true, logLevel: 'off', theme: THEME, fontFamily: 'Mono', fontWeight: 400, fontWeightBold: 700,
    fontSize: look.size, lineHeight: look.lineHeight, letterSpacing: look.spacing, ...options,
  });
  activateUnicode11(terminal);
  terminal.open(page.createElement('div') as unknown as HTMLElement);
  const addon = new WebglAddon();
  terminal.loadAddon(addon);
  const { _renderer: renderer } = addon as unknown as { _renderer: Renderer };
  const { textarea } = (terminal as unknown as { _core: { textarea: PageElement } })._core;
  return { terminal, renderer, textBox: textarea };
}

function close(terminal: Terminal): void {
  terminal.dispose();
  contexts.make = undefined;
  Object.assign(globalThis.window, { devicePixelRatio: 1 });
}

/** A long drawing by its length and hash (FNV-1a over UTF-16), so the recording stays readable. */
function short(text: string, longest: number): string {
  if (text.length <= longest) return text;
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) hash = Math.imul(hash ^ text.charCodeAt(index), 0x01000193) >>> 0;
  return `${text.length} long, ${hash.toString(16)}`;
}

/** Lets time pass a frame at a time. In between runs what waits for the end of a task, as in a browser. */
async function pass(milliseconds: number, step = 16): Promise<void> {
  for (let left = milliseconds; left > 0; left -= step) {
    await Promise.resolve();
    wait(Math.min(left, step));
    await Promise.resolve();
  }
}

/** Each glyph's marks, then its width and height and how far it is left of and above its cell. */
export function glyphs(look: Look, shown: Picture, texts: Packed[], longest: number): string[] {
  const { terminal, renderer } = open(look, [10, 2], {});
  picture = shown;
  const drawn = texts.map(([text, bg, fg, ext]) => {
    marks = [];
    const { size, offset } = renderer._charAtlas._drawToCache(text.length === 1 ? text.charCodeAt(0) : text, bg, fg, ext, false, undefined);
    return `${short(marks.join('; '), longest)} > ${size.x},${size.y},${offset.x},${offset.y}`;
  });
  close(terminal);
  return drawn;
}

export function sizes(look: Look, size: [number, number]): object {
  const { terminal, renderer: { dimensions: { device, css } } } = open(look, size, {});
  const answer = { cell: [device.cell.width, device.cell.height], char: [device.char.width, device.char.height, device.char.left, device.char.top], page: [css.canvas.width, css.canvas.height], onPage: [css.cell.width, css.cell.height] };
  close(terminal);
  return answer;
}

/** The line under a link once the mouse is on it: a rectangle for each of its rows that can be seen. */
export function linkLine(look: Look, size: [number, number], text: string, scrolled: number, range: [number, number, number, number], at: [column: number, row: number]): string[] {
  const { terminal, renderer: { dimensions: { device, css } } } = open(look, size, { scrollback: 20 });
  terminal.registerLinkProvider({
    provideLinks: (_, callback) => callback([{ text: 'link', range: { start: { x: range[0], y: range[1] }, end: { x: range[2], y: range[3] } }, activate: () => undefined }]),
  });
  terminal.write(text);
  wait(100);
  terminal.scrollLines(scrolled);
  wait(1000);
  marks = [];
  const { screenElement } = (terminal as unknown as { _core: { screenElement: PageElement } })._core;
  dispatch(screenElement, 'mousemove', { clientX: (at[0] + 0.5) * css.cell.width, clientY: (at[1] + 0.5) * css.cell.height, button: 0, buttons: 0 });
  const drawn = marks.filter((mark) => {
    const top = Number(mark.split(',')[1]) / 1000;
    return mark.startsWith('rect') && top >= 0 && top < device.canvas.height;
  });
  close(terminal);
  return drawn;
}

/** Whether the cursor is there, every 50 ms, while the terminal gets and loses the keyboard. */
export async function blinking(steps: [at: number, what: 'focus' | 'blur' | 'move' | 'click'][], end: number): Promise<string> {
  const { terminal, renderer, textBox } = open({ letter: [10, 20], size: 14, ratio: 1, lineHeight: 1, spacing: 0 }, [10, 2], { cursorBlink: true });
  const real = Date.now;
  Date.now = () => 1_000_000 + clock();
  const waiting = [...steps];
  const start = clock();
  let seen = '';
  for (let time = 0; time <= end; time += 10) {
    for (; waiting.length > 0 && waiting[0][0] <= time; waiting.shift()) {
      const [, what] = waiting[0];
      if (what === 'focus' || what === 'blur') textBox[what]();
      else if (what === 'click') page.listeners.filter(({ type }) => type === 'mousedown').forEach(({ listener }) => listener({ type: 'mousedown', defaultPrevented: false, isStopped: false }));
      else (renderer as unknown as { handleCursorMove(): void }).handleCursorMove();
    }
    if (time % 50 === 0) seen += renderer._cursorBlinkStateManager.value?.isCursorVisible ? '1' : '0';
    await pass(start + time + 10 - clock());
  }
  Date.now = real;
  close(terminal);
  return seen.replace(/(.)\1{9,}/g, (run, first: string) => `${first}*${run.length} `);
}

export type ScreenStep =
  | { write: string }
  | { size: [number, number] }
  | { focus: boolean }
  | { scroll: number }
  | { select: [column: number, row: number, length: number] }
  | { call: 'selectAll' | 'clearSelection' }
  | { box: [x1: number, y1: number, x2: number, y2: number] }
  | { find: string };
export type ScreenCase = [look: Look, size: [number, number], cursor: [style: 'block' | 'underline' | 'bar', unfocused: 'block' | 'underline' | 'bar' | 'outline' | 'none'], steps: ScreenStep[]];

const FIND_COLORS = { matchBackground: '#574e1e', matchOverviewRuler: '#574e1e', activeMatchBackground: '#7d6e29', activeMatchBorder: '#d9b83f', activeMatchColorOverviewRuler: '#7d6e29' };

/** The rectangles and the glyphs on the graphics card after every step, only the rows that changed. */
export async function screens(look: Look, size: [number, number], [cursorStyle, cursorInactiveStyle]: ScreenCase[2], steps: ScreenStep[]): Promise<object[]> {
  const { terminal, renderer, textBox } = open(look, size, { cursorStyle, cursorInactiveStyle, scrollback: 20 });
  const search = new SearchAddon({ highlightLimit: 50 });
  terminal.loadAddon(search);
  const names: string[] = [''];
  // Every glyph gets a made-up size from its text, and its number in `names` as its place.
  const named = (text: string, bg: number, fg: number, ext: number): Glyph => {
    const name = `${text} ${[bg, fg, ext].map((value) => (value >>> 0).toString(16)).join(' ')}`;
    if (!names.includes(name)) names.push(name);
    const unit = text.charCodeAt(text.length - 1);
    const width = text === ' ' && ext === 0 ? 0 : 6 + (unit % 5);
    return {
      texturePage: 0, texturePosition: { x: 0, y: 0 }, texturePositionClipSpace: { x: 0, y: names.indexOf(name) },
      offset: { x: (unit % 4) - 1, y: unit % 3 }, size: { x: width, y: width && 12 }, sizeClipSpace: { x: 0, y: 0 },
    };
  };
  const rows = (): Map<string, string> => {
    const { canvas, cell } = renderer.dimensions.device;
    const listed = new Map<string, string>();
    const add = (name: string, text: string): void => { listed.set(name, `${listed.has(name) ? `${listed.get(name)} | ` : ''}${text}`); };
    const boxes = ({ attributes, count }: Vertices, name?: string): void => {
      for (let index = 0; index < count; index += 1) {
        const [x, y, width, height, ...color] = attributes.subarray(index * 8, index * 8 + 8);
        const sides = [x * canvas.width, y * canvas.height, width * canvas.width, height * canvas.height].map((side) => Math.round(side * 100) / 100 || 0);
        add(name ?? (index === 0 ? 'behind' : `behind ${Math.round(sides[1] / cell.height)}`), `${sides.join(',')} ${hex(color.map((channel) => Math.round(channel * 255)))}`);
      }
    };
    // The first one is the terminal's own background. It is there before the first cell is.
    const { attributes: sides, count } = renderer._rectangleRenderer.value._vertices;
    boxes({ attributes: sides, count: Math.max(count, 1) });
    boxes(renderer._rectangleRenderer.value._verticesCursor, 'cursor');
    const { attributes } = renderer._glyphRenderer.value._vertices;
    for (let row = 0; row < terminal.rows; row += 1) {
      for (let column = 0; column < terminal.cols; column += 1) {
        const [x, y, width, height, , from, name] = attributes.subarray((row * terminal.cols + column) * 11);
        if (width > 0) add(`text ${row}`, `${column * cell.width + x},${row * cell.height + y},${Math.round(width * canvas.width)},${Math.round(height * canvas.height)}+${Math.round(from * 512)} ${names[name]}`);
      }
    }
    return listed;
  };
  // On the class, because a resize can make a new atlas.
  const atlas = Object.getPrototypeOf(renderer._charAtlas) as Atlas;
  const { getRasterizedGlyph, getRasterizedGlyphCombinedChar } = atlas;
  atlas.getRasterizedGlyph = (code, bg, fg, ext) => named(String.fromCodePoint(code), bg, fg, ext);
  atlas.getRasterizedGlyphCombinedChar = (text, bg, fg, ext) => named(text, bg, fg, ext);
  await pass(100);
  let last = new Map<string, string>();
  const seen: object[] = [];
  for (const step of [undefined, ...steps]) {
    if (!step) terminal.refresh(0, terminal.rows - 1);
    else if ('write' in step) terminal.write(step.write);
    else if ('size' in step) { terminal.resize(...step.size); terminal.refresh(0, terminal.rows - 1); }
    else if ('focus' in step) textBox[step.focus ? 'focus' : 'blur']();
    else if ('scroll' in step) terminal.scrollLines(step.scroll);
    else if ('select' in step) terminal.select(...step.select);
    else if ('call' in step) terminal[step.call]();
    else if ('box' in step) {
      const { screenElement } = (terminal as unknown as { _core: { screenElement: PageElement } })._core;
      const [x1, y1, x2, y2] = step.box;
      const mouse = { button: 0, detail: 1, altKey: true, shiftKey: false, ctrlKey: false, metaKey: false };
      dispatch(screenElement, 'mousedown', { ...mouse, clientX: x1, clientY: y1, buttons: 1, timeStamp: 0 });
      dispatch(screenElement, 'mousemove', { ...mouse, clientX: x2, clientY: y2, buttons: 1, timeStamp: 100 });
      dispatch(screenElement, 'mouseup', { ...mouse, clientX: x2, clientY: y2, buttons: 0, timeStamp: 900 });
    } else search.findNext(step.find, { decorations: FIND_COLORS });
    await pass(400);
    const now = rows();
    const changed: Record<string, string> = {};
    for (const name of [...new Set([...last.keys(), ...now.keys()])].sort()) if (last.get(name) !== now.get(name)) changed[name] = now.get(name) ?? '';
    last = now;
    seen.push(changed);
  }
  Object.assign(atlas, { getRasterizedGlyph, getRasterizedGlyphCombinedChar });
  close(terminal);
  return seen;
}

const WORDS = ['a', 'word ', '日本', '한', '✅', '🎉', 'e\u0301', '👩\u200d💻', '│', '─', '░', '▒▓', '\ue0b0', '\ue0a0', '█', '  ', 'xyz', '\u{1fb95}'];
const STYLES = ['0', '7', '27', '1', '2', '3', '4', '4:3', '4:4', '4:5', '21', '31', '92', '41', '103', '38;5;200', '48;5;17', '38;2;1;2;3', '48;2;90;80;70', '39', '49', '58;5;9', '9', '53', '8', '5', '7;31', '7;44', '7;2'];
export const LOOKS: Look[] = [
  { letter: [8.4, 17], size: 14, ratio: 1, lineHeight: 1, spacing: 0 },
  { letter: [8.4, 17], size: 14, ratio: 1.25, lineHeight: 1.2, spacing: 3 },
  { letter: [7.7, 15], size: 13, ratio: 2, lineHeight: 1, spacing: -1 },
];

const FRAME_ON = '\x1b[?2026h';
const FRAME_OFF = '\x1b[?2026l';
/** What random screens do not reach. */
export const SCREEN_HABITS: ScreenCase[] = [
  // A search that left marks of an earlier one behind.
  [LOOKS[0], [12, 3], ['block', 'outline'], [{ write: 'Word one\r\nword two' }, { find: 'word' }, { find: 'one' }, { find: 'word' }, { write: '\r\nword\r\nx' }]],
  // A box, forwards and backwards.
  [LOOKS[0], [12, 4], ['block', 'outline'], [{ write: 'hello world\r\nsecond row\r\n\x1b[41mthird\x1b[0m' }, { box: [14, 5, 50, 45] }, { box: [60, 40, 20, 5] }, { call: 'clearSelection' }]],
  // A frame the program holds back, and one that begins as another ends.
  [LOOKS[0], [8, 3], ['block', 'outline'], [{ focus: true }, { write: 'one' }, { write: `${FRAME_ON}\r\ntwo` }, { focus: false }, { write: FRAME_OFF }, { write: `${FRAME_ON}\r\nx` }, { write: `y${FRAME_OFF}z${FRAME_ON}` }, { write: 'late' }, { write: '' }, { write: '' }]],
  // The second screen shows the cursor before the terminal has the keyboard once.
  [LOOKS[0], [8, 3], ['block', 'outline'], [{ write: 'ab' }, { write: '\x1b[?1049h' }, { write: 'cd' }]],
  [LOOKS[0], [8, 3], ['bar', 'block'], [{ write: 'ab' }, { write: '\x1b[?1049l' }]],
  // The keyboard comes back while the selection is drawn where it was before a resize.
  [LOOKS[0], [8, 4], ['block', 'outline'], [{ write: 'abcdefghijkl\r\nmno\r\npqr\r\nstu\r\nvw' }, { focus: true }, { select: [1, 2, 4] }, { focus: false }, { size: [5, 4] }, { focus: true }]],
  // The second screen with rows past its lines.
  [LOOKS[0], [25, 2], ['block', 'outline'], [{ size: [14, 9] }, { size: [19, 4] }, { write: '\x1b[9B\x1b[?1047h\x1bD\x1b[9Ac' }, { size: [8, 9] }, { write: 'x' }]],
  [LOOKS[0], [2, 3], ['block', 'outline'], [{ size: [2, 2] }, { write: '\x1b[?1049h' }, { write: '日本語日本語日本語' }, { write: '\x1b[r' }, { size: [2, 3] }, { write: '\r\n' }, { size: [2, 4] }, { write: 'x' }]],
];

export function randomScreen(seed: number, length: number): ScreenCase {
  const random = randomFrom(seed);
  const pick = <Item>(items: readonly Item[]): Item => items[random(items.length)];
  const size = (): [number, number] => [4 + random(14), 2 + random(4)];
  const output = (): string => Array.from({ length: 1 + random(8) }, () => pick([
    () => pick(WORDS), () => pick(WORDS), () => `\x1b[${pick(STYLES)}m`, () => `\x1b[${pick(STYLES)}m`, () => '\r\n', () => `\x1b[${1 + random(4)};${1 + random(9)}H`,
    () => `\x1b[${pick(['K', 'J', '1K', 'X', 'M', '?25l', '?25h', '?25h', '2 q', '4 q', '6 q', '0 q'])}`,
  ])()).join('');
  const steps = Array.from({ length }, (): ScreenStep => {
    switch (random(16)) {
      case 0: return { focus: random(3) !== 0 };
      case 1: return { select: [random(8), random(4), 1 + random(20)] };
      case 2: return random(3) === 0 ? { call: 'selectAll' } : { call: 'clearSelection' };
      case 3: return { scroll: random(7) - 3 };
      case 4: return { find: pick(['a', 'word', 'x', '日']) };
      case 5: return random(3) === 0 ? { size: size() } : { write: output() };
      default: return { write: output() };
    }
  });
  return [pick(LOOKS), size(), [pick(['block', 'underline', 'bar'] as const), pick(['block', 'underline', 'bar', 'outline', 'none'] as const)], steps];
}

/** Letters so large that a dot of a dotted line is wider than a pixel, with the line begun at each place it can. */
export const DOTTED: Parameters<typeof glyphs>[] = [30, 45, 64].map((size) => [
  { letter: [size * 0.6, size * 1.2], size, ratio: 1.5, lineHeight: 1, spacing: 1 },
  [6, 5, 5, 9, 120],
  ['a', 'g', '日'].flatMap((text) => Array.from({ length: 8 }, (_, variant): Packed => [text, 0x10000000, 0x10000000, 4 * 0x4000000 + variant * 0x20000000])),
  2000,
]);

const UNDERLINES = [0, 1, 2, 3, 4, 5];
const PICTURES: Picture[] = [[6, 5, 5, 9, 120], [0, 0, 40, 40, 120], [2, 3, 30, 4, 90], [7, 12, 3, 13, 200], [5, 6, 8, 8, 4], [4, 30, 8, 2, 120]];

/** Letters in every style a cell can have, a few on each picture. */
export function randomGlyphs(seed: number, count: number): [look: Look, shown: Picture, texts: Packed[], longest: number] {
  const random = randomFrom(seed);
  const pick = <Item>(items: readonly Item[]): Item => items[random(items.length)];
  const flags = (names: number[]): number => names.reduce((all, flag) => all + (random(4) === 0 ? flag : 0), 0);
  const color = (): number => pick([() => 0, () => 0x1000000 + random(16), () => 0x2000000 + random(256), () => 0x3000000 + random(0x1000000)])();
  const texts = Array.from({ length: count }, (): Packed => {
    const bg = color() + flags([0x4000000, 0x8000000, 0x40000000]) + (random(2) === 0 ? 0x10000000 : 0);
    const fg = color() + flags([0x4000000, 0x8000000, 0x10000000, 0x20000000, 0x80000000]) + (random(20) === 0 ? 0x40000000 : 0);
    return [pick(['a', 'g', '_', ' ', 'W', '日', '🎉', 'e\u0301', '─', '▒', '█', '\ue0b0', '\ue0a4', '⣿', '\u{1fbb1}']), bg, fg, color() + pick(UNDERLINES) * 0x4000000 + random(8) * 0x20000000];
  });
  return [LOOKS[seed % LOOKS.length], pick(PICTURES), texts, 2000];
}
