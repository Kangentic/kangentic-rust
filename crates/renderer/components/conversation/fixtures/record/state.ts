// A conversation as its window holds it: the first read, the route and its tabs, the live reads and the copy.
import { mount, NOW, play, type Mounted, type Step } from './page';
import { BASE, extent, page, turn } from './paging';
import { looked, response, samples, tail, tidy } from './pager';
import { responseAfterReply, routeSignature, transcriptSignature, useConversationState, type ConversationState, type ConversationStateOptions, type ConversationTuiAnchor } from '../../../../../../src/renderer/components/conversation/use-conversation-state';
import type { ConversationSessionMeta, ConversationTabRequest, TaskReportRouteColumn, TranscriptEntry, TranscriptGetResponse } from '../../../../../../src/shared/types';

const MINUTE = 60_000;
const GET = 'transcripts.get';
const PAGE = 'transcripts.page';
const TIMELINE = 'transcripts.timeline';
const LOCATE = 'transcripts.locate';
const ROUTE = 'sessions.getTaskRoute';
const COPY = 'clipboard.writeText';

const at = (minute: number): string => new Date(BASE + minute * MINUTE).toISOString();
const column = (swimlaneId: string, name: string, minutes: number[], change: Partial<TaskReportRouteColumn> = {}): TaskReportRouteColumn => ({
  swimlaneId, name, color: '#888', icon: null, role: null, activeMs: null, waitingMs: null, totalMs: 1,
  visits: minutes.map((minute) => ({ startedAt: at(minute), durationMs: 1, activeMs: null, waitingMs: null })), ...change,
});
const session = (change: Partial<ConversationSessionMeta> = {}): ConversationSessionMeta => (
  { sessionId: 's1', agentName: 'claude', startedAt: at(0), exitedAt: null, isolatedSwimlaneId: null, status: 'exited', ...change }
);
const route = [column('plan', 'Planning', [0]), column('do', 'Executing', [3, 8]), column('review', 'Code Review', [6])];
const talk = (count: number, text = 'A turn'): TranscriptEntry[] => Array.from({ length: count }, (_, index) => (
  index % 2 === 0
    ? { kind: 'user', uuid: `u${index}`, ts: BASE + index * MINUTE, text: `${text} ${index}` }
    : { kind: 'assistant', uuid: `a${index}`, ts: BASE + index * MINUTE, blocks: [{ type: 'text', text: `Answer ${index} to that` }] }
));
const whole = (change: Partial<TranscriptGetResponse> = {}) => response(talk(10), undefined, change);
const running = (change: Partial<TranscriptGetResponse> = {}) => whole({ sessionStatus: 'running', ...change });
const delta = (change: object) => {
  const { entries: _entries, ...meta } = running({ revision: 2 });
  return { ...meta, delta: true, baseRevision: 1, length: 11, upserts: [], ...change };
};
const added: TranscriptEntry = { kind: 'user', uuid: 'u10', ts: BASE + 10 * MINUTE, text: 'One more' };
const cut = response(tail(40, 50), [extent('A', 5000, 4000)]);
const longRoute = [column('plan', 'Planning', [0]), column('do', 'Executing', [12, 42]), column('review', 'Code Review', [30])];
const times = { status: 'ok', conversationId: 'A', samples: samples(6) };

const requests: Record<string, ConversationTabRequest> = {
  do: { swimlaneId: 'do' },
  again: { swimlaneId: 'do' },
  second: { swimlaneId: 'do', visitStartedAt: at(8) },
  late: { swimlaneId: 'do', visitStartedAt: at(42) },
  bad: { swimlaneId: 'do', visitStartedAt: 'never' },
  all: { swimlaneId: null },
  new: { swimlaneId: 'new' },
};
const anchors: Record<string, ConversationTuiAnchor & { atBottom: boolean }> = {
  here: { sessionId: 's1', visibleLines: ['x', 'Answer 5 to that', 'A turn 6', 'Answer 7 to that', 'x'], atBottom: false },
  nowhere: { sessionId: 's1', visibleLines: ['something else entirely', 'that nobody said here'], atBottom: false },
  other: { sessionId: 's9', visibleLines: ['Answer 5 to that'], atBottom: false },
};

