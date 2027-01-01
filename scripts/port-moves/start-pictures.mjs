/**
 * What the pictures of a start say, for `starts.mjs`: when the window was there, and when its board was. No access to a screen, so the
 * unit tier runs it.
 *
 * An installed app says to nobody when its board shows. So both programs are measured by what is on the screen: the board shows at the
 * first picture that is nearly the one on which nothing moved any more.
 */
import zlib from 'node:zlib';
import { median } from '../port-bench/numbers.mjs';
import { OLD_VERSION } from '../port-old-app.mjs';

/** A pixel is another one when one of its colors differs by more. The dark app has shades that lie this close. */
const SAME_COLOR = 6;
/** What a board may still lack: a number that comes later, or a mark that moves. */
export const NEARLY = 0.01;
/** The window is there when this much of its place no longer shows what was there before it. */
const MOST = 0.5;
/** The course of a start names a step from this much on. */
const STEP = 0.005;
/** The screen went back when so much more than before was still to come. */
const BACK = 0.05;
/** Two starts of one program end on the same picture. More than this is another screen. */
const OTHER_SCREEN = 0.1;

/** The share of the pixels in `area` that two pictures do not have in common. The pictures are `width` pixels wide. */
export function shareOfChange(one, other, width, { left, top, right, bottom }) {
  // This runs between two looks at the screen, so it makes nothing for a pixel.
  const differs = (at) => one[at] - other[at] > SAME_COLOR || other[at] - one[at] > SAME_COLOR;
  let changed = 0;
  for (let row = top; row < bottom; row += 1) {
    for (let at = (row * width + left) * 4; at < (row * width + right) * 4; at += 4) {
      if (differs(at) || differs(at + 1) || differs(at + 2)) changed += 1;
    }
  }
  return changed / ((right - left) * (bottom - top));
}

/** The place of a window in pictures that have one pixel of `step`, without the unseen border around it. */
export function areaOf({ x, y, width, height }, screen, border = 8) {
  const within = (value, most) => Math.min(Math.max(Math.round(value / screen.step), 0), most);
  return {
    left: within(x + border, screen.width), top: within(y + border, screen.height),
    right: within(x + width - border, screen.width), bottom: within(y + height - border, screen.height),
  };
}

/**
 * Reads one start. `frames` are its pictures in their order, `{ at, pixels }` with the time since the start. The first one is from
 * before the start, and the last one is the board with nothing more to come. `board` and `window` are places in the list, and so is `back`: the first
 * picture between them that is further from the board than the one before it, or -1. A person sees that as a flash.
 */
export function readStart(frames, width, area) {
  const [before, settled] = [frames[0], frames.at(-1)];
  const left = frames.map(({ pixels }) => shareOfChange(pixels, settled.pixels, width, area));
  if (left[0] <= NEARLY) throw new Error('the screen looked the same before the start');
  const window = frames.findIndex(({ pixels }) => shareOfChange(pixels, before.pixels, width, area) >= MOST);
  const board = left.findIndex((share) => share <= NEARLY);
  const back = left.findIndex((share, index) => window >= 0 && index > window && index < board && share - left[index - 1] >= BACK);
  const course = [];
  for (const [index, share] of left.entries()) {
    if (course.length === 0 || Math.abs(course.at(-1).left - share) >= STEP) course.push({ at: frames[index].at, left: share });
  }
  return { window, board, back, course };
}

function chunk(kind, bytes) {
  const [size, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
  const named = Buffer.concat([Buffer.from(kind, 'latin1'), bytes]);
  size.writeUInt32BE(bytes.length);
  sum.writeUInt32BE(zlib.crc32(named));
  return Buffer.concat([size, named, sum]);
}

/** A picture as a PNG file. */
export function pngOf({ width, height, pixels }) {
  const rows = Buffer.alloc((width * 3 + 1) * height);
  for (let row = 0; row < height; row += 1) {
    for (let column = 0; column < width; column += 1) {
      const [from, to] = [(row * width + column) * 4, row * (width * 3 + 1) + 1 + column * 3];
      for (const color of [0, 1, 2]) rows[to + color] = pixels[from + 2 - color];
    }
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  // Eight bits for each of three colors.
  header.set([8, 2], 8);
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  return Buffer.concat([signature, chunk('IHDR', header), chunk('IDAT', zlib.deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
}

/** The kinds of start, in the order in which a computer makes them. */
export const KINDS = [
  { id: 'first', name: 'First start after the install' },
  { id: 'later', name: 'Later start' },
  { id: 'cold', name: 'Start with nothing of it in memory' },
  { id: 'updated', name: 'First start after an install over it' },
  { id: 'new-folder', name: 'Start with a new data folder of its browser' },
];
export const PROGRAMS = [{ id: 'port', name: 'Rust app' }, { id: 'old', name: OLD_VERSION }];

/** Whether a start ended on the board that the others of its computer ended on. Any other one has no time. */
export const hasTime = ({ failed, fromFirst = 0 }) => !failed && fromFirst <= OTHER_SCREEN;

const whole = (value) => (value === null ? '' : String(Math.round(value)));

/**
 * The tables of a run. `computers` are the results of `starts.mjs measure`, one for each computer. A computer that made one kind of start
 * several times counts with its middle one, so each computer has one voice. Those with the virus scanner and those without it have tables
 * of their own.
 */
export function startTables(computers) {
  const settings = [...new Set(computers.map(({ scannerIs }) => scannerIs))].sort();
  return settings.flatMap((setting) => tablesOf(computers.filter(({ scannerIs }) => scannerIs === setting), settings.length > 1 ? `, scanner ${setting}` : ''));
}

function tablesOf(computers, which) {
  const of = (program) => computers.filter((one) => one.program === program);
  const middleOf = ({ starts }, kind, field) => {
    const values = starts.filter((start) => start.kind === kind && hasTime(start)).map((start) => start[field]).filter(Number.isFinite);
    return median(values);
  };
  const cell = (program, kind, field) => {
    const values = of(program).map((computer) => middleOf(computer, kind, field)).filter((value) => value !== null).sort((one, other) => one - other);
    if (values.length === 0) return '';
    return `**${whole(median(values))}** (${values.map(whole).join(', ')})`;
  };
  const table = (title, field) => [
    `| ${title}${which} | ${PROGRAMS.map(({ name }) => name).join(' | ')} |`, `|---|${PROGRAMS.map(() => '---|').join('')}`,
    ...KINDS.map(({ id, name }) => `| ${name} | ${PROGRAMS.map((program) => cell(program.id, id, field)).join(' | ')} |`), '',
  ];
  return [...table('The board shows, ms', 'board'), ...table('The window shows, ms', 'window'), ...table('Read from the disk until the board, MB', 'megabytes')];
}
