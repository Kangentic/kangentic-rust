/** From the cases of `tests/ui/conversation-*.spec.ts`. */
import type { Answers, Step, Walk } from '../../../../../../scripts/port-walk';

const MINUTE = 60_000;
const START = Date.UTC(2026, 9, 1, 9, 0, 0);
const at = (minutes: number) => START + minutes * MINUTE;
const iso = (minutes: number) => new Date(at(minutes)).toISOString();

const LIST = 'conversation-scroll-container';
const SEARCH = 'conversation-search-input';
const THUMB = 'conversation-scrollbar-thumb';
const RAIL = 'conversation-scrollbar-rail';

const user = (uuid: string, minutes: number, text: string) => ({ kind: 'user', uuid, ts: at(minutes), text });
const agent = (uuid: string, minutes: number, blocks: object[]) => ({ kind: 'assistant', uuid, ts: at(minutes), model: 'claude-opus-4-8', blocks });
const says = (text: string) => ({ type: 'text', text });
const result = (uuid: string, minutes: number, toolUseId: string, content: string, more: object = {}) => ({ kind: 'tool_result', uuid, ts: at(minutes), toolUseId, content, isError: false, ...more });

/** Turns of different heights: one line, some lines, and an answer with a tool. */
const many = (count: number) => Array.from({ length: count }, (_, index) => {
  if (index % 3 === 0) return user(`turn-${index}`, index, `Question ${index}`);
  if (index % 3 === 1) return agent(`turn-${index}`, index, [says(`Answer ${index}. ${'It takes some more words to fill a few lines. '.repeat(1 + (index % 5) * 2)}`)]);
  return agent(`turn-${index}`, index, [says(`## Heading ${index}\n\nA paragraph.\n\n- one\n- two`), { type: 'tool_use', id: `tool-${index}`, name: 'Read', input: { file_path: `src/file-${index}.ts` } }]);
});

/** One of every kind of turn. */
const KINDS = [
  user('question', 0, 'USER_QUESTION_ALPHA'),
  agent('answer', 1, [
    says('ASSISTANT_TEXT_ALPHA'),
    { type: 'thinking', text: 'INNER_THOUGHT_ALPHA' },
    { type: 'tool_use', id: 'read', name: 'Read', input: { file: 'auth.ts' } },
    { type: 'tool_use', id: 'edit', name: 'Edit', input: { file_path: '/mock/greet.ts', old_string: 'const value = 1;', new_string: 'const value = 2;' } },
  ]),
  result('read-result', 2, 'read', 'TOOL_RESULT_BODY_ALPHA'),
  { kind: 'system', uuid: 'compacted', ts: at(3), subtype: 'compaction', text: 'compacted' },
  result('orphan', 4, 'nobody', 'ORPHAN_RESULT_ALPHA', { isError: true }),
  { kind: 'system', uuid: 'boundary', ts: at(5), subtype: 'session_boundary', text: 'New session' },
  agent('plan', 6, [{ type: 'tool_use', id: 'plan-call', name: 'ExitPlanMode', input: { plan: '## Context\n\nPLAN_BODY', planFilePath: '/mock/plans/bravo.md' } }]),
  result('plan-result', 7, 'plan-call', 'User has approved your plan.', { approval: 'user' }),
  user('again', 8, 'USER_QUESTION_BRAVO'),
];

const view = (name: string, props: object, steps: Step[], more: Partial<Walk> = {}): Walk => ({
  name: `view ${name}`, draw: 'view', moves: true, steps, ...more,
  props: { degraded: false, source: 'live', agentName: 'Claude Code', scrollToTurnUuid: null, autoFollowNewMessages: true, isFocused: true, ...props },
});
const entries = many(40);

