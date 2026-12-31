import { mock } from 'node:test';
import { HeadlessFrameBuffer } from '../../../../../../src/main/pty/buffer/headless-frame';
import { PtyBufferManager } from '../../../../../../src/main/pty/buffer/pty-buffer-manager';
import { digest } from './frame';
import { numbers } from './random';

/**
 * The first screen a phone gets, taken from the real emulator while a session goes on. Texts are recipes and
 * long answers are numbers, so a session of thousands of lines stays small here.
 *
 * - `lines`: a text so many times, with its own number in place of `#`
 * - `cells`: so many cells, each with two colors of its own, from a seed
 * - `take`: a screen with so many lines of history, and meanwhile the text after it is printed
 * - `open`: a screen as a phone asks for it, after the redraw that follows a change of size
 * - `phone`: the last screen and all that was sent since, on a terminal of its own
 */
type SeedStep =
  | ['lines', string, number]
  | ['cells', number, number]
  | ['resize', number, number]
  | ['take', number | null, string]
  | ['open']
  | ['wait', number]
  | ['phone'];

const SESSION = 's';
const realImmediate = setImmediate;

const cellsOf = (seed: number, count: number): string => {
  const next = numbers(seed);
  const color = () => `${next(256)};${next(256)};${next(256)}`;
  return Array.from({ length: count }, () => `\x1b[38;2;${color()};48;2;${color()}m${String.fromCharCode(48 + next(75))}`).join('');
};

async function drive(size: [number, number], steps: SeedStep[]): Promise<unknown[]> {
  const log: unknown[][] = [];
  const sent: { data: string; end: number }[] = [];
  let taken = { frame: '', barrierOffset: 0 };
  let now = size;
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: Date.parse('2026-01-01T00:00:00.000Z') });
  // The emulator reads what it was given on timers of no length. Those run by themselves, and the clock stands still.
  const mocked = globalThis.setTimeout;
  globalThis.setTimeout = ((run: () => void, delay?: number) => (delay ? mocked(run, delay) : realImmediate(run))) as typeof setTimeout;
  const rest = async (): Promise<void> => {
    for (let turn = 0; turn < 3; turn += 1) {
      await new Promise((resolve) => { realImmediate(resolve); });
    }
  };
  const finish = async <Answer>(work: Promise<Answer>): Promise<Answer> => {
    let isDone = false;
    const done = work.finally(() => { isDone = true; });
    for (let turn = 0; !isDone; turn += 1) {
      if (turn > 10_000) throw new Error('a wait that only the clock ends: the case has to wait longer');
      await rest();
    }
    return done;
  };
  const manager = new PtyBufferManager({
    onFlush: (_, data, end) => { sent.push({ data, end }); log.push(['sent', digest(data), data.length, end]); },
    onDrain: () => { throw new Error('a phone takes nothing away'); },
  });
  const note = (seed: { frame: string; barrierOffset: number }): void => {
    taken = seed;
    // What it takes in a message, before it is packed.
    const bytes = Buffer.byteLength(JSON.stringify(seed.frame), 'utf8');
    log.push(['seed', digest(seed.frame), seed.frame.length, bytes, seed.barrierOffset]);
  };
  try {
    manager.initSession(SESSION, '', ...size);
    const opening: Promise<void>[] = [];
    for (const step of steps) {
      if (step[0] === 'lines') manager.onData(SESSION, Array.from({ length: step[2] }, (_, index) => step[1].replaceAll('#', String(index))).join(''));
      else if (step[0] === 'cells') manager.onData(SESSION, cellsOf(step[1], step[2]));
      else if (step[0] === 'resize') {
        now = [step[1], step[2]];
        // The original's emulator is behind, and a size reaches what it has not read yet as well.
        await finish(manager.getSeedFrame(SESSION));
        manager.onResize(SESSION, ...now);
      } else if (step[0] === 'take') {
        const seed = manager.getSeedFrame(SESSION, step[1] ?? undefined);
        if (step[2]) manager.onData(SESSION, step[2]);
        note(await finish(seed));
      } else if (step[0] === 'open') {
        opening.push(manager.waitForResizeRepaint(SESSION).then(() => manager.getSeedFrame(SESSION)).then(note));
        await rest();
      } else if (step[0] === 'wait') {
        for (let elapsed = 0; elapsed < step[1]; elapsed += 1) {
          mock.timers.tick(1);
          await rest();
        }
      } else {
        const phone = new HeadlessFrameBuffer(...now);
        phone.write(taken.frame);
        for (const { data, end } of sent) {
          const isAfter = end - data.length >= taken.barrierOffset;
          if (end > taken.barrierOffset) phone.write(isAfter ? data : data.slice(data.length - (end - taken.barrierOffset)));
        }
        const whole = await finish(phone.serialize());
        log.push(['phone', digest(whole), whole.length, phone.screenRows().filter(Boolean).slice(-4).map((row) => row.slice(0, 12))]);
        phone.dispose();
      }
    }
    await finish(Promise.all(opening));
    return log;
  } finally {
    manager.removeSession(SESSION);
    globalThis.setTimeout = mocked;
    mock.timers.reset();
  }
}