interface Shows {
  projectId?: string | null;
  session?: string;
  tab?: string;
  scroll?: string | null;
  anchor?: string;
  /** The tasks an agent runs for. */
  live?: string[];
}

const conversation = (knownRequests: typeof requests, knownAnchors: typeof anchors, steps: Step[]) => play(steps, ({ note }) => {
  let hook: Mounted<ConversationStateOptions, ConversationState> | null = null;
  const now = () => hook!.result();
  const onScrollConsumed = () => note('scroll consumed');
  const onTuiAnchorConsumed = () => note('anchor consumed');
  return {
    show: ({ projectId = 'p1', session: anchorSessionId = 's1', tab, scroll, anchor, live }: Shows) => {
      const options: ConversationStateOptions = {
        projectId, anchorSessionId, requestKey: 'window', onScrollConsumed, onTuiAnchorConsumed,
        tabRequest: tab ? knownRequests[tab] : null, scrollTarget: scroll, tuiAnchor: anchor ? knownAnchors[anchor] : null,
        isTaskLive: live ? (taskId) => live.includes(taskId) : undefined,
      };
      if (hook) hook.update(options);
      else hook = mount(useConversationState, options);
    },
    close: () => hook!.unmount(),
    select: (tab: string) => now().selectTab(tab),
    consume: () => now().consumeScroll(),
    copy: () => now().copyMarkdown(),
    near: (edge: 'top' | 'bottom') => now().paging.onNearEdge(edge),
    start: () => now().paging.jumpToStart(),
    look: () => {
      const state = now();
      note(tidy({
        revision: state.response?.revision, ready: state.ready, taskId: state.taskId, route: state.route.map(({ name }) => name), showTabs: state.showTabs, activeTab: state.activeTab,
        column: state.columnOnScreen?.name, isolated: [...state.isolatedSwimlaneIds], entries: state.visibleEntries.map(({ uuid }) => uuid), dividers: state.slice && [...state.slice.dividerColumns.keys()],
        scroll: state.viewScrollTarget, opens: state.viewInitialPosition, search: state.searchPlaceholder, copied: state.copied, generation: state.paging.generation,
        jumping: state.paging.jumping, pages: state.viewPaging && { top: state.viewPaging.topEdge, bottom: state.viewPaging.bottomEdge, reachesTail: state.viewPaging.reachesTail, start: state.viewPaging.logicalStart, end: state.viewPaging.logicalEnd, total: state.viewPaging.logicalTotal },
      }));
    },
  };
});

const read: Step[] = [['show', {}], ['answer', GET, whole()], ['answer', ROUTE, route]];

