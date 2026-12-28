import { composedMatchesPty, measureComposedCols } from '../../../../src/devtools/main/composed-width';
import { formatTerminalTraceLine, terminalTraceFilePath } from '../../../../src/devtools/main/terminal-trace-persist';
import { DEFECTIVE_JUMP_FRAME, TUI_SETUP } from '../../../../tests/fixtures/claude-code-frames';

const ALT = '\x1b[?1049h';

const rule = (columns: number, times = 1): string => (`${'─'.repeat(columns)}\r\n`).repeat(times);
const spaces = (columns: number, text: string, times = 1): string => (`${' '.repeat(columns)}${text}\r\n`).repeat(times);
const erase = (columns: number | string, times = 1): string => `\x1b[${columns}X\r\n`.repeat(times);

/** 1,100 different widths, more than are compared. */
const manyWidths = Array.from({ length: 1100 }, (_, index) => erase(40 + index * 3)).join('');

export default {
  'measure-composed-cols': {
    call: measureComposedCols,
    inputs: [
      [''],
      ['plain text\r\n'],
      [ALT + (`\x1b[H${rule(120)}${spaces(120, '')}text\x1b[K\r\n`).repeat(3)],
      [TUI_SETUP + DEFECTIVE_JUMP_FRAME],
      [TUI_SETUP + DEFECTIVE_JUMP_FRAME, 210],
      ['='.repeat(500) + ALT + rule(120, 3)],
      [ALT + rule(306, 3) + '\x1b[2J' + rule(120, 4)],
      [ALT + rule(306, 3) + '\x1b[2J' + rule(120, 1)],
      [ALT + rule(306, 3) + '\x1b[2J' + rule(120, 3)],
      [ALT + erase(210, 3)],
      // The count of an erase: with a mark before it, two counts, none, one below the floor, and too big a number.
      [ALT + erase('?210') + erase('210;3') + erase('') + erase(39) + erase('+77') + erase('-90')],
      [ALT + erase('9'.repeat(30))],
      [ALT + erase('9'.repeat(400)) + rule(50)],
      [ALT + '─'.repeat(60) + '\x1b[38;5;1m' + '─'.repeat(60)],
      [ALT + '漢'.repeat(30)],
      [ALT + '😀'.repeat(30)],
      [ALT + '─'.repeat(612), 306],
      [ALT + rule(612, 9), 306],
      [ALT + '─'.repeat(612)],
      [ALT + rule(612) + rule(306)],
      [ALT + rule(600) + rule(120, 2), 306],
      [
        ALT + rule(306, 12) + spaces(612, '', 3) + erase(301, 6) + erase(236, 5) + spaces(264, '', 3) + spaces(297, '', 3),
        306,
      ],
      [ALT + rule(120, 4) + spaces(240, '') + spaces(40, 'indented text', 8) + spaces(80, 'deeper', 5), 120],
      [
        ALT + rule(120, 95) + rule(47, 21) + rule(73, 21) + spaces(40, 'indent', 7) + spaces(80, 'indent', 7)
          + erase(84, 20) + erase(108, 20) + erase(115, 20),
        306,
      ],
      [ALT + rule(39) + 'plain prose text\r\n'],
      [rule(200, 300) + rule(306, 160)],
      [ALT + rule(100, 3) + rule(700)],
      [ALT + manyWidths],
      [ALT + manyWidths, 306],
      [ALT + rule(306, 6), 210],
      [ALT + rule(120, 2), 0],
      // Escapes that end nowhere, titles with both ends, character sets, and one that eats half a pair.
      [ALT + rule(50) + '\x1b['],
      [ALT + rule(50) + '\x1b[210'],
      [ALT + rule(50) + '\x1b'],
      [`${ALT}\x1b]0;${'x'.repeat(60)}\x07${rule(50)}`],
      [`${ALT}\x1b]0;${'x'.repeat(60)}\x1b\\${rule(50)}`],
      [`${ALT}${rule(50)}\x1b]0;${'x'.repeat(60)}`],
      [`${ALT}\x1b(B${rule(50)}\x1b)0\x1b#8\x1b7${rule(50)}`],
      [`${ALT}\x1b😀${rule(50)}`],
      [`${ALT}\x1b${'😀'.repeat(41)}`],
      [`${ALT}${'─'.repeat(30)}\x7f${'─'.repeat(30)}`],
      // A half that is left behind is no U+FFFD.
      [`${ALT}\x1b😀${'\uFFFD'.repeat(39)}`],
      // A switch of the screen drops what came before it, and a clear only when enough comes after it.
      [ALT + rule(306, 3) + ALT + rule(120, 3)],
      [ALT + rule(306, 3) + '\x1b[2J' + rule(200, 3) + '\x1b[2J' + rule(120, 3)],
      [ALT + rule(306, 3) + '\x1b[2J' + rule(120, 2)],
      // Many widths, and one of them often.
      [ALT + erase(5000, 10) + manyWidths],
      // The cut falls between the halves of a pair.
      ['😀'.repeat(24577) + 'x'.repeat(1)],
      ['x' + '😀'.repeat(24577)],
    ],
  },
  'composed-matches-pty': {
    call: composedMatchesPty,
    inputs: [[null, 120], [120, null], [null, null], [120, 120], [122, 120], [118, 120], [123, 120], [117, 120], [120, 306]],
  },
  'terminal-trace-line': {
    call: formatTerminalTraceLine,
    inputs: [
      [{ ts: 1788048000123, source: 'main', process: 'pty-host', sessionId: 's-1', event: 'pty-resize', detail: { toCols: 210, fromCols: 306, ratio: 1.5, note: 'é😀\u2028"\\', gone: null } }],
      [{ ts: 0, source: 'main', process: 'main', sessionId: '', event: 'settle' }],
      [{ ts: 1, source: 'main', process: 'main', sessionId: 's', event: 'settle', detail: {} }],
    ],
  },
  'terminal-trace-path-windows': {
    call: terminalTraceFilePath,
    platform: 'win32',
    inputs: [['C:\\Users\\dev\\AppData\\Roaming\\kangentic'], ['C:/data/']],
  },
  'terminal-trace-path-linux': {
    call: terminalTraceFilePath,
    platform: 'linux',
    inputs: [['/home/dev/.config/kangentic']],
  },
};
