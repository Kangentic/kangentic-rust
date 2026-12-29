// What the grid is tested with: random programs from a seed, and one case per habit of xterm.
import type { Step } from './drive';

export type GridCase = [size: [number, number], scrollback: number, steps: Step[]];

/** The same numbers for the same seed (mulberry32). */
export function randomFrom(seed: number): (limit: number) => number {
  let state = seed >>> 0;
  return (limit) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) % limit;
  };
}

const ESC = '\x1b';
const CSI = `${ESC}[`;
const OSC = `${ESC}]`;
const WORDS = ['a', 'bc', 'word ', 'longer text ', '日本', '語', '한글', '✅', '🎉', 'e\u0301', '\u0301', '👩\u200d💻', '❤\ufe0f', '│', '─', '\u00ad', '\u200b', '~`q'];
const COLORS = ['31', '1;32', '0', '', '7', '4', '4:3', '21', '58;5;9', '58;2;1;2;3', '58:2::4:5:6', '59', '38;5;200', '48;2;10;20;30', '38:2::7:8:9', '41', '92', '103', '9;53', '2;3', '22', '24', '27;29', '39;49', '55', '5;8', '25;28', '38;5', '48;2;1', '4:0'];
const PRIVATE = [1, 3, 6, 7, 9, 12, 25, 45, 47, 66, 1000, 1002, 1003, 1004, 1006, 1016, 1047, 1048, 1049, 2004, 2026];
const LINKS = ['http://a.test', 'id=x;http://a.test', 'id=y:z=1;http://b.test/;c'];
const ESCAPES = ['7', '8', 'D', 'E', 'H', 'M', '=', '>', '(0', '(B', ')0', '#8', 'n', 'o', '~', '}', '|'];
const CONTROLS = ['\r\n', '\r\n', '\n', '\r', '\b', '\t', '\x0b', '\x0c', '\x0e', '\x0f', '\x07', '\x7f', '\x84', '\x85', '\x88'];

/** One seeded program. `kind` leans it to one of the places where two terminals drift apart. */
export function randomCase(seed: number, kind: 'any' | 'resize' | 'edit' | 'screens', length: number): GridCase {
  const random = randomFrom(seed);
  const pick = <Item>(items: Item[]): Item => items[random(items.length)];
  const size = (): [number, number] => [2 + random(24), 2 + random(9)];
  const start = size();
  // Never 0 for good: the app only passes through 0, to drop the history.
  const scrollback = pick([1, 3, 10, 40]);
  const number = (): string => pick(['', '0', '1', '1', '2', '3', '5', '9', '40']);
  const sequence = (): string => {
    switch (random(16)) {
      case 0: case 1: return `${CSI}${pick(COLORS)}m`;
      case 2: return `${CSI}${number()};${number()}H`;
      case 3: return `${CSI}${number()}${pick(['A', 'B', 'C', 'D', 'E', 'F', 'G', '`', 'a', 'd', 'e'])}`;
      case 4: return `${CSI}${pick(['', '0', '1', '2', '3'])}J`;
      case 5: return `${CSI}${pick(['', '0', '1', '2'])}K`;
      case 6: return `${CSI}${number()}${pick(['@', 'P', 'X', 'L', 'M', 'S', 'T'])}`;
      case 7: return `${CSI}${number()}${pick(['b', 'I', 'Z', "'}", "'~", ' @', ' A'])}`;
      case 8: return `${CSI}${number()};${number()}r`;
      case 9: return `${CSI}?${pick(PRIVATE)}${pick(['h', 'h', 'l'])}`;
      case 10: return `${CSI}${pick(['4h', '4l', '20h', '20l', 's', 'u', '!p', '0g', '3g', '1"q', '0"q', '?0J', '?2J', '?0K', '?2K', '5 q', '2 q', '0 q'])}`;
      case 11: return `${OSC}8;${pick(LINKS)}\x07`;
      case 12: return `${OSC}8;;${ESC}\\`;
      case 13: return `${ESC}${pick(ESCAPES)}`;
      case 14: return random(12) === 0 ? `${ESC}c` : `${CSI}${pick(['6n', '5n', '?6n', 'c', '>c', '?25$p', '?7$p', '4$p', '?1049$p'])}`;
      default: return `${OSC}${pick(['0;title', '2;other', '4;1;?', '10;?'])}${ESC}\\`;
    }
  };
  const text = (): string => (random(4) === 0 ? pick(WORDS).repeat(1 + random(12)) : pick(WORDS));
  const editing = (): string => `${CSI}${number()}${pick(['@', 'P', 'X', 'L', 'M', 'S', 'T', 'b', 'A', 'D', 'C', 'B'])}`;
  const screens = (): string => pick([`${CSI}?1049h`, `${CSI}?1049l`, `${CSI}?47h`, `${CSI}?47l`, `${CSI}?1047h`, `${CSI}?1047l`, `${CSI}?1048h`, `${CSI}?1048l`, `${ESC}7`, `${ESC}8`, `${CSI}s`, `${CSI}u`]);
  const steps: Step[] = [];
  let written = '';
  const flush = (): void => {
    if (written) steps.push(written);
    written = '';
  };
  for (let index = 0; index < length; index += 1) {
    const choice = random(20);
    if (kind === 'resize' && choice < 4) { flush(); steps.push({ size: size() }); }
    else if (kind === 'edit' && choice < 6) written += editing();
    else if (kind === 'screens' && choice < 5) written += screens();
    else if (choice < 11) written += text();
    else if (choice < 15) written += pick(CONTROLS);
    else if (choice < 19) written += kind === 'resize' && random(3) !== 0 ? text() : sequence();
    else if (random(4) === 0) { flush(); steps.push({ size: size() }); }
    else if (random(3) === 0) { flush(); steps.push({ scroll: random(9) - 5 }); }
    else if (random(5) === 0) { flush(); steps.push({ history: 0 }, { history: scrollback }); }
    else flush();
  }
  flush();
  return [start, scrollback, steps];
}

