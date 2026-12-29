import { mock } from 'node:test';
import { HeadlessFrameBuffer } from '../../../../../../src/main/pty/buffer/headless-frame';
import { PtyBufferManager, type CarryoverGeometry } from '../../../../../../src/main/pty/buffer/pty-buffer-manager';
import windows10 from '../../../../../../tests/fixtures/conpty-win10-handoff.json';
import { numbers, pick } from './random';

/** What happens to the terminals: a name, the session, and what the name takes. */
type ManagerEvent = [string, ...unknown[]];

const START = Date.parse('2026-01-01T00:00:00.000Z');
const HISTORY = Array.from({ length: 14 }, (_, row) => `h${row}`);
const realImmediate = setImmediate;

/** Long texts by their length and their ends. */
function short(text: string): unknown {
  const characters = [...text];
  if (characters.length <= 200) return text;
  return [text.length, characters.slice(0, 60).join(''), characters.slice(-60).join('')];
}

/** A long text as one number, so a difference in its middle shows as well. */
function sum(text: string): number {
  let total = 0;
  for (let index = 0; index < text.length; index += 1) total = (Math.imul(total, 31) + text.charCodeAt(index)) >>> 0;
  return total;
}

/**
 * A screen that only counts what it read, in place of the real one: 14 lines of history, and one line that
 * says how often it was written to. `manager.rs` has the same one.
 */
class CountingScreen {
  writes = 0;
  isAlternate = false;

  constructor(private readonly log: unknown[][]) {}

