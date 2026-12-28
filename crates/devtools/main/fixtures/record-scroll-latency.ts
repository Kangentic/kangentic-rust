import type { HostRoundTripEvent, HostRoundTripReading } from '../../../../src/main/diagnostics/pty-round-trip-probe';
import type { RendererRoundTripEvent, RendererRoundTripReading } from '../../../../src/renderer/utils/scroll-latency-probe';
import { buildScrollLatencyReport, latencyStats } from '../../../../src/devtools/main/scroll-latency-report';
// @ts-expect-error The recorder exports these too.
import { cpuInWindow, parseDrive, syncWorkDelta, withinWindow } from '../../../../src/devtools/main/scroll-latency-route';

const SESSION = '0f4c2a18-session-a';
const OTHER = 'b';
const reading = (events: RendererRoundTripEvent[], more: Partial<RendererRoundTripReading> = {}): RendererRoundTripReading =>
  ({ armedAt: 0, armedUntil: 10_000, now: 10_000, events, droppedEvents: 0, ...more }) as RendererRoundTripReading;
const host = (events: HostRoundTripEvent[], more: Partial<HostRoundTripReading> = {}): HostRoundTripReading =>
  ({ armedAt: 0, armedUntil: 10_000, now: 10_000, events, flushTimers: [], eventLoopDelay: null, droppedEvents: 0, ...more }) as HostRoundTripReading;

type WindowRow = [at: number, stage: RendererRoundTripEvent['stage'], chars?: number, input?: 'mouse' | 'key'];
const seen = (rows: WindowRow[], sessionId = SESSION): RendererRoundTripEvent[] => rows.map(([at, stage, chars, input]) =>
  ({ at, sessionId, stage, ...(chars === undefined ? {} : { chars }), ...(input === undefined ? {} : { input }) }));
type HostRow = [at: number, stage: HostRoundTripEvent['stage'], chars: number, input?: 'mouse' | 'key'];
const held = (rows: HostRow[], sessionId = SESSION): HostRoundTripEvent[] => rows.map(([at, stage, chars, input]) =>
  ({ at, sessionId, stage, chars, ...(input === undefined ? {} : { [input]: true }) }));

/** Three reports 100 ms apart, each answered the same way, on two clocks. */
const answered = [0, 100, 200].flatMap((offset) => seen([
  [999 + offset, 'wheel'], [1000 + offset, 'report', 11], [1000 + offset, 'send', 11], [1060 + offset, 'arrive', 3000], [1062 + offset, 'parsed', 3000], [1070 + offset, 'painted'],
]));
const answering = [0, 100, 200].flatMap((offset) => held([
  [5000 + offset, 'write', 11, 'mouse'], [5040 + offset, 'data', 3000], [5056 + offset, 'flush', 3000],
]));
const inOrder = <Event extends { at: number }>(events: Event[]): Event[] => [...events].sort((left, right) => left.at - right.at);

/** The same numbers on every run, and no even spacing. */
function spread(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state * 48_271) % 2_147_483_647;
    return state / 2_147_483_647;
  };
}

