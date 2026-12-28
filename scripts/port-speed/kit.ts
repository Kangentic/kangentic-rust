// The original's half of scripts/port-speed.mjs. crates/port-tools/speed-kit is the port's, and the two measure in the
// same steps. This half warms up for longer, because V8 compiles what runs often while it runs.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const [folder, only] = process.argv.slice(2);
const cyclesPerMicrosecond = Number(process.env.PORT_SPEED_CYCLES ?? 1000);

// The originals write to the app's data folder, so started by hand they would write to the real one.
const { PORT_SPEED_HOME: home, HOME, APPDATA, XDG_CONFIG_HOME, KANGENTIC_DATA_DIR } = process.env;
if (!home || HOME !== home || APPDATA !== home || XDG_CONFIG_HOME || KANGENTIC_DATA_DIR) throw new Error('start this with node scripts/port-speed.mjs, which gives it a data folder of its own');

/** The processor time of this whole process in microseconds, collecting garbage and compiling included. Only Windows
 * tells it: elsewhere this is the clock on the wall, as in the port's half. */
const processorTime = ((): (() => number) => {
  if (process.platform !== 'win32') return () => performance.now() * 1000;
  const koffi = createRequire(path.join(process.env.PORT_SPEED_ROOT ?? '.', 'package.json'))('koffi');
  const kernel32 = koffi.load('kernel32.dll');
  const cyclesOf = kernel32.func('int QueryProcessCycleTime(intptr_t, void *)');
  const ownHandle = -1;
  const cycles = Buffer.alloc(8);
  return () => { cyclesOf(ownHandle, cycles); return Number(cycles.readBigUInt64LE(0)) / cyclesPerMicrosecond; };
})();

const WARM_UP = 300;
const SAMPLE = 200;
/** The most calls between two readings of the clock. A case that uses up its input holds that many of them at once. */
const GROUP = 5000;
const GROUP_MADE = 32;
/** How long a group should take, because reading the clock takes some microseconds. */
const GROUP_MILLISECONDS = 0.3;

let held: unknown;
const keep = (value: unknown): void => { held = value; };
const print = (line: object): void => { process.stdout.write(`@speed ${JSON.stringify(line)}\n`); };
const runs = (name: string): boolean => !only || name.includes(only);
const memory = (): number => { const { heapUsed, external } = process.memoryUsage(); return heapUsed + external; };

export const inputFolder = folder;
export const read = (name: string): string => fs.readFileSync(path.join(folder, name), 'utf8');

/** Work that uses up what `make` gives it. Making it is not counted. */
export const caseFrom = <Input, Result>(name: string, make: () => Input | Promise<Input>, work: (input: Input) => Result, answer: (result: Awaited<Result>) => string): Promise<void> => measure(name, GROUP_MADE, make, work, answer);

async function measure<Input, Result>(name: string, most: number, make: () => Input | Promise<Input>, work: (input: Input) => Result, answer: (result: Awaited<Result>) => string): Promise<void> {
  if (!runs(name)) return;
  let result = work(await make());
  const waits = result instanceof Promise;
  if (waits) result = await result as Awaited<Result>;
  const said = answer(result as Awaited<Result>);
  // The first call is slow, so later ones say how many make a group.
  let milliseconds = 0;
  for (let index = 0; index < 5; index += 1) {
    const input = await make();
    const started = performance.now();
    keep(waits ? await work(input) : work(input));
    milliseconds = performance.now() - started;
    if (milliseconds > GROUP_MILLISECONDS) break;
  }
  const group = Math.min(most, Math.max(1, Math.floor(GROUP_MILLISECONDS / Math.max(milliseconds, 1e-4))));

  const run = async (long: number): Promise<{ times: number; wall: number; processor: number }> => {
    let times = 0;
    let wall = 0;
    let processor = 0;
    const ends = performance.now() + long * 4;
    while ((wall < long && performance.now() < ends) || times === 0) {
      const made: Input[] = [];
      for (let index = 0; index < group; index += 1) made.push(await make());
      const before = processorTime();
      const started = performance.now();
      // Waiting costs a turn of the queue, so only what gives a promise is waited for.
      if (waits) for (const one of made) keep(await work(one));
      else for (const one of made) keep(work(one));
      wall += performance.now() - started;
      processor += processorTime() - before;
      times += group;
    }
    return { times, wall, processor };
  };
  await run(WARM_UP);
  const { times, wall, processor } = await run(SAMPLE);

  // V8 does not count what it allocates. What one call leaves behind before a collection is the nearest thing.
  const last = await make();
  globalThis.gc?.();
  const before = memory();
  keep(waits ? await work(last) : work(last));
  const bytes = memory() - before;
  print({ name, times, processor: processor / times, wall: (wall * 1000) / times, bytes: bytes > 0 ? bytes : null, answer: said });
}

/** Work that can be done again and again. */
export const speedCase = <Result>(name: string, work: () => Result, answer: (result: Awaited<Result>) => string): Promise<void> => measure(name, GROUP, () => undefined, () => work(), answer);

/** Work an app does once, at its start. Nothing warms it up. */
export async function once<Result>(name: string, work: () => Result, answer: (result: Awaited<Result>) => string): Promise<void> {
  if (!runs(name)) return;
  const before = processorTime();
  const started = performance.now();
  const result = await work();
  const wall = performance.now() - started;
  print({ name, times: 1, processor: processorTime() - before, wall: wall * 1000, bytes: null, answer: answer(result) });
}

/** Keeps the last result from being thrown away by the compiler. */
export const lastResult = (): unknown => held;
