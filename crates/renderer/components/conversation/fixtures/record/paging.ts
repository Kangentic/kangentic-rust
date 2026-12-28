// The paging model. `null` stands for infinity in a scene, and an infinite number in an answer is its text.
import {
  buildPagingWindow,
  entryNearPosition,
  heldBytes,
  insertBlock,
  isPagingMode,
  pageFitsRequest,
  retainSeam,
} from '../../../../../../src/renderer/components/conversation/conversation-paging';
import type { HeldBlock, PageRequest, PagingInput } from '../../../../../../src/renderer/components/conversation/conversation-paging';
import type { ConversationExtent, TranscriptEntry } from '../../../../../../src/shared/types';

const MINUTE = 60_000;
export const BASE = Date.UTC(2026, 9, 1, 9, 0, 0);

export interface Scene {
  tail: TranscriptEntry[];
  conversations: ConversationExtent[];
  blocks: HeldBlock[];
  timelines: Record<string, Array<{ position: number; ts: number }>>;
  anchorTs: number | null;
  timeRanges?: Array<{ start: number; end: number | null }>;
  /** Positions of the whole transcript, and moments, to ask about. */
  positions: number[];
  moments: number[];
}

export const shown = (value: unknown): unknown => JSON.parse(JSON.stringify(value ?? null, (_key, member: unknown) => (
  typeof member === 'number' && !Number.isFinite(member) ? String(member) : member
)));

export const inputOf = (scene: Scene): PagingInput => ({
  ...scene,
  timelines: new Map(Object.entries(scene.timelines)),
  anchorTs: scene.anchorTs ?? Infinity,
  timeRanges: scene.timeRanges?.map((range) => ({ start: range.start, end: range.end ?? Infinity })),
});

/** Where an entry comes from, which tells whether it is the same object. */
function placeOf(scene: Pick<Scene, 'tail' | 'blocks'>, entry: TranscriptEntry): string {
  const inTail = scene.tail.indexOf(entry);
  if (inTail >= 0) return `tail ${inTail}`;
  const block = scene.blocks.findIndex((held) => held.entries.includes(entry));
  return block < 0 ? 'new' : `block ${block} ${scene.blocks[block].entries.indexOf(entry)}`;
}

function pagingWindow(scene: Scene) {
  const window = buildPagingWindow(inputOf(scene));
  return shown({
    entries: window.entries.map((entry) => placeOf(scene, entry)),
    topHole: window.topHole,
    bottomHole: window.bottomHole,
    reachesTail: window.reachesTail,
    anchorTs: window.anchorTs,
    logical: window.entries.map((entry) => window.logicalByUuid.get(entry.uuid) ?? null),
    times: window.entries.map((entry) => window.timeByUuid.get(entry.uuid) ?? null),
    logicalStart: window.logicalStart,
    logicalEnd: window.logicalEnd,
    logicalTotal: window.logicalTotal,
    targets: scene.positions.map((position) => window.targetAt(position)),
    timesAt: scene.positions.map((position) => window.timeAt(position)),
    top: window.requestFor('top'),
    bottom: window.requestFor('bottom'),
    forTimes: scene.moments.map((moment) => window.requestForTime(moment)),
    forPositions: scene.conversations.map((extent) => scene.positions.map((position) => window.requestForPosition(extent.conversationId, position))),
  });
}

export function turn(conversationId: string, index: number, options: { ts?: number; position?: number } = {}): TranscriptEntry {
  return {
    kind: 'user',
    uuid: `${conversationId}-${index}`,
    ts: options.ts ?? BASE + index * MINUTE,
    text: `${conversationId} turn ${index}`,
    origin: { conversationId, position: options.position ?? index * 100 },
  };
}