/** Busy sessions, with answers in pieces, late flushes and inputs that overlap. */
function busy(seed: number, input: 'mouse' | 'key'): [RendererRoundTripReading, HostRoundTripReading] {
  const random = spread(seed);
  const windowEvents: RendererRoundTripEvent[] = [];
  const hostEvents: HostRoundTripEvent[] = [];
  for (const sessionId of [SESSION, OTHER]) {
    let at = 100 + random() * 20;
    for (let index = 0; index < 40; index++) {
      const first: WindowRow[] = input === 'key' ? [[at - random() * 60, 'key']] : [[at - random() * 130, 'wheel'], [at, 'report', 11]];
      const window: WindowRow[] = [...first, [at, 'send', 11, input]];
      const holder: HostRow[] = [[at + 1, 'write', 11, input]];
      let piece = at + 2 + random() * 40;
      for (let pieces = 1 + Math.floor(random() * 5); pieces > 0; pieces--) {
        const chars = Math.floor(random() * 4000);
        const flushed = piece + random() * 17;
        holder.push([piece, 'data', chars], [flushed, 'flush', chars]);
        window.push([flushed + 0.4, 'arrive', chars], [flushed + 0.9, 'parsed', chars], [flushed + 0.9 + random() * 16, 'painted']);
        piece += random() * 36;
      }
      if (random() < 0.1) holder.push([piece, 'pause', 0]);
      windowEvents.push(...seen(window, sessionId));
      hostEvents.push(...held(holder, sessionId));
      at += 10 + random() * 70;
    }
  }
  const timers = Array.from({ length: 45 }, (_, index) => ({ at: index, sessionId: SESSION, requestedMs: index % 4 === 0 ? 0 : 16, actualMs: 15 + random() * 18 }));
  return [
    reading(inOrder(windowEvents), { timeOrigin: 1_700_000_003_999.25, droppedEvents: 7 }),
    host(inOrder(hostEvents), { timeOrigin: 1_700_000_003_998.5, flushTimers: timers, droppedEvents: 3, eventLoopDelay: { samples: 9, meanMs: 1.2, p50Ms: 1.1, p99Ms: 16, maxMs: 31.5 } }),
  ];
}

type Report = [RendererRoundTripReading, HostRoundTripReading | null, string | null, 'mouse' | 'key'];
const frames = Array.from({ length: 40 }, (_, tick) => tick * 50);
const stats = (count: number, totalMs: number) => ({ count, totalMs, maxMs: totalMs, atLeastMs: {} });
const DRIVES: unknown[] = [
  null, 5, 'wheel', true, [], {},
  { kind: 'keys' }, { kind: 'keys', direction: 'up', ticks: 3 }, { kind: 'touch' },
  { direction: 'up' }, { direction: 'down', ticks: 2.5 }, { direction: 'left', ticks: 3.5 },
  { ticks: 0 }, { ticks: 9_999 }, { ticks: '20' }, { ticks: null },
  { intervalMs: 1 }, { intervalMs: 5_000, ticks: 500 }, { intervalMs: 5_000, settleMs: 30_000, ticks: 500, direction: 'up' }, { intervalMs: 33.3, ticks: 500, settleMs: 99_999 },
  { deltaY: -100 }, { deltaY: 12.5 }, { deltaY: 1e9 }, { settleMs: -1 },
];

