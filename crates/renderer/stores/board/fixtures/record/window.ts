/**
 * The window the originals run in. Import this before any original: some of them read `window` while they
 * load.
 *
 * Every call to the main process goes to `main.call`, which a scenario sets. Outside a scenario it answers
 * nothing.
 */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

export const main: {
  call: (name: string, args: unknown[]) => unknown;
  /** What the preload gives back at once, by its method. */
  facts: Record<string, unknown>;
} = { call: () => undefined, facts: {} };

const group = (groupName: string) => new Proxy({}, {
  get: (_target, method) => {
    const name = `${groupName}.${String(method)}`;
    return name in main.facts ? main.facts[name] : (...args: unknown[]) => main.call(name, args);
  },
});
const groups = new Map<string, unknown>();
const electronAPI = new Proxy({}, {
  get: (_target, name) => {
    if (name === 'platform') return (globalThis as { recordPlatform?: string }).recordPlatform ?? 'win32';
    const key = String(name);
    if (!groups.has(key)) groups.set(key, group(key));
    return groups.get(key);
  },
});
Object.assign(globalThis, { window: globalThis, electronAPI, location: { hash: '', search: '' } });

/** Timers a scenario moves by hand. */
export const timers = {
  now: Date.parse('2026-05-01T08:00:00.000Z'),
  next: 1,
  waiting: new Map<number, { due: number; run: () => void }>(),
  reset(): void {
    this.now = Date.parse('2026-05-01T08:00:00.000Z');
    this.next = 1;
    this.waiting.clear();
  },
  advance(milliseconds: number): void {
    const until = this.now + milliseconds;
    for (;;) {
      const due = [...this.waiting].filter(([, timer]) => timer.due <= until).sort(([, left], [, right]) => left.due - right.due)[0];
      if (!due) break;
      this.waiting.delete(due[0]);
      this.now = due[1].due;
      due[1].run();
    }
    this.now = until;
  },
};

// English, read from the code as the app does when a catalog has no entry.
i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });

const realImmediate = globalThis.setImmediate;
/** Lets every promise that can go on, go on. */
export async function settle(): Promise<void> {
  for (let round = 0; round < 3; round += 1) await new Promise<void>((resolve) => { realImmediate(resolve); });
}
