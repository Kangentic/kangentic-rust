// What the keyboard, the mouse, the selection, links and search are tested with: random programs from a
// seed, and one case per habit of xterm.
import { randomFrom } from './cases';
import type { Act } from './interact';

export type ViewCase = [size: [number, number], scrollback: number, acts: Act[]];

const ESC = '\x1b';
const CSI = `${ESC}[`;
const link = (uri: string, text: string): string => `${ESC}]8;;${uri}\x07${text}${ESC}]8;;\x07`;

/** A key as a browser reports it on a US keyboard: `key`, `key` with Shift, `code`, `keyCode`. */
type KeyRow = [plain: string, shifted: string, code: string, number: number];

const LETTERS: KeyRow[] = [...'abcdefghijklmnopqrstuvwxyz'].map((letter) => [letter, letter.toUpperCase(), `Key${letter.toUpperCase()}`, letter.toUpperCase().charCodeAt(0)]);
const DIGITS: KeyRow[] = [...'0123456789'].map((digit) => [digit, ')!@#$%^&*('[Number(digit)], `Digit${digit}`, 48 + Number(digit)]);
const SIGNS: KeyRow[] = [
  [';', ':', 'Semicolon', 186], ['=', '+', 'Equal', 187], [',', '<', 'Comma', 188], ['-', '_', 'Minus', 189], ['.', '>', 'Period', 190], ['/', '?', 'Slash', 191],
  ['`', '~', 'Backquote', 192], ['[', '{', 'BracketLeft', 219], ['\\', '|', 'Backslash', 220], [']', '}', 'BracketRight', 221], ["'", '"', 'Quote', 222], [' ', ' ', 'Space', 32],
];
const same = (name: string, number: number, code = name): KeyRow => [name, name, code, number];
const NAMED: KeyRow[] = [
  same('Backspace', 8), same('Tab', 9), same('Enter', 13), same('Enter', 13, 'NumpadEnter'), same('Escape', 27), same('ArrowLeft', 37), same('ArrowUp', 38), same('ArrowRight', 39), same('ArrowDown', 40),
  same('Insert', 45), same('Delete', 46), same('Home', 36), same('End', 35), same('PageUp', 33), same('PageDown', 34),
  ...Array.from({ length: 12 }, (_, index) => same(`F${index + 1}`, 112 + index)),
  same('Shift', 16, 'ShiftLeft'), same('Control', 17, 'ControlLeft'), same('Alt', 18, 'AltLeft'), same('AltGraph', 18, 'AltRight'), same('Meta', 91, 'MetaLeft'), same('CapsLock', 20),
  same('Dead', 192, 'Backquote'), same('Dead', 229, 'KeyE'), same('Process', 229, 'KeyA'), same('Unidentified', 0, ''), same('ContextMenu', 93), same('F13', 124),
  same('UIKeyInputUpArrow', 0, ''), same('UIKeyInputLeftArrow', 0, ''), same('UIKeyInputRightArrow', 0, ''), same('UIKeyInputDownArrow', 0, ''),
  same('\u00e9', 0, 'Digit2'), same('\u00e9', 50, 'Digit2'), same('\u0444', 65, 'KeyA'), same('5', 101, 'Numpad5'), same('+', 107, 'NumpadAdd'),
];
export const KEYS: KeyRow[] = [...LETTERS, ...DIGITS, ...SIGNS, ...NAMED];

const LINES = ['hello world', 'one two  three', 'see http://a.test/path now', '日本語 text', 'a👩\u200d💻b e\u0301x', '(quoted) "words" [here]', 'a long line that goes on past the end of the row', '', '    indented', 'tab\tstop', 'Word word WORD', '│ box │'];
const MODES = ['?1000h', '?1002h', '?1003h', '?9h', '?1003l', '?1000l', '?1006h', '?1006l', '?1016h', '?1004h', '?1004l', '?2004h', '?2004l', '?1h', '?1l', '?1049h', '?1049l', '?1049h', '?1049l', '?2026h', '?2026l', '?2026l'];
const TERMS = ['word', 'WORD', 'o', 'e', '日本', 'a', 'line that goes', 'x', 'zzz', ''];
const HELD = ['', '', '', '', 's', 'a', 'c', 'm', 'sa', 'ca', 'cs', 'g'];

