import './page';
import { evaluateKeyboardEvent } from '../../../node_modules/@xterm/xterm/src/common/input/Keyboard';
import { parseColor, toRgbString } from '../../../node_modules/@xterm/xterm/src/common/input/XParseColor';
import { wcwidthV11 } from '../../../src/shared/terminal/xterm-unicode11';
import claude from '../../../tests/captures/fixtures/demo/contoso-web-claude-terminal.json';
import claudeShort from '../../../tests/captures/fixtures/demo/redis-claude-pin-expire.json';
import copilot from '../../../tests/captures/fixtures/demo/contoso-web-copilot-rate-limit.json';
import shell from '../../../tests/captures/fixtures/demo/terminal-proj-contoso-web.json';
import { KEYS, VIEW_HABITS, randomView } from './acts';
import { HABITS, randomCase } from './cases';
import { drive, type Step } from './drive';
import { interact } from './interact';

const SESSIONS: Record<string, { cols: number; rows: number; stream: { data: string }[] }> = {
  'contoso-web-claude-terminal': claude,
  'redis-claude-pin-expire': claudeShort,
  'contoso-web-copilot-rate-limit': copilot,
  'terminal-proj-contoso-web': shell,
};
const SESSION_SCROLLBACK = 60;

/** One recorded agent session, then a few sizes the window could take. The test reads the same file. */
function session(name: string, scrollback: number, sizes: [number, number][]): object {
  const { cols, rows, stream } = SESSIONS[name];
  return drive([cols, rows], scrollback, [...stream.map(({ data }) => data), ...sizes.map((size): Step => ({ size }))]);
}

/** The code points where the width changes, each with the width from there on. */
function widthChanges(): [number, number][] {
  const changes: [number, number][] = [];
  for (let code = 0; code <= 0x10ffff; code += 1) {
    const width = wcwidthV11(code);
    if (changes.at(-1)?.[1] !== width) changes.push([code, width]);
  }
  return changes;
}

const KINDS = ['any', 'resize', 'resize', 'edit', 'screens'] as const;

/** What a key does with every mix of Shift, Alt, Ctrl and Meta, in both cursor key modes, off and on a Mac. */
function keyTable(key: string, code: string, keyCode: number): string[] {
  return Array.from({ length: 64 }, (_, bits) => {
    const [shiftKey, altKey, ctrlKey, metaKey, isApplication, isMac] = [1, 2, 4, 8, 16, 32].map((bit) => (bits & bit) !== 0);
    const result = evaluateKeyboardEvent({ type: 'keydown', key, code, keyCode, shiftKey, altKey, ctrlKey, metaKey }, isApplication, isMac, false);
    return `${result.type}${result.cancel ? ' cancel' : ''} ${result.key ?? ''}`;
  });
}

const LENGTH = 45;
/** The habits where the three systems part. */
const SYSTEM_HABITS = ['a drag selects from the nearest cell edge', 'a double click selects a word', 'shift selects while a program reads the mouse', 'the wheel scrolls', 'the menu gets the selection', 'the scrollbar jumps and drags'];

/** Programs left out. xterm copies text from a line it had dropped before, and the port keeps no such line. */
const READS_DROPPED_LINES = [2036];

function views(platform: 'win32' | 'darwin' | 'linux', names: string[], firstSeed: number, count: number): object {
  return {
    [`view-habits-${platform}`]: { platform, call: (_: string, ...view: Parameters<typeof interact>) => interact(...view), inputs: names.map((name) => [name, ...VIEW_HABITS[name]]) },
    [`view-random-${platform}`]: { platform, call: interact, inputs: Array.from({ length: count }, (_, index) => firstSeed + index).filter((seed) => !READS_DROPPED_LINES.includes(seed)).map((seed) => randomView(seed, LENGTH)) },
  };
}

const COLORS = ['rgb:ff/80/00', 'rgb:f/8/0', 'rgb:fff/801/000', 'rgb:ffff/8001/0000', 'RGB:FF/80/00', 'rgb:ff/8/00', 'rgb:ff/80', 'rgb:ff/80/00/11', 'rgb:gg/80/00', '#f80', '#ff8000', '#fff800000', '#ffff80000000', '#FF8000', '#ff80', '#', '', 'red', 'rgba:ff/80/00/ff', ' #ff8000', '#7f7f7f', 'rgb:7/7/7', 'rgb:7ff/7ff/7ff'];

export default {
  'parse-color': { call: (text: string) => parseColor(text) ?? null, inputs: COLORS.map((text) => [text]) },
  'report-color': { call: (color: [number, number, number]) => toRgbString(color, 16), inputs: [[[255, 128, 0]], [[0, 7, 16]]] },
  'widths': { call: widthChanges, inputs: [[]] },
  'keys': { call: keyTable, inputs: KEYS.flatMap(([plain, shifted, code, number]) => [...new Set([plain, shifted])].map((key) => [key, code, number])) },
  ...views('win32', Object.keys(VIEW_HABITS), 1, 80),
  ...views('darwin', SYSTEM_HABITS, 1001, 40),
  ...views('linux', SYSTEM_HABITS, 2001, 40),
  'grid-habits': { call: (_: string, ...rest: Parameters<typeof drive>) => drive(...rest), inputs: Object.entries(HABITS).map(([name, habit]) => [name, ...habit]) },
  'grid-random': { call: drive, inputs: Array.from({ length: 150 }, (_, seed) => randomCase(seed + 1, KINDS[seed % KINDS.length], 24 + (seed % 40))) },
  'grid-sessions': {
    call: session,
    inputs: Object.keys(SESSIONS).flatMap((name) => [[name, SESSION_SCROLLBACK, []], [name, SESSION_SCROLLBACK, [[61, 20], [140, 33]]]]),
  },
};
