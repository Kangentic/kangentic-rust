/**
 * The page the originals run in. Import this before any original: some of them read `window` while they load.
 *
 * Outside a scene, every call to the main process answers nothing.
 */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

type Listener = (...values: unknown[]) => void;
type Call = { name: string; resolve: (value: unknown) => void; reject: (error: unknown) => void };

let call: (name: string, args: unknown[]) => unknown = () => undefined;
const group = (groupName: string) => new Proxy({}, {
  // Which window this is: the main one.
  get: (_target, method) => (...args: unknown[]) => (method === 'getDescriptor' ? null : call(`${groupName}.${String(method)}`, args)),
});
/** What a recording sets `platform` and `arch` to. */
export const computer = { platform: 'win32', arch: 'x64' };
const electronAPI = new Proxy({}, {
  get: (_target, name) => (name === 'platform' || name === 'arch' ? computer[name] : group(String(name))),
});

const windowListeners = new Map<string, Set<Listener>>();
Object.assign(globalThis, {
  window: globalThis,
  electronAPI,
  location: { hash: '', search: '' },
  addEventListener: (name: string, listener: Listener) => { windowListeners.set(name, (windowListeners.get(name) ?? new Set()).add(listener)); },
  removeEventListener: (name: string, listener: Listener) => { windowListeners.get(name)?.delete(listener); },
});

// English, read from the code as the app does when a catalog has no entry.
i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });

/** Lets everything that waits on a settled promise run. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 40; turn += 1) await Promise.resolve();
}

/** The value with sorted keys, and without the ones that have no value. */
function plain(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(plain);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).filter(([, member]) => member !== undefined).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, plain(member)]));
}

export interface Scene {
  /** Writes a line down. A step's answer is the lines written during it. */
  note: (...line: unknown[]) => void;
  /** Tells the window's own listeners of an event. */
  dispatch: (name: string) => void;
}
/** A step: its name, then its values. Besides those a play has, every scene knows `wait`, `answer` and `fail`. */
export type Step = [string, ...unknown[]];

/**
 * Plays steps on a clock that moves only with `['wait', ms]`, and gives the lines written down in each step.
 *
 * A call to the main process is a line `['call', name, ...arguments]` and waits for `['answer', name, value]` or
 * `['fail', name, message]`, the oldest call of that name first. A `message` of null throws a value that is no error.
 */
export async function play(steps: Step[], start: (scene: Scene) => Record<string, (...values: never[]) => unknown>): Promise<unknown[]> {
  let lines: unknown[] = [];
  const waiting: Call[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
  let now = 0;
  let nextId = 0;
  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, warn: console.warn };
  const note = (...line: unknown[]): void => { lines.push(plain(line)); };
  windowListeners.clear();
  Object.assign(globalThis, {
    setTimeout: (run: () => void, delay = 0) => { nextId += 1; timers.set(nextId, { at: now + delay, run }); return nextId; },
    clearTimeout: (id: number) => { timers.delete(id); },
  });
  console.warn = () => { lines.push(['warning']); };
  call = (name, args) => {
    note('call', name, ...args);
    return new Promise((resolve, reject) => { waiting.push({ name, resolve, reject }); });
  };
  const take = (name: string): Call => {
    const index = waiting.findIndex((waits) => waits.name === name);
    if (index < 0) throw new Error(`nothing waits for ${name}`);
    return waiting.splice(index, 1)[0];
  };
  try {
    const actions = start({ note, dispatch: (name) => { for (const listener of [...windowListeners.get(name) ?? []]) listener(); } });
    const answers: unknown[] = [];
    for (const [name, ...values] of steps) {
      if (name === 'wait') {
        const end = now + (values[0] as number);
        for (;;) {
          const due = [...timers].filter(([, timer]) => timer.at <= end).sort(([leftId, left], [rightId, right]) => left.at - right.at || leftId - rightId)[0];
          if (!due) break;
          timers.delete(due[0]);
          now = due[1].at;
          due[1].run();
          await settle();
        }
        now = end;
      } else if (name === 'answer') {
        take(values[0] as string).resolve(structuredClone(values[1]));
      } else if (name === 'fail') {
        const message = values[1] as string | null;
        take(values[0] as string).reject(message === null ? 'refused' : new Error(message));
      } else {
        const action = actions[name];
        if (!action) throw new Error(`no step ${name}`);
        action(...(values as never[]));
      }
      await settle();
      answers.push(lines);
      lines = [];
    }
    return answers;
  } finally {
    Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout });
    console.warn = real.warn;
    call = () => undefined;
  }
}
