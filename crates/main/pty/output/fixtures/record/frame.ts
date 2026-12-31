import { HeadlessFrameBuffer } from '../../../../../../src/main/pty/buffer/headless-frame';
import cmdFailures from '../../../../../../tests/fixtures/conpty-cmd-failures.json';
import windows10 from '../../../../../../tests/fixtures/conpty-win10-handoff.json';
import launchCaptures from '../../../../../../tests/fixtures/launch-output-captures.json';
import claude from '../../../../../../tests/captures/fixtures/demo/contoso-web-claude-api-client.json';
import codex from '../../../../../../tests/captures/fixtures/demo/online-boutique-codex-redis-ttl.json';
import copilot from '../../../../../../tests/captures/fixtures/demo/contoso-web-copilot-rate-limit.json';
import cursor from '../../../../../../tests/captures/fixtures/demo/contoso-web-cursor-integration.json';
import opencode from '../../../../../../tests/captures/fixtures/demo/spring-petclinic-opencode-caffeine.json';
import { numbers, pick } from './random';

/** Text to write, or a new size. */
type Step = string | [columns: number, rows: number];

interface OriginalLine {
  length: number;
  isWrapped: boolean;
  _data: Uint32Array;
  _combined: Record<number, string>;
  _extendedAttrs: Record<number, { ext: number } | undefined>;
}
interface OriginalBuffer {
  x: number; y: number; ybase: number; scrollTop: number; scrollBottom: number;
  lines: { length: number; get(index: number): OriginalLine };
}
interface OriginalTerminal {
  cols: number;
  rows: number;
  modes: Record<string, unknown>;
  _core: {
    buffers: { normal: OriginalBuffer; alt: OriginalBuffer; active: OriginalBuffer };
    _inputHandler: { _curAttrData: { fg: number; bg: number; extended: { ext: number } } };
  };
}

const HAS_EXTENDED = 0x10000000;

/**
 * The cells of a line, short: a text is a run of cells with one character of one column each, a number that
 * many empty cells, three numbers the style from there on, and the rest a cell by itself. What is left out at
 * the end is empty and has no style.
 */
function lineOf(line: OriginalLine): unknown {
  const cells: unknown[] = [];
  let last = '0,0,0';
  for (let column = 0; column < line.length; column += 1) {
    const [content, fg, bg] = line._data.subarray(column * 3, column * 3 + 3);
    const style = [fg, bg, bg & HAS_EXTENDED ? line._extendedAttrs[column]!.ext >>> 0 : 0];
    if (String(style) !== last) cells.push(style);
    last = String(style);
    const isCombined = (content & 0x200000) !== 0;
    const code = content & 0x1fffff;
    const text = isCombined ? line._combined[column] : code === 0 ? '' : String.fromCodePoint(code);
    const width = content >>> 22;
    const before = cells[cells.length - 1];
    if (width !== 1 || isCombined) cells.push({ text, width });
    else if (text === '') typeof before === 'number' ? (cells[cells.length - 1] = before + 1) : cells.push(1);
    else typeof before === 'string' ? (cells[cells.length - 1] = before + text) : cells.push(text);
  }
  if (last === '0,0,0' && typeof cells[cells.length - 1] === 'number') cells.pop();
  return { length: line.length, wrapped: line.isWrapped, cells };
}

const bufferOf = (buffer: OriginalBuffer) => ({
  base: buffer.ybase,
  cursor: [buffer.y, buffer.x],
  lines: Array.from({ length: buffer.lines.length }, (_, index) => lineOf(buffer.lines.get(index))),
});

/** Everything the frame reads of xterm. */
function gridOf(frame: HeadlessFrameBuffer): unknown {
  const { terminal } = frame as unknown as { terminal: OriginalTerminal };
  const { buffers, _inputHandler: { _curAttrData: style } } = terminal._core;
  return {
    columns: terminal.cols,
    rows: terminal.rows,
    isAlternate: buffers.active === buffers.alt,
    normal: bufferOf(buffers.normal),
    alternate: bufferOf(buffers.alt),
    margins: [buffers.active.scrollTop, buffers.active.scrollBottom],
    style: [style.fg >>> 0, style.bg >>> 0, style.bg & HAS_EXTENDED ? style.extended.ext >>> 0 : 0],
    modes: terminal.modes,
  };
}

