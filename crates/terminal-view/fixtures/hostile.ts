// Broken and rare terminal output from a seed, for the escape code parser.
import { type GridCase, randomFrom } from './cases';

const ESC = '\x1b';
const BELL = '\x07';
const CANCEL = '\x18';
const SUBSTITUTE = '\x1a';
const DELETE = '\x7f';
const STRING_END = '\x9c';
const BYTE_ORDER_MARK = '\ufeff';

const WORDS = [
  'a', 'bc', 'word ', 'longer text ', 'ls -l', 'x=1;y:2', '[31m', '0123', '~`q|{}', 'm', 'H', 'b b', '#8',
  '日本', '語', '한글', '✅', '🎉', 'e\u0301', '\u0301', '👩\u200d💻', '❤\ufe0f', '🇳🇱', '│', '─', '\u00b7', '\u00a0', '\u00a1', '\u00ad', '\u00ff', '\u200b', BYTE_ORDER_MARK,
];
const NOT_ASCII = ['é', '\u00a0', '\u00b7', '\u00ad', '日', '🎉', '\u0301', BYTE_ORDER_MARK];
const LINE_CONTROLS = ['\r\n', '\r\n', '\n', '\r', '\b', '\t', '\x0b', '\x0c'];
/** The C0 bytes that a code goes on after: all but CAN, SUB and ESC. */
const STEADY_CONTROLS = Array.from({ length: 32 }, (_, code) => String.fromCharCode(code)).filter((text) => ![CANCEL, SUBSTITUTE, ESC].includes(text));

const SMALL_NUMBERS = ['', '', '0', '1', '1', '2', '3', '4', '5', '7', '9', '17', '40', '00', '007', '0000000000002'];
/** Among them the limits of 16, 31, 32 and 64 bits, and small numbers with 2^32 or 2^64 added. */
const HUGE_NUMBERS = [
  '199', '200', '255', '256', '999', '1049', '9999', '32767', '32768', '65535', '65536', '65537', '70000', '2147483646', '2147483647', '2147483648',
  '4294967295', '4294967296', '4294967298', '99999999999', '18446744073709551617', '0000000000099999999999',
];
const MARKS = ['<', '=', '>', '?'];
const INTERMEDIATES = [' ', ' ', '!', '"', '"', '#', '$', '$', '%', '&', "'", "'", '(', ')', '*', '+', ',', '-', '.', '/'];
const MODES = ['1', '3', '4', '6', '7', '9', '12', '20', '25', '45', '47', '66', '1000', '1002', '1003', '1004', '1006', '1016', '1047', '1048', '1049', '2004', '2026'];
const STYLES = [
  '31', '1;32', '0', '', '7', '4', '4:3', '21', '58;5;9', '58:2::4:5:6', '59', '38;5;200', '48;2;10;20;30', '38:2::7:8:9', '38:5:200', '41', '92', '103', '9;53', '2;3', '22', '39;49',
  '38;5', '48;2;1', '4:0', '4:', ':4', '38:5', '38;2;300;256;-1', '38;5;256', '48;5;65537', '38:2:1:2:3', '31:4', ';;1', '1;;31', '4:3:2', '38;2:1:2:3', '38:5;1', '221;222',
];

/** One way into each state of the parser. Some states have two, because the original has a shortcut for `ESC [`. */
const OPENINGS = [
  '', ESC, `${ESC}(`, '\x9b', '\x9b1', `${ESC}[1`, '\x9b!', '\x9b1<', `${ESC}X`, `${ESC}]`, `${ESC}]0;a`, `${ESC}P`, `${ESC}P1`, `${ESC}P1<`, `${ESC}P$`, `${ESC}P$q`, `${ESC}_`, `${ESC}_!`, `${ESC}_G`,
];
/** The table of the original has an entry for each code up to 0x9f, and one for all letters above. */
const CODES_READ = 0xa1;

/** Codes that count to their number, one step at a time. A program that sends 2147483647 there never ends. */
const COUNTING = /((?:\x1b[\x00-\x17\x19\x1c-\x1f\x7f\ufeff]*\[|\x9b)[\x00-\x17\x19\x1c-\x3f\x7f\ufeff]*)([bSTLMIZ@PX^}~A])/g;
const LARGEST_COUNT = 199;

/**
 * Takes digits away until no number of such a code is above LARGEST_COUNT. It reads the finished text, because a code
 * left open takes its final from the word after it. A control byte, DEL or a byte order mark does not end a number.
 */