export function randomView(seed: number, length: number): ViewCase {
  const random = randomFrom(seed);
  const pick = <Item>(items: Item[]): Item => items[random(items.length)];
  const newSize = (): [number, number] => [4 + random(24), 2 + random(7)];
  let size = newSize();
  const scrollback = pick([2, 5, 30, 30]);
  const acts: Act[] = [];
  let time = 0;

  const text = (): string => Array.from({ length: 1 + random(4) }, () => (random(9) === 0 ? link(pick(['http://a.test/1', 'https://b.test', 'file:///c']), pick(LINES)) : pick(LINES))).join('\r\n');
  const place = (): [number, number] => [random(size[0] * 20) / 2, random(size[1] * 20)];
  const outside = (): [number, number] => [random(size[0] * 14) - 20, pick([-3 - random(60), size[1] * 20 + 3 + random(60)])];
  const mouse = (mouse: 'mousedown' | 'mousemove' | 'mouseup', at: [number, number], more: Partial<Extract<Act, { mouse: unknown }>> = {}): void => {
    acts.push({ mouse, at, button: 0, buttons: mouse === 'mouseup' ? 0 : 1, clicks: 1, held: '', time, outside: false, ...more });
  };
  const key = (row: KeyRow, held: string): void => {
    const name = row[held.includes('s') ? 1 : 0];
    acts.push({ key: 'keydown', name, code: row[2], number: row[3], held });
    if (name.length === 1 && random(3) !== 0) acts.push({ press: name.charCodeAt(0), held });
    if (random(2) === 0) acts.push({ key: 'keyup', name, code: row[2], number: row[3], held: random(3) === 0 ? held : '' });
  };
  const click = (): void => {
    const at = place();
    const held = pick(HELD);
    const button = pick([0, 0, 0, 0, 0, 1, 2]);
    const clicks = button === 0 ? 1 + random(4) : 1;
    if (random(2) === 0) mouse('mousemove', at, { buttons: 0, held });
    mouse('mousedown', at, { button, buttons: [1, 4, 2][button], held, clicks });
    time += pick([50, 50, 700]);
    mouse('mouseup', at, { button, held, clicks });
  };
  const drag = (): void => {
    const held = pick(HELD);
    mouse('mousedown', place(), { held, clicks: pick([1, 1, 1, 2, 3]) });
    let isOutside = false;
    for (let moves = 1 + random(4); moves > 0; moves -= 1) {
      isOutside = random(4) === 0;
      mouse('mousemove', isOutside ? outside() : place(), { held, outside: isOutside });
      if (random(3) === 0) acts.push({ wait: pick([20, 60, 130]) });
      if (random(6) === 0) acts.push({ write: `\r\n${text()}` });
    }
    time += 700;
    mouse('mouseup', isOutside ? outside() : place(), { held, outside: isOutside });
  };
  const hover = (): void => {
    if (random(2) === 0) {
      const rows = Array.from({ length: 1 + random(3) }, (): [number, number, [number, number, number, number, string][]] => {
        const row = 1 + random(size[1] + 3);
        return [row, random(2), Array.from({ length: 1 + random(2) }, (_, index) => {
          const start = 1 + random(size[0]);
          const isLong = random(4) === 0;
          return [start, row, isLong ? 1 + random(size[0]) : Math.min(size[0], start + random(6)), isLong ? row + 1 : row, `l${row}.${index}`];
        })];
      });
      acts.push({ links: rows });
    }
    for (let moves = 1 + random(4); moves > 0; moves -= 1) mouse('mousemove', place(), { buttons: 0, held: pick(HELD) });
    if (random(3) === 0) acts.push({ over: false });
  };
  const bar = (): void => {
    if (random(2) === 0) acts.push({ over: true });
    const x = random(14);
    acts.push({ bar: 'pointerdown', at: [x, random(size[1] * 20)], button: random(8) === 0 ? 2 : 0 });
    for (let moves = random(3); moves > 0; moves -= 1) acts.push({ bar: 'pointermove', at: [random(6) === 0 ? 200 : x, random(size[1] * 24)], button: 0 });
    acts.push({ bar: 'pointerup', at: [x, 0], button: 0 });
    if (random(2) === 0) acts.push({ over: false });
  };
  const typeThroughMethod = (): void => {
    const before = pick(['', '', 'ab']);
    const [first, last] = pick([['\u304b', '\u4f1a'], ['ni', '\u4f60'], ['\u3042', '\u3042']]);
    acts.push({ box: [before, before.length, before.length] });
    if (random(2) === 0) acts.push({ key: 'keydown', name: 'Process', code: 'KeyA', number: 229, held: '' });
    acts.push({ compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: first }, { box: [before + first, before.length + first.length, before.length + first.length] });
    if (random(4) !== 0) acts.push({ wait: 5 });
    if (random(3) === 0) acts.push({ write: 'out' }, { wait: 20 });
    acts.push({ compose: 'compositionupdate', text: last }, { box: [before + last, before.length + last.length, before.length + last.length] });
    if (random(4) !== 0) acts.push({ wait: 5 });
    if (random(4) === 0) key(pick(NAMED), '');
    if (random(5) !== 0) acts.push({ compose: 'compositionend', text: last }, { insert: last, composed: true });
    if (random(4) !== 0) acts.push({ wait: 5 });
  };
  const wheel = (): void => {
    const held = pick(HELD);
    for (let turns = 1 + random(3); turns > 0; turns -= 1) acts.push({ wheel: pick([-100, -100, 100, 100, -4, 7, 0]), mode: pick([0, 0, 0, 0, 1]), at: place(), held });
  };

  const swipe = (): void => {
    const isOutside = random(8) === 0;
    const finger = (fingers: 'touchstart' | 'touchmove' | 'touchend', ...at: [number, number, number][]): void => { acts.push({ fingers, at, outside: isOutside }); };
    const [x, start] = place();
    let y = start;
    const second = random(4) === 0;
    finger('touchstart', [0, x, y]);
    if (second) finger('touchstart', [0, x, y], [1, x + 5, y]);
    for (let moves = 1 + random(6); moves > 0; moves -= 1) {
      acts.push({ wait: pick([8, 16, 16, 60]) });
      y += pick([-45, -20, 12, 30, 30]);
      finger('touchmove', [0, x, y]);
    }
    if (second) finger('touchend', [1, x + 5, start]);
    if (random(6) === 0) acts.push({ wait: 700 });
    finger('touchend', [0, x, y]);
    acts.push({ wait: pick([16, 50, 400]) });
  };

  acts.push({ write: text() });
  while (acts.length < length) {
    time += 40;
    switch (random(26)) {
      case 0: case 1: case 2: acts.push({ write: `${random(3) === 0 ? '' : '\r\n'}${text()}` }); break;
      case 3: acts.push({ write: `${CSI}${pick(MODES)}` }); break;
      case 4: acts.push({ write: pick([`${CSI}H`, `${CSI}2J`, `${CSI}3J`, `${CSI}2A`, `${CSI}K`, `${CSI}M`, `${ESC}M`, `${CSI}6n`, '\n\n\n']) }); break;
      case 5: size = newSize(); acts.push({ size }); break;
      case 6: acts.push({ wait: pick([5, 20, 20, 120, 250, 600, 1100]) }); break;
      case 7: case 8: key(pick(KEYS), pick(HELD)); break;
      case 9: key(pick(NAMED), pick(HELD)); break;
      case 10: acts.push({ insert: pick(['x', '日本', '']), composed: random(2) === 0 }); break;
      case 11: typeThroughMethod(); break;
      case 12: case 13: case 14: click(); break;
      case 15: case 16: drag(); break;
      case 17: wheel(); break;
      case 18: acts.push({ menu: place() }); break;
      case 19: acts.push({ paste: pick(['one\r\ntwo\nthree', `a${ESC}[201~b`, 'x']) }); break;
      case 20: acts.push({ focus: random(2) === 0 }); break;
      case 21: acts.push(pick<Act>([{ call: 'selectAll' }, { call: 'clearSelection' }, { call: 'scrollToBottom' }, { call: 'reset' }, { scroll: random(9) - 5 }, { scroll: -2 }, { select: [random(size[0]), random(6), random(30)] }])); break;
      case 22: for (let times = 1 + random(3), term = pick(TERMS), older = random(2) === 0; times > 0; times -= 1) acts.push({ find: term, older }); break;
      case 23: case 24: hover(); break;
      default: if (random(2) === 0) bar(); else swipe();
    }
  }
  return [size, scrollback, acts];
}

