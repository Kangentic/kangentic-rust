// Short random programs from a seed, each about one part of the terminal: what is selected, found, linked,
// scrolled, typed, or told to a program about the mouse. The texts are the ones where terminals drift apart:
// wide and joined letters, right to left, emoji, and lines that go over many rows. A screen can be as small
// as one is allowed to be.
import { KEYS } from './acts';
import { randomFrom } from './cases';
import type { Act } from './interact';

export const PARTS = ['select', 'search', 'links', 'scroll', 'keys', 'mouse'] as const;
export type Part = (typeof PARTS)[number];
export type PartCase = [part: Part, seed: number, size: [number, number], scrollback: number, acts: Act[]];

const ESC = '\x1b';
const CSI = `${ESC}[`;
/** More than any case writes. xterm copies text from lines it had dropped, and the port keeps no such line. */
const SCROLLBACK = 400;
const TEXTS = [
  'one two  three', 'path/to/file.rs:12', '(a) [b] {c} "d" \'e\'', '日本語 と 한글', 'e\u0301te\u0301 n\u0303o', 'a\u0301\u0302\u0303b', '\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd', '\u0645\u0631\u062d\u0628\u0627 abc',
  '🎉 party 🎉🎉', '👩\u200d💻 at work', '🇳🇱🇯🇵', '❤\ufe0f red', '', ' ', '   lead', 'tail   ', 'x', 'Word word WORD', `long${'er'.repeat(60)} end`, 'ab '.repeat(30), '日'.repeat(25), 'I\u0130i\u0131 \u00df\u1e9e', 'tab\tstop\t|',
];
const TERMS = ['word', 'WORD', 'o', 'er', 'erer', 'ab a', '日', '日日日', 'e\u0301', 'e', '\u0301', '\u05e2\u05d5\u05dc\u05dd', '\u0645', '🎉', '👩', '\u200d', ' ', '  ', 'i\u0307', '\u00df', 'three', 'none here', ''];
const HELD = ['', '', '', 's', 'a', 'c', 'm', 'sa', 'cs'];
const CODINGS = ['', '', '?1006h', '?1016h'];