async function drive(size: [number, number], steps: Step[], histories: number[]): Promise<unknown> {
  const frame = new HeadlessFrameBuffer(...size);
  for (const step of steps) {
    if (typeof step === 'string') frame.write(step);
    else {
      await frame.serialize();
      frame.resize(...step);
    }
  }
  const whole = await frame.serialize();
  const answer = {
    grid: gridOf(frame),
    whole,
    frames: await Promise.all(histories.map((history) => frame.serialize(history))),
    cursorRow: frame.cursorRow(),
    floorRows: [0, 2, 1000].map((rows) => frame.peekFloorRow(rows)),
    screen: frame.screenRows(),
    lines: [0, 1, 2, 3].map((row) => frame.lineAt(Math.min(row, frame.cursorRow()))),
    resetCursors: [frame.resetCursor(true), frame.resetCursor(false)],
  };
  frame.dispose();
  return answer;
}

const ALPHABET: Array<(next: (limit: number) => number) => string> = [
  () => 'word', () => 'a b  c', () => ' ', () => '    ', () => 'x'.repeat(13), () => '\u4e2d', () => '\u4e2d\u6587\u5b57', () => '\u2705 ok', () => 'e\u0301', () => '\u{1f468}\u200d\u{1f469}',
  () => '\r\n', () => '\r\n', () => '\r\n', () => '\n', () => '\t', () => '\b\b',
  (next) => `\x1b[${pick(next, [0, 1, 2, 3, 4, 5, 7, 8, 9, 21, 22, 23, 24, 25, 27, 28, 29, 31, 39, 44, 49, 53, 55, 59, 91, 97, 102, 107])}m`,
  (next) => `\x1b[${pick(next, ['', '0', '1;2', '1;31;44', '38;5;1', '38;5;9', '38;5;200', '48;5;17', '48;5;4', '38;2;1;20;255', '48;2;200;0;9', '4:0', '4:1', '4:2', '4:3', '4:4', '4:5', '4;58;5;3', '4:3;58:2::9:8:7', '4;31;58;2;1;2;3', '58;5;200', '4;59', '7;41', '22;2'])}m`,
  (next) => `\x1b[${next(7)};${next(14)}H`, (next) => `\x1b[${1 + next(4)}${pick(next, ['A', 'B', 'C', 'D', 'G'])}`,
  (next) => `\x1b[${next(4)}${pick(next, ['K', 'J', 'X', '@', 'P', 'L', 'M', 'S', 'T'])}`,
  (next) => `\x1b[${1 + next(3)};${3 + next(4)}r`, () => '\x1b[r',
  (next) => `\x1b[?${pick(next, [1, 6, 7, 9, 25, 45, 66, 1000, 1002, 1003, 1004, 2004])}${pick(next, ['h', 'h', 'l'])}`,
  (next) => pick(next, ['\x1b[4h', '\x1b[4l', '\x1b=', '\x1b>', '\x1b7', '\x1b8', '\x1bM', '\x1b[1"q', '\x1b[0"q']),
  (next) => pick(next, ['\x1b[?1049h', '\x1b[?1049h', '\x1b[?1049l', '\x1b[?47h', '\x1b[?47l']),
  (next) => pick(next, ['\x1b]8;;https://example.com/a\x07link\x1b]8;;\x07', '\x1b]0;title\x07', '\x1b[!p', '\x1b#8']),
];

function randomCase(seed: number): [[number, number], Step[], number[]] {
  const next = numbers(seed);
  const size = (): [number, number] => [pick(next, [2, 5, 10, 12, 12, 12, 20]), 1 + next(6)];
  const steps = Array.from({ length: 10 + next(70) }, (): Step => (next(25) === 0 ? size() : pick(next, ALPHABET)(next)));
  // Style codes alone, so that every pair of styles meets.
  if (seed % 3 === 0) for (let index = 0; index < 30; index += 1) steps.push(ALPHABET[16 + next(2)](next), pick(next, ['a', '\u4e2d', '\x1b[1X\x1b[C']));
  return [size(), steps, [0, 1, 3]];
}

