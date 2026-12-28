// xterm's own parser with handlers that write down each call. It shows what the cells do not.
import { DcsHandler } from '../../../../node_modules/@xterm/xterm/src/common/parser/DcsParser';
import { EscapeSequenceParser, VT500_TRANSITION_TABLE } from '../../../../node_modules/@xterm/xterm/src/common/parser/EscapeSequenceParser';
import { OscHandler } from '../../../../node_modules/@xterm/xterm/src/common/parser/OscParser';
import { StringToUtf32, utf32ToString } from '../../../../node_modules/@xterm/xterm/src/common/input/TextDecoder';

/** The last column of the table stands for every character from U+00A0 on. */
const LAST_CODE = 0xa0;
export const STATES = 17;

/** One state's row: for each code the action in the upper byte and the next state in the lower one. */
export function tableRow(state: number): number[] {
  return Array.from({ length: LAST_CODE + 1 }, (_, code) => VT500_TRANSITION_TABLE.table[(state << 8) | code]);
}

function parse(parser: EscapeSequenceParser, pieces: string[]): void {
  const decoder = new StringToUtf32();
  for (const piece of pieces) {
    const codes = new Uint32Array(piece.length);
    parser.parse(codes, decoder.decode(piece, codes));
  }
}

/** The name of a code. No handler has three bytes before its last one, and xterm forgets the first of many. */
function nameOf(identifier: number): string {
  const before = identifier >>> 8;
  const bytes = before > 0xffff ? [] : [before >> 8, before & 0xff].filter((byte) => byte !== 0);
  return `${before > 0xffff ? 'too many ' : ''}${String.fromCharCode(...bytes, identifier & 0xff)}`;
}

/** From this number on the port stops counting. No handler has it. */
const LARGEST = 0xffffffff;

/** Everything the parser hands over for these writes. A print says whether a letter to repeat came before it. */
export function calls(pieces: string[]): string[] {
  const log: string[] = [];
  const parser = new EscapeSequenceParser();
  parser.setPrintHandler((codes, start, end) => {
    log.push(`print ${parser.precedingJoinState !== 0} ${utf32ToString(codes, start, end)}`);
    parser.precedingJoinState = 1;
  });
  parser.setExecuteHandlerFallback((code) => log.push(`control ${code}`));
  parser.setCsiHandlerFallback((identifier, parameters) => log.push(`csi ${nameOf(identifier)} ${JSON.stringify(parameters.toArray())}`));
  parser.setEscHandlerFallback((identifier) => log.push(`esc ${nameOf(identifier)}`));
  let data = '';
  parser.setOscHandlerFallback((identifier, action, part) => {
    if (action === 'START') data = '';
    else if (action === 'PUT') data += part;
    else if (part && identifier >= 0 && identifier < LARGEST) log.push(`osc ${identifier} ${data}`);
  });
  parser.registerDcsHandler({ intermediates: '$', final: 'q' }, new DcsHandler((text) => { log.push(`status ${text}`); return true; }));
  parse(parser, pieces);
  return log;
}

/** The lengths of the texts that reach a handler, for one of `count` times `unit` and a short one after it. */
export function lengths(unit: string, count: number): number[] {
  const found: number[] = [];
  const parser = new EscapeSequenceParser();
  const keep = (text: string): boolean => { found.push(text.length); return true; };
  parser.registerOscHandler(52, new OscHandler(keep));
  parser.registerDcsHandler({ intermediates: '$', final: 'q' }, new DcsHandler(keep));
  const start = unit.repeat(count >> 1);
  const end = unit.repeat(count - (count >> 1));
  parse(parser, ['\x1b]52;', start, end, '\x07\x1b]52;ab\x07', '\x1bP$q', start, end, '\x1b\\\x1bP$qabc\x1b\\']);
  return found;
}