export function randomPart(part: Part, seed: number): PartCase {
  const random = randomFrom(seed);
  const pick = <Item>(items: readonly Item[]): Item => items[random(items.length)];
  const newSize = (): [number, number] => pick([() => [2 + random(4), 1 + random(3)] as [number, number], () => [6 + random(20), 2 + random(6)] as [number, number], () => [10 + random(30), 3 + random(5)] as [number, number]])();
  const first = newSize();
  let size = first;
  const acts: Act[] = [];
  let time = 0;
  const text = (most = 4): string => Array.from({ length: 1 + random(most) }, () => pick(TEXTS)).join('\r\n');
  const at = (): [number, number] => [random(size[0] * 20) / 2, random(size[1] * 20)];
  const mouse = (name: 'mousedown' | 'mousemove' | 'mouseup', to: [number, number], more: Partial<Extract<Act, { mouse: unknown }>> = {}): void => {
    acts.push({ mouse: name, at: to, button: 0, buttons: name === 'mouseup' ? 0 : 1, clicks: 1, held: '', time, outside: false, ...more });
  };
  const resize = (): void => { size = newSize(); acts.push({ size }); };

  const select = (): void => {
    switch (random(9)) {
      case 0: acts.push({ select: [random(size[0] + 2), random(8), random(60)] }); break;
      case 1: acts.push({ call: pick(['selectAll', 'clearSelection'] as const) }); break;
      case 2: acts.push({ write: `\r\n${text(2)}` }); break;
      case 3: if (random(2) === 0) resize(); else acts.push({ scroll: random(7) - 4 }); break;
      default: {
        const held = pick(['', '', '', 'a', 's', 'sa']);
        const clicks = pick([1, 1, 2, 2, 3, 4]);
        mouse('mousedown', at(), { held, clicks });
        for (let moves = random(3); moves > 0; moves -= 1) mouse('mousemove', at(), { held, clicks });
        time += pick([90, 700]);
        mouse('mouseup', at(), { held, clicks });
      }
    }
  };
  const search = (): void => {
    switch (random(8)) {
      case 0: acts.push({ write: `${pick(['\r\n', '', ' '])}${text(2)}` }, { wait: 250 }); break;
      case 1: acts.push({ closeFind: true }); break;
      case 2: resize(); acts.push({ wait: 250 }); break;
      case 3: acts.push({ write: `${CSI}?1049${pick(['h', 'l'])}${pick(TEXTS)}` }, { wait: 250 }); break;
      default: {
        const find = pick(TERMS);
        const older = random(2) === 0;
        for (let times = 1 + random(3); times > 0; times -= 1) acts.push({ find, older: random(5) === 0 ? !older : older });
      }
    }
  };
  const links = (): void => {
    switch (random(7)) {
      case 0: {
        const rows = Array.from({ length: 1 + random(3) }, (_, index): [number, number, [number, number, number, number, string][]] => {
          const row = 1 + random(size[1] + 2);
          const start = 1 + random(size[0]);
          const isLong = random(3) === 0;
          return [row, random(2), [[start, row, isLong ? 1 + random(size[0]) : Math.min(size[0], start + random(8)), isLong ? row + 1 + random(2) : row, `page ${index}`]]];
        });
        acts.push({ links: rows });
        break;
      }
      case 1: acts.push({ write: `${pick(['\r\n', ''])}${ESC}]8;${pick(['', '', 'id=same'])};${pick(['http://a.test/1', 'https://b.test/2', 'file:///c', 'http:'])}\x07${pick(TEXTS)}${pick(TEXTS)}${ESC}]8;;\x07` }, { wait: 20 }); break;
      case 2: acts.push(pick<Act>([{ over: false }, { scroll: random(5) - 3 }, { write: 'x' }, { wait: 20 }])); break;
      case 3: {
        const to = at();
        mouse('mousemove', to, { buttons: 0 });
        mouse('mousedown', to);
        mouse('mouseup', random(3) === 0 ? at() : to);
        break;
      }
      default: for (let moves = 1 + random(4); moves > 0; moves -= 1) mouse('mousemove', at(), { buttons: 0, held: pick(HELD) });
    }
  };
  const scroll = (): void => {
    switch (random(9)) {
      case 0: acts.push({ line: random(40) - 5 }); break;
      case 1: acts.push({ scroll: random(41) - 20 }); break;
      case 2: acts.push({ call: 'scrollToBottom' }); break;
      case 3: case 4: for (let turns = 1 + random(3); turns > 0; turns -= 1) acts.push({ wheel: pick([-100, 100, -250, 30, -7, 1, 0, 3, -3]), mode: pick([0, 0, 1]), at: at(), held: pick(HELD) }); break;
      case 5: acts.push({ bar: 'pointerdown', at: [random(14), random(size[1] * 20)], button: 0 }, { bar: 'pointermove', at: [random(14), random(size[1] * 30) - size[1] * 5], button: 0 }, { bar: 'pointerup', at: [0, 0], button: 0 }); break;
      case 6: acts.push({ write: `\r\n${text(3)}` }, { wait: 20 }); break;
      case 7: if (random(2) === 0) resize(); else acts.push({ write: `${CSI}?1049${pick(['h', 'l', 'l'])}` }); break;
      default: {
        const [x, y] = at();
        acts.push({ fingers: 'touchstart', at: [[1, x, y]], outside: false }, { wait: 16 }, { fingers: 'touchmove', at: [[1, x, y + pick([-50, 25, 60, 200])]], outside: false }, { wait: 16 }, { fingers: 'touchend', at: [[1, x, y]], outside: false }, { wait: 60 });
      }
    }
  };
  const keys = (): void => {
    switch (random(9)) {
      case 0: acts.push({ write: pick([`${CSI}?1h`, `${CSI}?1l`, `${ESC}=`, `${ESC}>`, `${CSI}?2004h`, `${CSI}?2004l`, `${CSI}?1049h`]) }); break;
      case 1: acts.push({ paste: pick([...TEXTS, 'a\nb\r\nc\rd', `x${ESC}[201~y\x03`]) }); break;
      case 2: acts.push({ keeps: random(3) === 0 }); break;
      case 3: acts.push({ insert: pick(['日本', '🎉', 'e\u0301', 'x', '']), composed: random(2) === 0 }); break;
      default: {
        const [plain, shifted, code, number] = pick(KEYS);
        const held = pick([...HELD, 'g', 'ca', 'csam']);
        const name = held.includes('s') ? shifted : plain;
        acts.push({ key: 'keydown', name, code, number, held });
        if (name.length === 1 && random(3) !== 0) acts.push({ press: name.charCodeAt(0), held });
        acts.push({ key: 'keyup', name, code, number, held: '' });
      }
    }
  };
  const report = (): void => {
    const held = pick(HELD);
    switch (random(8)) {
      case 0: acts.push({ write: `${CSI}${pick(['?1000h', '?1002h', '?1003h', '?9h', '?1006l', ...CODINGS.slice(2)])}` }); break;
      case 1: acts.push({ wheel: pick([-100, 100, 5]), mode: pick([0, 0, 1]), at: at(), held }); break;
      case 2: acts.push({ beside: [random(size[0] * 14), random(size[1] * 28)] }); break;
      case 3: { const to = at(); mouse('mousemove', to, { buttons: 0, held }); mouse('mousemove', to, { buttons: 0, held }); break; }
      default: {
        const button = random(5);
        const buttons = [1, 4, 2, 8, 16][button];
        mouse('mousedown', at(), { button, buttons, held });
        for (let moves = random(3); moves > 0; moves -= 1) mouse('mousemove', at(), { button, buttons, held });
        time += 700;
        mouse('mouseup', at(), { button, held });
      }
    }
  };

  const start = part === 'scroll' ? `${text(6)}\r\n${text(6)}\r\n${text(6)}` : text(6);
  acts.push({ write: part === 'mouse' ? `${start}${CSI}${pick(['?1000h', '?1002h', '?1002h', '?1003h', '?1003h', '?9h'])}` : start });
  if (part === 'mouse') {
    const coding = pick(CODINGS);
    if (coding) acts.push({ write: `${CSI}${coding}` });
  }
  const next = { select, search, links, scroll, keys, mouse: report }[part];
  while (acts.length < 9) {
    time += 40;
    next();
  }
  return [part, seed, first, SCROLLBACK, acts];
}
