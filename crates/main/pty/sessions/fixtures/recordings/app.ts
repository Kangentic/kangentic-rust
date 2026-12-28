// The parts of the app and of the computer that a story decides, and where it notes what the original does.
import { VirtualTime, settle } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { initAnalytics } from '../../../../../../src/main/analytics/analytics';
import { UmamiClient } from '../../../../../../src/main/analytics/umami';
import { setHostSchedulingGapSource, type HostSchedulingGap } from '../../../../../../src/main/pty/host/host-scheduling-gap';
import { outside, type Lookup } from './outside';

export const START = 1_700_000_000_000;

export interface Scene {
  time: VirtualTime;
  calls: unknown[][];
  log: (...entry: unknown[]) => void;
}

/** The steps that change what is around the session. */
export const aroundSteps = {
  /** What the computer says of its network from now on. The last lookup answers for all that follow. */
  network: (network: { offline?: boolean | 'throws'; lookups?: Lookup[] }) => { Object.assign(outside, { offline: network.offline ?? false, lookups: [...(network.lookups ?? [[null, 0]])] }); },
  /** Whether the terminal host ran. `null` is no host. */
  gap: (gap: HostSchedulingGap | null) => { setHostSchedulingGapSource(gap === null ? null : { mark: () => ({ tail: {}, seen: 0 }), since: () => gap }); },
  quit: () => { outside.isShuttingDown = true; },
};

/** What the recorder's files in memory lack: reading the start of one through a handle. */
const HANDLES = {
  open: (file: string) => {
    const bytes = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files.get(file.replaceAll('\\', '/'));
    if (!bytes) throw Object.assign(new Error('ENOENT: no such file or directory, open'), { code: 'ENOENT' });
    // `fs.promises` reads through the handle itself.
    return { bytes, read: (buffer: Buffer, offset: number, length: number, position: number) => bytes.copy(buffer, offset, position, position + length) };
  },
  read: (file: { bytes: Buffer }, buffer: Buffer, offset: number, length: number, position: number) => file.bytes.copy(buffer, offset, position, position + length),
  close: () => undefined,
};

/** Runs `body` on a clock of its own, with every log line, report and counted event noted. */
export async function scene(body: (scene: Scene) => Promise<void>): Promise<unknown[][]> {
  const time = new VirtualTime();
  const restore = time.install();
  const calls: unknown[][] = [];
  // As it is now: what a call hands out can change later.
  const log = (...entry: unknown[]) => { calls.push(JSON.parse(JSON.stringify([time.now - START, ...entry]))); };
  const real = { log: console.log, info: console.info, warn: console.warn, error: console.error, track: UmamiClient.prototype.track, telemetry: process.env.KANGENTIC_TELEMETRY };
  for (const [name, value] of Object.entries(HANDLES)) Object.defineProperty(Object.prototype, name, { configurable: true, writable: true, value });
  try {
    time.now = START;
    time.advance(0);
    Object.assign(outside, { isShuttingDown: false, offline: false, lookups: [[null, 0]], report: (...values: unknown[]) => log('report', ...values) });
    setHostSchedulingGapSource(null);
    process.env.KANGENTIC_TELEMETRY = '1';
    initAnalytics();
    const line = (...values: unknown[]) => log('log', values.map(String).join(' '));
    Object.assign(console, { log: line, info: line, warn: line, error: line });
    UmamiClient.prototype.track = (name?: string, props?: unknown) => { log('count', name, props); };
    await body({ time, calls, log });
    return calls;
  } finally {
    const { track, telemetry, ...lines } = real;
    Object.assign(console, lines);
    UmamiClient.prototype.track = track;
    if (telemetry === undefined) delete process.env.KANGENTIC_TELEMETRY;
    else process.env.KANGENTIC_TELEMETRY = telemetry;
    outside.report = () => undefined;
    setHostSchedulingGapSource(null);
    for (const name of Object.keys(HANDLES)) Reflect.deleteProperty(Object.prototype, name);
    restore();
  }
}

/** Lets even a long chain of promises come to its end. */
export async function rest(): Promise<void> {
  for (let turn = 0; turn < 6; turn += 1) await settle();
}

/** The same numbers in the same order for a seed. */
export function randomOf(seed: number) {
  let state = seed;
  const next = () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32;
  };
  return {
    chance: (share: number) => next() < share,
    pick: <T>(values: readonly T[]): T => values[Math.floor(next() * values.length)],
    between: (low: number, high: number) => low + Math.floor(next() * (high - low)),
  };
}
export type Random = ReturnType<typeof randomOf>;
