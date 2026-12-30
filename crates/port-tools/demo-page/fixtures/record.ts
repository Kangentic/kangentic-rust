// What the demo's own terminal of `npm run build:demo -- --original` answers, which is xterm.js: demo/replay-emulator.ts.
import { createHash } from 'node:crypto';
import { createReplayEmulator, type ReplayFrame } from '../../../../demo/replay-emulator';
import claude from '../../../../tests/captures/fixtures/demo/contoso-web-claude-terminal.json';
import claudeSmall from '../../../../tests/captures/fixtures/demo/redis-claude-pin-expire.json';
import claudeTiled from '../../../../tests/captures/fixtures/demo/contoso-web-claude-terminal-tiled.json';
import codex from '../../../../tests/captures/fixtures/demo/online-boutique-codex-redis-ttl.json';
import copilot from '../../../../tests/captures/fixtures/demo/contoso-web-copilot-rate-limit.json';
import cursor from '../../../../tests/captures/fixtures/demo/contoso-web-cursor-integration.json';
import opencode from '../../../../tests/captures/fixtures/demo/online-boutique-opencode-mtls.json';
import shell from '../../../../tests/captures/fixtures/demo/terminal-proj-online-boutique.json';

interface Recording {
  cols: number;
  rows: number;
  stream: Array<{ data: string }>;
}

/** One session of each agent. The Rust test reads the same files. */
const RECORDINGS: Record<string, Recording> = {
  'contoso-web-claude-terminal': claude,
  'contoso-web-claude-terminal-tiled': claudeTiled,
  'redis-claude-pin-expire': claudeSmall,
  'online-boutique-codex-redis-ttl': codex,
  'contoso-web-copilot-rate-limit': copilot,
  'contoso-web-cursor-integration': cursor,
  'online-boutique-opencode-mtls': opencode,
  'terminal-proj-online-boutique': shell,
};

/** How many rows above the screen each frame asks for, one after the other. */
const ROWS_ABOVE = [0, 7, 500];
const PARTS = 10;

/** A text to write, or a number of rows above the screen to take a frame with. */
type Step = string | number;

async function play(columns: number, rows: number, steps: Step[]): Promise<ReplayFrame[]> {
  const emulator = createReplayEmulator(columns, rows);
  const frames: ReplayFrame[] = [];
  for (const step of steps) {
    if (typeof step === 'string') await emulator.write(step);
    else frames.push(emulator.frame(step));
  }
  emulator.dispose();
  return frames;
}

/** A frame after each chunk of a session. They are megabytes, so each tenth of the session is one hash of its frames. */
async function playRecording(name: string): Promise<string[]> {
  const { cols, rows, stream } = RECORDINGS[name];
  const steps = stream.flatMap(({ data }, index): Step[] => [data, ROWS_ABOVE[index % ROWS_ABOVE.length]]);
  const frames = await play(cols, rows, steps);
  const size = Math.ceil(frames.length / PARTS);
  return Array.from({ length: Math.ceil(frames.length / size) }, (_unused, part) => {
    const hash = createHash('sha256');
    for (const frame of frames.slice(part * size, (part + 1) * size)) {
      hash.update(`${frame.frame}\n${frame.cursorHidden} ${frame.scrolledRows} ${frame.alternate} ${frame.historyCleared}\n`);
    }
    return hash.digest('hex');
  });
}

const LINES = Array.from({ length: 12 }, (_unused, index) => `line ${index}`).join('\r\n');
const LINK = '\x1b]8;;https://example.com/\x07';
const NO_LINK = '\x1b]8;;\x07';

