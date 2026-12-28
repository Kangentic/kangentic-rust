import * as backpressure from '../../../../../../src/main/pty/buffer/backpressure-controller';
import * as outputPeek from '../../../../../../src/main/pty/buffer/output-peek';
import {
  DESIGNATION_ESCAPE,
  findSpawnHandoffClear,
  hasPrintableOutput,
  spawnClearShapeOf,
  stripAnsiSequences,
} from '../../../../../../src/main/pty/buffer/spawn-handoff';
import { buildTerminalModeReset } from '../../../../../../src/main/pty/buffer/terminal-mode-reset';
import cmdFailures from '../../../../../../tests/fixtures/conpty-cmd-failures.json';
import windows10 from '../../../../../../tests/fixtures/conpty-win10-handoff.json';
import launchCaptures from '../../../../../../tests/fixtures/launch-output-captures.json';
import claudeGrid from '../../../../../../tests/fixtures/terminal-grids/claude-fullscreen-tui.json';
import shellGrid from '../../../../../../tests/fixtures/terminal-grids/powershell-normal-buffer.json';
import { numbers, pick } from './random';

/** What happens to a controller: a name, then the session and a number where it takes them. */
type BackpressureEvent = [string, (string | number)?, (string | number)?];

function driveBackpressure(options: backpressure.BackpressureOptions, events: BackpressureEvent[]): unknown[] {
  let now = 1_000;
  const programs = new Map<string, string>();
  let calls: string[] = [];
  const act = (action: string, sessionId: string) => () => {
    calls.push(`${action} ${sessionId}`);
    if (programs.get(sessionId) === 'throws') throw new Error('no such terminal');
  };
  const controller = new backpressure.BackpressureController(
    (sessionId) => (programs.get(sessionId) === 'gone' ? null : { pause: act('pause', sessionId), resume: act('resume', sessionId) }),
    { ...options, now: () => now },
  );
  return events.map(([name, first, second]) => {
    calls = [];
    const sessionId = String(first);
    const amount = Number(second);
    let released: backpressure.StalePauseRelease[] = [];
    if (name === 'emitted') controller.recordEmitted(sessionId, amount);
    else if (name === 'taken') controller.acknowledge(sessionId, amount);
    else if (name === 'pending') controller.recordPending(sessionId, amount);
    else if (name === 'program') programs.set(sessionId, String(second));
    else if (name === 'wait') now += Number(first);
    else if (name === 'sweep') released = controller.releaseStalePauses();
    else if (name === 'release') controller.release(sessionId);
    else controller.reset();
    return {
      calls,
      released,
      anyPaused: controller.hasPausedSession(),
      sessions: ['a', 'b', 'c'].map((id) => [controller.isPaused(id), controller.getInFlight(id)]),
    };
  });
}

function randomBackpressure(seed: number): BackpressureEvent[] {
  const next = numbers(seed);
  return Array.from({ length: 80 }, (): BackpressureEvent => {
    const sessionId = pick(next, ['a', 'b', 'c']);
    const name = pick(next, ['emitted', 'emitted', 'emitted', 'taken', 'taken', 'pending', 'pending', 'wait', 'sweep', 'program', 'release', 'reset']);
    if (name === 'wait') return [name, next(9_000)];
    if (name === 'program') return [name, sessionId, pick(next, ['works', 'works', 'gone', 'throws'])];
    if (name === 'sweep' || name === 'reset') return [name];
    if (name === 'release') return [name, sessionId];
    return [name, sessionId, name === 'pending' ? next(2_500) : next(700)];
  });
}

const small = { highWater: 1_000, lowWater: 200, pendingHighWater: 2_000, pendingLowWater: 100, stalePauseMs: 5_000, releasedHighWater: 4_000 };
const mebibyte = 1024 * 1024;