export default {
  'latency-stats': {
    call: latencyStats,
    inputs: [[], [30, 10, 20, 40], [0.05], [1.25, 1.35, -0.05], ...[7, 20, 60, 100, 200, 700].map((length) => Array.from({ length }, (_, index) => ((index * 7919) % length) + 0.04))].map((values) => [values]),
  },
  'build-scroll-latency-report': {
    call: (window: RendererRoundTripReading, holder: HostRoundTripReading | null, sessionId: string | null, input: 'mouse' | 'key') =>
      buildScrollLatencyReport(window, holder, sessionId ?? undefined, input),
    inputs: [
      [reading(answered), host(answering), null, 'mouse'],
      [reading(answered, { timeOrigin: 1_700_000_003_999 }), host(answering, { timeOrigin: 1_700_000_000_000 }), null, 'mouse'],
      [reading(answered, { timeOrigin: 1_700_000_003_999 }), host(answering), null, 'mouse'],
      [reading(answered), host(answering.slice(3)), null, 'mouse'],
      [reading(answered), host(answering), null, 'key'],
      [reading(inOrder([...answered, ...seen([[1010, 'arrive', 10]], OTHER)])), host(inOrder([...answering, ...held([[5010, 'data', 10]], OTHER)])), SESSION, 'mouse'],
      [reading([]), host(held([[100, 'write', 11, 'mouse'], [103, 'data', 4000], [103.5, 'data', 4000], [109, 'data', 500], [200, 'data', 10]])), SESSION, 'mouse'],
      // The host flushed after the window had an answer, so it was another one.
      [reading(answered), host([0, 100, 200].flatMap((offset) => held([[5000 + offset, 'write', 11, 'mouse'], [5040 + offset, 'data', 3000], [5075 + offset * 0.1, 'flush', 3000]]))), null, 'mouse'],
      // An empty pair, the frame, then a short tail.
      [reading(seen([[100, 'send'], [103, 'arrive', 16], [103.2, 'parsed', 16], [107, 'painted'], [108, 'arrive', 4700], [108.5, 'parsed', 4700], [114, 'painted'], [125, 'arrive', 3]])), null, null, 'mouse'],
      // A redraw painted in halves, then one that came whole.
      [reading(seen([[100, 'send'], [102, 'arrive', 1000], [103, 'painted'], [103.5, 'painted'], [106, 'arrive', 1000], [120, 'painted'], [121, 'arrive', 1000], [130, 'painted'], [400, 'send'], [402, 'arrive', 3000], [410, 'painted']])), null, null, 'mouse'],
      [reading(seen([[100, 'send'], [102, 'arrive'], [103, 'painted'], [106, 'arrive']])), null, null, 'mouse'],
      [reading(seen([[100, 'send'], [116, 'send'], [150, 'arrive', 100]])), null, null, 'mouse'],
      [reading(seen([[100, 'send']])), null, null, 'mouse'],
      [reading(seen([[100, 'send', 1, 'mouse'], [105, 'arrive', 4000], [300, 'send', 1, 'key'], [302, 'arrive', 20], [302.2, 'parsed', 20], [306, 'painted']])),
        host(held([[1000, 'write', 11, 'mouse'], [1001, 'data', 4000], [1200, 'write', 1, 'key'], [1201, 'data', 20], [1201.1, 'flush', 20]])), SESSION, 'key'],
      [reading(seen([[100, 'key'], [150, 'key'], [300, 'send', 1, 'key'], [301, 'send', 1, 'key'], [303, 'arrive', 20], [303.2, 'parsed', 20], [304, 'arrive', 20], [304.2, 'parsed', 20], [310, 'painted']])), null, SESSION, 'key'],
      [reading(seen([[100, 'key'], [3200, 'send', 1, 'key'], [3202, 'arrive', 20]])), null, SESSION, 'key'],
      [reading(seen([[5, 'arrive', 120]], OTHER)), host([...held([[1, 'flush', 100]]), ...held([[2, 'flush', 50], [3, 'flush', 70], [4, 'pause', 0]], OTHER)]), null, 'mouse'],
      [reading(frames.flatMap((at) => [...seen([[at + 2, 'arrive', 10]]), ...(at < 500 || at >= 1300 ? seen([[at + 2, 'arrive', 10]], OTHER) : [])])),
        host(frames.flatMap((at) => [...held([[at, 'flush', 10]]), ...held([[at, 'flush', 10]], OTHER)])), null, 'mouse'],
      [reading([]), host([], { flushTimers: [16, 16.5, 31, 31.2, 20].map((actualMs, index) => ({ at: index, sessionId: SESSION, requestedMs: 16, actualMs })) }), 'gone', 'mouse'],
      // Only the host saw it.
      [reading([]), host(held([[1, 'write', 11, 'mouse'], [5, 'data', 10], [6, 'flush', 10]], OTHER)), null, 'mouse'],
      // A pause of 30 ms belongs to the answer, a longer one ends it.
      ...[30, 30.5].map((pause): Report => [
        reading(seen([[100, 'send'], [110, 'arrive', 10], [110 + pause, 'arrive', 20], [111 + pause, 'parsed'], [112 + pause, 'painted']])),
        host(held([[100, 'write', 11, 'mouse'], [105, 'data', 10], [105 + pause, 'data', 20], [106 + pause, 'flush', 30]])), null, 'mouse']),
      // Everything at the same moment as what it follows.
      [reading(seen([[100, 'send'], [100, 'arrive', 5], [120, 'send'], [130, 'arrive', 10], [130, 'parsed'], [130, 'painted'], [140, 'send'], [140, 'arrive', 7], [150, 'arrive', 7]])),
        host(held([[100, 'write', 11, 'mouse'], [100, 'data', 5], [120, 'write', 11, 'mouse'], [125, 'data', 5], [125, 'flush', 5], [140, 'write', 11, 'mouse'], [140, 'data', 5], [145, 'data', 5], [145, 'flush', 5]])), null, 'mouse'],
      // A key counts for 2 s, and is slow from 50 ms on.
      ...[2000, 2000.5].map((age): Report => [reading(seen([[5000 - age, 'key'], [5000, 'send', 1, 'key'], [5005, 'arrive', 9], [5006, 'parsed'], [5007, 'painted']])), null, null, 'key']),
      ...[50, 49.9].map((wait): Report => [reading(seen([[100, 'key'], [100, 'send', 1, 'key'], [105, 'arrive', 9], [106, 'parsed'], [100 + wait, 'painted']])), null, null, 'key']),
      // A wheel counts for 100 ms.
      [reading(seen([[10, 'report', 11], [100, 'wheel'], [100, 'report', 11], [200, 'report', 11], [200.5, 'report', 11], [201, 'send', 11]])), null, null, 'mouse'],
      // Painted with 5 and 95 percent there, and with a little less and more.
      ...[5, 4.9].map((edge): Report => [reading(seen([[100, 'send'], [110, 'arrive', edge], [112, 'painted'], [118, 'arrive', 100 - 2 * edge], [122, 'painted'], [128, 'arrive', edge], [129, 'painted']])), null, null, 'mouse']),
      // Two paints 4 ms apart are one frame.
      ...[4, 4.5].map((apart): Report => [reading(seen([[100, 'send'], [110, 'arrive', 50], [112, 'painted'], [112 + apart, 'painted'], [120, 'arrive', 50]])), null, null, 'mouse']),
      // Parsed and never painted, and two pieces of one size.
      [reading(seen([[100, 'send'], [110, 'arrive', 10], [111, 'parsed'], [115, 'arrive', 10], [117, 'parsed']])), null, null, 'mouse'],
      // As many flushes in both sessions, and an answer that came after the next input only.
      [reading(seen([[1, 'arrive', 1]])), host([...held([[100, 'write', 11, 'mouse'], [110, 'write', 11, 'mouse'], [110, 'data', 9], [111, 'flush', 9]]), ...held([[112, 'flush', 9]], OTHER)]), null, 'mouse'],
      [...busy(11, 'mouse'), null, 'mouse'],
      [...busy(12, 'key'), null, 'key'],
      [...busy(13, 'mouse'), OTHER, 'mouse'],
    ],
  },
  'parse-drive': { call: parseDrive, inputs: DRIVES.map((drive) => [drive]) },
  'sync-work-delta': {
    call: syncWorkDelta,
    inputs: [
      [null, null],
      [null, { syncWorkByLabel: { a: stats(2, 3.5), b: stats(0, 0) } }],
      [{ syncWorkByLabel: { a: stats(2, 3.5), c: stats(1, 1) } }, { syncWorkByLabel: { z: stats(1, 0.4), a: stats(5, 9.1), c: stats(1, 1) } }],
    ],
  },
  'cpu-in-window': {
    // A map goes in as its entries.
    call: (before: Array<[string, number]>, after: Array<[string, number]>, windowMs: number) => cpuInWindow(new Map(before), new Map(after), windowMs),
    inputs: [
      [[['Browser:7', 1.5], ['GPU:GPU', 2]], [['Browser:7', 1.6004], ['Utility:new', 9], ['GPU:GPU', 2.75], ['Tab:same', 1]], 1234],
      [[], [['Browser:7', 1]], 500],
    ],
  },
  'within-window': {
    call: withinWindow,
    inputs: [[['2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.001Z', '2026-01-01T00:00:01.000Z', '2026-01-01T00:00:01.001Z', 'never'].map((at) => ({ at, lagMs: 1 })), 1_767_225_600_001, 1_767_225_601_000]],
  },
};