const scenes: Step[][] = [
  // The first read, its tabs, and the copy of what shows.
  [...read, ['select', 'do'], ['copy'], ['answer', COPY, null], ['wait', 1499], ['wait', 1], ['select', 'review'], ['copy'], ['fail', COPY, 'refused'], ['select', 'all'], ['select', 'gone'], ['copy'], ['answer', COPY, null], ['wait', 1000], ['copy'], ['answer', COPY, null], ['wait', 500], ['wait', 1000]],
  // A copy before anything is there.
  [['show', {}], ['copy'], ['consume'], ['answer', GET, whole({ taskId: null })], ['copy']],
  // A read that fails is tried again.
  [['show', {}], ['fail', GET, 'gone'], ['wait', 4999], ['wait', 1], ['fail', GET, 'gone'], ['show', { session: 's2' }], ['wait', 6000], ['answer', GET, whole({ sessionId: 's2' })], ['fail', ROUTE, 'gone'], ['wait', 9000]],
  // Another conversation before the first one came, and one after it.
  [['show', {}], ['show', { session: 's2' }], ['answer', GET, whole({ revision: 7 })], ['answer', GET, whole({ taskId: 't2' })], ['answer', ROUTE, route], ['show', { session: 's3' }], ['answer', GET, whole({ taskId: 't3', revision: 4 })], ['fail', ROUTE, 'gone'], ['show', { session: 's3', projectId: 'p2' }], ['answer', GET, { unchanged: true, revision: 4 }], ['show', { session: 's3', projectId: null }], ['answer', GET, delta({})]],
  // One column is no reason for tabs.
  [['show', { tab: 'do' }], ['answer', GET, whole()], ['answer', ROUTE, route.slice(1, 2)]],
  // An open that names a column: known, missing until the route is read again, and missing for good.
  [['show', { tab: 'do' }], ['answer', GET, whole()], ['answer', ROUTE, route], ['show', { tab: 'do' }], ['select', 'plan'], ['show', { tab: 'do' }], ['show', { tab: 'again' }], ['answer', ROUTE, route], ['show', { tab: 'new' }], ['answer', ROUTE, [...route, column('new', 'New', [9])]], ['show', { tab: 'all' }], ['answer', ROUTE, route], ['show', { tab: 'new' }], ['answer', ROUTE, route], ['show', { tab: 'all' }], ['show', { tab: 'new' }], ['fail', ROUTE, 'gone'], ['fail', ROUTE, 'gone']],
  // One stay in a column, scrolled to once.
  [...read, ['show', { tab: 'second' }], ['answer', ROUTE, route], ['consume'], ['consume'], ['show', { tab: 'bad' }], ['consume'], ['select', 'all'], ['consume']],
  // A turn a search found takes the tab of all.
  [...read, ['select', 'do'], ['show', { scroll: 'a5' }], ['consume'], ['show', { scroll: null }], ['select', 'do'], ['show', { scroll: 'a5' }], ['select', 'review'], ['show', { scroll: 'a7' }], ['show', { tab: 'do', scroll: 'a1' }]],
  // Where the terminal was.
  [['show', { anchor: 'here' }], ['answer', GET, whole()], ['show', {}], ['show', { anchor: 'nowhere' }], ['answer', ROUTE, route], ['select', 'do'], ['select', 'all']],
  [['show', { anchor: 'nowhere' }], ['answer', GET, whole()]],
  [['show', { anchor: 'other' }], ['answer', GET, whole()], ['show', { anchor: 'here' }]],
  // The agent goes on: nothing new, a change, one that shows the same, one that does not fit, and the end.
  [['show', {}], ['answer', GET, running()], ['answer', ROUTE, route], ['wait', 2500], ['answer', GET, { unchanged: true, revision: 1 }], ['wait', 2500], ['wait', 2500], ['answer', GET, delta({ upserts: [[10, added]] })], ['answer', ROUTE, route],
    ['wait', 2500], ['answer', GET, delta({ revision: 3, baseRevision: 2, length: 11 })], ['wait', 2500], ['answer', GET, delta({ revision: 9, baseRevision: 8, length: 11 })], ['wait', 2500], ['fail', GET, 'gone'], ['wait', 2500], ['answer', GET, running({ revision: 9, entries: talk(12) })], ['answer', ROUTE, route],
    ['wait', 2500], ['answer', GET, whole({ revision: 9, entries: talk(12) })], ['wait', 9000]],
  // The answer that says that the agent ended brings its last turns.
  [['show', {}], ['answer', GET, running()], ['answer', ROUTE, route], ['wait', 2500], ['answer', GET, whole({ revision: 2, entries: talk(12) })], ['answer', ROUTE, route], ['wait', 9000]],
  // An agent that another part of the app knows to run, and an answer after it ended.
  [['show', { live: [] }], ['answer', GET, whole()], ['answer', ROUTE, route], ['wait', 9000], ['show', { live: ['t1'] }], ['wait', 2500], ['show', { live: [] }], ['answer', GET, running({ revision: 5 })], ['show', { live: ['t1', 't2'] }], ['wait', 2500], ['show', { live: [] }], ['fail', GET, 'late'], ['wait', 5000]],
  // Isolated columns, a saved copy and a queued session.
  [['show', {}], ['answer', GET, whole({ sessionStatus: 'queued', sessions: [session({ isolatedSwimlaneId: 'review' }), session({ isolatedSwimlaneId: 'do' }), session()] })], ['answer', ROUTE, route], ['wait', 2500], ['answer', GET, whole({ sessionStatus: 'queued', sessions: [session({ isolatedSwimlaneId: 'review' })] })]],
  // A long conversation: a column in the history, one stay of it, and back.
  [['show', {}], ['answer', GET, cut], ['answer', TIMELINE, times], ['answer', ROUTE, longRoute], ['near', 'top'], ['answer', PAGE, { status: 'ok', ...page('A', 30, 40) }], ['copy'], ['select', 'review'], ['select', 'plan'], ['answer', PAGE, { status: 'ok', ...page('A', 0, 12) }], ['copy'], ['select', 'do'], ['answer', PAGE, { status: 'ok', ...page('A', 10, 31) }], ['show', { tab: 'late' }], ['consume'], ['select', 'all'], ['start'], ['answer', PAGE, { status: 'ok', ...page('A', 0, 20) }]],
  [['show', { scroll: 'A-15' }], ['answer', GET, cut], ['answer', TIMELINE, times], ['answer', ROUTE, longRoute], ['answer', LOCATE, { status: 'found', page: page('A', 10, 20) }], ['consume'], ['show', {}], ['select', 'plan']],
  // "Nothing new" as the answer to a read of everything, and a turn with no name to scroll to.
  [['show', {}], ['answer', GET, { unchanged: true, revision: 1 }], ['wait', 5000]],
  [['show', { scroll: '' }], ['answer', GET, whole()], ['answer', ROUTE, route], ['consume']],
];