const VIEWS: Walk[] = [
  view('opens at the end', { entries }, [{ wait: 400 }]),
  view('opens at a turn', { entries, scrollToTurnUuid: 'turn-12' }, [{ wait: 400 }, { wait: 2000 }]),
  view('opens at a place it was given', { entries, initialPosition: { kind: 'uuid', uuid: 'turn-20' } }, [{ wait: 400 }]),
  view('opens at the start', { entries, initialPosition: { kind: 'top' } }, [{ wait: 400 }]),
  view('opens at a command, so at the turn after it', { entries: [...many(20), user('command', 21, '/code-review'), user('after', 22, 'CMDANCHOR_CONTENT'), ...many(12).map((entry) => ({ ...entry, uuid: `late-${entry.uuid}` }))], scrollToTurnUuid: 'command' }, [{ wait: 400 }]),
  view('goes to a turn later', { entries }, [{ wait: 400 }, { set: { props: { scrollToTurnUuid: 'turn-5' } } }, { wait: 400 }, { set: { props: { scrollToTurnUuid: 'nobody' } } }, { wait: 2000 }]),
  view('every kind of turn', { entries: KINDS }, [
    { wait: 300 }, { scroll: [LIST, 0] }, { hover: 'css:[data-turn-uuid="question"]' },
    { click: 'conversation-thinking-toggle' }, { click: 'conversation-tool-toggle' }, { click: 'conversation-tool-toggle@1' }, { wait: 100 }, { click: 'conversation-tool-toggle' }, { click: 'conversation-plan-toggle' },
    { scroll: [LIST, 10_000] },
  ]),
  view('copies turns', { entries: KINDS }, [
    { wait: 300 }, { scroll: [LIST, 0] }, { wait: 100 }, { click: 'css:[data-turn-uuid="question"] button' }, { wait: 1600 },
    { click: 'css:[data-turn-uuid="answer"] button' }, { copy: 'css:[data-turn-uuid="answer"]' }, { copy: LIST },
  ]),
  view('copies a heading and a paragraph', { entries: [agent('blocks', 0, [says('## HEADING_ALPHA\n\nPARAGRAPH_BODY_ALPHA.')])] }, [{ copy: 'css:[data-turn-uuid="blocks"]' }]),
  view('that fits has no rail', { entries: many(2) }, [{ wait: 300 }, { wheel: [0, 1], on: LIST }, { set: { props: { entries: many(12) } } }, { wait: 300 }, { set: { props: { entries: many(2) } } }, { wait: 300 }]),
  view('that is lower than it was thought has no rail', { entries: Array.from({ length: 8 }, (_, index) => ({ kind: 'system', uuid: `boundary-${index}`, ts: at(index), subtype: 'session_boundary', text: 'New session' })) }, [{ wait: 300 }]),
  view('that comes back shorter has no rail', { entries: many(12) }, [{ wait: 300 }, { set: { props: { entries: [] } } }, { wait: 300 }, { set: { props: { entries: many(2) } } }, { wait: 300 }]),
  view('a wide table and a long word', { entries: [agent('wide', 0, [says(`| ${Array.from({ length: 30 }, (_, index) => `Col${index}`).join(' | ')} |\n|${' --- |'.repeat(30)}\n| ${Array.from({ length: 30 }, (_, index) => `Val${index}`).join(' | ')} |\n\n${'Unbreakable'.repeat(20)}`)])] }, [{ wait: 300 }], { width: 420 }),
  view('a turn that comes twice', { entries: [user('same', 0, 'DUPUUID_FIRST'), agent('other', 1, [says('DUPUUID_MIDDLE')]), user('same', 2, 'DUPUUID_REPLAY')] }, [{ wait: 100 }]),
  view('degraded', { entries: many(3), degraded: true, source: 'index', archivedAgentName: 'Claude Code' }, []),
  view('from the archive', { entries: many(3), source: 'archive', archivedAgentName: 'Claude Code' }, []),
  ...['unsupported_agent', 'no_agent_session_id', 'file_missing', undefined].map((unavailableReason) => view(`nothing, ${unavailableReason}`, { entries: [], source: 'none', unavailableReason }, [])),
  view('nothing yet, then turns', { entries: [] }, [{ set: { props: { entries } } }, { wait: 400 }]),
  view('follows at the end alone', { entries: many(30) }, [
    { wait: 400 }, { wheel: [0, 1], on: LIST }, { set: { props: { entries: many(32) } } }, { wait: 200 }, { scroll: [LIST, 0] }, { wait: 200 },
    { set: { props: { entries: many(34) } } }, { wait: 200 }, { click: 'conversation-jump-to-latest' }, { wait: 400 },
    { set: { props: { autoFollowNewMessages: false, entries: many(37) } } }, { wait: 200 },
  ]),
  view('is read by hand', { entries }, [
    { wait: 400 }, { wheel: [0, 1], on: LIST }, { scroll: [LIST, 900] }, { wait: 200 }, { scroll: [LIST, 200] }, { wait: 200 }, { scroll: [LIST, 1500.5] }, { wait: 200 }, { scroll: [LIST, 0] }, { wait: 400 },
  ]),
  view('gets narrower and lower', { entries }, [{ wait: 400 }, { wheel: [0, 1], on: LIST }, { scroll: [LIST, 800] }, { wait: 200 }, { set: { props: { height: 300 } } }, { wait: 300 }]),
  view('the thumb is dragged', { entries }, [
    { wait: 400 }, { wheel: [0, 1], on: LIST }, { hover: RAIL }, { down: THUMB }, { moveTo: [0, -100] }, { wait: 100 }, { moveTo: [0, -220] }, { wait: 100 }, { moveTo: [30, -2000] }, { wait: 100 }, { up: true }, { wait: 200 },
  ]),
  view('the rail is pressed', { entries }, [{ wait: 400 }, { wheel: [0, 1], on: LIST }, { down: RAIL }, { wait: 100 }, { up: true }, { wait: 300 }]),
  view('is searched', { entries: [...KINDS, ...many(20)] }, [
    { wait: 400 }, { key: 'Mod+f' }, { type: 'answer' }, { wait: 200 }, { key: 'Enter' }, { wait: 200 }, { key: 'Enter' }, { wait: 200 }, { key: 'Shift+Enter' }, { key: 'Shift+Enter' }, { wait: 200 },
    { click: 'conversation-search-next' }, { click: 'conversation-search-previous' }, { wait: 200 }, { hover: 'conversation-search-result@2' }, { click: 'conversation-search-result@2' }, { wait: 300 }, { wait: 2000 },
    { focus: SEARCH }, { key: 'ArrowDown' }, { key: 'Escape' }, { focus: SEARCH }, { type: '' }, { type: 'TOOL_RESULT_BODY' }, { click: 'conversation-search-result' }, { wait: 300 },
    { focus: SEARCH }, { type: 'INNER_THOUGHT' }, { key: 'Enter' }, { wait: 300 }, { focus: SEARCH }, { type: 'no such words' }, { wait: 100 },
  ]),
  view('search keeps its place while turns come', { entries: many(10) }, [{ wait: 300 }, { focus: SEARCH }, { type: 'question' }, { key: 'Enter' }, { set: { props: { entries: many(16) } } }, { wait: 200 }, { key: 'Enter' }, { wait: 200 }]),
  view('search keys without the focus of the window', { entries: many(4), isFocused: false }, [{ key: 'Mod+f' }, { set: { props: { isFocused: true } } }, { key: 'Mod+f' }]),
];

