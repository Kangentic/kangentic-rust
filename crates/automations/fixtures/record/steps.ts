// Runs lists of calls on the original and records, for each call, what it asked of the app around it and what came
// back. `src/tests/bench.rs` has the same for the port.
import { mock } from 'node:test';

export const NOW = '2026-12-23T09:08:07.654Z';

/** A method and its arguments. `tick` lets that many milliseconds pass. */
export type Call = [method: string, ...values: unknown[]];
export type Log = (event: unknown[]) => void;
export type Methods = Record<string, (...values: never[]) => unknown>;

/** Plain data with its keys in order, without what is undefined. */
export function sorted(value: unknown): unknown {
  if (value instanceof Map) return sorted(Object.fromEntries(value));
  if (value instanceof Set) return [...value].map(sorted);
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object') return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined);
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

export const textOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

const realImmediate = setImmediate;
/** Lets every promise that can settle do so. */
export const settle = async () => {
  for (let turn = 0; turn < 16; turn += 1) await new Promise((resolve) => { realImmediate(resolve); });
};

/** `app` makes the methods of one list, and may give one named `end` that is called after it. */
function runner<World>(app: (world: World, log: Log) => Methods) {
  return async (world: World, calls: Call[]) => {
    mock.timers.reset();
    mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: Date.parse(NOW) });
    let events: unknown[] = [];
    // What calls answered, by the number of the call.
    let answers: Array<[number, unknown]> = [];
    const log: Log = (event) => { events.push(sorted(JSON.parse(JSON.stringify(sorted(event))))); };
    const methods = app(world, log);
    const recorded: unknown[] = [];
    const isOurs = (error: unknown) => error instanceof TypeError || error instanceof ReferenceError;
    let broken: unknown;
    for (const [index, [method, ...values]] of calls.entries()) {
      events = [];
      answers = [];
      const say = (event: unknown[]) => { answers.push([index, sorted(JSON.parse(JSON.stringify(sorted(event))))]); };
      const answered = (answer: unknown) => { say(answer === undefined || answer === null ? ['done', index] : ['answer', index, answer]); };
      const failed = (error: unknown) => {
        if (isOurs(error)) broken ??= error;
        say(['threw', index, textOf(error)]);
      };
      if (method === 'tick') mock.timers.tick(Number(values[0]));
      else {
        try {
          const answer = methods[method](...(values as never[]));
          if (answer instanceof Promise) answer.then(answered, failed);
          else if (answer !== undefined) answered(answer);
        } catch (error) {
          failed(error);
        }
      }
      await settle();
      if (broken) throw broken;
      // Which of two promises settles first is Node's own order, so the answers come last.
      recorded.push([...events, ...answers.sort(([left], [right]) => left - right).map(([, event]) => event)]);
    }
    // What it still asks from here on belongs to no call.
    events = [];
    methods.end?.();
    await settle();
    return recorded;
  };
}

/** A recording of lists of calls, each in a world of its own. */
export const scenarios = <World>(app: (world: World, log: Log) => Methods, inputs: Array<[World, Call[]]>) => ({ call: runner(app), inputs, now: NOW, files: {} });