/** What a conversation still does once it closed. */
const closed: Step[][] = [
  [...looked([['show', {}]]), ['close'], ['answer', GET, whole()], ['wait', 9000]],
  [...looked([['show', {}]]), ['close'], ['fail', GET, 'gone'], ['wait', 6000]],
  [...looked([['show', {}], ['answer', GET, whole()]]), ['close'], ['fail', ROUTE, 'gone'], ['wait', 6000]],
  [...looked([['show', {}], ['answer', GET, running()], ['answer', ROUTE, route], ['wait', 2500]]), ['close'], ['fail', GET, 'late'], ['wait', 5000]],
  [...looked([['show', {}], ['answer', GET, running()], ['answer', ROUTE, route], ['wait', 2500]]), ['close'], ['answer', GET, running({ revision: 2 })], ['wait', 5000]],
  [...looked([...read, ['copy']]), ['close'], ['answer', COPY, null], ['wait', 2000]],
];

const named = (change: object, entries = talk(3)) => response(entries, undefined, change);
const replies = {
  held: named({}),
  delta: { ...delta({ length: 4, upserts: [[1, added], [3, turn('A', 3)]] }) },
};

export default {
  conversation: { call: conversation, now: NOW, inputs: [...scenes.map(looked), ...closed].map((steps) => [requests, anchors, steps]) },
  'route-signature': {
    call: routeSignature,
    inputs: [[[]], [route], [[column('a', 'A', [], { icon: 'star' }), column('b', 'B', [1, 2])]]],
  },
  'transcript-signature': {
    call: transcriptSignature,
    inputs: [
      [null], [named({}, [])], [named({})], [named({}, talk(4))], [named({ sessionStatus: 'running', degraded: true, source: 'archive', sessions: [session({ isolatedSwimlaneId: 'b' }), session({ isolatedSwimlaneId: 'a' })] })],
      [named({ sessionStatus: null, source: 'index' }, [{ kind: 'tool_result', uuid: 'r', ts: 1.5, toolUseId: 't', content: 'done \u{1F600}' }])],
      [named({}, [{ kind: 'assistant', uuid: 'x', ts: 0, blocks: [{ type: 'text', text: 'one' }, { type: 'thinking', text: 'three' }, { type: 'tool_use', id: 't', name: 'Read', input: { text: 'long' } }] }])],
      [named({}, [{ kind: 'system', uuid: 'y', ts: 3, subtype: 'compaction', text: 'shorter' }])],
    ],
  },
  'response-after-delta': {
    call: (held: TranscriptGetResponse | null, reply: Parameters<typeof responseAfterReply>[1]) => {
      const next = responseAfterReply(held, reply);
      if (!next) return next;
      const { entries, ...about } = next;
      return { ...about, places: entries.map((entry) => held?.entries.indexOf(entry) ?? -1), uuids: entries.map((entry) => entry.uuid) };
    },
    inputs: [[replies.held, replies.delta], [null, replies.delta], [replies.held, { ...replies.delta, baseRevision: 3 }], [replies.held, delta({ length: 2 })], [replies.held, delta({ length: 0, archivedAgentName: null, conversations: [extent('A', 3, 0)] })]],
  },
};