/** A conversation of 200 turns. The tail holds the last 50 and the pages the rest. */
const TAIL_FROM = 150;
const TURNS = 200;
const paged = (index: number) => ({ ...user(`turn-${index}`, index, `PAGED_TURN_${index} with enough words to give the row a little height`), origin: { conversationId: 'paged', position: index * 100 } });
const range = (from: number, to: number) => Array.from({ length: to - from }, (_, index) => paged(from + index));
const history = (from: number, to: number) => ({
  conversationId: 'paged', sourceToken: 'jsonl:fixture', startCursor: `j:${from * 100}`, endCursor: `j:${to * 100}`,
  startPosition: from * 100, endPosition: to * 100, totalPosition: TURNS * 100, reachedStart: from === 0, reachedEnd: to >= TAIL_FROM, entries: range(from, to),
});
const page = (from: number, to: number, after?: number): Answers => ({ 'transcripts.page': { ok: { status: 'ok', ...history(from, to) }, after } });
const pageSays = (answer: object, after?: number): Answers => ({ 'transcripts.page': { ok: answer, after } });

const meta = (more: object = {}) => ({ sessionId: 'session', agentName: 'Claude Code', startedAt: iso(0), exitedAt: iso(1), isolatedSwimlaneId: null, status: 'exited', ...more });
const transcript = (turns: object[], more: object = {}): Answers => ({
  'transcripts.get': {
    ok: {
      sessionId: 'session', taskId: 'task', taskTitle: 'Paging fixture task', agentName: 'Claude Code', startedAt: iso(0), sessionStatus: 'exited',
      source: 'live', sourcePath: '/mock/one.jsonl', entries: turns, degraded: false, sessions: [meta()], revision: 1, archivedAgentName: null, ...more,
    },
  },
});
const NOTICE = {
  kind: 'system', uuid: `kangentic-truncated:paged:${TAIL_FROM * 100}`, ts: at(TAIL_FROM), subtype: 'truncated',
  text: 'Earlier 14.6 KB of this conversation are not shown (the transcript is 19.5 KB).',
  earlierHistory: { conversationId: 'paged', cursor: `j:${TAIL_FROM * 100}`, position: TAIL_FROM * 100 },
};
const PAGED = transcript([NOTICE, ...range(TAIL_FROM, TURNS)], {
  conversations: [{ conversationId: 'paged', totalPosition: TURNS * 100, tailStartPosition: TAIL_FROM * 100, pageable: true, hasTimestamps: true }],
});
const TIMELINE: Answers = {
  'transcripts.timeline': { ok: { status: 'ok', conversationId: 'paged', samples: Array.from({ length: 20 }, (_, index) => ({ position: index * 1000, ts: at(index * 10) })) } },
};
const column = (swimlaneId: string, name: string, color: string, visits: number[], more: object = {}) => ({
  swimlaneId, name, color, icon: null, role: null, activeMs: null, waitingMs: null, totalMs: 0, visits: visits.map((minutes) => ({ startedAt: iso(minutes), durationMs: 0, activeMs: null, waitingMs: null })), ...more,
});
const route = (...columns: object[]): Answers => ({ 'sessions.getTaskRoute': { ok: columns } });
const NO_ROUTE = route();
const PAGED_ROUTE = route(column('executing', 'Executing', '#3b82f6', [5, 160]), column('review', 'Code Review', '#f59e0b', [20]));

