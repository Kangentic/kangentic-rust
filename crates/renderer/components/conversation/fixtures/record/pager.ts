// The history as it is read. Each scene names its transcripts, because the same object twice is no new transcript.
import { mount, NOW, play, type Mounted, type Step } from './page';
import { BASE, extent, notice, page, shown, turn } from './paging';
import { useConversationPaging, type ConversationPaging, type ConversationPagingOptions } from '../../../../../../src/renderer/components/conversation/use-conversation-paging';
import type { ConversationExtent, TranscriptEntry, TranscriptGetResponse } from '../../../../../../src/shared/types';

const MINUTE = 60_000;
const PAGE = 'transcripts.page';
const TIMELINE = 'transcripts.timeline';
const LOCATE = 'transcripts.locate';

export const response = (entries: TranscriptEntry[], conversations: ConversationExtent[] | undefined, change: Partial<TranscriptGetResponse> = {}): TranscriptGetResponse => ({
  sessionId: 's1', taskId: 't1', taskTitle: 'Task', agentName: 'claude', startedAt: '2026-10-01T09:00:00.000Z', sessionStatus: 'exited', source: 'live', sourcePath: null,
  entries, degraded: false, sessions: [], revision: 1, ...(conversations ? { conversations } : {}), ...change,
});

export const tail = (from: number, to: number): TranscriptEntry[] => [
  notice('A', from * 100, BASE + from * MINUTE),
  ...Array.from({ length: to - from }, (_, index) => turn('A', from + index)),
];
export const samples = (count: number) => Array.from({ length: count }, (_, index) => ({ position: index * 1000, ts: BASE + index * 10 * MINUTE }));

const transcripts = {
  tail: response(tail(40, 50), [extent('A', 5000, 4000)]),
  grown: response(tail(40, 53), [extent('A', 5300, 4000)], { revision: 2 }),
  moved: response(tail(45, 55), [extent('A', 5500, 4500)], { revision: 3 }),
  whole: response([turn('A', 0), turn('A', 1)], [extent('A', 200, 0)]),
  plain: response([turn('A', 0), turn('A', 1)], undefined),
  untimed: response(tail(40, 50), [extent('A', 5000, 4000, { hasTimestamps: false })]),
  closed: response(tail(40, 50), [extent('A', 5000, 4000, { pageable: false })]),
  two: response([...tail(40, 44), { kind: 'system', uuid: 'to-B', ts: BASE + 60 * MINUTE, subtype: 'session_boundary', text: 'New session' }, notice('B', 6500, BASE + 65 * MINUTE), turn('B', 65), turn('B', 66)],
    [extent('A', 4400, 4000), extent('B', 6700, 6500)]),
};
const ranges = {
  early: [{ start: BASE + 5 * MINUTE, end: BASE + 12 * MINUTE }],
  both: [{ start: BASE + 5 * MINUTE, end: BASE + 12 * MINUTE }, { start: BASE + 41 * MINUTE, end: BASE + 90 * MINUTE }],
};

/** What shows, without what there is none of. */
export const tidy = (value: object): object => Object.fromEntries(Object.entries(shown(value) as object).filter(([, member]) => member !== null));

interface Shows extends Partial<Omit<ConversationPagingOptions, 'response' | 'timeRanges'>> {
  response?: keyof typeof transcripts | null;
  timeRanges?: keyof typeof ranges;
}

const pager = (known: typeof transcripts, knownRanges: typeof ranges, steps: Step[]) => play(steps, ({ note }) => {
  let hook: Mounted<ConversationPagingOptions, ConversationPaging> | null = null;
  const now = () => hook!.result();
  return {
    show: ({ response: name, timeRanges, ...rest }: Shows) => {
      const options: ConversationPagingOptions = {
        projectId: 'p1', sessionId: 's1', requestKey: 'window', resetKey: 'all', openingTs: null, visitTs: null, turnUuid: null, ...rest,
        response: name ? known[name] : null,
        timeRanges: timeRanges ? knownRanges[timeRanges] : undefined,
      };
      if (hook) hook.update(options);
      else hook = mount(useConversationPaging, options);
    },
    close: () => hook!.unmount(),
    near: (edge: 'top' | 'bottom') => now().onNearEdge(edge),
    retry: (edge: 'top' | 'bottom') => now().retry(edge),
    reader: (uuid: string | null) => now().onReaderMove(uuid),
    start: () => now().jumpToStart(),
    latest: () => now().jumpToLatest(),
    seek: (logical: number | null) => { void now().seekLogical(logical).then((outcome) => note('sought', logical, outcome)); },
    look: () => {
      const { enabled, window, entries, topEdge, bottomEdge, generation, opening, jumping, jumpLabelTs, historyUnloaded, turnTarget, copyNotice } = now();
      note(tidy({
        enabled, topEdge, bottomEdge, generation, opening, jumping, jumpLabelTs, historyUnloaded, turnTarget,
        copyNotice: copyNotice && { ...copyNotice }, first: entries[0]?.uuid, last: entries.at(-1)?.uuid, count: entries.length, anchorTs: window?.anchorTs, total: window?.logicalTotal,
      }));
    },
  };
});