  write(data: string): void {
    // The real one reads nothing in an empty text.
    if (!data) return;
    this.writes += 1;
    const switches = [...data.matchAll(/\x1b\[\?1049([hl])/g)];
    if (switches.length > 0) this.isAlternate = switches[switches.length - 1][1] === 'h';
    this.log.push(['screen', short(data)]);
  }

  resize(columns: number, rows: number): void { this.log.push(['screen-size', columns, rows]); }
  normal(): string { return `n${this.writes}`; }
  alternate(): string { return `alt${this.writes}`; }
  lines(): string[] { return this.isAlternate ? [this.alternate()] : [...HISTORY, this.normal()]; }
  lineAt(row: number): string { return this.lines()[row] ?? ''; }
  cursorRow(): number { return this.lines().length - 1; }
  peekFloorRow(lookback: number): number { return Math.max(0, this.cursorRow() - lookback); }
  screenRows(): string[] { return [this.lineAt(this.cursorRow())]; }

  resetCursor(leavingAltScreen: boolean): { row: number; col: number } {
    return { row: 0, col: (this.isAlternate && !leavingAltScreen ? this.alternate() : this.normal()).length };
  }

  serialize(history = 500): Promise<string> {
    const normal = [...HISTORY.slice(Math.max(0, 14 - history)), this.normal()].join('\r\n');
    return Promise.resolve(this.isAlternate ? `${normal}\x1b[?1049h\x1b[H${this.alternate()}` : normal);
  }

  dispose(): void {}
}

async function drive(events: ManagerEvent[]): Promise<unknown[]> {
  const log: unknown[][] = [];
  const screens = new WeakMap<object, CountingScreen>();
  const screenOf = (frame: object): CountingScreen => {
    if (!screens.has(frame)) screens.set(frame, new CountingScreen(log));
    return screens.get(frame)!;
  };
  const prototype = HeadlessFrameBuffer.prototype as unknown as Record<string, unknown>;
  const originals: [string, unknown][] = [];
  for (const name of ['write', 'resize', 'lineAt', 'cursorRow', 'peekFloorRow', 'screenRows', 'resetCursor', 'serialize'] as const) {
    originals.push([name, prototype[name]]);
    prototype[name] = function (this: object, ...values: unknown[]): unknown {
      const screen = screenOf(this) as unknown as Record<string, (...all: unknown[]) => unknown>;
      return screen[name](...values);
    };
  }
  const logError = console.error;
  console.error = () => {};
  mock.timers.enable({ apis: ['Date', 'setTimeout', 'setImmediate'], now: START });
  const rest = () => new Promise((resolve) => { realImmediate(resolve); });
  try {
    const without = new Set<string>();
    let drainFails = false;
    const manager = new PtyBufferManager({
      onFlush: (id, data, end) => log.push(['flush', id, short(data), end]),
      onDrain: (id, data, end) => {
        log.push(['drain', id, short(data), end]);
        if (drainFails) throw new Error('nobody drains');
      },
      onAltScreenEnter: (id) => log.push(['alt-screen', id, true]),
      onAltScreenExit: (id) => log.push(['alt-screen', id, false]),
      onBracketedPasteMode: (id, on) => log.push(['paste', id, on]),
      hasFlushConsumer: (id) => !without.has(id),
      onPendingChange: (id, chars) => log.push(['pending', id, chars]),
      handledErrors: { report: (code: string, error: unknown) => log.push(['handled', code, (error as Error).message]) } as never,
    });
    const steps: unknown[] = [];
    let settled: string[] = [];
    const logSettled = () => { for (const label of settled.sort()) log.push(['settled', label]); settled = []; };
    for (const [index, [name, first, ...values]] of events.entries()) {
      const id = String(first);
      if (name === 'init') {
        const [previous, columns, rows, geometry, transient] = values as [string | [string, number], number, number, CarryoverGeometry | null, boolean];
        manager.initSession(id, typeof previous === 'string' ? previous : previous[0].repeat(previous[1]), columns, rows, geometry, transient);
      } else if (name === 'carry') {
        // The next session takes over what the first one left.
        const [next, columns, rows] = values as [string, number, number];
        manager.initSession(next, manager.getRawScrollback(id), columns, rows, manager.getCarryoverGeometry(id));
      } else if (name === 'data') manager.onData(id, values[0] as string);
      else if (name === 'repeat') manager.onData(id, (values[0] as string).repeat(values[1] as number));
      else if (name === 'resize') log.push(['wider', manager.onResize(id, values[0] as number, values[1] as number)]);
      else if (name === 'input') manager.noteInput(id);
      else if (name === 'reset') manager.resetTerminalModes(id, values[0] as boolean);
      else if (name === 'remove') manager.removeSession(id);
      else if (name === 'consumer') values[0] ? without.delete(id) : without.add(id);
      else if (name === 'drain-fails') drainFails = first as boolean;
      else if (name === 'settle') void manager.waitForResizeRepaint(id).then(() => settled.push(`${index}`));
      else if (name === 'replay') log.push(['replay', short(await manager.getReplaySnapshot(id))]);
      else if (name === 'scrollback') log.push(['scrollback', short(manager.getScrollback(id))]);
      else if (name === 'raw') log.push(['raw', short(manager.getRawScrollback(id)), short(manager.getRawScrollback(id, true))]);
      else if (name === 'sums') log.push(['sums', sum(manager.getRawScrollback(id)), sum(await manager.getReplaySnapshot(id))]);
      else if (name === 'seed') log.push(['seed', await manager.getSeedFrame(id, values[0] as number | undefined)]);
      else if (name === 'peek') log.push(['peek', manager.getOutputPeek(id, values[0] as number | undefined), manager.getScreenRows(id)]);
      else if (name === 'late') { mock.timers.tick(first as number); await rest(); }
      else {
        for (let step = 0; step < Number(first); step += 1) {
          mock.timers.tick(1);
          await rest();
          if (settled.length > 0) log.push(['at', Date.now() - START]);
          logSettled();
        }
      }
      await rest();
      logSettled();
      const sessions = manager.sessionIds().map((session) => {
        const { pendingRepaintAt, ...state } = manager.getDimensionState(session)!;
        return [session, { ...state, pendingRepaintAt: pendingRepaintAt && pendingRepaintAt - START }, manager.getBufferStats(session), manager.getCarryoverGeometry(session)];
      });
      steps.push({ log: log.splice(0), sessions });
    }
    return steps;
  } finally {
    mock.timers.reset();
    console.error = logError;
    for (const [name, original] of originals) prototype[name] = original;
  }
}

const CLEAR = '\x1b[2J';
/** `previous` is a text, or one and how often it comes. */
const init = (id: string, previous: string | [string, number] = '', geometry: CarryoverGeometry | null = null, transient = false): ManagerEvent =>
  ['init', id, previous, 80, 30, geometry, transient];
/** A session past its shell, whose program has drawn a whole frame. */
const drawn: ManagerEvent[] = [init('a'), ['data', 'a', `prompt> ${CLEAR}frame`], ['wait', 20]];
const reads: ManagerEvent[] = [['raw', 'a'], ['replay', 'a'], ['scrollback', 'a'], ['seed', 'a'], ['seed', 'a', 3], ['peek', 'a'], ['peek', 'a', 20]];

const written: ManagerEvent[][] = [
  // Nothing knows the session.
  [['data', 'a', 'x'], ['resize', 'a', 5, 5], ['input', 'a'], ['reset', 'a', false], ['remove', 'a'], ['settle', 'a'], ...reads, ['wait', 20]],
  // Started, and silent.
  [init('a'), ...reads, ['settle', 'a'], ['data', 'a', ''], ['wait', 20], ...reads],
  // Taking over from an earlier session: the same size, another, and one that changed before.
  [init('a', 'old é😀 text'), ['data', 'a', 'new'], ...reads],
  [init('a', 'old é😀 text', { cols: 80, rows: 30, geometryChangedAtRingIndex: null }), ['data', 'a', 'new'], ...reads],
  [init('a', 'old é😀 text', { cols: 80, rows: 30, geometryChangedAtRingIndex: 4 }), ['data', 'a', 'new'], ...reads],
  [init('a', 'old é😀 text', { cols: 81, rows: 30, geometryChangedAtRingIndex: null }), ...reads],
  [...drawn, ['resize', 'a', 90, 30], ['data', 'a', 'é😀'], ['carry', 'a', 'b', 90, 30], ['carry', 'a', 'c', 90, 31], ['remove', 'a'], ['raw', 'b'], ['replay', 'b'], ['replay', 'c']],
  // The shell hands over: at once, with the clear cut in two, late, in a Command Terminal, with a title only,
  // and after the time for it.
  [init('a'), ['data', 'a', 'PS> claude\r\n'], ['data', 'a', `\x1b[m${CLEAR}\x1b[Hframe`], ['wait', 20], ...reads],
  [init('a'), ['data', 'a', 'PS> claude\r\n\x1b['], ['data', 'a', '2'], ['data', 'a', 'Jframe'], ['wait', 20], ...reads, ['data', 'a', `x${CLEAR}y`], ['scrollback', 'a']],
  [init('a', '', null, true), ['data', 'a', `PS> claude\r\n${CLEAR}frame`], ['wait', 20], ...reads],
  [init('a'), ['data', 'a', `\x1b]0;title\x07${CLEAR}`], ['data', 'a', '\t\r\n'], ['data', 'a', CLEAR], ['data', 'a', 'é'], ['data', 'a', `${CLEAR}frame`], ['scrollback', 'a']],
  [init('a'), ['data', 'a', 'PS> '], ['late', 15_000], ['data', 'a', `${CLEAR}frame`], ['wait', 20], ['scrollback', 'a']],
  [init('a'), ['data', 'a', 'PS> '], ['late', 15_001], ['data', 'a', `${CLEAR}frame`], ['wait', 20], ['scrollback', 'a']],
  [init('a'), ['data', 'a', `PS> \x1b[?1049h${CLEAR}frame`], ['data', 'a', `\x1b[?1049l${CLEAR}after`], ['wait', 20], ...reads],
  ...windows10.cells.map((cell): ManagerEvent[] => [init('a'), ...cell.chunks.map((chunk): ManagerEvent => ['data', 'a', chunk]), ['wait', 20], ['scrollback', 'a'], ['raw', 'a']]),
  // Modes, whole and cut anywhere.
  [init('a'), ['data', 'a', '\x1b[?2004;1006;1;1000h\x1b[?25l'], ['data', 'a', '\x1b[?1006;;0001l\x1b[?99999999999;1004h'], ...reads, ['data', 'a', '\x1b[?1049h'], ...reads,
    ['data', 'a', '\x1b[!p'], ...reads, ['data', 'a', '\x1b[?2026h'], ['data', 'a', '\x1b[?1h'], ['scrollback', 'a'], ['data', 'a', '\x1bc'], ...reads],
  [init('a'), ...[...'a\x1b[?2004;1049hb\x1b[!px\x1b[?47;1047l\x1bc'].map((character): ManagerEvent => ['data', 'a', character]), ...reads],
  [init('a'), ['data', 'a', `\x1b[?${'1;'.repeat(30)}`], ['data', 'a', '1h'], ['data', 'a', `\x1b[?${'1;'.repeat(30)}1`], ['data', 'a', 'l'], ['scrollback', 'a'], ['data', 'a', `\x1b[?${'1;'.repeat(31)}`], ['data', 'a', '1l'], ['scrollback', 'a']],
  // The codes that turned the modes on are long out of the ring, and one was turned off since.
  [init('a'), ['data', 'a', '\x1b[?1;1000;1006;1004;2004h'], ['repeat', 'a', 'x', 786_432], ['data', 'a', '\x1b[?1004l'], ['repeat', 'a', 'y', 786_432], ['scrollback', 'a'], ['replay', 'a']],
  // An answer to input goes out at once, on the alternate screen only.
  [...drawn, ['input', 'a'], ['data', 'a', 'x'], ['wait', 17], ['data', 'a', '\x1b[?1049h'], ['wait', 2], ['wait', 240], ['data', 'a', 'late'], ['wait', 17], ['input', 'a'], ['late', 249], ['data', 'a', 'y'], ['wait', 1], ['late', 1], ['data', 'a', 'z'], ['wait', 17]],
  // More than one batch, with and without someone to send it to, and with an emoji across the end of a batch.
  [...drawn, ['data', 'a', 'x'], ['repeat', 'a', '😀', 300_000], ['wait', 60]],
  [...drawn, ['repeat', 'a', `${'x'.repeat(1023)}😀`, 700], ['wait', 60], ['consumer', 'a', false], ['repeat', 'a', 'x', 300_000], ['wait', 20]],
  [...drawn, ['input', 'a'], ['data', 'a', '\x1b[?1049h'], ['repeat', 'a', 'x', 600_000], ['wait', 50]],
  // A ring that is cut: inside plain text, an emoji, a color, a title, and with places in it that move along.
  [init('a', 'old'), ['repeat', 'a', 'x', 786_429], ['raw', 'a'], ['repeat', 'a', 'y', 1], ...reads, ['repeat', 'a', `${CLEAR}z`, 100_000], ...reads],
  [init('a'), ['data', 'a', 'x'], ['repeat', 'a', '😀', 393_216], ['raw', 'a'], ['replay', 'a']],
  [init('a'), ['data', 'a', '😀'.repeat(2)], ['repeat', 'a', '😀', 393_216], ['raw', 'a'], ['replay', 'a']],
  [init('a'), ['repeat', 'a', '\x1b[38;2;200;100;50mé', 41_000], ['raw', 'a'], ['replay', 'a']],
  [init('a'), ['repeat', 'a', `\x1b]0;${'t'.repeat(80)}\x07 `, 9_100], ['raw', 'a'], ['replay', 'a']],
  [init('a', ['x', 1000]), ['repeat', 'a', 'x', 500_000], ['resize', 'a', 90, 30], ['repeat', 'a', 'y', 300_000], ['raw', 'a'], ['settle', 'a'], ['data', 'a', CLEAR], ['wait', 20], ['repeat', 'a', 'z', 500_000], ['replay', 'a'], ['raw', 'a']],
  // A carried ring over the most that is replayed, and a start of the agent's part that leaves too much.
  [init('a', ['é', 600_000]), ['scrollback', 'a'], ['replay', 'a']],
  [init('a'), ['data', 'a', `PS> ${CLEAR}`], ['repeat', 'a', ' x', 300_000], ['scrollback', 'a']],
  // Reset terminal, on both screens, with the program running and not.
  ...[false, true].flatMap((keep) => ['', '\x1b[?1049h\x1b[?2004;1000h'].map((modes): ManagerEvent[] => [...drawn, ['data', 'a', `${modes}é`], ['reset', 'a', keep], ['wait', 20], ...reads])),
  // A replay takes what waits, whoever listens fails or not.
  [...drawn, ['data', 'a', 'one'], ['replay', 'a'], ['wait', 20], ['data', 'a', 'two'], ['drain-fails', true], ['scrollback', 'a'], ['data', 'a', '\x1b[?1049hthree'], ['replay', 'a'], ['wait', 20]],
  // Gone, and started again with the same name, while a flush and a wait are still under way.
  [...drawn, ['data', 'a', 'lost'], ['resize', 'a', 90, 30], ['settle', 'a'], ['wait', 3], ['remove', 'a'], ['wait', 30]],
  [...drawn, ['data', 'a', 'lost'], ['resize', 'a', 90, 30], ['settle', 'a'], ['wait', 3], ['remove', 'a'], init('a'), ['data', 'a', 'again'], ['wait', 500]],
  [...drawn, ['resize', 'a', 90, 30], ['settle', 'a'], ['wait', 3], init('a'), ['resize', 'a', 90, 30], ['settle', 'a'], ['wait', 500]],
];

/** What a program does after a resize, from the original's tests of the wait. */
const answers: ManagerEvent[][] = [
  [['settle', 'a'], ['wait', 450]],
  [['data', 'a', CLEAR], ['settle', 'a'], ['wait', 100]],
  [['data', 'a', '\x1b[H'], ['settle', 'a'], ['wait', 60], ['data', 'a', `${CLEAR}redrawn`], ['wait', 400]],
  [['data', 'a', 'no clear'], ['settle', 'a'], ['wait', 450]],
  [['settle', 'a'], ['wait', 20], ['data', 'a', 'x'], ['wait', 20], ['data', 'a', `\x1b[?2026h${CLEAR}`], ['wait', 60], ['data', 'a', '\x1b[?2026l'], ['wait', 400]],
  [['wait', 100], ['resize', 'a', 100, 30], ['data', 'a', CLEAR], ['settle', 'a'], ['wait', 30], ['data', 'a', 'more'], ['wait', 450]],
  [['wait', 399], ['resize', 'a', 100, 30], ['data', 'a', 'x'], ['settle', 'a'], ['wait', 450]],
  [['wait', 400], ['resize', 'a', 100, 30], ['data', 'a', CLEAR], ['settle', 'a'], ['wait', 450]],
  [['data', 'a', 'x'], ['settle', 'a'], ['wait', 100], ['resize', 'a', 80, 30], ['data', 'a', 'y'], ['settle', 'a'], ['wait', 600]],
  [['settle', 'a'], ['wait', 10], ['settle', 'a'], ['wait', 20], ['data', 'a', CLEAR], ['wait', 20], ['settle', 'a']],
  [['settle', 'a'], ...Array.from({ length: 30 }, (): ManagerEvent[] => [['data', 'a', 'busy'], ['wait', 16]]).flat()],
  [['late', 2_000], ['settle', 'a'], ['wait', 450]],
  [['late', 2_001], ['settle', 'a'], ['settle', 'a']],
  [['settle', 'a'], ['late', 700], ['wait', 20]],
];
for (const answer of answers) {
  written.push([...drawn, ['resize', 'a', 90, 30], ...answer, ['replay', 'a']]);
  written.push([init('a'), ['data', 'a', 'PS C:\\dev> '], ['wait', 20], ['resize', 'a', 80, 20], ...answer, ['replay', 'a']]);
}
written.push([init('a'), ['resize', 'a', 90, 30], ['settle', 'a'], ['wait', 100], ['data', 'a', 'x'], ['replay', 'a']]);

const added: ManagerEvent[][] = [
  // Every mouse mode, on and off again.
  [init('a'), ['data', 'a', '\x1b[?1002;1003;1015;1016h'], ['scrollback', 'a'], ['data', 'a', '\x1b[?1003;1015l'], ['scrollback', 'a']],
  // A cut while a resize waits for its repaint, which moves the place the wait looks from.
  [init('a'), ['data', 'a', CLEAR], ['repeat', 'a', 'x', 700_000], ['resize', 'a', 90, 30], ['settle', 'a'], ['repeat', 'a', 'y', 100_000], ['data', 'a', CLEAR], ['wait', 20], ['sums', 'a']],
  // A full screen program prints more than one flush takes just after a key. The rest of it waits for the timer.
  [...drawn, ['data', 'a', '\x1b[?1049h'], ['wait', 20], ['input', 'a'], ['repeat', 'a', 'x', 600_000], ['wait', 1], ['wait', 1], ['wait', 1], ['wait', 16], ['wait', 20]],
  // A ring whose middle is not the same everywhere, before and after a cut.
  [init('a'), ...Array.from({ length: 30 }, (_, line): ManagerEvent[] => [['repeat', 'a', `${line} é \x1b[${line}m`, 4_000], ['sums', 'a']]).flat()],
];

const pieces = [
  'x', 'word ', 'é', '😀', '\r\n', CLEAR, CLEAR, '\x1b[3J', '\x1b[K', '\x1b[?1049h', '\x1b[?1049l', '\x1b[?2004h', '\x1b[?2004l', '\x1b[?2026h', '\x1b[?2026l',
  '\x1b[?1000;1006h', '\x1b[?1006', 'l', '\x1b', '[?47h', '[2J', '\x1b[!p', '\x1bc', '\x1b]0;t\x07', '\x1b[31m',
];

function random(seed: number): ManagerEvent[] {
  const next = numbers(seed);
  const id = () => pick(next, ['a', 'a', 'a', 'b']);
  const events: ManagerEvent[] = [init('a'), init('b', 'earlier')];
  for (let count = 0; count < 60; count += 1) {
    const text = Array.from({ length: 1 + next(4) }, () => pick(next, pieces)).join('');
    events.push(pick<() => ManagerEvent>(next, [
      ...Array.from({ length: 8 }, () => (): ManagerEvent => ['data', id(), text]),
      () => ['repeat', id(), `${text}${pick(next, ['é😀', 'x', ' '])}`, 2_000 + next(16_000)],
      () => ['resize', id(), 80 + next(3), 30 + next(2)],
      () => ['resize', id(), 80 + next(3), 30],
      () => ['settle', id()],
      () => ['settle', id()],
      () => ['input', id()],
      ...Array.from({ length: 5 }, () => (): ManagerEvent => ['wait', pick(next, [1, 5, 16, 17, 40, 60, 160])]),
      () => ['late', pick(next, [3, 20, 300, 2_100])],
      () => ['reset', id(), next(2) === 0],
      () => ['replay', id()],
      () => ['replay', id()],
      () => ['scrollback', id()],
      () => ['raw', id()],
      () => ['seed', id(), next(20)],
      () => ['consumer', id(), next(2) === 0],
      () => (next(4) === 0 ? ['remove', 'b'] : init('b', text)),
    ])());
  }
  return events;
}

export default {
  'buffer-manager': { call: drive, inputs: [...written, ...Array.from({ length: 60 }, (_, seed) => random(seed + 1)), ...added].map((events) => [events]) },
};