const TOP: Step[] = [{ wheel: [0, 1], on: LIST }, { scroll: [LIST, 0] }];
const conversation = (name: string, answers: Answers, steps: Step[], props: object = {}, more: Partial<Walk> = {}): Walk => ({
  name: `conversation ${name}`, draw: 'conversation', moves: true, answers: { ...NO_ROUTE, ...TIMELINE, ...answers }, props: { ...props }, steps, ...more,
});
/** From the end of the conversation to its first quarter. */
const FAR: Step[] = [{ wheel: [0, 1], on: LIST }, { down: THUMB }, { moveTo: [0, -230] }];

const PAGING: Walk[] = [
  conversation('reads the page above', { ...PAGED, ...PAGED_ROUTE, ...page(110, 150, 300) }, [{ wait: 400 }, ...TOP, { wait: 100 }, { wait: 500 }, { wait: 300 }]),
  conversation('reads to its start', { ...PAGED, ...page(110, 150) }, [
    { wait: 400 }, ...TOP, { answers: page(40, 110) }, { wait: 300 }, ...TOP, { answers: page(0, 40) }, { wait: 300 }, ...TOP, { wait: 300 }, ...TOP, { wait: 300 },
  ]),
  conversation('an empty page at the start', { ...PAGED, ...pageSays({ status: 'ok', ...history(150, 150), reachedStart: true }, 300) }, [{ wait: 400 }, { wheel: [0, 1], on: LIST }, { scroll: [LIST, 300] }, { wait: 100 }, { wait: 500 }]),
  conversation('asks once while it reads', { ...PAGED, ...page(110, 150, 1000) }, [{ wait: 400 }, ...TOP, { wheel: [0, 1], on: LIST }, { scroll: [LIST, 100_000] }, { wait: 100 }, ...TOP, { wait: 100 }]),
  conversation('a hit in history', { ...PAGED, 'transcripts.locate': { ok: { status: 'found', page: history(10, 50) }, after: 200 } }, [{ wait: 100 }, { wait: 600 }, { wait: 2000 }], { scrollTarget: 'turn-30' }),
  ...['in_tail', 'not_found', 'busy', 'superseded'].map((status) => conversation(`a hit that is ${status}`, { ...PAGED, 'transcripts.locate': { ok: { status } } }, [{ wait: 600 }, { wait: 1500 }], { scrollTarget: 'turn-30' })),
  conversation('a hit nobody could look for', { ...PAGED, 'transcripts.locate': { error: 'The worker is gone' } }, [{ wait: 600 }], { scrollTarget: 'turn-30' }),
  conversation('a tab opens at a stay it reads', { ...PAGED, ...PAGED_ROUTE, ...page(0, 40, 100) }, [{ wait: 600 }, { click: 'conversation-route-tabs-review' }, { wait: 500 }], { tabRequest: { swimlaneId: 'executing' } }),
  conversation('a tab whose times come late', { ...PAGED, ...PAGED_ROUTE, ...page(0, 40), 'transcripts.timeline': { ok: { status: 'unavailable', reason: 'worker_unavailable' } } }, [{ wait: 300 }, { answers: TIMELINE }, { wait: 6000 }], { tabRequest: { swimlaneId: 'executing' } }),
  conversation('a page that failed', { ...PAGED, ...pageSays({ status: 'unavailable', reason: 'read_failed' }) }, [{ wait: 400 }, ...TOP, { wait: 200 }, { answers: page(110, 150) }, { click: 'text:Retry' }, { wait: 400 }]),
  conversation('a page that is refused', { ...PAGED, 'transcripts.page': { error: 'no' } }, [{ wait: 400 }, ...TOP, { wait: 400 }]),
  conversation('a worker that is busy', { ...PAGED, ...pageSays({ status: 'busy' }) }, [{ wait: 400 }, ...TOP, { wait: 200 }, { answers: page(110, 150) }, { wait: 3000 }]),
  conversation('a file that was written again', { ...PAGED, ...page(110, 150) }, [{ wait: 400 }, ...TOP, { wait: 300 }, { answers: pageSays({ status: 'reset', conversationId: 'paged' }) }, ...TOP, { wait: 500 }]),
  conversation('to the start and back', { ...PAGED, ...page(0, 40, 200) }, [{ wait: 400 }, { click: 'to-start' }, { wait: 500 }, { click: 'conversation-jump-to-latest' }, { wait: 500 }]),
  conversation('to the start and down', { ...PAGED, ...page(0, 40) }, [{ wait: 400 }, { click: 'to-start' }, { wait: 400 }, { answers: page(40, 80, 100) }, { wheel: [0, 1], on: LIST }, { scroll: [LIST, 100_000] }, { wait: 500 }]),
  conversation('to the start during a lookup', { ...PAGED, ...page(0, 40) }, [{ wait: 200 }, { click: 'to-start' }, { wait: 500 }], { scrollTarget: 'turn-30' }),
  conversation('a far drag that rests', { ...PAGED, ...page(30, 70, 100) }, [{ wait: 400 }, ...FAR, { wait: 50 }, { wait: 800 }, { moveTo: [0, -225] }, { up: true }, { wait: 300 }]),
  conversation('a far drag let go early', { ...PAGED, ...page(30, 70, 500) }, [{ wait: 400 }, ...FAR, { up: true }, { wait: 100 }, { wait: 800 }]),
  conversation('a far drag that fails once', { ...PAGED, ...pageSays({ status: 'unavailable', reason: 'read_failed' }) }, [{ wait: 400 }, ...FAR, { wait: 500 }, { answers: page(30, 70) }, { wait: 1500 }, { up: true }, { wait: 200 }]),
  conversation('two far drags that fail', { ...PAGED, ...pageSays({ status: 'unavailable', reason: 'read_failed' }) }, [{ wait: 400 }, ...FAR, { wait: 2500 }, { up: true }, { wait: 500 }, ...FAR, { wait: 2500 }, { up: true }, { wait: 500 }]),
  conversation('a far drag in a high window', { ...PAGED }, [{ wait: 400 }, { wheel: [0, 1], on: LIST }, { down: THUMB }, { moveTo: [0, -500] }, { wait: 300 }], { height: 900 }),
  conversation('held whole', transcript(range(0, 3)), [{ wait: 300 }, ...TOP, { wait: 300 }]),
];