/** What shows after each step. */
export const looked = (steps: Step[]): Step[] => steps.flatMap((step): Step[] => [step, ['look']]);

const ok = (from: number, to: number, change: object = {}) => ({ status: 'ok', ...page('A', from, to), ...change });
const times = { status: 'ok', conversationId: 'A', samples: samples(6) };
/** Opens the tail with its timeline read. */
const opened = (shows: Shows = {}): Step[] => [['show', { response: 'tail', ...shows }], ['answer', TIMELINE, times]];

const busy: Step = ['answer', PAGE, { status: 'busy' }];

const scenes: Step[][] = [
  // Up through the history to its start, and back to the end.
  [...opened(), ['reader', 'A-40'], ['near', 'top'], ['near', 'top'], ['near', 'bottom'], ['answer', PAGE, ok(25, 40)], ['reader', 'A-26'], ['near', 'top'], ['answer', PAGE, ok(0, 25)], ['near', 'top'], ['latest'], ['reader', null]],
  // The reader is where no row is known: the last time that was, or the end.
  [...opened(), ['near', 'top'], ['answer', PAGE, ok(25, 40)], ['reader', 'gone'], ['near', 'top'], ['answer', PAGE, ok(20, 25)], ['reader', 'A-30'], ['near', 'top'], ['answer', PAGE, ok(15, 20)], ['reader', 'gone'], ['near', 'top'], ['answer', PAGE, ok(10, 15)]],
  // A read that fails, each way.
  [...opened(), ['near', 'top'], ['fail', PAGE, 'gone'], ['near', 'top'], ['retry', 'top'], ['answer', PAGE, { status: 'unavailable', reason: 'read_failed' }], ['retry', 'top'], ['answer', PAGE, ok(30, 40)], ['near', 'top'], ['answer', PAGE, { status: 'superseded' }], ['near', 'top'], ['answer', PAGE, { status: 'reset', conversationId: 'A' }]],
  [...opened(), ['near', 'top'], ['answer', PAGE, { status: 'busy' }], ['wait', 999], ['wait', 1], ['answer', PAGE, { status: 'busy' }], ['wait', 1000], ['answer', PAGE, { status: 'busy' }], ['wait', 5000], ['retry', 'top'], ['answer', PAGE, { status: 'busy' }], ['wait', 1000], ['answer', PAGE, ok(30, 40)]],
  // A page of another conversation, an empty one, and an empty one at the start.
  [...opened(), ['near', 'top'], ['answer', PAGE, { ...ok(30, 40), conversationId: 'B' }], ['retry', 'top'], ['answer', PAGE, ok(40, 40)], ['retry', 'top'], ['answer', PAGE, ok(40, 40, { reachedStart: true })]],
  // To the start and down again.
  [...opened(), ['start'], ['near', 'top'], ['answer', PAGE, ok(0, 10)], ['near', 'bottom'], ['reader', 'A-9'], ['answer', PAGE, ok(10, 20)], ['near', 'bottom'], ['fail', PAGE, 'gone'], ['near', 'bottom'], ['retry', 'bottom'], ['answer', PAGE, ok(20, 40)], ['near', 'bottom'], ['start']],
  // A jump whose answer nobody waits for any more, one that fails, and one of a rewritten transcript.
  [...opened(), ['start'], ['latest'], ['answer', PAGE, ok(0, 10)], ['start'], ['fail', PAGE, 'gone'], ['start'], ['answer', PAGE, { status: 'busy' }], ['start'], ['start'], ['answer', PAGE, ok(0, 5)], ['answer', PAGE, ok(0, 10)], ['latest'], ['start'], ['answer', PAGE, { status: 'reset', conversationId: 'A' }]],
  // The jump takes the place of a read at the edge.
  [...opened(), ['near', 'top'], ['start'], ['answer', PAGE, ok(30, 40)], ['answer', PAGE, ok(0, 10)]],
  [['show', { response: 'tail' }], ['start'], ['answer', TIMELINE, times], ['answer', PAGE, ok(0, 10)]],
  // Dragged over the history.
  [...opened(), ['seek', 1500], ['answer', PAGE, ok(10, 20)], ['seek', 4500], ['seek', 1550], ['seek', 300], ['seek', 700], ['answer', PAGE, ok(0, 5)], ['answer', PAGE, ok(5, 10)], ['near', 'bottom'], ['answer', PAGE, ok(10, 40)]],
  [...opened(), ['seek', 1500], ['seek', null], ['answer', PAGE, ok(10, 20)], ['seek', 2500], ['fail', PAGE, 'gone'], ['seek', 2500], ['answer', PAGE, { status: 'reset', conversationId: 'A' }], ['seek', null], ['near', 'top'], ['seek', null], ['answer', PAGE, ok(30, 40)], ['seek', 900], ['latest'], ['answer', PAGE, ok(5, 10)]],
  // With no history to read.
  [['show', { response: null }], ['seek', 5], ['near', 'top'], ['start'], ['latest'], ['show', { response: 'whole' }], ['seek', 50], ['start'], ['near', 'top'], ['show', { response: 'plain' }], ['seek', 50], ['start']],
  // A column's tab opens at its first stay, once the times are known.
  [['show', { response: 'tail', resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['answer', TIMELINE, times], ['answer', PAGE, ok(3, 14)], ['near', 'top'], ['near', 'bottom']],
  [['show', { response: 'tail', resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['answer', TIMELINE, times], ['fail', PAGE, 'gone'], ['fail', PAGE, 'gone'], ['answer', PAGE, { status: 'busy' }], ['wait', 5000]],
  [['show', { response: 'tail', resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['answer', TIMELINE, times], ['answer', PAGE, ok(20, 30)], ['answer', PAGE, ok(20, 30)], ['answer', PAGE, ok(20, 30)]],
  [['show', { response: 'tail', resetKey: 'column', timeRanges: 'both', openingTs: BASE + 42 * MINUTE }], ['answer', TIMELINE, times], ['near', 'top'], ['answer', PAGE, ok(5, 13)], ['latest']],
  // A tab before the conversation came, another tab while a page is read, and back.
  [['show', { response: null }], ['show', { response: null, resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['show', { response: 'tail', resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['show', { response: 'tail' }], ['answer', TIMELINE, times], ['near', 'top'], ['show', { response: 'tail', resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['answer', PAGE, ok(30, 40)], ['answer', PAGE, ok(3, 14)], ['show', { response: 'tail' }]],
  // A stay that is asked for, met by the tail, by a page, and never.
  [...opened(), ['show', { response: 'tail', visitTs: BASE + 45 * MINUTE }], ['show', { response: 'tail' }], ['show', { response: 'tail', visitTs: BASE + 7 * MINUTE }], ['answer', PAGE, ok(5, 9)], ['show', { response: 'tail' }], ['show', { response: 'tail', visitTs: BASE + 7 * MINUTE }], ['latest'], ['show', { response: 'tail', visitTs: BASE + 25 * MINUTE }], ['latest'], ['answer', PAGE, ok(20, 30)]],
  // A turn a search found: in the tail, in the history, nowhere.
  [...opened({ turnUuid: 'A-45' }), ['show', { response: 'tail', turnUuid: 'A-15' }], ['answer', LOCATE, { status: 'found', page: page('A', 10, 20) }], ['near', 'top'], ['answer', PAGE, ok(5, 10)], ['show', { response: 'tail', turnUuid: 'A-45' }], ['show', { response: 'tail' }]],
  [...opened({ turnUuid: 'A-15' }), ['answer', LOCATE, { status: 'not_found' }], ['show', { response: 'tail', turnUuid: 'A-16' }], ['fail', LOCATE, 'gone'], ['show', { response: 'tail', turnUuid: 'A-17' }], ['answer', LOCATE, { status: 'in_tail' }], ['show', { response: 'tail', turnUuid: null }], ['show', { response: 'tail', turnUuid: 'A-17' }], ['answer', LOCATE, { status: 'busy' }], ['show', { response: 'tail', turnUuid: 'A-18' }], ['answer', LOCATE, { status: 'unavailable', reason: 'not_found' }]],
  [...opened({ turnUuid: 'A-15' }), ['latest'], ['answer', LOCATE, { status: 'found', page: page('A', 10, 20) }], ['show', { response: 'tail', turnUuid: 'gone' }], ['answer', LOCATE, { status: 'found', page: page('A', 10, 20) }], ['show', { response: 'tail', turnUuid: 'late' }], ['start'], ['answer', LOCATE, { status: 'in_tail' }]],
  [['show', { response: null, turnUuid: 'A-15' }], ['show', { response: 'tail', turnUuid: 'A-15' }], ['show', { response: 'tail', turnUuid: 'A-15', resetKey: 'column' }], ['answer', LOCATE, { status: 'found', page: page('A', 10, 20) }], ['answer', LOCATE, { status: 'found', page: page('A', 10, 20, { ts: () => 0 }) }], ['answer', TIMELINE, times]],
  // The conversation grows, and its tail moves on past what is loaded.
  [...opened(), ['near', 'top'], ['answer', PAGE, ok(30, 40)], ['show', { response: 'grown' }], ['near', 'top'], ['show', { response: 'moved' }], ['answer', PAGE, ok(20, 30)], ['reader', 'A-44'], ['near', 'top'], ['answer', PAGE, ok(0, 20)]],
  // The times: asked for once, again when the reader was busy, and again for another session.
  [['show', { response: 'tail' }], ['answer', TIMELINE, { status: 'busy' }], ['wait', 1000], ['answer', TIMELINE, { status: 'unavailable', reason: 'worker_unavailable' }], ['wait', 2999], ['wait', 1], ['fail', TIMELINE, 'gone'], ['wait', 9000], ['show', { response: 'grown' }]],
  [['show', { response: 'tail' }], ['answer', TIMELINE, { status: 'unavailable', reason: 'read_failed' }], ['wait', 9000], ['show', { response: 'tail', sessionId: 's2', resetKey: 's2' }], ['show', { response: 'tail' }], ['answer', TIMELINE, times], ['answer', TIMELINE, times], ['show', { response: 'tail', sessionId: 's3' }], ['answer', TIMELINE, { status: 'busy' }], ['show', { response: 'tail' }], ['wait', 1000], ['answer', TIMELINE, { status: 'superseded' }]],
  // Transcripts with no times, with none to page, and two that are cut.
  [['show', { response: 'untimed' }], ['near', 'top'], ['answer', PAGE, { ...ok(30, 40), entries: page('A', 30, 40, { ts: () => 0 }).entries }], ['start'], ['answer', PAGE, ok(0, 3)]],
  [['show', { response: 'closed' }], ['near', 'top'], ['start'], ['show', { response: 'closed', projectId: null }]],
  [['show', { response: 'two' }], ['answer', TIMELINE, { ...times, conversationId: 'B' }], ['answer', TIMELINE, times], ['near', 'top'], ['answer', PAGE, { status: 'ok', ...page('B', 0, 65) }], ['near', 'top'], ['near', 'bottom'], ['start'], ['answer', PAGE, ok(0, 12)], ['near', 'bottom'], ['answer', PAGE, ok(12, 40)]],
  // Back to a session whose times are known, from one whose times never came.
  [...opened(), ['show', { response: 'tail', sessionId: 's2' }], ['show', { response: 'tail' }], ['start'], ['answer', PAGE, ok(0, 10)]],
  // A column's opening read of a rewritten transcript.
  [['show', { response: 'tail', resetKey: 'column', timeRanges: 'early', openingTs: BASE + 5 * MINUTE }], ['answer', TIMELINE, times], ['answer', PAGE, { status: 'reset', conversationId: 'A' }], ['near', 'top']],
  // A read that worked starts the count of the busy answers again.
  [...opened(), ['near', 'top'], busy, ['wait', 1000], busy, ['wait', 1000], ['answer', PAGE, ok(30, 40)], ['near', 'top'], busy, ['wait', 1000], busy, ['wait', 1000], ['answer', PAGE, ok(20, 30)]],
  // The answer of an edge comes after another tab took its place.
  [...opened(), ['near', 'top'], ['show', { response: 'tail', resetKey: 'other' }], ['answer', PAGE, ok(30, 40)], ['near', 'top'], ['answer', PAGE, ok(30, 40)]],
  // Back at the end while an edge is still read: its page would leave a gap, so it is dropped, and the edge can be read anew.
  [...opened(), ['start'], ['answer', PAGE, ok(0, 10)], ['near', 'bottom'], ['latest'], ['near', 'top'], ['answer', PAGE, ok(10, 20)], ['answer', PAGE, ok(30, 40)]],
];

/** What the pager still asks for once its conversation closed. */
const closed: Step[][] = [
  [...looked([...opened(), ['near', 'top']]), ['close'], busy, ['wait', 1000], busy, ['wait', 1000], ['answer', PAGE, ok(30, 40)], ['wait', 5000]],
  [...looked([['show', { response: 'tail' }]]), ['close'], ['answer', TIMELINE, { status: 'busy' }], ['wait', 5000]],
  [...looked([...opened(), ['start']]), ['close'], ['answer', PAGE, { status: 'busy' }], ['wait', 5000]],
];

export default {
  pager: { call: pager, now: NOW, inputs: [...scenes.map(looked), ...closed].map((steps) => [transcripts, ranges, steps]) },
};
