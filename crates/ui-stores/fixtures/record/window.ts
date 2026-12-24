/**
 * The window the originals run in. Import this before any original: some of them read `window` while they
 * load.
 *
 * Every call to the main process goes to `main.call`, which a scenario sets. Outside a scenario it answers
 * nothing.
 */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

export const main: { call: (name: string, args: unknown[]) => unknown; note: (...entry: unknown[]) => void } = {
  call: () => undefined,
  note: () => undefined,
};

type Listener = (...event: unknown[]) => void;
/** Who listens to each push of the main process. */
export const listeners = new Map<string, Set<Listener>>();
function listen(name: string, listener: Listener): () => void {
  const known = listeners.get(name) ?? new Set();
  listeners.set(name, known.add(listener));
  return () => { known.delete(listener); };
}

const group = (groupName: string) => new Proxy({}, {
  get: (_target, method) => (...args: unknown[]) => {
    // Which window this is. The main one, and no call a store makes.
    if (method === 'getDescriptor') return null;
    const name = `${groupName}.${String(method)}`;
    return /^on[A-Z]/.test(String(method)) ? listen(name, args[0] as Listener) : main.call(name, args);
  },
});
const groups = new Map<string, unknown>();
const electronAPI = new Proxy({}, {
  get: (_target, name) => {
    if (name === 'platform') return 'win32';
    const key = String(name);
    if (!groups.has(key)) groups.set(key, group(key));
    return groups.get(key);
  },
});

/** A field in the settings panel that has the focus, always. */
class Field {
  closest(): this { return this; }
  blur(): void { main.note('blur'); }
}
/** The classes of the document. A scenario starts with none. */
export const painted = new Set<string>();
/** What the settings do to the document: `paint` names the theme it was given, and `unpaint` the one it lost. Dark has no class. */
const classList = {
  forEach: (each: (name: string) => void) => { [...painted].forEach(each); },
  add: (name: string) => { painted.add(name); main.note('paint', name.slice('theme-'.length)); },
  remove: (name: string) => { painted.delete(name); main.note('unpaint', name.slice('theme-'.length)); },
  toggle: (_name: string, off: boolean) => { main.note('motion', !off); },
};
Object.assign(globalThis, {
  window: globalThis,
  electronAPI,
  location: { hash: '', search: '' },
  HTMLElement: Field,
  document: { activeElement: new Field(), documentElement: { classList } },
});
Object.defineProperty(globalThis, 'localStorage', { value: { setItem: (key: string, value: string) => { main.note('remember', key, value); } } });

// An action nobody waits for can fail with nobody told. The app goes on, and so does the recording.
process.on('unhandledRejection', () => undefined);

export const START = Date.parse('2026-05-01T08:00:00.000Z');

/** Timers a scenario moves by hand. */
export const timers = {
  now: START,
  next: 1,
  waiting: new Map<number, { due: number; run: () => void }>(),
  reset(): void {
    this.now = START;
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
