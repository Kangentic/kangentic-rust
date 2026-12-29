/**
 * A still frame of the web demo (`still=1`) is the one a poster is shot from, so it has to draw the same whenever it is
 * looked at. `demo/boot.js` stops its clock and lets a terminal's cursor blink out once. It is a classic script, so the
 * two parts are lifted out of it and run in node:vm, with a clock and timers that the test moves.
 */
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { describe, expect, it } from 'vitest';

const REPO_ROOT = path.resolve(__dirname, '..', '..');
const BOOT = fs.readFileSync(path.join(REPO_ROOT, 'demo', 'boot.js'), 'utf8');

/** The text from `start` up to (not including) `end`, failing loudly when either marker moved. */
function between(start: string, end: string): string {
  const from = BOOT.indexOf(start);
  const to = BOOT.indexOf(end, from);
  if (from < 0 || to < 0) throw new Error(`could not lift ${start} .. ${end} out of boot.js`);
  return BOOT.slice(from, to);
}

interface Timer {
  callback: (...given: unknown[]) => void;
  wait: number;
  given: unknown[];
}

function openFrame() {
  const timers: Timer[] = [];
  const page = {
    nativeNow: 0,
    document: { readyState: 'loading' },
    setTimeout: (callback: Timer['callback'], wait: number, ...given: unknown[]): number => timers.push({ callback, wait, given }),
  };
  const context = vm.createContext(page);
  vm.runInContext('var window = globalThis; Date.now = function () { return nativeNow; };', context);
  vm.runInContext(between('var DEMO_CLOCK_START', '(function forgetAppStorage'), context);
  return {
    page,
    /** What `still=1` adds. */
    holdStill: (): void => { vm.runInContext(between('clockStands = true;', 'var nativeAnimate'), context); },
    now: (): number => vm.runInContext('new Date().getTime()', context) as number,
    /** Runs what waits, and what that sets, up to a number that a cursor that never stops would pass. */
    runTimers: (): void => {
      for (let run = 0; run < 20; run += 1) {
        const timer = timers.shift();
        timer?.callback(...timer.given);
      }
    },
  };
}

describe('the clock of a frame', () => {
  it('runs in a frame that moves', () => {
    const frame = openFrame();
    const opened = frame.now();
    frame.page.nativeNow = 60_000;
    expect(frame.now() - opened).toBe(60_000);
  });

  it('stands in a still, a little later for the app than for the sample install', () => {
    const frame = openFrame();
    frame.holdStill();
    const made = frame.now();
    frame.page.nativeNow = 60_000;
    expect(frame.now()).toBe(made);

    frame.page.document.readyState = 'interactive';
    const shown = frame.now();
    frame.page.nativeNow = 120_000;
    expect(frame.now()).toBe(shown);
    // A limit that the sample install says resets in 2h 10m reads 2h 9m to the app.
    expect(shown).toBeGreaterThan(made);
    expect(shown - made).toBeLessThan(60_000);
  });
});

describe('a terminal\'s cursor in a still', () => {
  const blinkSource = fs.readFileSync(path.join(REPO_ROOT, 'crates', 'libraries', 'terminal-view', 'src', 'draw', 'blink.rs'), 'utf8');
  /** How long the terminal waits from one blink to the next. `boot.js` knows a blink by it. */
  const interval = Number(/const INTERVAL: f64 = ([\d.]+);/.exec(blinkSource)?.[1]);

  it('blinks out once and does not come back, also when it moved meanwhile', () => {
    expect(interval).toBeGreaterThan(0);
    const frame = openFrame();
    frame.holdStill();
    const drawn: unknown[] = [];
    const blink = (): void => { drawn.push('blink'); frame.page.setTimeout(blink, interval); };
    frame.page.setTimeout(blink, interval);
    frame.runTimers();
    expect(drawn).toEqual(['blink']);

    // A cursor that moved waits out the rest of its time, and then blinks on.
    drawn.length = 0;
    const rest = (): void => { drawn.push('rest'); frame.page.setTimeout(blink, interval); };
    frame.page.setTimeout(() => { drawn.push('blink'); frame.page.setTimeout(rest, interval / 2); }, interval);
    frame.runTimers();
    expect(drawn).toEqual(['blink', 'rest']);

    // Every other wait is the page's own, before and after a blink.
    drawn.length = 0;
    frame.page.setTimeout((word: unknown) => { drawn.push(word); }, interval / 2, 'other');
    frame.runTimers();
    expect(drawn).toEqual(['other']);
  });
});
