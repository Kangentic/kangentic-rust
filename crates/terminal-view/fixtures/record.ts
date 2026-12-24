import { parseColor, toRgbString } from '../../../node_modules/@xterm/xterm/src/common/input/XParseColor';
import { wcwidthV11 } from '../../../src/shared/terminal/xterm-unicode11';
import claude from '../../../tests/captures/fixtures/demo/contoso-web-claude-terminal.json';
import claudeShort from '../../../tests/captures/fixtures/demo/redis-claude-pin-expire.json';
import copilot from '../../../tests/captures/fixtures/demo/contoso-web-copilot-rate-limit.json';
import shell from '../../../tests/captures/fixtures/demo/terminal-proj-contoso-web.json';
import { HABITS, randomCase } from './cases';
import { drive, type Step } from './drive';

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

const COLORS = ['rgb:ff/80/00', 'rgb:f/8/0', 'rgb:fff/801/000', 'rgb:ffff/8001/0000', 'RGB:FF/80/00', 'rgb:ff/8/00', 'rgb:ff/80', 'rgb:ff/80/00/11', 'rgb:gg/80/00', '#f80', '#ff8000', '#fff800000', '#ffff80000000', '#FF8000', '#ff80', '#', '', 'red', 'rgba:ff/80/00/ff', ' #ff8000', '#7f7f7f', 'rgb:7/7/7', 'rgb:7ff/7ff/7ff'];

export default {
  'parse-color': { call: (text: string) => parseColor(text) ?? null, inputs: COLORS.map((text) => [text]) },
  'report-color': { call: (color: [number, number, number]) => toRgbString(color, 16), inputs: [[[255, 128, 0]], [[0, 7, 16]]] },
  'widths': { call: widthChanges, inputs: [[]] },
  'grid-habits': { call: (_: string, ...rest: Parameters<typeof drive>) => drive(...rest), inputs: Object.entries(HABITS).map(([name, habit]) => [name, ...habit]) },
  'grid-random': { call: drive, inputs: Array.from({ length: 150 }, (_, seed) => randomCase(seed + 1, KINDS[seed % KINDS.length], 24 + (seed % 40))) },
  'grid-sessions': {
    call: session,
    inputs: Object.keys(SESSIONS).flatMap((name) => [[name, SESSION_SCROLLBACK, []], [name, SESSION_SCROLLBACK, [[61, 20], [140, 33]]]]),
  },
};
