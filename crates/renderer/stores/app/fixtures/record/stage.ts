/**
 * Plays a list of steps on the real stores and writes down, after each step, what the original did:
 *
 * - `log`: every call to the main process and every failure report, in order;
 * - `<store>`: the fields of a store that are another object or value than before the step, which is what
 *   makes a screen draw again;
 * - `settled`: the actions that finished, with what they gave back.
 *
 * `tests/recorded/play.rs` plays the same steps on the port. Both sides sort the keys of every object,
 * because the order a store writes them in says nothing. Where the order of a map does say something, the
 * store lists the field under `ordered`, and it is written as pairs. In a field under `rows`, an item that
 * is still the same object as before shows as `=<its key>`.
 */
import { listeners, main, painted, settle, timers } from './window';
import { deepMergeConfig } from '../../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../../src/shared/types';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';

export type Data = Record<string, unknown>;
type Action = (...args: never[]) => unknown;

/** A store a scenario acts on. */
export interface Part {
  store: { getState: () => object; getInitialState: () => object; setState: (state: never, replace?: never) => void };
  /** Fields that are maps, in the order they were filled. */
  ordered?: string[];
  /** Lists of objects whose identity counts, with the key that names one. */
  rows?: Record<string, string>;
  /** Fields that hold `true` for each key. */
  sets?: string[];
  /** Large objects, of which only the members that differ from before are written. */
  differences?: string[];
  /** Fields the port compares by content: the same content again is no change. */
  byContent?: string[];
  /** Actions that are functions of their own, not of the store. */
  actions?: Record<string, Action>;
  /** Forgets what the module remembers besides the state. */
  reset?: () => void;
}

export interface Scenario {
  about: string;
  /** What the stores hold when it starts, by store and field. */
  start?: Record<string, Data>;
  /** What the settings hold besides the defaults when it starts, project and global alike. */
  settings?: Data;
  /** Steps to where the scenario starts. What they do is not written down. */
  before?: Step[];
  /** Answers that come at once. A call that is not here waits for an `answer` or a `fail` step. */
  replies?: Data;
  steps: Step[];
}

export type Step =
  | { do: string; with?: unknown[] }
  /** `nth` picks among the calls of this name that wait, the oldest first. */
  | { answer: string; value?: unknown; nth?: number }
  /** With no `message`, nothing answers this call, the kind of failure the original reports itself. */
  | { fail: string; message?: string; nth?: number }
  /** Answers the oldest `config.get` and `config.getGlobal`, with these over the defaults. */
  | { settings: Data; global?: Data }
  /** The main process sends something by itself. The port is told by a call of the same name. */
  | { push: string; with: unknown[] }
  | { wait: number };

const settingsOf = (settings: Data): Data => deepMergeConfig(structuredClone(DEFAULT_CONFIG), settings) as unknown as Data;

const dataOf = (state: object): Data => Object.fromEntries(Object.entries(state).filter(([, value]) => typeof value !== 'function'));

/** Plain data with sorted keys. A function shows as text, an error as its message, and a field with no value is left out. */
export function plain(value: unknown): unknown {
  if (typeof value === 'function') return 'a function';
  if (value instanceof Error) return value.message;
  if (Array.isArray(value)) return value.map(plain);
  if (value instanceof Map) return new Map([...value].map(([key, member]) => [key, plain(member)]));
  if (value instanceof Set) return [...value].map(plain);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).filter(([, member]) => member !== undefined).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, plain(member)]));
}

function differences(value: Data, before: Data): Data {
  const keys = [...new Set([...Object.keys(value), ...Object.keys(before)])].sort();
  const text = (member: unknown) => JSON.stringify(plain(member) ?? null);
  return Object.fromEntries(keys.filter((key) => text(value[key]) !== text(before[key])).map((key) => [key, plain(value[key]) ?? null]));
}

function shown(part: Part, field: string, value: unknown, before: unknown): unknown {
  if (value === undefined || value === null) return null;
  if (part.differences?.includes(field)) return before ? differences(value as Data, before as Data) : plain(value);
  if (part.sets?.includes(field)) return Object.keys(value as object);
  if (part.ordered?.includes(field)) {
    const pairs = value instanceof Map ? [...value] : Object.entries(value as object);
    return pairs.map(([key, member]) => [key, plain(member)]);
  }
  const key = part.rows?.[field];
  if (key !== undefined && Array.isArray(value)) {
    const known = Array.isArray(before) ? before : [];
    return value.map((item) => (known.includes(item) ? `=${(item as Data)[key]}` : plain(item)));
  }
  return plain(value);
}

