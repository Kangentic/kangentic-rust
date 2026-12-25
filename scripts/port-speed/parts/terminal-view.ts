// Output becoming lines of cells, by xterm.js itself. The app's page runs the same parser and buffer under V8.
// Drawing is not in it. A window measures that: scripts/port-bench.mjs.
import { Terminal } from '@xterm/headless';
import { activateUnicode11 } from '../../../src/shared/terminal/xterm-unicode11';
import { caseFrom, read, speedCase } from '../kit';

const { agent, log } = JSON.parse(read('output.json')) as { agent: string[]; log: string[] };
console.warn = () => undefined;

const COLUMNS = 154;
const ROWS = 37;
/** `TERMINAL_SCROLLBACK_LINES` */
const SCROLLBACK = 5000;

const started = (): Terminal => {
  const terminal = new Terminal({ cols: COLUMNS, rows: ROWS, scrollback: SCROLLBACK, allowProposedApi: true });
  activateUnicode11(terminal);
  return terminal;
};
// Without the timer `write` waits on, so this is the work alone.
const write = (terminal: Terminal, text: string): void => (terminal as unknown as { _core: { writeSync(text: string): void } })._core.writeSync(text);
const play = (terminal: Terminal, chunks: string[]): Terminal => { for (const chunk of chunks) write(terminal, chunk); return terminal; };
const lines = (terminal: Terminal): string[] => {
  const { active } = terminal.buffer;
  return Array.from({ length: active.length }, (_, row) => active.getLine(row)?.translateToString(true) ?? '');
};
const last = (terminal: Terminal): string => `${terminal.buffer.active.length} ${JSON.stringify(lines(terminal).slice(-3))}`;

export default (async (): Promise<void> => {
  await caseFrom('read 1 MB of an agent', started, (terminal) => play(terminal, agent), last);
  await caseFrom('read 1 MB of a build log', started, (terminal) => play(terminal, log), last);
  const words = log.join('').replace(/\x1b\[[0-9;]*m/g, '');
  await caseFrom('read plain text', started, (terminal) => play(terminal, [words]), last);

  const twenty = (): Terminal[] => Array.from({ length: 20 }, started);
  await caseFrom('read 1 MB for 20 terminals', twenty, (terminals) => { agent.forEach((chunk, index) => write(terminals[index % 20], chunk)); return terminals; }, (terminals) => last(terminals[7]));

  const full = play(started(), log);
  await speedCase('make 5,000 lines narrower and wide again', () => { full.resize(100, ROWS); full.resize(COLUMNS, ROWS); return full; }, last);
  await speedCase('scroll through 5,000 lines', () => { for (let step = 0; step < 1000; step += 1) full.scrollLines(-5); for (let step = 0; step < 1000; step += 1) full.scrollLines(5); return full.buffer.active.viewportY; }, String);
  // xterm.js keeps the text of a line it was asked for, so each call reads a terminal nobody has read.
  await caseFrom('read the text of 5,000 lines', () => play(started(), log), lines, (texts) => String(texts.join('\n').length));
})();