/** Before the log, then Executing, Code Review, Executing again, and Merge without a turn. */
const STAYS = [
  user('before', -5, 'BEFORE_THE_LOG'), agent('exec-one', 1, [says('EXEC_ONE')]), { kind: 'system', uuid: 'review-boundary', ts: at(21), subtype: 'session_boundary', text: 'New session' },
  agent('review-one', 21, [says('REVIEW_ONE')]), agent('exec-two', 31, [says('EXEC_TWO')]),
];
const EXECUTING = column('executing', 'Executing', '#3b82f6', [0, 30]);
const REVIEW = column('review', 'Code Review', '#f59e0b', [20]);
const MERGE = column('merge', 'Merge', '#f97316', [50]);
const ROUTE = route(EXECUTING, REVIEW, MERGE);
const LONG_ROUTE = route(...Array.from({ length: 24 }, (_, index) => column(`lane-${index}`, `Column number ${index}`, '#3b82f6', [index], index % 2 === 0 ? { icon: 'rocket' } : {})));
const live = (turns: object[], more: object = {}) => transcript(turns, { sessionStatus: 'running', ...more });

const TABS: Walk[] = [
  conversation('has a tab for each column', { ...transcript(STAYS), ...ROUTE }, [
    { wait: 300 }, { click: 'conversation-route-tabs-executing' }, { wait: 300 }, { copy: LIST }, { click: 'copy' }, { wait: 1600 }, { focus: SEARCH }, { type: 'exec' }, { key: 'Enter' }, { wait: 200 },
    { click: 'conversation-route-tabs-merge' }, { wait: 200 }, { click: 'conversation-route-tabs-all' }, { wait: 300 }, { click: 'copy' },
  ]),
  conversation('is asked for another tab', { ...transcript(STAYS), ...ROUTE }, [
    { wait: 300 }, { set: { props: { tabRequest: { swimlaneId: 'review' } } } }, { wait: 300 }, { set: { props: { scrollTarget: 'exec-two' } } }, { wait: 400 },
    { answers: route(EXECUTING, REVIEW, MERGE, column('done', 'Done', '#22c55e', [60])) }, { set: { props: { tabRequest: { swimlaneId: 'done' } } } }, { wait: 300 },
    { set: { props: { tabRequest: { swimlaneId: 'executing', visitStartedAt: iso(30) } } } }, { wait: 400 },
  ]),
  conversation('opens on a tab', { ...transcript(STAYS), ...ROUTE }, [{ wait: 300 }], { tabRequest: { swimlaneId: 'review' } }),
  conversation('one column has no tabs', { ...transcript(STAYS), ...route(EXECUTING) }, [{ wait: 300 }]),
  conversation('a route that failed', { ...transcript(STAYS), 'sessions.getTaskRoute': { error: 'no' } }, [{ wait: 300 }]),
  conversation('a route that fails later', { ...transcript(STAYS), ...ROUTE }, [{ wait: 300 }, { answers: { 'sessions.getTaskRoute': { error: 'no' } } }, { set: { props: { tabRequest: { swimlaneId: 'review' } } } }, { wait: 300 }]),
  conversation('columns that ran alone', { ...transcript(STAYS, { sessions: [meta(), meta({ sessionId: 'alone', isolatedSwimlaneId: 'review' })] }), ...ROUTE }, [{ wait: 300 }, { hover: 'css:[data-testid="conversation-route-tabs-review"] svg' }, { wait: 800 }]),
  conversation('tabs that do not fit', { ...transcript(STAYS, { sessions: [meta(), meta({ sessionId: 'alone', isolatedSwimlaneId: 'review' })] }), ...ROUTE }, [{ wait: 300 }, { hover: 'conversation-route-tabs-review' }, { wait: 800 }], {}, { width: 240 }),
  conversation('more tabs than fit', { ...transcript(STAYS), ...LONG_ROUTE }, [{ wait: 300 }, { set: { props: { tabRequest: { swimlaneId: 'lane-20' } } } }, { wait: 400 }, { focus: 'conversation-route-tabs-lane-20' }, { key: 'ArrowRight' }, { wait: 200 }, { key: 'Home' }, { wait: 200 }], {}, { width: 420 }),
  conversation('opens where the terminal was', transcript(many(40)), [{ wait: 400 }], { tuiAnchor: { sessionId: 'session', visibleLines: ['Heading 14', 'A paragraph.', 'Question 15'], atBottom: false } }),
  conversation('of another session', transcript(many(10)), [{ wait: 300 }, { answers: transcript(STAYS, { sessionId: 'other' }) }, { set: { props: { anchorSessionId: 'other' } } }, { wait: 300 }]),
  conversation('that cannot be read', { 'transcripts.get': { error: 'no' } }, [{ wait: 300 }, { answers: transcript(STAYS) }, { wait: 5200 }]),
];

