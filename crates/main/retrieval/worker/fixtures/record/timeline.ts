// A clock that moves on 7 ms with each piece of timed work, and jumps to the first timer when nothing else is left to do.
// It notes both, so a recording holds the order of all work and the length of every rest.
import { onTimedWork } from '../../../../../../src/main/diagnostics/event-loop-lag';

const WORK_MS = 7;
/** Turns of the event loop in which everything that waits for no timer is done. */
const TURNS = 20;

// A recording may watch the turns the original takes. This clock's own are none of them.
const nextTurn = globalThis.setImmediate;

interface Timer { at: number; run: () => void }

export interface Timeline {
  trace: unknown[];
  /** Runs what is due until `done`, or until no timer is left. */
  run(done?: () => boolean): Promise<void>;
  advance(ms: number): void;
  /** Milliseconds since it began. */
  elapsed(): number;
}

/** `beforeSleep` is told the number of each timer, from 1. */
export async function onTimeline<Value>(work: (timeline: Timeline) => Promise<Value>, beforeSleep: (count: number) => void = () => undefined): Promise<Value> {
  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, now: Date.now };
  const start = Date.now();
  const timers: Timer[] = [];
  const trace: unknown[] = [];
  let elapsed = 0;
  let sleeps = 0;
  Date.now = () => start + elapsed;
  globalThis.setTimeout = ((run: () => void, ms = 0) => {
    sleeps += 1;
    trace.push(['sleep', ms]);
    beforeSleep(sleeps);
    const timer = { at: elapsed + Math.round(ms), run, unref: () => undefined };
    timers.push(timer);
    return timer;
  }) as never;
  globalThis.clearTimeout = ((timer: Timer) => {
    const index = timers.indexOf(timer);
    if (index >= 0) timers.splice(index, 1);
  }) as never;
  onTimedWork((label) => { trace.push(['work', label]); elapsed += WORK_MS; });
  const timeline: Timeline = {
    trace,
    advance: (ms) => { elapsed += ms; },
    elapsed: () => elapsed,
    async run(done = () => false) {
      for (;;) {
        for (let turn = 0; turn < TURNS; turn += 1) await new Promise((resolve) => { nextTurn(resolve); });
        if (done() || timers.length === 0) return;
        const first = timers.reduce((left, right) => (right.at < left.at ? right : left));
        timers.splice(timers.indexOf(first), 1);
        elapsed = Math.max(elapsed, first.at);
        first.run();
      }
    },
  };
  try {
    return await work(timeline);
  } finally {
    onTimedWork(null);
    Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout });
    Date.now = real.now;
  }
}