function withSmallCounts(text: string): string {
  return text.replace(COUNTING, (whole: string, start: string, final: string) => {
    if (final === 'A' && !start.includes(' ')) return whole;
    let value = 0;
    let kept = '';
    for (const letter of start) {
      if (letter >= '0' && letter <= '9') {
        const next = value * 10 + Number(letter);
        if (next > LARGEST_COUNT) continue;
        value = next;
      } else if (letter >= ' ' && letter < DELETE) value = 0;
      kept += letter;
    }
    return kept + final;
  });
}

/** About 60 to 250 characters of output, the same for the same seed. */
export function hostileText(seed: number): string {
  const random = randomFrom(seed);
  const pick = <Item>(items: readonly Item[]): Item => items[random(items.length)];
  const byte = (first: number, last: number): string => String.fromCharCode(first + random(last - first + 1));
  const times = (count: number, make: () => string): string => Array.from({ length: count }, make).join('');
  const oneIn = (count: number): boolean => random(count) === 0;

  const word = (): string => (oneIn(5) ? pick(WORDS).repeat(1 + random(6)) : pick(WORDS));
  const number = (): string => (oneIn(4) ? pick(HUGE_NUMBERS) : pick(SMALL_NUMBERS));
  const smallNumber = (): string => pick(['', '0', '1', '1', '2', '3', '5', '9', '40']);
  const csi = (): string => (oneIn(4) ? '\x9b' : `${ESC}[`);
  const stringEnd = (): string => {
    switch (random(12)) {
      case 0: case 1: case 2: return BELL;
      case 3: case 4: case 5: return `${ESC}\\`;
      case 6: return STRING_END;
      case 7: return CANCEL;
      case 8: return SUBSTITUTE;
      case 9: return byte(0x80, 0x9f);
      case 10: return `${ESC}${pick(['[', 'c', '7', ']', 'P', '_', 'X', '(', '\x7f\\', '\n\\'])}`;
      default: return '';
    }
  };
  /** A byte that does not belong there, at a random place. Never between the halves of one letter. */
  const broken = (code: string): string => {
    const letters = [...code];
    const intruder = pick([pick(STEADY_CONTROLS), pick(STEADY_CONTROLS), '\n', DELETE, DELETE, pick(NOT_ASCII), CANCEL, SUBSTITUTE, byte(0x80, 0x9f), pick(MARKS), BYTE_ORDER_MARK]);
    letters.splice(1 + random(letters.length), 0, intruder);
    return letters.join('');
  };

  const wellFormed = (): string => {
    switch (random(10)) {
      case 0: case 1: case 2: return `${csi()}${pick(STYLES)}m`;
      case 3: return `${csi()}${smallNumber()};${smallNumber()}${pick(['H', 'f'])}`;
      case 4: return `${csi()}${smallNumber()}${pick([...'ABCDEFG`ade'])}`;
      case 5: return `${csi()}${smallNumber()}${pick(['@', 'P', 'X', 'L', 'M', 'S', 'T', '^', 'b', 'b', 'I', 'Z', "'}", "'~", ' @', ' A'])}`;
      case 6: return `${csi()}${pick(['K', '1K', '2K', '?K', 'J', '1J', '?J', '2J', '3J'])}`;
      case 7: return `${csi()}?${pick(MODES)}${pick(['h', 'h', 'l'])}`;
      case 8: return `${csi()}${pick(['4h', '4l', '20h', '20l', 's', 'u', '!p', '0g', '3g', '1"q', '0"q', '5 q', '2 q', '6n', '5n', '?6n', 'c', '>c', '?25$p', '4$p', '>q', '18t', '?u', '2;4r', 'r'])}`;
      default: return `${ESC}${pick(['7', '8', 'D', 'E', 'H', 'M', '=', '>', '(0', '(B', ')0', '*A', '+C', '-A', '.A', '/A', '%G', '%@', '#8', 'n', 'o', '~', '}', '|', '\\'])}`;
    }
  };
  const argumentList = (): string => {
    if (oneIn(14)) return times(31 + random(6), () => `${pick(['', '', '1', '0'])};`) + pick(['31', '7', '']);
    if (oneIn(14)) return `${pick(['4', '38', '1'])}${times(31 + random(5), () => `:${pick(['', '', '3', '5'])}`)}${pick(['', ';31', ':7;32', ':'])}`;
    const count = random(5);
    return times(count, () => `${number()}${pick([';', ';', ';', ':'])}`) + (oneIn(3) ? '' : number());
  };
  const intermediates = (): string => times(pick([0, 0, 0, 0, 1, 1, 1, 2, 3, 5]), () => pick(INTERMEDIATES));
  const control = (): string => {
    const mark = oneIn(3) ? times(oneIn(6) ? 2 : 1, () => pick(MARKS)) : '';
    const wrongMark = oneIn(10) ? `${pick(MARKS)}${number()}` : '';
    const lateNumber = oneIn(12) ? number() : '';
    const final = oneIn(7) ? '' : pick([byte(0x40, 0x7e), byte(0x40, 0x7e), pick([...'mhlHrJKgnpqcsu'])]);
    return `${csi()}${mark}${argumentList()}${wrongMark}${intermediates()}${lateNumber}${final}`;
  };
  /** Styles, one in three around the limits of 32 arguments and 32 parts, with a letter that shows which ones counted. */
  const style = (): string => {
    switch (random(6)) {
      case 0: return `${csi()}${';'.repeat(28 + random(6))}31;42;7mx`;
      case 1: return `${csi()}0${':1'.repeat(29 + random(5))};4:3;31mx`;
      default: return `${csi()}${times(1 + random(3), () => `${pick(STYLES)};`)}${number()}m`;
    }
  };
  const escape = (): string => `${ESC}${intermediates()}${oneIn(10) ? '' : byte(0x30, 0x7e)}`;

  const colors = (): string => pick(['?', '?', '#102030', '#fff', 'rgb:ff/00/00', 'red', '', '#12', '?;?', '#aabbcc;?;?;?']);
  const link = (): string => pick([';http://a.test', 'id=x;http://a.test', 'id=y:z=1;http://b.test/;c', ';', '', 'id=x;', ' ; ', ';é日🎉', 'z:id=;q']);
  const payload = (): string => pick(['title', 'one;two', 'é日🎉', `a${DELETE}b`, `a${pick(STEADY_CONTROLS)}b`, `a${BYTE_ORDER_MARK}b`, '', ' ', '\u00a0', times(17 + random(4), () => `${random(10)};`), 'c;aGk=', ';?', 'c;?', 'c;a;b']);
  const command = (): string => {
    const start = oneIn(4) ? '\x9d' : `${ESC}]`;
    let body: string;
    switch (random(12)) {
      case 0: case 1: body = `${pick(['0', '1', '2', '2', '00', '002', '4294967298', '18446744073709551618', '65538'])};${payload()}`; break;
      case 2: body = `4;${times(1 + random(3), () => `${pick(['1', '0', '255', '256', '007', '', 'x', '99999999999'])};${colors()};`)}${pick(['', '1', '1;?'])}`; break;
      case 3: case 4: body = `8;${link()}`; break;
      case 5: body = `${pick(['10', '11', '12'])};${colors()}`; break;
      case 6: case 7: body = `52;${payload()}`; break;
      case 8: body = `${pick(['104', '110', '111', '112'])}${pick(['', ';', ';1', ';1;2;x', ';256', ';;'])}`; break;
      case 9: body = `${pick(['7', '9', '133', '633', '1337', '999999', '3', '5'])}${pick([';', ''])}${payload()}`; break;
      case 10: body = pick(['', ';', ';title', 'title', '0', '2', '52', '8', '4', '10']); break;
      default: body = pick(['0a;title', 'a0;title', '2 ;title', '-2;title', ' 2;title', 'é2;title', '2é;title', `${DELETE}2;title`, `2${DELETE};title`, '2:title', '2\n;title', '2\x1c3;title']); break;
    }
    return `${start}${body}${stringEnd()}`;
  };
  const deviceString = (): string => {
    const start = oneIn(4) ? '\x90' : `${ESC}P`;
    if (oneIn(3)) return `${start}${oneIn(4) ? pick(MARKS) : ''}${argumentList()}${intermediates()}${oneIn(10) ? pick([...'0:;<?']) : ''}${byte(0x40, 0x7e)}${payload()}${stringEnd()}`;
    const request = pick(['m', 'r', '"p', '"q', ' q', 'x', '', 'mm', 'é', '日', '0m', ' ', '"', 'q']);
    const intruder = oneIn(3) ? pick([DELETE, DELETE, pick(STEADY_CONTROLS), pick(STEADY_CONTROLS), BYTE_ORDER_MARK]) : '';
    const place = random(request.length + 1);
    return `${start}${oneIn(8) ? number() : ''}$q${request.slice(0, place)}${intruder}${request.slice(place)}${stringEnd()}`;
  };
  const silentString = (): string => {
    const start = pick([`${ESC}X`, `${ESC}^`, `${ESC}_`, `${ESC}_`, '\x98', '\x9e', '\x9f', '\x9f']);
    const inside = pick(['text', 'Ga=T;AAAA', 'é日🎉', `a${pick(NOT_ASCII)}b`, `a${pick(STEADY_CONTROLS)}b`, `${pick(STEADY_CONTROLS)}ab`, `${DELETE}ab`, `a${DELETE}b`, '', ' ', ' !Gx', `#${DELETE}G`, `#${pick(STEADY_CONTROLS)}Gx`, '#é', `[31m${byte(0x20, 0x7e)}`]);
    return `${start}${inside}${stringEnd()}`;
  };
  /** Any code from any state of the parser. */
  const anywhere = (open = pick(OPENINGS), code = oneIn(12) ? pick(NOT_ASCII) : byte(0, 0x9f)): string =>
    `${open}${code}${pick(['', 'm', '1m', 'a', '?25l', `${ESC}\\`])}${open.length > 1 && !oneIn(4) ? STRING_END : ''}`;
  /** What the original reads another way when a write ends inside it. */
  const cutSensitive = (): string => {
    const quiet = pick(['\n', DELETE, '\r', '\x00', '\x1c', '\x1f', BYTE_ORDER_MARK]);
    return pick([`${ESC}[${quiet}?${pick(MODES)}${pick(['h', 'l'])}`, `${ESC}[${quiet}31m`, `${ESC}[${quiet}>c`, `${ESC}P$q${pick(['m', 'r'])}${quiet}${ESC}\\`, `${ESC}P$q${quiet}m${ESC}\\`]);
  };

  const wanted = 60 + random(170);
  // One seed in three starts with the next entry of the parser's table, so 9,177 seeds in a row read all of it.
  const entry = seed % 3 === 0 ? seed / 3 : undefined;
  let text = entry === undefined ? '' : anywhere(OPENINGS[entry % OPENINGS.length], String.fromCharCode(Math.floor(entry / OPENINGS.length) % CODES_READ));
  while (text.length < wanted) {
    const choice = random(40);
    if (choice < 11) text += word();
    else if (choice < 14) text += pick(LINE_CONTROLS);
    else if (choice < 20) text += wellFormed();
    else if (choice < 24) text += control();
    else if (choice < 25) text += style();
    else if (choice < 27) text += broken(pick([wellFormed, control, command, deviceString])());
    else if (choice < 28) text += escape();
    else if (choice < 31) text += command();
    else if (choice < 33) text += deviceString();
    else if (choice < 34) text += silentString();
    else if (choice < 35) text += pick([byte(0, 0x1f), byte(0x80, 0x9f), DELETE]);
    else if (choice < 36) text += cutSensitive();
    else text += anywhere();
  }
  return withSmallCounts(text);
}

