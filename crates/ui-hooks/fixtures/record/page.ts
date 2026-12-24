/**
 * The page the originals run in. Import this before any original: some of them read `window` while they load.
 *
 * Outside a scene, every call to the main process answers nothing.
 */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';
import { onPage, type FakePage, type OpenPage } from '../../../ui-helpers-board/fixtures/record/fake-page';

type Listener = (...values: unknown[]) => void;
type Call = { name: string; resolve: (value: unknown) => void; reject: (error: unknown) => void };

let call: (name: string, args: unknown[]) => unknown = () => undefined;
/** Who hears what the main process pushes, by the name of the method that asks for it. */
let pushes: Array<{ name: string; hear: Listener }> = [];
const follow = (name: string, hear: Listener) => {
  const known = { name, hear };
  pushes.push(known);
  return () => { pushes = pushes.filter((one) => one !== known); };
};
const group = (groupName: string) => new Proxy({}, {
  // Which window this is: the main one.
  get: (_target, method) => (...args: unknown[]) => (method === 'getDescriptor' ? null : /^on[A-Z]/.test(String(method)) ? follow(`${groupName}.${String(method)}`, args[0] as Listener) : call(`${groupName}.${String(method)}`, args)),
});
/** What a recording sets `platform` and `arch` to. */
export const computer = { platform: 'win32', arch: 'x64' };
const electronAPI = new Proxy({}, {
  get: (_target, name) => (name === 'platform' || name === 'arch' ? computer[name] : group(String(name))),
});

type Target = 'window' | 'document';
/** Who listens in the page, in the order they came. */
let listeners: Array<{ target: Target; name: string; listener: Listener; capture: boolean }> = [];
const eventTarget = (target: Target) => ({
  addEventListener: (name: string, listener: Listener, capture = false) => {
    const isKnown = listeners.some((known) => known.target === target && known.name === name && known.listener === listener && known.capture === capture);
    if (!isKnown) listeners.push({ target, name, listener, capture });
  },
  removeEventListener: (name: string, listener: Listener, capture = false) => {
    listeners = listeners.filter((known) => known.target !== target || known.name !== name || known.listener !== listener || known.capture !== capture);
  },
});
Object.assign(globalThis, {
  window: globalThis,
  electronAPI,
  location: { hash: '', search: '' },
  ...eventTarget('window'),
});
/** The document of a scene. A recording puts in it what its original reads. */
export const page: Record<string, unknown> = { activeElement: null, querySelector: () => null };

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

/** What a scene has to end. What ran outside one ends when the next one starts. */
export const endings: Array<() => void> = [];

/** Puts something in the place of globals until the scene ends. */
export function replaceGlobals(values: Record<string, unknown>): void {
  const before = Object.keys(values).map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
  endings.push(() => {
    for (const [name, known] of before) {
      if (known) Object.defineProperty(globalThis, name, known);
      else delete (globalThis as unknown as Record<string, unknown>)[name];
    }
  });
  for (const [name, value] of Object.entries(values)) Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
}

/** Opens the fake page of `ui-helpers-board` for the rest of the scene. */
export function openPage(data: FakePage): OpenPage {
  const globals = globalThis as unknown as Record<string, unknown>;
  const names = ['Node', 'Element', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'KeyboardEvent', 'innerWidth', 'innerHeight', 'getSelection', 'CSS', 'getComputedStyle'];
  replaceGlobals(Object.fromEntries(names.map((name) => [name, globals[name]])));
  return onPage(data, (opened) => opened);
}

export interface Scene {
  /** Writes a line down. A step's answer is the lines written during it. */
  note: (...line: unknown[]) => void;
  /** Tells the window's own listeners of an event. */
  dispatch: (name: string) => void;
  /** Sends an event down from the window to the document and up again, as a key or a button does. */
  send: (name: string, fields: Record<string, unknown>) => void;
  /** Tells who follows a push of the main process, by the name of the method. */
  push: (name: string, ...values: unknown[]) => void;
  /** Writes down who listens to keys and buttons. */
  noteListeners: () => void;
}
/** A step: its name, then its values. Besides those a play has, every scene knows `wait`, `answer` and `fail`. */
export type Step = [string, ...unknown[]];

/**
 * Plays steps on a clock that moves only with `['wait', ms]`, and gives the lines written down in each step.
 *
 * A call to the main process is a line `['call', name, ...arguments]` and waits for `['answer', name, value]` or
 * `['fail', name, message]`, the oldest call of that name first. A `message` of null throws a value that is no error.
 */
export async function play(steps: Step[], begin: (scene: Scene) => Record<string, (...values: never[]) => unknown>): Promise<unknown[]> {
  let lines: unknown[] = [];
  const waiting: Call[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
  let now = 0;
  let nextId = 0;
  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, warn: console.warn, performance: globalThis.performance, now: Date.now };
  const start = Date.now();
  const note = (...line: unknown[]): void => { lines.push(plain(line)); };
  const later = (run: () => void, delay = 0): number => { nextId += 1; timers.set(nextId, { at: now + delay, run }); return nextId; };
  const cancel = (id: number): void => { timers.delete(id); };
  for (const end of endings.splice(0)) end();
  listeners = [];
  pushes = [];
  Object.assign(globalThis, {
    setTimeout: later,
    clearTimeout: cancel,
    // A frame comes 16 ms after it was asked for.
    requestAnimationFrame: (run: (time: number) => void) => later(() => run(now), 16),
    cancelAnimationFrame: cancel,
    document: Object.assign(page, eventTarget('document')),
  });
  Object.defineProperty(globalThis, 'performance', { configurable: true, value: { now: () => now } });
  Date.now = () => start + now;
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
  const send = (name: string, fields: Record<string, unknown>): void => {
    let isStopped = false;
    const event = { type: name, ...fields, preventDefault: () => note('prevented'), stopPropagation: () => { isStopped = true; note('stopped'); } };
    for (const [target, capture] of [['window', true], ['document', true], ['document', false], ['window', false]] as const) {
      if (isStopped) return;
      for (const known of listeners.filter((one) => one.target === target && one.name === name && one.capture === capture)) known.listener(event);
    }
  };
  const noteListeners = (): void => {
    note('listeners', listeners.filter((known) => /^(key|pointer)/.test(known.name)).map((known) => `${known.target} ${known.name}${known.capture ? ' first' : ''}`).sort());
  };
  try {
    const actions = begin({ note, dispatch: (name) => { for (const known of [...listeners]) if (known.target === 'window' && known.name === name) known.listener(); }, send, noteListeners, push: (name, ...values) => { for (const known of [...pushes]) if (known.name === name) known.hear(...values); } });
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
    for (const end of endings.splice(0)) end();
    Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout, document: undefined });
    Object.defineProperty(globalThis, 'performance', { configurable: true, value: real.performance });
    Date.now = real.now;
    console.warn = real.warn;
    call = () => undefined;
  }
}