export function playOn(parts: Record<string, Part>) {
  return async (scenario: Scenario): Promise<unknown> => {
    let log: unknown[] = [];
    const settled: unknown[] = [];
    const waiting: { name: string; resolve: (value: unknown) => void; reject: (error: Error) => void }[] = [];
    const replies = scenario.replies ?? {};
    let nextId = 0;

    timers.reset();
    const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, Date, randomUUID: crypto.randomUUID };
    class HeldDate extends real.Date {
      constructor(...values: unknown[]) {
        super(...(values.length === 0 ? [timers.now] : values) as [number]);
      }
      static now(): number { return timers.now; }
    }
    Object.assign(globalThis, {
      setTimeout: (run: () => void, delay: number) => {
        const id = timers.next++;
        timers.waiting.set(id, { due: timers.now + (delay ?? 0), run });
        return id;
      },
      clearTimeout: (id: number) => { timers.waiting.delete(id); },
      Date: HeldDate,
    });
    crypto.randomUUID = (() => `id-${++nextId}`) as never;

    main.call = (name, args) => {
      const given = [...args];
      while (given.length > 0 && given.at(-1) === undefined) given.pop();
      log.push(['call', name, ...given.map((argument) => (argument === undefined ? null : plain(argument)))]);
      if (name in replies) return Promise.resolve(structuredClone(replies[name]));
      return new Promise((resolve, reject) => { waiting.push({ name, resolve, reject }); });
    };
    setRendererFailureSink((_error, tags, contexts) => { log.push(['report', tags.area, tags.op, ...Object.values(contexts.session_sync ?? {})]); });
    main.note = (...entry) => { log.push(entry); };
    for (const [name, part] of Object.entries(parts)) {
      part.reset?.();
      const settings = name === 'config' && scenario.settings ? { config: settingsOf(scenario.settings), globalConfig: settingsOf(scenario.settings) } : {};
      part.store.setState({ ...part.store.getInitialState(), ...settings, ...scenario.start?.[name] } as never, true as never);
    }
    log = [];
    painted.clear();

    const outcome: unknown[] = [];
    try {
      const before = scenario.before ?? [];
      for (const step of [...before, ...scenario.steps]) {
        const earlier = Object.fromEntries(Object.entries(parts).map(([name, part]) => [name, dataOf(part.store.getState())]));
        resetRendererFailureReports();
        settled.length = 0;
        if ('do' in step) {
          const [name, action] = step.do.split('.');
          const part = parts[name];
          const run = part?.actions?.[action] ?? (part?.store.getState() as Record<string, Action> | undefined)?.[action];
          if (!run) throw new Error(`no action ${step.do}`);
          const finish = (kind: string) => (value: unknown) => {
            settled.push([step.do, kind, kind === 'threw' ? (value as Error).message : plain(value) ?? null]);
          };
          try {
            const given = run(...((step.with ?? []) as never[]));
            if (given instanceof Promise) given.then(finish('gave'), finish('threw'));
            else finish('gave')(given);
          } catch (error) {
            finish('threw')(error);
          }
        } else if ('push' in step) {
          for (const listener of [...listeners.get(step.push) ?? []]) listener(...structuredClone(step.with));
        } else if ('wait' in step) {
          timers.advance(step.wait);
        } else if ('settings' in step) {
          for (const [name, settings] of [['config.get', step.settings], ['config.getGlobal', step.global ?? step.settings]] as const) {
            const call = waiting.find((waits) => waits.name === name);
            if (!call) throw new Error(`nothing waits for ${name} in "${scenario.about}"`);
            waiting.splice(waiting.indexOf(call), 1);
            call.resolve(settingsOf(settings));
          }
        } else {
          const name = 'answer' in step ? step.answer : step.fail;
          const call = waiting.filter((waits) => waits.name === name).at(step.nth ?? 0);
          if (!call) throw new Error(`nothing waits for ${name} in "${scenario.about}"`);
          waiting.splice(waiting.indexOf(call), 1);
          if ('answer' in step) call.resolve(structuredClone(step.value));
          else call.reject(new Error(`Error invoking remote method '${name}': ${step.message ?? `Error: No handler registered for '${name}'`}`));
        }
        await settle();
        const changed: Data = {};
        for (const [name, part] of Object.entries(parts)) {
          const fields = Object.entries(dataOf(part.store.getState())).filter(([field, value]) => (
            part.byContent?.includes(field) ? JSON.stringify(value) !== JSON.stringify(earlier[name][field]) : !Object.is(earlier[name][field], value)));
          if (fields.length > 0) changed[name] = Object.fromEntries(fields.sort(([left], [right]) => (left < right ? -1 : 1)).map(([field, value]) => [field, shown(part, field, value, earlier[name][field])]));
        }
        outcome.push({
          ...(log.length > 0 ? { log } : {}),
          ...changed,
          ...(settled.length > 0 ? { settled: [...settled] } : {}),
        });
        log = [];
      }
      outcome.splice(0, before.length);
    } finally {
      Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout, Date: real.Date });
      crypto.randomUUID = real.randomUUID;
      main.call = () => undefined;
      main.note = () => undefined;
      setRendererFailureSink(null);
    }
    return outcome;
  };
}

/** What each store holds before anything happened. */
export const startOf = (parts: Record<string, Part>) => (): unknown => Object.fromEntries(
  Object.entries(parts).map(([name, part]) => [name, Object.fromEntries(
    Object.entries(dataOf(part.store.getInitialState())).sort(([left], [right]) => (left < right ? -1 : 1)).map(([field, value]) => [field, shown(part, field, value, undefined)]),
  )]),
);