export function notice(conversationId: string, position: number, ts: number): TranscriptEntry {
  return {
    kind: 'system',
    uuid: `kangentic-truncated:${conversationId}:${position}`,
    ts,
    subtype: 'truncated',
    text: 'Earlier history is not shown.',
    earlierHistory: { conversationId, cursor: `j:${position}`, position },
  };
}

const boundary = (uuid: string, ts: number): TranscriptEntry => ({ kind: 'system', uuid, ts, subtype: 'session_boundary', text: 'New session' });

export const extent = (conversationId: string, totalPosition: number, tailStartPosition: number, options: Partial<ConversationExtent> = {}): ConversationExtent => (
  { conversationId, totalPosition, tailStartPosition, pageable: true, hasTimestamps: true, ...options }
);

export function page(conversationId: string, from: number, to: number, options: { reachedStart?: boolean; ts?: (index: number) => number } = {}): HeldBlock {
  const entries: TranscriptEntry[] = [];
  for (let index = from; index < to; index += 1) entries.push(turn(conversationId, index, { ts: options.ts?.(index) }));
  const block = {
    conversationId,
    sourceToken: 'jsonl:token',
    startCursor: `j:${from * 100}`,
    endCursor: `j:${to * 100}`,
    startPosition: from * 100,
    endPosition: to * 100,
    totalPosition: 0,
    reachedStart: options.reachedStart ?? from === 0,
    reachedEnd: false,
    entries,
  };
  return block;
}

/** The last ten of 50 turns, behind a notice. */
export function single(scene: Partial<Scene> = {}): Scene {
  const tail = [notice('A', 4000, BASE + 40 * MINUTE)];
  for (let index = 40; index < 50; index += 1) tail.push(turn('A', index));
  return {
    tail,
    conversations: [extent('A', 5000, 4000)],
    blocks: [],
    timelines: {},
    anchorTs: null,
    positions: [-10, 0, 1, 1250, 1999.5, 3999, 4000, 4550, 5000, 9000],
    moments: [BASE - 1, BASE + 10 * MINUTE, BASE + 25.5 * MINUTE, BASE + 45 * MINUTE],
    ...scene,
  };
}

const TIMELINE = { A: [0, 10, 20, 30, 40].map((index) => ({ position: index * 100, ts: BASE + index * MINUTE })) };

/** An old session that is complete, a big one that is cut, and dividers between them. */
function stitched(scene: Partial<Scene> = {}): Scene {
  const old = [0, 1, 2].map((index) => turn('old', index, { ts: BASE + (index + 5) * MINUTE }));
  const tail = [...old, boundary('to-A', BASE + 40 * MINUTE), notice('A', 4000, BASE + 40 * MINUTE)];
  for (let index = 40; index < 45; index += 1) tail.push(turn('A', index));
  tail.push(boundary('to-new', BASE + 45 * MINUTE), turn('new', 0, { ts: BASE + 46 * MINUTE }), turn('new', 1, { ts: BASE + 47 * MINUTE }));
  return single({ tail, conversations: [extent('old', 300, 0), extent('A', 4500, 4000), extent('new', 200, 0)], ...scene });
}

const noTimes = (conversationId: string, from: number, to: number) => {
  const block = page(conversationId, from, to, { ts: () => 0 });
  return block;
};

// A small generator, so the scenes are the same on every run.
function generator(seed: number) {
  let state = seed;
  return (below: number) => {
    state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff;
    return (state >>> 8) % below;
  };
}

