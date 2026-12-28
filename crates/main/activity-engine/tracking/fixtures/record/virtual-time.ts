// A clock the recordings move by hand. `mock.timers` sets the time to the end of a tick before it runs what
// was due on the way, so a timer would read a later time than it has in the app.
import { mock } from 'node:test';

interface Timer {
  id: number;
  runAt: number;
  period: number | null;
  callback: (...values: unknown[]) => void;
}

const GLOBALS = ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] as const;

export class VirtualTime {
  now = 0;
  /** How far the time of day is ahead of the timers, which do not know that somebody set the clock. */
  private ahead = 0;
  private nextId = 0;
  private timers: Timer[] = [];

  private readonly set = (callback: Timer['callback'], delay: number | undefined, repeats: boolean) => {
    const wait = Math.max(1, delay ?? 1);
    const timer: Timer = { id: (this.nextId += 1), runAt: this.now + wait, period: repeats ? wait : null, callback };
    this.timers.push(timer);
    const handle = { timer, unref: () => handle, ref: () => handle, hasRef: () => true };
    return handle;
  };

  private readonly clear = (handle: { timer: Timer } | undefined | null) => {
    if (handle) this.timers = this.timers.filter((timer) => timer !== handle.timer);
  };

  /** Runs what is due up to `milliseconds` from now, each at its own time, in the order it was set. */
  advance(milliseconds: number): void {
    const end = this.now + milliseconds;
    while (this.runNext(end));
    this.moveTo(end);
  }

  /** The same for an original that waits on promises between its timers. */
  async advanceAsync(milliseconds: number): Promise<void> {
    const end = this.now + milliseconds;
    await settle();
    while (this.runNext(end)) await settle();
    this.moveTo(end);
  }

  private runNext(end: number): boolean {
    const due = this.timers.filter((timer) => timer.runAt <= end).sort((left, right) => left.runAt - right.runAt || left.id - right.id)[0];
    if (!due) return false;
    this.moveTo(Math.max(this.now, due.runAt));
    if (due.period === null) this.timers = this.timers.filter((timer) => timer !== due);
    due.callback();
    if (due.period !== null && this.timers.includes(due)) {
      due.runAt = this.now + due.period;
      due.id = this.nextId += 1;
    }
    return true;
  }

  /** Sets the time of day forward or back. No timer runs sooner or later for it. */
  jump(milliseconds: number): void {
    this.ahead += milliseconds;
    this.moveTo(this.now);
  }

  private moveTo(time: number): void {
    this.now = time;
    mock.timers.setTime(time + this.ahead);
  }

  install(): () => void {
    mock.timers.enable({ apis: ['Date'], now: 0 });
    const real = GLOBALS.map((name) => globalThis[name]);
    const stand = {
      setTimeout: (callback: Timer['callback'], delay?: number) => this.set(callback, delay, false),
      setInterval: (callback: Timer['callback'], delay?: number) => this.set(callback, delay, true),
      clearTimeout: this.clear,
      clearInterval: this.clear,
    };
    Object.assign(globalThis, stand);
    return () => {
      GLOBALS.forEach((name, index) => Object.assign(globalThis, { [name]: real[index] }));
      mock.timers.reset();
    };
  }
}

/** Lets every promise that can go on do so. */
export async function settle(): Promise<void> {
  for (let turn = 0; turn < 50; turn += 1) await Promise.resolve();
}

/** Runs `body` on a clock of its own that starts at 0. */
export function withTime<T>(body: (time: VirtualTime) => T): T {
  const time = new VirtualTime();
  const restore = time.install();
  try {
    return body(time);
  } finally {
    restore();
  }
}