const backpressureCases: [backpressure.BackpressureOptions, BackpressureEvent[]][] = [
  [{}, [
    ['emitted', 'a', 0], ['emitted', 'a', mebibyte - 1], ['emitted', 'a', 1], ['taken', 'a', mebibyte - 256 * 1024 - 1], ['taken', 'a', 1],
    ['pending', 'b', 4 * mebibyte - 1], ['pending', 'b', 4 * mebibyte], ['pending', 'b', 256 * 1024 + 1], ['pending', 'b', 256 * 1024],
    ['emitted', 'a', mebibyte], ['wait', 9_999], ['sweep'], ['wait', 1], ['sweep'], ['emitted', 'a', 8 * mebibyte - 1], ['emitted', 'a', 1],
    ['taken', 'a', 1], ['taken', 'a', 9 * mebibyte], ['taken', 'c', 5], ['release', 'c'], ['reset'],
  ]],
  // Two sessions let go in one sweep, in the order they first wrote.
  [small, [
    ['emitted', 'b', 1_000], ['emitted', 'a', 1_500], ['wait', 5_000], ['sweep'], ['sweep'],
    ['emitted', 'b', 3_999], ['emitted', 'b', 1], ['taken', 'b', 1], ['taken', 'b', 3_999],
  ]],
  // Let go of what the window owes, but still paused for what waits to be sent.
  [small, [['emitted', 'a', 1_000], ['pending', 'a', 2_000], ['wait', 6_000], ['sweep'], ['sweep'], ['pending', 'a', 100]]],
  // A clock that went back.
  [small, [['emitted', 'a', 1_000], ['wait', -8_000], ['sweep'], ['wait', 13_000], ['sweep']]],
  [small, [
    ['program', 'a', 'gone'], ['emitted', 'a', 1_000], ['program', 'a', 'throws'], ['emitted', 'a', 1], ['program', 'a', 'works'], ['emitted', 'a', 1],
    ['program', 'a', 'throws'], ['taken', 'a', 1_002], ['program', 'a', 'works'], ['emitted', 'a', 1_000], ['program', 'a', 'gone'], ['release', 'a'],
  ]],
  ...Array.from({ length: 24 }, (_, seed): [backpressure.BackpressureOptions, BackpressureEvent[]] => [small, randomBackpressure(seed + 1)]),
];

const banner = '▐▛███▜▌ Claude Code v2.1.220';
const peekCases: [string[], number, number?][] = [
  [claudeGrid.lines, claudeGrid.cursorRow],
  ...[0, 1, 2, 3, 6, 40].map((count): [string[], number, number] => [claudeGrid.lines, claudeGrid.cursorRow, count]),
  ...[1, 2, 3, 4, 5, 8, 12].map((row): [string[], number, number] => [claudeGrid.lines, row, 3]),
  [shellGrid.lines, shellGrid.cursorRow],
  [shellGrid.lines, shellGrid.lines.length, 2],
  [[], 0], [[], 5], [['alpha', 'bravo'], 0], [['alpha', 'bravo'], 99],
  [['alpha', '', '   ', 'bravo', '', 'charlie', ''], 7, 3],
  [[banner, '  ▝▜█████▛▘  Sonnet 5', '▛▜▛▜', '─────', '  ─ ─ ─  ', '│ in a box │', '│', '    indented   '], 8, 9],
  // Spaces of other kinds: at the end, on a row of their own, and before a border.
  [['text\u00a0\ufeff', '\ufeff\u2003', '\u0085', '\u3000│', '│\u3000', '│ \ufeff'], 6, 9],
  [['x'.repeat(200), 'x'.repeat(201), '─'.repeat(10) + 'y'.repeat(205), '🎉'.repeat(100), '🎉'.repeat(101), '🎉'.repeat(150), '🎉'.repeat(250), 'é'.repeat(230)], 8, 9],
];