const labels = Array.from({ length: 30 }, (_, index) => `row-${index + 1}`).join('\r\n');
const wide = ['wide row zero', 'row0 text\u4e2dtail', 'row0 tex\u4e2dtail', 'wide row three'].map((text, row) => `\x1b[${row + 1};1H${text}`).join('');
const cases: Array<[[number, number], Step[], number[]]> = [
  [[80, 24], [], [0]],
  [[0, 0], ['ab\u4e2dc'], [0]],
  [[1.9, 2.9], ['abcde'], [0]],
  [[80, 6], [labels], [0, 10, 23, 24, -5, NaN, Infinity, 1_000_000, 2.7]],
  [[20, 4], [Array.from({ length: 600 }, (_, index) => String(index)).join('\r\n')], [500, 501, 1]],
  [[40, 24], ['A\u2705' + ' '.repeat(37) + 'B' + ' '.repeat(39) + 'C'], [0]],
  ...['\x1b[5;20r\x1b[8;3Hhello', '\x1b[5;20r\x1b[?6h\x1b[3;1Hhi', 'plain', '\x1b[?6h\x1b[8;3Hhello', '\x1b[5;24r\x1b[8;3Hhello', '\x1b[1;20r\x1b[?6hx']
    .flatMap((text): Array<[[number, number], Step[], number[]]> => [[[80, 24], [`\x1b[?1049h${text}`], [0]], [[80, 24], [text], [0]]]),
  [[20, 4], [`\x1b[?1049h${wide}`, [10, 4]], [0]],
  [[20, 4], [`\x1b[?1049h${wide}`, [10, 4], '\x1b[Hrow0 text row1\x1b[K\r\nrow2 more row3\x1b[K'], [0]],
  [[20, 4], [`\x1b[?1049h${wide}`, [10, 4], [20, 4]], [0]],
  [[20, 4], ['normal text here\r\nnext', [10, 4], '\x1b[?1049h\x1b[1;1Halt row 0'], [0]],
  [[20, 4], ['normal text here\r\nnext', [10, 4], '\x1b[?1049h\x1b[1;1Halt row 0\x1b[?1049l'], [0]],
  // A line that wraps where the text above it does not reach its end.
  ...['\x1b[1K', '\x1b[3X', '\x1b[44m\x1b[3X', '\x1b[2X', '\x1b[1X'].flatMap((erase) => ['tail', '\u4e2d', ''].map((tail): [[number, number], Step[], number[]] =>
    [[10, 3], [`0123456789${tail}x\x1b[1;8H${erase}\x1b[3;1H`], [0]])),
  ...[launchCaptures, cmdFailures].flatMap((captures) => Object.values(captures).filter((value): value is string => typeof value === 'string'))
    .map((text): [[number, number], Step[], number[]] => [[120, 30], [text], [0]]),
  ...windows10.cells.map((cell): [[number, number], Step[], number[]] => [[120, 30], [cell.chunks.join('')], [0]]),
  ...Array.from({ length: 240 }, (_, seed) => randomCase(seed + 1)),
];

const SESSIONS: Record<string, { cols: number; rows: number; stream: { data: string }[] }> = {
  'contoso-web-claude-api-client': claude,
  'online-boutique-codex-redis-ttl': codex,
  'contoso-web-cursor-integration': cursor,
  'spring-petclinic-opencode-caffeine': opencode,
  'contoso-web-copilot-rate-limit': copilot,
};

/** An agent that ended leaves its own screen, its margins and its colors. A recording can stop before that. */
const SHELL_AGAIN = '\x1b[?1049l\x1b[r\x1b[0m\r\n';

/** Recorded sessions, one after the other in one terminal whose window changes its size. What the terminal host would write
 *  then comes as one number, after each so many pieces and after each session. */
async function longRun(every: number, names: string[]): Promise<unknown> {
  const frame = new HeadlessFrameBuffer(80, 24);
  const answer: unknown[] = [];
  for (const name of names) {
    const { cols, rows, stream } = SESSIONS[name];
    const sizes: [number, number][] = [[cols, rows], [61, 20], [cols, rows], [200, 50]];
    const quarter = Math.ceil(stream.length / sizes.length);
    const frames: string[] = [];
    for (const [index, { data }] of stream.entries()) {
      if (index % quarter === 0) {
        await frame.serialize();
        frame.resize(...sizes[index / quarter]);
      }
      frame.write(data);
      if ((index + 1) % every === 0) frames.push(digest(await frame.serialize()));
    }
    frame.write(SHELL_AGAIN);
    const whole = await frame.serialize();
    answer.push({ frames: frames.join(' '), whole: digest(whole), length: whole.length, cursorRow: frame.cursorRow(), screen: digest(frame.screenRows().join('\n')) });
  }
  frame.dispose();
  return answer;
}

/** FNV-1a over the UTF-16 units. */
export function digest(text: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) hash = Math.imul(hash ^ text.charCodeAt(index), 0x01000193);
  return (hash >>> 0).toString(16);
}

export default {
  'headless-frame': { call: drive, inputs: cases },
  'long-frames': { call: longRun, inputs: [[8, Object.keys(SESSIONS)]] },
};