const CSI = '\x1b[';
const MANY = Array.from({ length: 40 }, (_, index) => index + 1);
/** A few codes each, whole or cut at the places where xterm's fast ways differ from its table. */
export const PARSED: string[][] = [
  ['plain text\r\nand more\x7fafter\x9cone\u00a0two\u009fx'],
  [`${CSI}m${CSI}1;2;3m${CSI};;m${CSI}4:3m${CSI}4:m${CSI}38:2::1:2:3m${CSI}:5m${CSI}0010m`],
  [`${CSI}65535;65536;2147483647;2147483648;99999999999999999999m${CSI}4:65536:2147483648:99999999999m`],
  [`${CSI}${MANY.join(';')}m`, `${CSI}${MANY.join(':')}m`, `${CSI}${MANY.join(';')}:7:8m`, `${CSI}1${':'.repeat(33)}9;8:9m`],
  [`${CSI}?25h${CSI}>c${CSI}=1c${CSI}<1c${CSI}?1$p${CSI}!p${CSI} q${CSI}"q${CSI}?$$p${CSI}      p`],
  [`${CSI}1?2h${CSI}??1h${CSI}1 2h${CSI}?1<h`, 'after'],
  [`${CSI}\x07?25l`, 'one'], [`${CSI}`, '\x07?25l', 'one'], ['\x1b', '[\x07?25l', 'one'],
  [`${CSI}1\x072\r3m${CSI}1\x7f2m${CSI}?\x7f1h${CSI}1 \x07q${CSI}1<\x07\x7f2h`],
  [`${CSI}1\u00e9m`, `${CSI}\u65e5m`, `\x1b\u65e5x`, `\x1b(\u65e5B`, `${CSI}1<\u65e5hx`],
  [`${CSI}3\x18a${CSI}3\x1ab${CSI}3\x1b[4mc\x1b\x1b[5m`],
  ['\x1b(B\x1b)0\x1b#8\x1b%G\x1b(((B\x1bc\x1b7\x1b\\\x1bZ\x1b \x07F\x1b\x07D\x1b\x7fE'],
  ['\x9b1m\x9d0;a\x9c\x90$qm\x9c\x84\x85\x88\x80\x99a\x98text\x9cb\x9etext\x9cc\x9fGtext\x9cd'],
  ['\x9b1', '\x84', 'x\x9b1\x9b2my'],
  ['\x1b]0;one\x07\x1b]2;two;three\x1b\\\x1b]104\x07\x1b];x\x07\x1b]\x07\x1b]4x;y\x07\x1b]007;z\x07\x1b]99999999999999999999;z\x07\x1b]4;\x07'],
  [`\x1b]4;${MANY.join(';')}\x07`],
  ['\x1b]0;a\r\n\x19b\x7fc\u65e5\u00a0\x07', '\x1b]0;one\x18two', '\x1b]0;one\x1atwo', '\x1b]0;one\x84two', '\x1b]0;one\x1b[1mtwo', '\x1b]0;one\x9d2;two\x07', '\x1b]0;one\x1b', '\\two'],
  ['\x1b]', '1', '0', ';', 'a', 'b', '\x1b', ']2', '\x07'],
  ['\x1bP$q"p\x1b\\\x1bP$qa\r\n\x7fb\u65e5\x07c\x9c\x1bP$qone\x18\x1bP$qtwo\x9b1m\x1bP1;2$q"q\x1b\\\x1bP?$qm\x1b\\\x1bP$$qm\x1b\\\x1bP+qm\x1b\\'],
  ['\x1bP$q\x7fm\x1b\\', '\x1bP$q', '\x7fm\x7f', '\x7f\x1b\\', '\x1bP$qa', '\x7f', 'b\x9c'],
  ['\x1bP1<2q text\x1b\\a\x1bP1 2q text\x9cb\x1bP\u65e5c\x1bP1\u65e5d\x1bP\x07\x7f$\x07\x7fqm\x9c'],
  ['\x1bXone\u65e5two\x1b\\', '\x1b^one\x07\x7ftwo\x18three', '\x1b_Gone\u65e5\r\x07\x7ftwo\x1b\\three', '\x1b_\u65e5x', '\x1b_  \u65e5y', '\x1b_  Gz\x1az'],
  ['a\x1b[', 'b', '\x1b[?', '1h', '\x1b[1', ';2', ':3m', '\x1b[4 ', 'q'],
  ['\ufeffa\x1b\ufeff[1\ufeffmb', '\ufeff', '\x1b]0;x\ufeffy\x07'],
  ['ab\x08c\x18d\x1ae\x7ff\x19g\x1ch\x00i'],
];
/** The longest text xterm takes, one letter more, and the same in letters of three bytes and of two units. */
export const LONG: [string, number][] = [['x', 10_000_000], ['x', 10_000_001], ['\u65e5', 10_000_000], ['\u{1f389}', 5_000_000], ['\u{1f389}', 5_000_001]];