/** The text cut at 1 to 12 places, one in three of them just behind the start of a code. Never inside a surrogate pair. */
export function piecesOf(text: string, seed: number): string[] {
  const random = randomFrom(seed ^ 0x5bd1e995);
  const starts = [...text.matchAll(/[\x1b\x90-\x9f]/g)].map(({ index }) => index);
  const isInsideLetter = (place: number): boolean => /^[\ud800-\udbff][\udc00-\udfff]$/.test(text.slice(place - 1, place + 1));
  const places = new Set<number>();
  const wanted = 1 + random(12);
  for (let attempt = 0; attempt < wanted; attempt += 1) {
    const place = starts.length > 0 && random(3) === 0 ? starts[random(starts.length)] + 1 + random(4) : 1 + random(Math.max(1, text.length - 1));
    if (place < text.length && !isInsideLetter(place)) places.add(place);
  }
  const cuts = [0, ...[...places].sort((left, right) => left - right), text.length];
  return cuts.slice(1).map((end, index) => text.slice(cuts[index], end));
}

/** The size and history of a terminal, and the text it gets. */
export function hostileCase(seed: number): [size: [number, number], scrollback: number, text: string] {
  const random = randomFrom(seed ^ 0x2545f491);
  return [[2 + random(24), 2 + random(9)], [1, 3, 10, 40][random(4)], hostileText(seed)];
}

/** One stream twice: in one piece, and cut. xterm does not always read the two alike, so each has its own answer. */
export function hostileCases(seed: number): GridCase[] {
  const [size, scrollback, text] = hostileCase(seed);
  return [[text], piecesOf(text, seed)].map((steps): GridCase => [size, scrollback, steps]);
}