const row = '\x1b[K\r\n';
const home = '\x1b[K\x1b[H';
const prompt = 'PS C:\\Users\\dev\\project> ';
const joined = '\x1b[\x1b\x1b[\x1b[\x1b]\x1b\\P';
const handoffTexts: string[] = [
  '', 'plain', '\x1b', '\x1b[', '\x1b[2J', '\x1b[3J', 'a\x1b[2J', 'a\x1b[3J', 'a\x1b[1J', ' \x1b[2J', '\t\r\n\x1b[2J', '\x7f\x1b[2J', '\u0085\x1b[2J',
  '\x1b[2J\x1b[m\x1b[H\x1b[?25l' + row.repeat(4) + home + '\x1b[?25h',
  prompt + row.repeat(2) + home,
  prompt + row.repeat(3) + home,
  prompt + row.repeat(30) + home + 'agent\x1b[2J',
  prompt + row.repeat(2) + '\x1b[K\x1b[m\r\n' + home,
  prompt + row.repeat(3) + 'text',
  prompt + row.repeat(5) + 'text\x1b[3J',
  prompt + row.repeat(5) + 'text\x1b[2J',
  prompt + row.repeat(2) + 'text',
  row.repeat(4) + prompt + row.repeat(3) + 'text',
  row.repeat(4) + home + row.repeat(3) + home + 'é' + row.repeat(3) + home,
  // Escapes with text beside them.
  '\x1b]0;title\x07\x1b[2J', '\x1b]0;title\x1b\\\x1b[2J', '\x1b]0;cut', '\x1b]0;cut\x1b[2J', '\x1bPdata\x1b\\x', '\x1b_a\x07', '\x1b^a\x07', '\x1bXa\x07',
  '\x1b(B', '\x1b(Bx', '\x1b)0\x1b(B\x1b[2J', '\x1b#8', '\x1b[?25', 'x\x1b[?25', '\x1b[1;2', '\x1b[ q', '\x1b[>4;1m', '\x1b[é', '\x1bé', '\x1b€', '\x1b\n', '\x1b\x1b', '\x1b\x1bc',
  // Taking the string out joins a code that takes the letter, and the start alone would leave a bracket.
  joined, '\n'.repeat(4090) + joined, joined + 'x', joined.repeat(2),
  // The escape takes half of the emoji.
  '\x1b😀', '\x1b😀\x1b[2J', '\x1b\u2028x',
  ...windows10.cells.map((cell) => cell.chunks.join('')),
  ...windows10.cells.flatMap((cell) => cell.chunks),
  ...[launchCaptures, cmdFailures].flatMap((captures) => Object.values(captures).filter((value): value is string => typeof value === 'string')),
];
const handoffAlphabet = ['\x1b[K\r\n', '\x1b[K\r\n', '\x1b[K\r\n', '\x1b[K\x1b[H', '\x1b[2J', '\x1b[3J', '\x1b[K', '\r\n', '\x1b[H', 'x', '\x1b]8;;a', '\x07', '\x1b(B', '\x1b', '[', '2J', 'é', '😀'];
for (let seed = 1; seed <= 60; seed += 1) {
  const next = numbers(seed);
  handoffTexts.push(Array.from({ length: 4 + next(16) }, () => pick(next, handoffAlphabet)).join(''));
}
const uniqueHandoffTexts = [...new Set(handoffTexts)];

export default {
  'backpressure-constants': {
    call: () => [
      backpressure.BACKPRESSURE_HIGH_WATER, backpressure.BACKPRESSURE_LOW_WATER, backpressure.PENDING_HIGH_WATER, backpressure.PENDING_LOW_WATER,
      backpressure.STALE_PAUSE_MS, backpressure.STALE_PAUSE_CHECK_MS, backpressure.RELEASED_HIGH_WATER,
    ],
    inputs: [[]],
  },
  'backpressure': { call: driveBackpressure, inputs: backpressureCases },
  'extract-peek-lines': { call: outputPeek.extractPeekLines, inputs: peekCases },
  'collect-peek-lines': {
    call: (lines: string[], cursorRow: number, count: number, floorRow: number) => {
      const read: number[] = [];
      const collected = outputPeek.collectPeekLines((line) => { read.push(line); return lines[line]; }, cursorRow, count, floorRow);
      return { read, collected };
    },
    inputs: [
      [claudeGrid.lines, claudeGrid.cursorRow, 1, 0], [claudeGrid.lines, claudeGrid.cursorRow, 4, 20], [[], 500, 3, 480],
      [claudeGrid.lines, claudeGrid.cursorRow, 0, 0], [['a', 'b'], 2, 5, 2], [['a', 'b'], 2, 5, 7],
    ],
  },
  'terminal-mode-reset': {
    call: buildTerminalModeReset,
    inputs: [true, false].flatMap((keepInputModes) => [true, false].flatMap((leaveAltScreen) => [
      [{ keepInputModes, leaveAltScreen, cursor: { row: 0, col: 0 } }],
      [{ keepInputModes, leaveAltScreen, cursor: { row: 41, col: 119 } }],
    ])),
  },
  'spawn-handoff': {
    call: (text: string) => {
      const describe = (clear: { index: number; length: number } | null) => clear && [clear.index, clear.index + clear.length];
      return {
        stripped: stripAnsiSequences(text),
        printable: hasPrintableOutput(text),
        clear: describe(findSpawnHandoffClear(text, false)),
        clearAfterText: describe(findSpawnHandoffClear(text, true)),
        shape: spawnClearShapeOf(text),
        withoutDesignations: text.replace(DESIGNATION_ESCAPE, ''),
      };
    },
    inputs: uniqueHandoffTexts.map((text) => [text]),
  },
};