const STEPS: Array<[number, number, Step[]]> = [
  [20, 5, [0]],
  [20, 5, ['hello world', 0, 3]],
  // The cursor, by the last code of a write.
  [20, 5, ['\x1b[?25l', 0, '\x1b[?25h', 0, '\x1b[?25l\x1b[?25h', 0, '\x1b[?25h\x1b[?25l', 0, 'text', 0]],
  // A reset shows the cursor, and a code that names two modes hides it. Neither is looked for.
  [20, 5, ['\x1b[?25l\x1bc', 0, '\x1b[?25h\x1b[?7;25l', 0]],
  // Rows above the screen, and what is left of them once they are cleared.
  [10, 3, [LINES, 0, 2, 500, 'a\x1b[3Jb', 0, 0, `\r\n${LINES}`, 4]],
  // The screen ends above empty rows, or at the cursor below the text.
  [10, 6, ['one\r\ntwo', 0, '\x1b[5;4H', 0, '\x1b[H', 0, '\x1b[2J', 0]],
  // The second screen has nothing above it, and the first one keeps what went above it.
  [10, 3, [LINES, '\x1b[?1049h\x1b[Hfull', 0, 500, '\x1b[?1049l', 0, 500]],
  // The cursor waits past the last column.
  [10, 3, ['0123456789', 0, 'x', 0]],
  // Wide letters, marks on letters, and a picture of two.
  [12, 4, ['\u4f60\u597d e\u0301 \u2705 \u{1f468}\u200d\u{1f469}', 0, '\x1b[1;2Hx', 0, '\x1b[2;12H\u4f60', 0]],
  // Each style on, one after the other, and off again.
  [60, 4, [[1, 2, 3, 4, 5, 7, 8, 9, 53].map((code) => `\x1b[${code}mx`).join(''), 0]],
  [60, 4, [`\x1b[1;2;3;4;5;7;8;9;53mx${[22, 23, 24, 25, 27, 28, 29, 55].map((code) => `\x1b[${code}mx`).join('')}`, 0]],
  [60, 4, ['\x1b[1mbold\x1b[22;2mdim\x1b[1mboth\x1b[22mnone', 0]],
  // The two palettes, whose first colors look the same, and a color of three numbers.
  [60, 4, ['\x1b[31ma\x1b[38;5;1mb\x1b[91mc\x1b[38;5;9md\x1b[38;5;200me\x1b[38;2;1;20;255mf\x1b[39mg', 0]],
  [60, 4, ['\x1b[41ma\x1b[48;5;1mb\x1b[101mc\x1b[48;5;9md\x1b[48;5;200me\x1b[48;2;1;20;255mf\x1b[49mg', 0]],
  // Every kind of underline, one with a color of its own, and that color with no underline.
  [60, 4, ['\x1b[4:1ma\x1b[4:2mb\x1b[4:3mc\x1b[4:4md\x1b[4:5me\x1b[4:0mf\x1b[21mg\x1b[24mh', 0]],
  [60, 4, ['\x1b[4;58;5;3ma\x1b[59mb\x1b[24;58;2;9;8;7mc\x1b[0md', 0]],
  // A link, which has no underline of its own, with spaces in it, and one that is underlined too.
  [60, 4, [`${LINK}a link${NO_LINK} and \x1b[4m${LINK}one more${NO_LINK}\x1b[24m end`, 0]],
  // Gaps: spaces at the end, a move over cells, and each of them with a background.
  [30, 5, ['text   \r\n\x1b[5Cfar\r\n\x1b[44m   \x1b[0m\r\na \x1b[3Cb', 0]],
  [30, 5, ['\x1b[42mgreen\x1b[K\x1b[0m\r\n\x1b[42m\x1b[K\x1b[10Cmid\x1b[0m\r\n\x1b[42mgreen\x1b[0m   \x1b[3Cx', 0]],
  [30, 5, ['\x1b[7m  \x1b[0m  \x1b[4m  \x1b[0m  x  \x1b[41m \x1b[0m ', 0]],
  [30, 5, ['\x1b[44m\x1b[2Jblue\x1b[0m\x1b[3;3H  \x1b[31mred', 0]],
  // A row that ran on into the next one stays two rows.
  [10, 4, ['a line of twenty-four ch', 0]],
];

export default {
  'replay-steps': { call: play, inputs: STEPS },
  'replay-recordings': { call: playRecording, inputs: Object.keys(RECORDINGS).map((name) => [name]) },
};