const CLEAR = '\x1b[2J\x1b[H';
/** Colors, two alphabets, an emoji, and a line longer than a phone is wide. */
const STYLED = '\x1b[1;32m#\x1b[0m \x1b[38;5;208mread\x1b[39m src/file-#.rs \x1b[4m中文字\x1b[24m ✅ \x1b[48;2;20;30;40mthe tests of part # pass\x1b[0m and the next one begins at once\r\n';
const PLAIN = 'line # of the build\r\n';
/** One screen of a full screen program, whose top line is written only once. */
const FRAME = `\x1b[?1049h\x1b[?1000;1006;2004h${CLEAR}\x1b[7m agent \x1b[0m static title\x1b[3;1H> ask`;
const repaint = (text: string): string => `\x1b[?2026h${CLEAR}\x1b[7m agent \x1b[0m ${text}\x1b[3;1H> ask\x1b[?2026l`;

const cases: [size: [number, number], steps: SeedStep[]][] = [
  // A long session whose history is full, and goes on.
  [[120, 30], [['lines', STYLED, 1400], ['take', null, ''], ['wait', 20], ['phone'], ['lines', STYLED, 300], ['wait', 20], ['phone'], ['take', null, ''], ['phone']]],
  [[120, 30], [['lines', PLAIN, 499], ['take', null, ''], ['lines', PLAIN, 31], ['take', null, ''], ['lines', PLAIN, 1], ['take', null, ''], ['wait', 20], ['phone']]],
  [[60, 20], [['lines', STYLED, 900], ['take', null, 'more\r\n'], ['wait', 20], ['phone']]],
  // A full screen program over a full history.
  [[120, 30], [['lines', STYLED, 700], ['lines', FRAME, 1], ['wait', 20], ['take', null, '\x1b[5;1Hanswer'], ['wait', 20], ['phone'], ['lines', '\x1b[?1049l', 1], ['take', null, ''], ['wait', 20], ['phone']]],
  // A screen too long for one message, then with less history, and by itself. 320 lines are what the bridge asks for
  // after a first screen of this length. `read-stream-shrink` of `mobile-bridge` holds that rule.
  [[200, 50], [['cells', 1, 120_000], ['take', null, ''], ['take', 320, ''], ['take', 0, ''], ['wait', 60], ['phone']]],
  [[200, 50], [['cells', 2, 120_000], ['take', null, 'a'], ['take', 320, 'b'], ['take', 0, 'c'], ['wait', 60], ['phone']]],
  // Right after the phone changed the size: redrawn at once, late, without a clear, not at all, and changed twice.
  [[120, 30], [['lines', STYLED, 700], ['lines', FRAME, 1], ['wait', 20], ['resize', 60, 20], ['open'], ['wait', 5], ['lines', repaint('narrow'), 1], ['wait', 40], ['phone']]],
  [[120, 30], [['lines', FRAME, 1], ['wait', 20], ['resize', 60, 20], ['open'], ['lines', '\x1b[Hspin', 1], ['wait', 90], ['lines', repaint('late'), 1], ['wait', 40], ['phone']]],
  [[120, 30], [['lines', FRAME, 1], ['wait', 20], ['resize', 60, 20], ['open'], ['wait', 30], ['lines', '\x1b[H\x1b[Kno clear', 1], ['wait', 200], ['phone']]],
  [[120, 30], [['lines', FRAME, 1], ['wait', 20], ['resize', 60, 20], ['open'], ['wait', 420], ['phone']]],
  [[120, 30], [['lines', FRAME, 1], ['wait', 20], ['resize', 60, 20], ['wait', 10], ['resize', 50, 25], ['open'], ['lines', repaint('first'), 1], ['wait', 30], ['lines', repaint('second'), 1], ['wait', 100], ['phone']]],
  // The same for a shell, whose history is laid out again, and back to the size of the desktop.
  [[120, 30], [['lines', STYLED, 800], ['wait', 60], ['resize', 60, 20], ['open'], ['wait', 80], ['phone'], ['lines', STYLED, 40], ['wait', 20], ['resize', 120, 30], ['open'], ['wait', 80], ['phone']]],
  // Output that comes while the screen is taken, with some before it that nobody was sent yet. One batch then lies
  // on both sides of the screen.
  [[60, 20], [['lines', STYLED, 30], ['take', null, 'while it was taken ✅\r\n'], ['lines', PLAIN, 3], ['wait', 20], ['phone']]],
  // Kept from 0.74.0: a screen taken in the middle of an escape code has only its first half behind it, so the phone
  // prints the other half as text.
  [[60, 20], [['lines', 'ab\x1b[3', 1], ['take', null, '1mred\x1b[0m\r\n'], ['wait', 20], ['phone']]],
  [[60, 20], [['lines', 'x', 300_000], ['take', null, 'y'.repeat(50)], ['wait', 60], ['phone']]],
  [[60, 20], [['lines', PLAIN, 5], ['wait', 20], ['take', null, FRAME], ['wait', 20], ['phone']]],
];

export default {
  'phone-seeds': { call: drive, inputs: cases },
};