/** Two or three conversations that overlap in time, with pages, holes, ranges and missing times. */
function randomScene(seed: number): Scene {
  const below = generator(seed);
  const names = ['A', 'B', 'C'].slice(0, 1 + below(3));
  const tail: TranscriptEntry[] = [];
  const conversations: ConversationExtent[] = [];
  const blocks: HeldBlock[] = [];
  const timelines: Scene['timelines'] = {};
  for (const [rank, name] of names.entries()) {
    const total = 12 + below(12);
    const tailStart = below(4) === 0 ? 0 : 6 + below(6);
    const hasTimestamps = below(5) !== 0;
    const start = rank * 7 + below(6);
    const pace = 1 + below(3);
    const time = (index: number) => (hasTimestamps ? (below(9) === 0 ? 0 : BASE + (start + index * pace) * MINUTE - below(2) * 3 * MINUTE) : 0);
    const times = Array.from({ length: total }, (_, index) => time(index));
    conversations.push(extent(name, total * 100, tailStart * 100, { hasTimestamps, pageable: below(8) !== 0 }));
    if (rank > 0) tail.push(boundary(`to-${name}`, BASE + start * MINUTE));
    if (tailStart > 0) tail.push(notice(name, tailStart * 100, times[tailStart]));
    for (let index = tailStart; index < total; index += 1) tail.push(turn(name, index, { ts: times[index] }));
    if (tailStart > 0) {
      for (let count = below(3); count > 0; count -= 1) {
        const from = below(tailStart);
        const to = Math.min(tailStart + 1, from + 1 + below(5));
        blocks.push(page(name, from, to, { ts: (index) => times[index], reachedStart: from === 0 && below(3) !== 0 }));
      }
      if (below(2) === 0) timelines[name] = times.map((ts, index) => ({ position: index * 100, ts })).filter((_, index) => index % 3 === 0);
    }
  }
  const ranges = below(3) === 0
    ? { timeRanges: [{ start: BASE + below(10) * MINUTE, end: BASE + (12 + below(8)) * MINUTE }, { start: BASE + (24 + below(20)) * MINUTE, end: below(2) === 0 ? null : BASE + 60 * MINUTE }] }
    : {};
  const total = conversations.reduce((sum, { totalPosition }) => sum + totalPosition, 0);
  return {
    tail, conversations, blocks, timelines, ...ranges,
    anchorTs: below(3) === 0 ? null : BASE + below(60) * MINUTE,
    positions: [0, 1, total / 7, total / 3, total / 2, total * 0.83, total - 1, total],
    moments: [3, 9.5, 17, 28, 44].map((minutes) => BASE + minutes * MINUTE),
  };
}

const spansOf = (blocks: ReadonlyArray<HeldBlock>) => blocks.map((block) => [block.conversationId, block.startPosition, block.endPosition]);

const REQUEST: PageRequest = { conversationId: 'A', direction: 'before', cursor: 'j:4000', untilPosition: 4000 };
const EARLY = page('A', 0, 10);
const MIDDLE = page('A', 15, 25);
const LATE = page('A', 30, 40);