// One case per habit

const down = (x: number, y: number, more: object = {}): Act => ({ mouse: 'mousedown', at: [x, y], button: 0, buttons: 1, clicks: 1, held: '', time: 0, outside: false, ...more });
const move = (x: number, y: number, more: object = {}): Act => ({ ...down(x, y), mouse: 'mousemove', ...more }) as Act;
const hoverAt = (x: number, y: number): Act => move(x, y, { buttons: 0 });
const up = (x: number, y: number, more: object = {}): Act => ({ ...down(x, y), mouse: 'mouseup', buttons: 0, time: 900, ...more }) as Act;
const press = (name: string, number: number, held = '', code = name): Act => ({ key: 'keydown', name, code, number, held });
const finger = (fingers: 'touchstart' | 'touchmove' | 'touchend', y: number): Act => ({ fingers, at: [[0, 5, y]], outside: false }) as Act;
const FIVE = '1\r\n2\r\n3\r\n4\r\n5';

export const VIEW_HABITS: Record<string, ViewCase> = {
  'a drag selects from the nearest cell edge': [[12, 3], 10, [{ write: 'hello world\r\nsecond' }, down(14, 5), move(16, 5), move(44, 25), up(44, 25)]],
  'a drag backwards': [[12, 3], 10, [{ write: 'hello world\r\nsecond' }, down(44, 25), move(14, 5), up(14, 5)]],
  'a drag with alt selects a box': [[12, 3], 10, [{ write: 'hello world\r\nsecond row' }, down(14, 5, { held: 'a' }), move(44, 25, { held: 'a' }), up(44, 25, { held: 'a' })]],
  'a drag past the bottom scrolls': [[12, 3], 10, [{ write: FIVE }, { scroll: -2 }, down(4, 5), move(4, 90, { outside: true }), { wait: 60 }, { wait: 60 }, up(4, 90, { outside: true })]],
  'a drag past the top scrolls': [[12, 3], 10, [{ write: FIVE }, down(8, 45), move(4, -8, { outside: true }), { wait: 110 }, up(4, -8, { outside: true })]],
  'a double click selects a word': [[20, 3], 10, [{ write: 'one (two) three' }, down(62, 5, { clicks: 2 }), move(115, 5, { clicks: 2 }), up(115, 5, { clicks: 2 })]],
  'a double click on a wrapped word': [[6, 4], 10, [{ write: 'ab longword c' }, down(8, 25, { clicks: 2 }), up(8, 25, { clicks: 2 })]],
  'a double click on wide letters': [[12, 3], 10, [{ write: 'a 日本語 b' }, down(46, 5, { clicks: 2 }), up(46, 5, { clicks: 2 })]],
  'a double click on blanks': [[12, 3], 10, [{ write: 'a    b' }, down(26, 5, { clicks: 2 }), up(26, 5, { clicks: 2 })]],
  'a triple click selects a wrapped line': [[6, 4], 10, [{ write: 'ab longword c\r\nnext' }, down(8, 25, { clicks: 3 }), move(8, 65, { clicks: 3 }), up(8, 65, { clicks: 3 })]],
  'shift extends the selection': [[12, 3], 10, [{ write: 'hello world' }, down(14, 5), move(34, 5), up(34, 5), down(84, 5, { held: 's' }), up(84, 5, { held: 's' })]],
  'copied text joins wrapped lines': [[5, 4], 10, [{ write: 'abcdefgh  \r\nx' }, { call: 'selectAll' }]],
  'the selection moves up with its lines': [[6, 2], 2, [{ write: '1\r\n2\r\n3\r\n4' }, { select: [0, 2, 1] }, { write: '\r\n5' }, { write: '\r\n6\r\n7\r\n8' }]],
  'typing drops the selection and goes down': [[6, 2], 5, [{ write: FIVE }, { select: [0, 1, 1] }, { scroll: -2 }, press('a', 65, '', 'KeyA'), { press: 97, held: '' }, { wait: 600 }]],
  'other rows drop the selection': [[6, 3], 5, [{ write: FIVE }, { select: [0, 1, 1] }, { size: [8, 3] }, { size: [8, 2] }]],
  'the second screen drops the selection': [[6, 3], 5, [{ write: FIVE }, { select: [0, 1, 1] }, { write: `${CSI}?1049h` }, { write: `${CSI}?1049l` }]],
  'mouse reports in the first encoding': [[12, 3], 5, [{ write: `${CSI}?1000h` }, down(14, 25), up(14, 25), down(34, 5, { button: 2, buttons: 2, held: 'c' })]],
  'mouse reports with sgr': [[12, 3], 5, [{ write: `${CSI}?1002h${CSI}?1006h` }, hoverAt(4, 5), down(14, 25), move(18, 25), move(24, 25), up(24, 25), hoverAt(4, 5)]],
  'mouse reports in pixels': [[12, 3], 5, [{ write: `${CSI}?1003h${CSI}?1016h` }, hoverAt(4.5, 5), hoverAt(5.5, 5), down(14, 25), up(300, 200, { outside: true })]],
  'shift selects while a program reads the mouse': [[12, 3], 5, [{ write: `hello${CSI}?1000h` }, down(4, 5, { held: 's' }), move(34, 5, { held: 's' }), up(34, 5, { held: 's' })]],
  'a mouse mode drops the selection': [[12, 3], 5, [{ write: 'hello' }, { select: [0, 0, 3] }, { write: `${CSI}?1000h` }, { write: `${CSI}?1000l` }]],
  'alt and a click move the cursor': [[12, 3], 5, [{ write: 'hello world' }, down(24, 5, { held: 'a' }), up(24, 5, { held: 'a', time: 100 })]],
  'the wheel scrolls': [[6, 3], 20, [{ write: `${FIVE}\r\n6\r\n7\r\n8\r\n9` }, { wheel: -100, mode: 0, at: [5, 5], held: '' }, { wheel: -100, mode: 0, at: [5, 5], held: 'a' }, { wheel: -100, mode: 0, at: [5, 5], held: '' }, { wheel: 100, mode: 0, at: [5, 5], held: 's' }, { wheel: 4, mode: 0, at: [5, 5], held: '' }, { wait: 600 }]],
  'the wheel is arrow keys with no history': [[6, 3], 20, [{ write: `${CSI}?1049h` }, { wheel: -100, mode: 0, at: [5, 5], held: '' }, { write: `${CSI}?1h` }, { wheel: 100, mode: 0, at: [5, 5], held: '' }, { wheel: 4, mode: 0, at: [5, 5], held: '' }]],
  'the wheel for a program': [[6, 3], 20, [{ write: `${CSI}?1000h${CSI}?1006h` }, { wheel: -100, mode: 0, at: [25, 25], held: '' }, { wheel: 5, mode: 0, at: [5, 5], held: '' }, { wheel: 1, mode: 1, at: [5, 5], held: 'c' }]],
  'reading up while output comes': [[6, 3], 4, [{ write: FIVE }, { scroll: -1 }, { write: '\r\n6' }, { wait: 20 }, { write: '\r\n7\r\n8\r\n9' }, { wait: 20 }]],
  'the scrollbar jumps and drags': [[6, 4], 40, [{ write: Array.from({ length: 30 }, (_, line) => line).join('\r\n') }, { over: true }, { wait: 5 }, { bar: 'pointerdown', at: [5, 10], button: 0 }, { bar: 'pointermove', at: [5, 40], button: 0 }, { bar: 'pointermove', at: [200, 45], button: 0 }, { over: false }, { bar: 'pointerup', at: [5, 40], button: 0 }]],
  'the scrollbar goes away': [[6, 3], 20, [{ write: FIVE }, { wait: 20 }, { wait: 490 }, { over: true }, { wait: 5 }, { wait: 900 }, { over: false }]],
  'touch scrolls': [[6, 3], 20, [{ write: `${FIVE}\r\n6\r\n7` }, finger('touchstart', 5), { wait: 20 }, finger('touchmove', 25), finger('touchend', 25), { write: `${CSI}?1049h` }, finger('touchstart', 5), { wait: 20 }, finger('touchmove', 30), { wait: 20 }, finger('touchmove', 50), finger('touchend', 50)]],
  'a flick glides until it is slow': [[6, 3], 400, [{ write: Array.from({ length: 300 }, (_, line) => line).join('\r\n') }, finger('touchstart', 5), ...[25, 45, 65, 85, 105].flatMap((y) => [{ wait: 16 }, finger('touchmove', y)]), finger('touchend', 105), { wait: 16 }, { wait: 16 }, { wait: 100 }, { wait: 1000 }]],
  'a finger stops a glide': [[6, 3], 400, [{ write: Array.from({ length: 300 }, (_, line) => line).join('\r\n') }, finger('touchstart', 5), { wait: 16 }, finger('touchmove', 65), finger('touchend', 65), { wait: 16 }, { ...finger('touchstart', 65), outside: true }, { wait: 100 }, { ...finger('touchend', 65), outside: true }]],
  'a glide tells a program nothing': [[6, 3], 20, [{ write: `${CSI}?1000h${CSI}?1006h` }, finger('touchstart', 5), { wait: 16 }, finger('touchmove', 65), finger('touchend', 65), { wait: 200 }]],
  'paste': [[12, 3], 5, [{ paste: 'a\r\nb\nc' }, { write: `${CSI}?2004h` }, { paste: `a${ESC}[201~b` }]],
  'focus reports': [[12, 3], 5, [{ focus: true }, { write: `${CSI}?1004h` }, { focus: false }, { focus: true }]],
  'an input method': [[12, 3], 5, [press('Process', 229, '', 'KeyA'), { compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: 'か' }, { box: ['か', 1, 1] }, { wait: 5 }, { compose: 'compositionupdate', text: '会' }, { box: ['会', 1, 1] }, { wait: 5 }, { compose: 'compositionend', text: '会' }, { insert: '会', composed: true }, { wait: 5 }]],
  'enter ends an input method': [[12, 3], 5, [{ compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: 'か' }, { box: ['か', 1, 1] }, { wait: 5 }, press('Enter', 13), { wait: 5 }]],
  'text typed again before the last was read': [[12, 3], 5, [{ compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: 'か' }, { box: ['か', 1, 1] }, { wait: 5 }, { compose: 'compositionend', text: 'か' }, { compose: 'compositionstart', text: '' }, { box: ['かき', 2, 2] }, { compose: 'compositionupdate', text: 'き' }, { wait: 5 }, { compose: 'compositionend', text: 'き' }, { wait: 5 }]],
  'a key an input method changed into text': [[12, 3], 5, [{ box: ['a', 1, 1] }, press('Process', 229, '', 'KeyA'), { box: ['aあ', 2, 2] }, { wait: 5 }]],
  'a dead key': [[12, 3], 5, [press('Dead', 192, '', 'Backquote'), press('e', 69, '', 'KeyE'), { press: 0xe8, held: '' }, press('Enter', 13)]],
  'an on-screen keyboard': [[12, 3], 5, [{ insert: 'x', composed: true }, { insert: 'y', composed: false }, press('Unidentified', 229, '', ''), { insert: 'z', composed: true }]],
  'page keys': [[6, 3], 20, [{ write: `${FIVE}\r\n6\r\n7` }, press('PageUp', 33, 's'), press('PageDown', 34, 's'), press('PageUp', 33)]],
  'links from the page': [[12, 3], 5, [{ links: [[1, 0, [[2, 1, 5, 1, 'first']]], [1, 1, [[4, 1, 8, 1, 'second'], [10, 1, 11, 1, 'third']]]] }, hoverAt(14, 5), hoverAt(18, 5), hoverAt(64, 5), hoverAt(104, 5), down(104, 5), up(104, 5), { over: false }]],
  'a link over two rows': [[6, 4], 5, [{ links: [[2, 0, [[4, 1, 2, 2, 'long']]], [1, 0, [[4, 1, 2, 2, 'long']]]] }, hoverAt(14, 25), hoverAt(24, 25), hoverAt(44, 5), down(44, 5, { clicks: 2 }), up(44, 5, { clicks: 2 })]],
  'links a program wrote': [[20, 4], 5, [{ write: `${link('http://a.test', 'one link')} and ${link('file:///x', 'not')}` }, hoverAt(14, 5), hoverAt(134, 5), hoverAt(24, 5), down(24, 5), up(24, 5)]],
  'a link is looked up again after output': [[12, 3], 5, [{ links: [[1, 0, [[1, 1, 5, 1, 'first']]]] }, hoverAt(14, 5), { write: 'x' }, { wait: 20 }, { size: [14, 3] }, hoverAt(24, 5)]],
  'a link is looked up again when a marked line is dropped': [[14, 7], 5, [{ write: Array.from({ length: 11 }, (_, line) => (line === 0 ? 'x' : line)).join('\r\n') }, { find: 'x', older: true }, { links: [[1, 0, [[1, 1, 5, 1, 'first']]]] }, hoverAt(14, 5), { wait: 600 }, { write: '\r\n11\r\n12' }, { wait: 5 }, { wait: 20 }, { wait: 300 }]],
  'a link is looked up again when the keyboard goes, not when it comes back': [[12, 3], 5, [{ links: [[1, 0, [[1, 1, 5, 1, 'first']]]] }, hoverAt(14, 5), { focus: true }, { wait: 20 }, { focus: false }, { wait: 20 }, { focus: true }, { wait: 20 }, { focus: false }, { wait: 20 }]],
  'find goes round': [[20, 3], 20, [{ write: 'Word one\r\nword two\r\nx\r\ny\r\nthree WORD' }, { find: 'word', older: false }, { find: 'word', older: false }, { find: 'word', older: false }, { find: 'word', older: false }, { find: 'word', older: true }, { find: 'wo', older: true }, { find: '', older: true }]],
  'find finds nothing': [[20, 3], 20, [{ write: 'one' }, { find: 'on', older: true }, { find: 'onx', older: true }]],
  'find over a wrapped line': [[6, 3], 20, [{ write: 'ab longword 日本語' }, { find: 'longword', older: true }, { find: '本語', older: true }]],
  'find looks again after output': [[20, 3], 20, [{ write: 'word' }, { find: 'word', older: true }, { write: '\r\nword\r\nword' }, { wait: 150 }, { write: ' word' }, { wait: 150 }, { wait: 60 }]],
  'find counts to its limit': [[20, 3], 20, [{ write: 'e'.repeat(30) }, { find: 'e', older: true }, { find: 'e', older: true }]],
  'the menu gets the selection': [[12, 3], 5, [{ write: 'hello world' }, { menu: [14, 5] }, { select: [6, 0, 5] }, { menu: [14, 5] }, { menu: [84, 5] }]],
  'a held back frame': [[12, 3], 5, [{ write: `${CSI}?2026h${FIVE}` }, { scroll: -1 }, { wait: 500 }, { wait: 600 }]],
  'a full reset': [[12, 3], 5, [{ write: `${FIVE}${CSI}?1000h` }, { find: '4', older: true }, { call: 'reset' }, { wait: 20 }]],
  'a held back frame ends and the next begins at once': [[12, 3], 5, [{ write: `${CSI}?2026h${FIVE}` }, { wait: 600 }, { write: `${CSI}?2026l\r\n6${CSI}?2026h` }, { wait: 500 }, { wait: 600 }]],
  'a whole frame in one write': [[6, 3], 20, [{ write: FIVE }, { wait: 600 }, { write: `${CSI}?2026h\r\n6\r\n7${CSI}?2026l` }, { wait: 20 }, { wait: 600 }, { scroll: -1 }, { write: `${CSI}?2026h\r\n8${CSI}?2026l` }, { wait: 20 }]],
  'lines on both sides of where a held back frame begins': [[6, 3], 20, [{ write: FIVE }, { wait: 600 }, { write: `\r\n6${CSI}?2026h\r\n7\r\n8` }, { wait: 20 }, { write: `\r\n9${CSI}?2026l\r\n10${CSI}?2026h\r\n11` }, { wait: 20 }, { write: `${CSI}?2026l` }, { wait: 20 }]],
  'a frame held back while nothing can be seen': [[12, 3], 5, [{ write: FIVE }, { wait: 20 }, { hidden: true }, { write: `${CSI}?2026h\r\n6` }, { wait: 1100 }, { hidden: false }, { wait: 20 }, { wait: 1100 }]],
  'a link is looked up again when it can be seen again': [[12, 3], 5, [{ links: [[1, 0, [[1, 1, 5, 1, 'first']]]] }, hoverAt(14, 5), { hidden: true }, { write: 'x' }, { wait: 20 }, { hidden: false }, { wait: 20 }]],
  'a link is looked up again when a search ends': [[12, 3], 5, [{ write: 'one' }, { links: [[1, 0, [[1, 1, 5, 1, 'first']]]] }, { find: 'on', older: false }, { wait: 20 }, hoverAt(14, 5), { closeFind: true }, { wait: 20 }, { closeFind: true }, { wait: 20 }]],
  'find reads lines again after a while': [[20, 3], 5, [{ write: 'one two' }, { find: 'one', older: false }, { write: `${ESC}7${CSI}Hxxx${ESC}8` }, { find: 'xxx', older: false }, { wait: 15300 }, { find: 'xxx', older: false }]],
  'find with letters whose small form is longer': [[20, 3], 5, [{ write: '\u0130x \u039f\u0394\u039f\u03a3 xx' }, { find: '\u039f\u0394\u039f\u03a3', older: false }, { find: '\u0130x', older: false }, { find: 'xx', older: false }]],
  'find in many wrapped rows': [[6, 4], 20, [{ write: `${'ab cd '.repeat(9)}needle x\r\ncd` }, { find: 'needle', older: false }, { find: 'cd', older: false }, { find: 'cd', older: false }, { find: 'needle', older: false }, { find: 'gone', older: false }]],
  'a double click in the middle of a long word': [[6, 5], 20, [{ write: `x ${'abcdefg'.repeat(6)} y` }, down(8, 45, { clicks: 2 }), up(8, 45, { clicks: 2 })]],
  'the wheel turned sideways': [[6, 3], 20, [{ write: `${FIVE}\r\n6\r\n7\r\n8\r\n9` }, { wheel: -100, sideways: 120, mode: 0, at: [5, 5], held: '' }, { wheel: -100, sideways: -100, mode: 0, at: [5, 5], held: '' }, { wheel: 0, sideways: 100, mode: 0, at: [5, 5], held: '' }]],
  'history changed by the page': [[6, 3], 20, [{ write: `${FIVE}\r\n6\r\n7` }, { scroll: -2 }, { select: [0, 3, 1] }, { history: 2 }, { wait: 20 }, { history: 0 }, { wait: 20 }, { history: 20 }, { write: '\r\n8\r\n9' }, { wait: 20 }]],
  'the mouse beside the text': [[12, 3], 5, [{ write: `${CSI}?1003h${CSI}?1006h` }, { beside: [130, 5] }, { beside: [130, 25] }]],
  'mouse reports far to the right': [[230, 3], 5, [{ write: `${CSI}?1000h` }, ...[944, 954, 2224, 2234].flatMap((x) => [down(x, 5), up(x, 5)])]],
  'an input method takes text away': [[12, 3], 5, [{ box: ['abc', 3, 3] }, { compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: 'x' }, { box: ['ab', 2, 2] }, { wait: 5 }, { compose: 'compositionend', text: '' }, { wait: 5 }]],
  'an input method changes text in place': [[12, 3], 5, [{ box: ['abc', 3, 3] }, press('Process', 229, '', 'KeyA'), { box: ['abd', 3, 3] }, { wait: 5 }, press('Process', 229, '', 'KeyA'), { box: ['ab', 2, 2] }, { wait: 5 }]],
  'a press just below the slider': [[6, 4], 40, [{ write: Array.from({ length: 30 }, (_, line) => line).join('\r\n') }, { scroll: -40 }, { wait: 5 }, { bar: 'pointerdown', at: [5, 19], button: 0 }, { bar: 'pointerup', at: [5, 19], button: 0 }, { bar: 'pointerdown', at: [5, 20], button: 0 }, { bar: 'pointerup', at: [5, 20], button: 0 }]],
  ...Object.fromEntries([['the first encoding', ''], ['sgr', '?1006h'], ['pixels', '?1016h']].map(([name, coding]): [string, ViewCase] => [`every button of the mouse in ${name}`, [[12, 3], 5, [
    { write: `${CSI}?1002h${coding && CSI}${coding}` },
    ...[[0, 1], [1, 4], [2, 2], [3, 8], [4, 16]].flatMap(([button, buttons]) => [down(14, 25, { button, buttons }), move(34, 25, { button, buttons, held: 's' }), move(36, 25, { button, buttons }), up(34, 25, { button, held: 'ac' })]),
    { write: `${CSI}?1003h` }, hoverAt(14, 5), hoverAt(14, 5), hoverAt(18, 5), hoverAt(24, 5), { wheel: 100, mode: 0, at: [5, 5], held: 'ca' },
    { write: `${CSI}?9h` }, down(14, 25, { button: 2, buttons: 2, held: 'c' }), up(14, 25, { button: 2 }),
  ]]])),
  ...Object.fromEntries([['second', `${CSI}?1049h`], ['first', '']].map(([name, screen]): [string, ViewCase] => [`alt and a click move the cursor over rows of the ${name} screen`, [[6, 5], 5, [
    { write: `${screen}abcdefghijklmnopqr\r\nxy` },
    ...[[14, 5], [44, 25], [4, 45], [14, 65], [54, 85]].flatMap(([x, y]) => [down(x, y, { held: 'a' }), up(x, y, { held: 'a', time: 100 })]),
    { write: `${CSI}2;3H` },
    ...[[14, 25], [44, 25], [34, 5], [4, 45], [24, 65]].flatMap(([x, y]) => [down(x, y, { held: 'a' }), up(x, y, { held: 'a', time: 100 })]),
    { write: `${CSI}?1h` }, down(4, 5, { held: 'a' }), up(4, 5, { held: 'a', time: 100 }),
  ]]])),
  'a finger nobody saw come down goes up': [[6, 3], 20, [{ write: `${FIVE}\r\n6` }, { fingers: 'touchend', at: [[7, 5, 5]], outside: false }, { fingers: 'touchmove', at: [[7, 5, 25]], outside: false }]],
  'a link that ends before it begins': [[12, 3], 5, [{ links: [[1, 0, [[5, 1, 2, 1, 'back']]]] }, hoverAt(14, 5), hoverAt(44, 5), hoverAt(64, 5)]],
  'a program\'s link that begins with a wrapped row': [[6, 4], 5, [{ write: `abcdef${link('http://a.test', 'ghi')}j` }, hoverAt(4, 25), hoverAt(24, 25), hoverAt(34, 25), hoverAt(54, 5)]],
  'a program\'s link over three rows': [[6, 4], 5, [{ write: `abc${link('http://a.test', 'defghijklmno')}p` }, hoverAt(4, 25), hoverAt(44, 5), hoverAt(14, 45), hoverAt(34, 45)]],
  'a double click on a word with a mark after it': [[12, 3], 10, [{ write: 'x abe\u0301cd y' }, down(24, 5, { clicks: 2 }), up(24, 5, { clicks: 2 }), down(64, 5, { clicks: 2 }), up(64, 5, { clicks: 2 })]],
  'a double click on emoji and letters to the left': [[20, 3], 10, [{ write: 'a 👩\u200d💻🎉b \u05e9\u05dc\u05d5\u05dd c' }, down(24, 5, { clicks: 2 }), up(24, 5, { clicks: 2 }), down(104, 5, { clicks: 2 }), up(104, 5, { clicks: 2 })]],
  'the page scrolls to a line': [[6, 3], 20, [{ write: `${FIVE}\r\n6\r\n7` }, { line: 0 }, { line: 2 }, { line: 2 }, { line: 99 }, { line: -3 }]],
  'other rows are drawn while a link is under the mouse': [[12, 4], 5, [{ links: [[2, 0, [[1, 2, 5, 2, 'second']]]] }, hoverAt(14, 25), { wait: 20 }, { write: `${CSI}4Hx` }, { wait: 20 }, { write: 'x' }, { wait: 20 }, { write: `${CSI}1Hx` }, { wait: 20 }, { write: `${CSI}2Hx` }, { wait: 20 }]],
  'find on the second screen, which then goes away': [[12, 4], 5, [{ write: 'word' }, { write: `${CSI}?1049h${CSI}Hword word\r\nword` }, { find: 'word', older: false }, { find: 'word', older: false }, { write: `${CSI}?1049l` }, { wait: 20 }, { wait: 300 }, { find: 'word', older: false }]],
  'every text selected with the keyboard of a Mac': [[12, 3], 5, [{ write: 'one\r\ntwo' }, press('a', 65, 'm', 'KeyA'), press('a', 65, 'c', 'KeyA')]],
  'two keys of an input method before the first is read': [[12, 3], 5, [press('Process', 229, '', 'KeyA'), press('Process', 229, '', 'KeyB'), { box: ['ab', 2, 2] }, { wait: 5 }]],
  'an input method with text after the cursor': [[12, 3], 5, [{ box: ['abc', 1, 1] }, { compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: 'x' }, { box: ['axbc', 2, 2] }, { wait: 5 }, { compose: 'compositionend', text: 'x' }, { wait: 5 }]],
  'an input method that also changes the text after the cursor': [[12, 3], 5, [{ box: ['abc', 1, 1] }, { compose: 'compositionstart', text: '' }, { compose: 'compositionupdate', text: 'x' }, { box: ['axx', 3, 3] }, { wait: 5 }, { compose: 'compositionend', text: 'x' }, { wait: 5 }]],
  'the page keeps a key for itself': [[12, 3], 5, [{ keeps: true }, press('a', 65, '', 'KeyA'), { press: 97, held: '' }, { key: 'keyup', name: 'a', code: 'KeyA', number: 65, held: '' }, press('Enter', 13), { keeps: false }, press('Enter', 13)]],
  'links that are found late': [[12, 3], 5, [{ links: [[1, 0, [[1, 1, 4, 1, 'one']]], [1, 1, [[1, 1, 6, 1, 'two']]], [2, 0, [[1, 2, 4, 2, 'three']]]] }, { slow: true }, hoverAt(14, 5), { release: 'last' }, { release: 'first' }, hoverAt(14, 25), hoverAt(14, 5), { release: 'first' }, { release: 'first' }, { release: 'first' }, { release: 'first' }]],
  'links that are found when the mouse is gone': [[12, 3], 5, [{ links: [[1, 0, [[1, 1, 4, 1, 'one']]]] }, { slow: true }, hoverAt(14, 5), { over: false }, { release: 'first' }, { release: 'first' }, hoverAt(14, 5), { release: 'first' }]],
  'the smallest screen': [[1, 1], 5, [{ write: '日a\r\nb' }, { call: 'selectAll' }, { find: 'b', older: true }, { find: '日', older: true }, down(4, 5, { clicks: 2 }), up(4, 5, { clicks: 2 }), { scroll: -9 }, { size: [3, 1] }, { size: [1, 1] }, { write: 'e\u0301x' }]],
  'marks of the second screen that stay on the first': [[4, 7], 0, [{ write: `${CSI}?1049h` }, { write: '\r\nab\r\nab\r\nab' }, { find: 'a', older: false }, { write: `${CSI}?47l` }, { wait: 20 }, { write: `${CSI}Hab` }, { wait: 300 }, { find: 'a', older: false }]],
  'narrower while a frame has not taken the last scroll in': [[2, 5], 0, [{ write: `${CSI}2;3r` }, { write: `${CSI}99;99H${CSI}?1049h${CSI}?1049l日${CSI}H` }, { size: [9, 5] }, { write: '\taaaaaaaaaaaaaaaa' }, { size: [2, 4] }, { wait: 20 }, { scroll: -1 }, { wait: 20 }]],
};