const poll = (answer: object): Answers => ({ 'transcripts.get': { ok: answer } });
const LIVE: Walk[] = [
  conversation('grows while it runs', { ...live(many(20)), ...ROUTE }, [
    { wait: 400 }, { answers: poll({ unchanged: true, revision: 1 }) }, { wait: 2600 }, { answers: live(many(22), { revision: 2 }) }, { wait: 2600 },
    { answers: poll({ delta: true, baseRevision: 2, length: 23, upserts: [[22, user('late', 40, 'A late turn')]], sessionId: 'session', taskId: 'task', taskTitle: 'Paging fixture task', agentName: 'Claude Code', startedAt: iso(0), sessionStatus: 'running', source: 'live', sourcePath: null, degraded: false, sessions: [meta()], revision: 3, archivedAgentName: null }) },
    { wait: 2600 }, { wait: 2600 }, { answers: { 'transcripts.get': { error: 'gone' } } }, { wait: 2600 }, { answers: live(many(24), { revision: 5, sessionStatus: 'exited' }) }, { wait: 2600 }, { wait: 2600 },
  ], { follows: true }),
  conversation('of a task that runs again', transcript(many(4), { sessionStatus: 'suspended' }), [{ wait: 300 }, { answers: transcript(many(6), { revision: 2 }) }, { wait: 2600 }, { set: { props: { live: [] } } }, { wait: 2600 }], { live: ['task'] }),
  conversation('grows below a reader of history', { ...PAGED, ...page(110, 150) }, [{ wait: 400 }, ...TOP, { wait: 400 }]),
];

export const CONVERSATION_WALKS: Walk[] = [
  ...VIEWS, ...PAGING, ...TABS, ...LIVE,
  { name: 'skeleton', draw: 'skeleton', props: { labelTs: at(30) } },
  { name: 'skeleton without a time', draw: 'skeleton', props: { labelTs: null }, width: 300 },
];