export default {
  'is-paging-mode': {
    call: isPagingMode,
    inputs: [[undefined], [[]], [[extent('A', 100, 0)]], [[extent('A', 100, 50, { pageable: false })]], [[extent('B', 100, 0), extent('A', 100, 50)]]],
  },
  'paging-window': {
    call: pagingWindow,
    inputs: [
      single(),
      single({ timelines: TIMELINE }),
      single({ blocks: [page('A', 30, 40)] }),
      single({ blocks: [page('A', 30, 40), page('A', 0, 30)], timelines: TIMELINE }),
      single({ blocks: [page('A', 35, 42)] }),
      single({ blocks: [page('A', 10, 20)], anchorTs: BASE + 15 * MINUTE }),
      single({ blocks: [page('A', 10, 20)], anchorTs: BASE + 25 * MINUTE, timelines: TIMELINE }),
      single({ blocks: [page('A', 0, 12), page('A', 10, 20), page('A', 25, 30)], anchorTs: BASE + 27 * MINUTE, timelines: TIMELINE }),
      single({ blocks: [page('A', 5, 12, { reachedStart: true })], anchorTs: BASE + 8 * MINUTE }),
      single({ conversations: [extent('A', 5000, 4000, { hasTimestamps: false })], timelines: TIMELINE }),
      single({ tail: single().tail.map((entry, index) => (index === 0 ? notice('A', 4000, 0) : { ...entry, ts: 0 })), blocks: [noTimes('A', 20, 30)], conversations: [extent('A', 5000, 4000, { hasTimestamps: false })] }),
      single({ tail: [notice('A', 4000, 0), turn('A', 40, { ts: 0 }), turn('A', 41), turn('A', 42, { ts: BASE }), turn('A', 43)] }),
      single({ tail: [{ ...turn('A', 40), uuid: 'same' }, { kind: 'tool_result', uuid: 'same', ts: BASE, toolUseId: 't1', content: 'ok', origin: { conversationId: 'A', position: 4100 } }, { ...turn('A', 40), uuid: 'same' }] }),
      single({ tail: [turn('A', 1), turn('A', 2)].map(({ ...entry }) => { delete entry.origin; return entry; }), conversations: [] }),
      single({ tail: [], conversations: [] }),
      single({ tail: [], conversations: [extent('A', 0, 0)] }),
      single({ timeRanges: [{ start: BASE + 5 * MINUTE, end: BASE + 12 * MINUTE }, { start: BASE + 41 * MINUTE, end: null }], timelines: TIMELINE }),
      single({ timeRanges: [{ start: BASE + 5 * MINUTE, end: BASE + 12 * MINUTE }, { start: BASE + 41 * MINUTE, end: null }], timelines: TIMELINE, blocks: [page('A', 8, 14)], anchorTs: BASE + 9 * MINUTE }),
      single({ timeRanges: [{ start: BASE + 42 * MINUTE, end: BASE + 44 * MINUTE }], timelines: TIMELINE }),
      single({ timeRanges: [], timelines: TIMELINE }),
      single({ timeRanges: [{ start: BASE + 20 * MINUTE, end: null }, { start: BASE + 2 * MINUTE, end: BASE + 6 * MINUTE }], timelines: TIMELINE, blocks: [page('A', 0, 4)], anchorTs: BASE + 3 * MINUTE }),
      stitched(),
      stitched({ blocks: [page('A', 20, 40)], timelines: TIMELINE }),
      stitched({ blocks: [page('A', 0, 40)] }),
      stitched({ anchorTs: BASE + 6 * MINUTE, timelines: TIMELINE }),
      // A notice with no cursor, blocks read from two files, a turn from nowhere, and a turn read again at another place.
      single({ tail: [{ ...notice('A', 4000, BASE), earlierHistory: { conversationId: 'A', cursor: '', position: 4000 } }, turn('A', 40)] }),
      single({ blocks: [page('A', 20, 30), { ...page('A', 30, 40), sourceToken: 'jsonl:other' }], timelines: TIMELINE }),
      single({ blocks: [{ ...page('A', 10, 20), sourceToken: 'jsonl:other' }, page('A', 30, 40)], anchorTs: BASE + 35 * MINUTE }),
      single({ blocks: [{ ...page('A', 30, 33), entries: page('A', 30, 33).entries.map(({ origin, ...entry }, index) => (index === 1 ? entry : { ...entry, origin }) as TranscriptEntry) }] }),
      single({ blocks: [page('A', 20, 30), { ...page('A', 30, 40), entries: [{ ...turn('A', 25), origin: { conversationId: 'A', position: 3050 } }, ...page('A', 31, 40).entries] }] }),
      ...Array.from({ length: 90 }, (_, index) => randomScene(index * 7919 + 3)),
    ].map((scene) => [scene]),
  },
  'page-fits-request': {
    call: pageFitsRequest,
    inputs: [
      [REQUEST, LATE], [REQUEST, page('B', 30, 40)], [REQUEST, page('A', 40, 40)], [REQUEST, page('A', 40, 40, { reachedStart: true })],
      [REQUEST, page('A', 40, 30)], [{ ...REQUEST, direction: 'around' }, page('A', 40, 40)], [{ ...REQUEST, direction: 'after' }, page('A', 3, 4)],
    ],
  },
  'held-bytes': { call: heldBytes, inputs: [[[]], [[EARLY, LATE]], [[page('A', 5, 3), MIDDLE]]] },
  'insert-block': {
    call: (blocks: HeldBlock[], added: HeldBlock, readerTs: number, maxBytes?: number, maxEntries?: number) => spansOf(insertBlock(blocks, added, readerTs, maxBytes, maxEntries)),
    inputs: [
      [[], EARLY, BASE], [[EARLY], EARLY, BASE], [[EARLY, MIDDLE], LATE, BASE],
      [[EARLY, MIDDLE], LATE, BASE + 35 * MINUTE, 2500], [[EARLY, MIDDLE], LATE, BASE + 5 * MINUTE, 2500], [[EARLY, MIDDLE], LATE, BASE + 12 * MINUTE, 1000],
      [[EARLY, MIDDLE], LATE, BASE + 18 * MINUTE, 1_000_000, 20], [[MIDDLE, EARLY], LATE, BASE + 45 * MINUTE, 1_000_000, 10], [[noTimes('A', 0, 3), EARLY, MIDDLE], LATE, BASE + 45 * MINUTE, 1_000_000, 30],
      [[EARLY], LATE, BASE + 5 * MINUTE, 1], [[EARLY, page('B', 0, 10)], LATE, BASE + 35 * MINUTE, 2000],
      // The same part read again, and more than is held by default.
      [[EARLY, MIDDLE], page('A', 0, 10), BASE], [[EARLY], { ...page('A', 0, 10), sourceToken: 'jsonl:other' }, BASE],
      [[EARLY, { ...MIDDLE, endPosition: 40_000_000 }], { ...LATE, startPosition: 40_000_000, endPosition: 90_000_000 }, BASE + 35 * MINUTE], [[EARLY, MIDDLE], { ...LATE, endPosition: 900_000_000 }, BASE + 5 * MINUTE],
    ],
  },
  'retain-seam': {
    call: (previous: TranscriptEntry[], next: TranscriptEntry[] | null, blocks: HeldBlock[], readerTs: number) => {
      const kept = retainSeam(previous, next ?? previous, blocks, readerTs);
      return { same: kept === blocks, blocks: kept.map(({ conversationId, sourceToken, startCursor, endCursor, startPosition, endPosition, reachedStart, entries }) => (
        { conversationId, sourceToken, startCursor, endCursor, startPosition, endPosition, reachedStart, entries: entries.map((entry) => entry.uuid) }
      )) };
    },
    inputs: [
      [single().tail, null, [LATE], BASE],
      [single().tail, [notice('A', 4300, BASE), turn('A', 43)], [], BASE],
      [single().tail, [notice('A', 4300, BASE), turn('A', 43)], [LATE], BASE + 35 * MINUTE],
      [single().tail, [notice('A', 4000, BASE), turn('A', 40)], [LATE], BASE],
      [single().tail, [notice('A', 3000, BASE)], [LATE], BASE],
      [single().tail, [turn('A', 40)], [LATE], BASE],
      [single().tail, [notice('A', 4300, BASE)], [page('B', 0, 3)], BASE],
      [[notice('B', 100, BASE), turn('B', 1), turn('B', 2), ...single().tail], [notice('A', 4200, BASE), notice('B', 200, BASE)], [LATE, page('B', 0, 1)], BASE],
    ],
  },
  'entry-near-position': {
    call: (entries: TranscriptEntry[], position: number) => entryNearPosition(entries, position)?.uuid ?? null,
    inputs: [
      [[], 5], [single().tail, 0], [single().tail, 4000], [single().tail, 4250], [single().tail, 9999], [[notice('A', 4000, BASE)], 3],
      [[notice('A', 4000, BASE), turn('A', 50), turn('A', 40)], 4500],
    ],
  },
};