/** What two terminals are known to do differently, one case each. */
export const HABITS: Record<string, GridCase> = {
  'a full row waits to wrap': [[5, 3], 10, ['abcde', `${CSI}K`]],
  'delete after a full row': [[5, 3], 10, ['abcde', `${CSI}2P`, 'x']],
  'erase after a full row': [[5, 3], 10, ['abcde', `${CSI}2X`, 'x']],
  'insert after a full row': [[5, 3], 10, ['abcde', `${CSI}2@`, 'x']],
  'tab after a full row': [[20, 3], 10, ['a'.repeat(20), '\tx']],
  'clear below after a full row': [[5, 3], 10, ['12345\r\n67890\r\nabcde', `${CSI}1;5H`, 'z', `${CSI}J`]],
  'clear all keeps history': [[5, 3], 10, ['1\r\n2\r\n3\r\n4\r\n5', `${CSI}2J`]],
  'clear history': [[5, 3], 10, ['1\r\n2\r\n3\r\n4\r\n5', `${CSI}3J`, 'x']],
  'history dropped by the page': [[5, 3], 10, ['1\r\n2\r\n3\r\n4\r\n5', { scroll: -1 }, { history: 0 }, { history: 10 }, '\r\n6\r\n7']],
  'less history': [[5, 3], 10, ['1\r\n2\r\n3\r\n4\r\n5\r\n6', { history: 1 }, '\r\n7']],
  'clear above unmarks a wrapped line': [[5, 3], 10, ['1\r\n2\r\n3\r\nabcdefgh', `${CSI}1J`]],
  'delete lines at the top': [[5, 4], 10, ['1\r\n2\r\n3\r\n4', `${CSI}H${CSI}2M`]],
  'scroll up inside margins': [[5, 4], 10, ['1\r\n2\r\n3\r\n4', `${CSI}2;3r${CSI}S`]],
  'line feed at the margin keeps history': [[5, 4], 10, [`${CSI}1;3r`, '1\r\n2\r\n3\r\n4\r\n5']],
  'reverse index at the margin': [[5, 4], 10, ['1\r\n2\r\n3\r\n4', `${CSI}2;3r${CSI}2H${ESC}M`, 'x']],
  'origin mode': [[8, 6], 10, [`${CSI}2;5r${CSI}?6h`, 'a', `${CSI}2;2H`, 'b', `${CSI}A`, 'c', `${CSI}6n`]],
  'repeat a letter': [[8, 3], 10, ['ab', `${CSI}4b`, '日', `${CSI}2b`]],
  'repeat a joined letter': [[8, 3], 10, ['e\u0301', `${CSI}3b`]],
  'repeat after a move does nothing': [[8, 3], 10, ['ab', `${CSI}H`, `${CSI}4b`]],
  'repeat over the row end': [[4, 3], 10, ['a', `${CSI}9b`]],
  'saved cursor and a resize': [[10, 5], 10, ['1\r\n2\r\nabcdefgh', `${ESC}7`, { size: [5, 3] }, `${ESC}8`, 'x']],
  'saved cursor keeps the color': [[10, 5], 10, [`${CSI}31m${ESC}7${CSI}0;1m${CSI}4;4H${ESC}8`, 'x']],
  'saved cursor on each screen': [[10, 5], 10, [`${CSI}2;2H${ESC}7${CSI}?1049h${CSI}4;4H${ESC}7${CSI}?1049l${ESC}8`, 'x']],
  'second screen starts at the same place': [[10, 4], 10, ['ab\r\ncd', `${CSI}?47h`, 'x', `${CSI}?47l`, 'y']],
  'second screen has no history': [[6, 3], 10, [`${CSI}?1049h`, '1\r\n2\r\n3\r\n4\r\n5']],
  'second screen is resized with the first': [[8, 4], 10, ['abcdefghij\r\nk', `${CSI}?1049h`, 'second one', { size: [5, 3] }]],
  'second screen left after a resize': [[8, 4], 10, ['abcdefghij\r\nk', `${CSI}?1049h`, 'second one', { size: [5, 3] }, `${CSI}?1049l`, 'x']],
  'narrower': [[10, 4], 20, ['abcdefghij klm\r\nshort\r\n', { size: [4, 4] }]],
  'narrower and back': [[10, 4], 20, ['abcdefghij klm\r\nshort\r\n', { size: [4, 4] }, { size: [10, 4] }]],
  'narrower with wide letters': [[10, 4], 20, ['日本語日本語日\r\nx', { size: [5, 4] }]],
  'wider joins a wrapped line': [[5, 5], 20, ['abcdefghijklm\r\nx', { size: [8, 5] }]],
  'wider with wide letters': [[5, 5], 20, ['日本語日本語日\r\nx', { size: [9, 5] }]],
  'fewer rows': [[6, 6], 20, ['1\r\n2\r\n3\r\n4\r\n5', { size: [6, 3] }]],
  'fewer rows with room below': [[6, 6], 20, ['1\r\n2', { size: [6, 3] }]],
  'more rows bring history back': [[6, 3], 20, ['1\r\n2\r\n3\r\n4\r\n5', { size: [6, 5] }]],
  'narrower past the history limit': [[12, 3], 3, ['abcdefghijkl\r\nmnopqrstuvwx\r\nyz', { size: [3, 3] }]],
  'scrolled up while output comes': [[6, 3], 20, ['1\r\n2\r\n3\r\n4\r\n5\r\n', { scroll: -2 }, '6\r\n7\r\n']],
  'scrolled up at the history limit': [[6, 3], 3, ['1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n', { scroll: -2 }, '7\r\n8\r\n9\r\n']],
  'wide letter at the last column': [[5, 3], 10, ['abcd日x']],
  'wide letter with no wrapping': [[5, 3], 10, [`${CSI}?7l`, 'abcd日x']],
  'overwrite half of a wide letter': [[6, 3], 10, ['日本', `${CSI}2G`, 'x', `${CSI}3G`, 'y']],
  'insert mode with wide letters': [[7, 3], 10, ['ab日本', `${CSI}G${CSI}4h`, 'x', '語']],
  'joined emoji': [[9, 3], 10, ['👩\u200d💻x❤\ufe0fy🇳🇱']],
  'mark on an empty cell': [[5, 3], 10, [`${CSI}3G`, '\u0301x']],
  'line drawing letters': [[12, 3], 10, [`${ESC}(0lqwqk${ESC}(Bx`]],
  'erase with a color': [[6, 3], 10, [`${CSI}44m${CSI}2J${CSI}2;2H${CSI}K`, 'a\r\nb\r\nc\r\nd']],
  'keep protected cells': [[8, 3], 10, [`a${CSI}1"qkeep${CSI}0"qb`, `${CSI}?2J`, `${CSI}2;1H`, `${CSI}1J`]],
  'full reset': [[8, 3], 10, [`${CSI}31m${CSI}?1049h${CSI}2;3r`, 'abc', `${ESC}c`, 'x']],
  'soft reset': [[8, 3], 10, [`${CSI}31m${CSI}?6h${CSI}2;3r${CSI}4h`, 'abc', `${CSI}!p`, 'x']],
  'fill with E': [[4, 3], 10, [`ab${ESC}#8`]],
  'back over a wrapped line': [[5, 3], 10, [`${CSI}?45h`, 'abcdefg', '\b\b\b\bx']],
  'a code split over writes': [[8, 3], 10, ['a\x1b', '[3', '1mb', `${OSC}0;ti`, 'tle\x07c']],
  'a code cancelled part way': [[8, 3], 10, [`${CSI}3\x18a${CSI}3\x1ab`]],
  'queries': [[8, 3], 10, [`ab${CSI}c${CSI}>c${CSI}5n${CSI}6n${CSI}?6n${CSI}?1$p${CSI}?7$p${CSI}4$p${CSI}20$p${CSI}?9999$p`]],
  'status strings': [[8, 3], 10, [`${ESC}P$qm${ESC}\\${ESC}P$qr${ESC}\\${ESC}P$q q${ESC}\\${ESC}P$q"p${ESC}\\${ESC}P$q"q${ESC}\\${ESC}P$qx${ESC}\\`]],
  'silenced queries': [[8, 3], 10, [`${CSI}>q${CSI}>0q${CSI}?996n${CSI}?u${CSI}18t`]],
  'titles and bells': [[8, 3], 10, [`${OSC}0;one\x07${OSC}2;two ; more${ESC}\\\x07`]],
  'copies': [[8, 3], 10, [`${OSC}52;c;aGk=\x07${OSC}52;;?${ESC}\\${OSC}52;\x07${OSC}52\x07a${OSC}52;c;a;b`, `;c\x07`]],
  'links': [[12, 3], 10, [`${OSC}8;;http://a.test\x07ab${OSC}8;;\x07c${OSC}8;id=1;http://a.test\x07d\r\n${OSC}8;id=1;http://a.test\x07e`]],
  'narrower over a full ring': [[15, 10], 3, ['rd word e│longer text e\x0b日本💻語', { size: [2, 3] }]],
  'narrower over a full ring that started over': [[2, 8], 3, ['語語語', { size: [20, 8] }, '👩💻👩👩💻👩💻\x0b글日本日本日本日本日本日本', { size: [2, 8] }]],
  'narrower with lines taken off the end': [[25, 8], 40, [`${ESC}#8`, { size: [7, 6] }]],
  'history dropped sets the tabs again': [[14, 6], 40, [`${CSI}3g`, { history: 0 }, '\t']],
  'history dropped on the second screen': [[4, 5], 10, [`${CSI}?1049h${CSI}2;4r`, 'abc', { history: 0 }, { history: 10 }, 'defg']],
  'second screen opened after fewer rows': [[18, 8], 1, ['\n', { size: [10, 2] }, `${CSI}?1049h1\r\n2\r\n3\r\n4\r\n5`, { size: [20, 5] }, 'x']],
  'second screen with rows past its lines': [[25, 2], 1, [{ size: [14, 9] }, { size: [19, 4] }, `${CSI}9B${CSI}?1047h${ESC}D${CSI}9Ac`, { size: [8, 9] }, `${CSI}J`]],
  'a wrap onto a row that is not there': [[2, 8], 3, [{ size: [3, 4] }, `✅x${CSI}?1047hword word wwo\f\x0b${CSI}?1049h${ESC}#8`, { size: [11, 7] }, `${CSI}u本`, { size: [2, 10] }, '🎉']],
  'one column wide letters': [[2, 3], 10, ['日a日', { size: [3, 3] }]],
  'byte order marks': [[8, 3], 10, ['\ufeffab\ufeffc', `${CSI}\ufeff31mx`, 'e\ufeff\u0301']],
  'a string cut off by an 8 bit code': [[12, 3], 10, [`${OSC}0;one\x9b31mx`, `${OSC}0;two\x84y`, `${OSC}0;three\x9cz`, `${ESC}P$qm\x9b1mq`, `${ESC}P$qm\x9cr`, `${OSC}0;four\x99s`]],
  'an 8 bit code and the letter to repeat': [[12, 5], 10, ['a\x9b3b', '\r\nb\x9c', `${CSI}2b`, `\r\nc\x99${CSI}2b`, `\r\nd${ESC}\\${CSI}2b`]],
  'other letter sets': [[14, 15], 10, [[...'A4C5RQKYE6ZH7='].map((set) => `${ESC}(${set}#@[\\]^_\`{|}~`).join('\r\n')]],
  'letter sets on each level': [[14, 4], 10, [`${ESC}*0${ESC}nq${ESC}+A${ESC}o#${ESC}-A\x0e#\x0f${ESC}.A${ESC}n#`, `${ESC}%@#${ESC}%G#`, `${ESC}(0q${CSI}?2hq`]],
  'rare styles': [[12, 3], 10, [`${CSI}1;2ma${CSI}221mb${CSI}1;2mc${CSI}222md${CSI}0m`, `${CSI}38:5:200me${CSI}48:5:17mf${CSI}4;58:5:9mg`]],
  'rare codes': [[12, 5], 10, [`${CSI}2;3fx`, `\r\n1\r\n2\r\n3${CSI}2^y`, `${CSI}2"qa${CSI}1"qb${CSI}2"qc${CSI}?2J`]],
  'colors asked for and put back': [[12, 3], 10, [`${OSC}4;1;#102030;2;rgb:ff/00/00\x07${OSC}10;#aabbcc;#ddeeff;red\x07`, `${OSC}4;1;?;300;?\x07${OSC}10;?;?;?\x07`, `${OSC}104;1\x07${OSC}104;x;2\x07`, `${OSC}104\x07${OSC}110\x07${OSC}111\x07${OSC}112\x07`]],
  'rare modes': [[12, 3], 10, [`${CSI}?1006h${CSI}?1005h${CSI}?1015h${CSI}?1005$p${CSI}?1006$p${CSI}?1015$p`, `${CSI}?67h${CSI}?67$p${CSI}?67l`]],
  'numbers past 16 bits': [[12, 3], 10, [`${CSI}70000$p${CSI}?2147483648$p${CSI}65561;65561Hx${CSI}?65561l`]],
  'a cursor sent as far as a number goes': [[12, 6], 10, [`${CSI}2;5r${CSI}?6h${CSI}3;3Ha`, `${CSI}2147483647Bb`, `${CSI}2147483647Cc`, `${CSI}2147483647;2147483647Hd`, `${CSI}3;3H${CSI}2147483647ee${CSI}2147483647Ff${CSI}2147483647dg`]],
  'numbers and parts are counted apart': [[12, 3], 10, [`${CSI}${';'.repeat(29)}4:3;38:2::1:2:3mx`, `${CSI}0m${CSI}${':'.repeat(32)};4:3my`, `${CSI}0m${CSI}${';'.repeat(40)}1mz`]],
  'a part with no digits': [[12, 3], 10, [`${CSI}4:mx${CSI}0;38:5:my${CSI}38:2:::2:mz`]],
  'a title of many parts': [[12, 3], 10, [`${OSC}0;${'a;'.repeat(20)}b\x07${OSC}00002;c\x07${OSC}4294967298;d\x07${OSC}2x;e\x07`]],
  'control characters in a title': [[12, 3], 10, [`${OSC}0;a\r\n\tb\x7fc\x19\x1cd\x07x`]],
  'a letter outside ASCII in an open code': [[12, 3], 10, [`${CSI}1日m`, `\r\n${ESC}語x`, `\r\n${ESC}(éB${CSI}?2é5l`]],
  'a letter outside ASCII after a code went wrong': [[12, 3], 10, [`${CSI}1<日31mx`]],
  'a letter outside ASCII in a string nobody reads': [[12, 3], 10, [`${ESC}Xa日b${ESC}\\`, `\r\n${ESC}^é1\x9c2`, `\r\n${ESC}_日c${ESC}_Gé${ESC}\\d`]],
  'a letter outside ASCII before a request': [[12, 3], 10, [`${ESC}P1日a`, `${ESC}P日b`, `${ESC}P$日c`]],
  'a control character before a private mark': [[12, 3], 10, [`${CSI}\x07?25lx`]],
  'a control character before a private mark, cut': [[12, 3], 10, [`${CSI}`, `\x07?25lx`]],
  'DEL in a request': [[12, 3], 10, [`${ESC}P$qm\x7f${ESC}\\`]],
  'DEL in a request, cut': [[12, 3], 10, [`${ESC}P$qm`, `\x7f${ESC}\\`]],
  'a request with more than its letter': [[12, 3], 10, [`${ESC}P$q日${ESC}\\${ESC}P1;2$qm${ESC}\\${ESC}P?$qm${ESC}\\${ESC}P$$qm${ESC}\\${ESC}P$qm\x18${ESC}P$q\nm\x9c`]],
  'too many bytes before the last': [[12, 3], 10, [`${CSI}   @${CSI}???25l${CSI}?$$p${ESC}((0q${ESC}##8`]],
  'a private mark in the wrong place': [[12, 3], 10, [`${CSI}2?5l${CSI}?2?5lx${CSI}<?25ly`]],
  'a new code inside an open one': [[12, 3], 10, [`${CSI}31${CSI}4mx${ESC}(${ESC}[1my${OSC}0;a\x9d2;b\x07`]],
  'repeat after a string nobody reads': [[12, 3], 10, [`a${ESC}_Gx${CSI}2b\r\nb${ESC}_Gx\x9c${CSI}2b\r\nc${ESC}Xx${CSI}2b`]],
  'repeat until every line is full': [[7, 3], 2, [`ab${CSI}199b`, `\r\n日${CSI}198b`, `${CSI}?7l\r\nxe\u0301${CSI}197b`, `${CSI}?7h${CSI}1;2r${CSI}H12${CSI}196b`]],
  'repeat far past the last line': [[7, 3], 2, [`ab${CSI}70000b`, `\r\n日${CSI}70001b`, `${CSI}4h\r\nx${CSI}70002b`]],
  'repeat in several parts': [[80, 24], 200, [`a${CSI}5000b`, `\r\n日${CSI}5000b`]],
  'repeat with no wrapping': [[6, 3], 10, [`${CSI}?7la${CSI}70000b\r\n日${CSI}70000b`, `\r\nx日${CSI}4h${CSI}70001b`]],
  'repeat a wide letter with a mark and no wrapping': [[6, 3], 10, [`${CSI}?7lab日\u0301${CSI}200b`]],
  'repeat a mark on its own': [[5, 2], 1, [`${CSI}?7l${CSI}3G\u0301c日${CSI}200b`]],
  'repeat after a resize': [[10, 3], 10, [`${CSI}?1049habcdef日`, { size: [6, 3] }, `${CSI}100b`]],
  'repeat inside margins on the second screen': [[7, 4], 2, [`${CSI}?1049h${CSI}2;3r${CSI}2Hab${CSI}70000b`, `${CSI}4Hc${CSI}70001b`]],
  'colors and styles past their range': [[8, 3], 10, [`${CSI}38;2;300;256;1;48:2::511:0:0mx${CSI}0;4:6my${CSI}0;3ma${CSI}23mb`]],
  'each mode set, asked for and put back': [[12, 3], 10, [1, 6, 7, 8, 9, 12, 25, 45, 47, 66, 67, 1000, 1002, 1003, 1004, 1005, 1006, 1015, 1016, 1047, 1048, 1049, 2004, 2026].map((mode) => `${CSI}?${mode}$p${CSI}?${mode}h${CSI}?${mode}$p${CSI}?${mode}l${CSI}?${mode}$p`)],
  'modes with no private mark asked for': [[12, 3], 10, [`${CSI}2$p${CSI}12$p${CSI}4$p${CSI}20$p`, `${CSI}4h${CSI}20h${CSI}4$p${CSI}20$p`, 'a\nb']],
  'an underline from the settings': [[12, 3], 10, [{ cursor: ['underline', true] }, `${ESC}P$q q${ESC}\\${CSI}?12$p`, `${CSI}2 q${ESC}P$q q${ESC}\\`]],
  'a bar from the settings': [[12, 3], 10, [{ cursor: ['bar', false] }, `${ESC}P$q q${ESC}\\${CSI}?12$p`, { cursor: ['block', true] }, `${ESC}P$q q${ESC}\\`]],
  'a cell put in before wide letters that fill the row': [[6, 3], 10, ['日本語', `${CSI}H${CSI}@`]],
  'back onto a row that a wide letter left short': [[5, 3], 10, [`${CSI}?45h`, 'abcd日', '\b\b\bx']],
  'line feeds on the last row, below the margins': [[5, 4], 10, [`${CSI}1;2r${CSI}4Ha\r\nb\nc`]],
  'columns put in and taken out above and below the margins': [[8, 5], 10, ['12345\r\n23456\r\n34567\r\n45678', `${CSI}2;3r${CSI}2'}${CSI}2'~${CSI}2 @${CSI}2 A`, `${CSI}5H${CSI}2'}${CSI}2'~${CSI}2 @${CSI}2 A`, 'x']],
  'fewer rows after lines were taken off the end': [[25, 8], 40, [`${ESC}#8`, { size: [7, 6] }, { size: [7, 3] }]],
  'narrower by turns with the cursor high up': [[24, 8], 5, ['a'.repeat(100), `${CSI}2H`, { size: [9, 5] }, { size: [5, 3] }, { size: [30, 7] }, 'x']],
  'the same history again': [[5, 3], 10, ['1\r\n2\r\n3\r\n4', { scroll: -1 }, { history: 10 }, 'x']],
  'a letter on a row that is not there': [[2, 8], 3, [{ size: [3, 4] }, `✅x${CSI}?1047hword word wwo\f\x0b${CSI}?1049h${ESC}#8`, { size: [11, 7] }, `${CSI}u本`, { size: [2, 10] }, 'x', `${CSI}3b`, 'y日']],
  'a row that is not there is cleared': [[2, 8], 3, [{ size: [3, 4] }, `✅x${CSI}?1047hword word wwo\f\x0b${CSI}?1049h${ESC}#8`, { size: [11, 7] }, `${CSI}u本`, { size: [2, 10] }, 'x', `${CSI}3b`, `${CSI}K${CSI}1K${CSI}2X${CSI}P${CSI}@`]],
  'a screen with rows that are not there is filled with E': [[2, 8], 3, [{ size: [3, 4] }, `✅x${CSI}?1047hword word wwo\f\x0b${CSI}?1049h${ESC}#8`, { size: [11, 7] }, `${CSI}u本`, { size: [2, 10] }, `${ESC}#8`]],
  'letters repeated on a row that is not there': [[2, 8], 3, [{ size: [3, 4] }, `✅x${CSI}?1047hword word wwo\f\x0b${CSI}?1049h${ESC}#8`, { size: [11, 7] }, `${CSI}u本`, { size: [2, 10] }, 'x', `${CSI}3b`]],
  'more links than are looked through at once': [[20, 4], 3, [`${OSC}8;;x:kept\x07k${OSC}8;;\x07\r\n`, ...Array.from({ length: 14 }, (_, part) => Array.from({ length: 40 }, (__, index) => `${OSC}8;;x:${part * 40 + index}\x07a`).join(''))]],
  'link ids used again after many links': [[20, 4], 3, Array.from({ length: 8 }, (_, part) => Array.from({ length: 40 }, (__, index) => `${OSC}8;id=${index % 7};x:${part * 40 + index}\x07a`).join(''))],
  'wide letters on the only row there is': [[2, 1], 0, ['日本語日本語日本語', 'ab']],
  'letters put in on a row that ends in half a wide letter': [[2, 1], 0, [`${CSI}4h`, { size: [5, 1] }, `${CSI}?1049h日\b\b\b`, { size: [2, 1] }, 'aaaaaaaaaaaaaaaa']],
  'fewer rows after the second screen lost some': [[2, 3], 0, [{ size: [2, 2] }, `${CSI}?1049h\n\n\n\n${CSI}H`, { size: [2, 3] }, { size: [2, 1] }, 'x']],
  'more rows after wide letters went over the end': [[9, 6], 0, [`\r\n日本語日本語日本語${CSI}r`, { size: [2, 2] }, { size: [2, 3] }, 'x', `${CSI}H日`]],
  'narrower after the lines of a wrapped word were dropped': [[4, 3], 1, [`日本語日本語日本語${CSI}2;3r${CSI}@${CSI}5S${CSI}?47h`, `${CSI}?47l${CSI}2;3H`, { size: [3, 2] }, { history: 2 }, `${CSI}?1049l`, `${CSI}P\r\nab\r\nab\r\nab`, { size: [4, 2] }, { size: [2, 2] }, 'x']],
  'a color of a kind there is none of': [[8, 3], 10, [`${CSI}31;44ma${CSI}38;7;1mb${CSI}48;3;4mc${CSI}38:9:1md${CSI}4;58;5;9me${CSI}58;1;2mf`]],
  'back at the start of a row that begins a line': [[5, 3], 10, [`${CSI}?45h`, 'ab\r\nc\r\b\bx', `${CSI}H\by`]],
};
