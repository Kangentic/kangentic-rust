// The page the originals run in. Import this before any original: some of them read `window` while they
// load, such as `IS_MAC` in keybindings.ts.
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

export const electronAPI: Record<string, unknown> = { platform: 'win32' };

/** An element of the fake page, with just what the originals touch. */
export class FakeNode {
  attributes: Record<string, string> = {};
  children: FakeNode[] = [];
  parent: FakeNode | null = null;
  className = '';
  textContent = '';
  offsetWidth = 120;
  offsetHeight = 24;
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  setAttribute(name: string, value: string): void { this.attributes[name] = value; }
  append(...nodes: FakeNode[]): void {
    for (const node of nodes) {
      node.parent = this;
      this.children.push(node);
    }
  }
  remove(): void {
    if (this.parent) this.parent.children = this.parent.children.filter((child) => child !== this);
    this.parent = null;
  }
  contains(): boolean { return true; }
}

/** Whether this recorder made the page. One of another crate that takes an entry from here has its own by now. */
export const isOwnPage = !('window' in globalThis);

if (isOwnPage) {
  Object.assign(globalThis, {
    window: globalThis,
    electronAPI,
    Node: FakeNode,
    addEventListener: () => {},
    removeEventListener: () => {},
    matchMedia: () => ({ matches: false, addEventListener: () => {}, removeEventListener: () => {} }),
  });
}

// English, read from the code as the app does when a catalog has no entry.
if (isOwnPage) {
  i18n.setMessagesCompiler(compileMessage);
  i18n.loadAndActivate({ locale: 'en', messages: {} });
}

export interface FakeClock {
  /** Runs every timer that is due in the next `ms` milliseconds, in order. */
  advance(ms: number): void;
  /** The same, with everything that waits on a settled promise run after each timer. */
  advanceSettled(ms: number): Promise<void>;
  /** Draws a frame now: runs what asked for one, with everything a settled promise holds after each. */
  drawFrame(): Promise<void>;
  now(): number;
}

/** Runs `body` on a clock and timers that move only when it says so. */
export async function withClock<Result>(body: (clock: FakeClock) => Result | Promise<Result>): Promise<Result> {
  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, requestAnimationFrame: globalThis.requestAnimationFrame };
  let frames: ((time: number) => void)[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
  let now = 1000;
  let nextId = 0;
  const runDue = (end: number): boolean => {
    const due = [...timers].filter(([, timer]) => timer.at <= end).sort(([leftId, left], [rightId, right]) => left.at - right.at || leftId - rightId)[0];
    if (!due) return false;
    timers.delete(due[0]);
    now = Math.max(now, due[1].at);
    due[1].run();
    return true;
  };
  const clock: FakeClock = {
    now: () => now,
    advance: (ms) => {
      const end = now + ms;
      while (runDue(end));
      now = end;
    },
    advanceSettled: async (ms) => {
      const end = now + ms;
      while (runDue(end)) await settle();
      now = end;
    },
    drawFrame: async () => {
      const asked = frames;
      frames = [];
      for (const run of asked) {
        run(now);
        await settle();
      }
    },
  };
  Object.assign(globalThis, {
    setTimeout: (run: () => void, ms = 0) => { nextId += 1; timers.set(nextId, { at: now + ms, run }); return nextId; },
    clearTimeout: (id: number) => { timers.delete(id); },
    requestAnimationFrame: (run: (time: number) => void) => frames.push(run),
  });
  Object.defineProperty(performance, 'now', { configurable: true, value: () => now });
  try {
    return await body(clock);
  } finally {
    Object.assign(globalThis, real);
    delete (performance as unknown as Record<string, unknown>).now;
  }
}

/** Lets everything that waits on a settled promise run. */
export async function settle(): Promise<void> {
  for (let turn = 0; turn < 20; turn += 1) await Promise.resolve();
}
