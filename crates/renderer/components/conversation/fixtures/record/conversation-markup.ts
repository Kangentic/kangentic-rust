// What the parts of a conversation draw first. No text starts or ends with a space, which `pieces` could not tell.
import * as React from 'react';
import { i18n } from '@lingui/core';
import { LinguiContext } from '@lingui/react';
import { drawn, mount, play } from './page';
import { elements } from './layout-effects';
import { pieces } from './pieces';
import { ConversationBody } from '../../../../../../src/renderer/components/conversation/ConversationBody';
import { buildSnippet, ConversationSearchBar } from '../../../../../../src/renderer/components/conversation/ConversationSearchBar';
import { ConversationSkeleton, skeletonRowHeights } from '../../../../../../src/renderer/components/conversation/ConversationSkeleton';
import {
  basename,
  ConversationRow,
  ConversationView,
  EdgeRow,
  summarizeInput,
  type ConversationViewPaging,
} from '../../../../../../src/renderer/components/conversation/ConversationView';
import { reconcileDisplayRows } from '../../../../../../src/renderer/components/conversation/display-rows';
import type { ConversationState } from '../../../../../../src/renderer/components/conversation/use-conversation-state';
import type { TaskReportColumn, TaskReportRouteColumn, TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype } from '../../../../../../src/shared/types';

const h = React.createElement;
const nothing = () => {};
/** Draws in a window of this height. The port's tests have no window, and there the skeleton has no rows. */
const inWindow = <Result>(height: number, screen: number | undefined, draw: () => Result): Result => {
  const page = globalThis.window as unknown as { innerHeight: number; screen?: { height: number } };
  Object.assign(page, { innerHeight: height, screen: screen === undefined ? undefined : { height: screen } });
  try {
    return draw();
  } finally {
    Object.assign(page, { innerHeight: 800, screen: undefined });
  }
};
const TS = Date.parse('2026-10-20T17:51:00.000Z');
// A date of this year is drawn without its year, so the recorder's clock stands in the year of TS.
const NOW = '2026-10-21T10:00:00.000Z';

const user = (uuid: string, text: string, ts = TS): TranscriptEntry => ({ kind: 'user', uuid, ts, text });
const agent = (uuid: string, blocks: TranscriptBlock[], more: object = {}): TranscriptEntry => ({ kind: 'assistant', uuid, ts: TS, blocks, ...more });
const call = (id: string, name: string, input: unknown): TranscriptBlock => ({ type: 'tool_use', id, name, input });
const answer = (toolUseId: string, content: string, more: object = {}): TranscriptEntry => ({ kind: 'tool_result', uuid: `r-${toolUseId}`, ts: TS + 60_000, toolUseId, content, ...more });
const line = (subtype: string, text: string): TranscriptEntry => ({ kind: 'system', uuid: `${subtype}-${text}`, ts: TS, subtype: subtype as TranscriptSystemSubtype, text });

const EDIT = { file_path: 'C:\\work\\src\\main.rs', old_string: 'one\ntwo\n\nthree', new_string: 'one\n2\n\nthree\nfour' };
const EDITS = { file_path: '/work/notes/', edits: [{ old_string: '', new_string: 'a' }, { old_string: 'gone\n', new_string: '' }, { old_string: 'same', new_string: 'same' }] };
const WHOLE = { file_path: 'new.txt', content: 'first\n\nlast' };
const PLAN = { plan: '# Do it\n\n- one\n- two' };
const smile = '\u{1F600}';

/** The entries, what is open, the name of the agent, and the column of a divider. */
type RowCase = [entries: TranscriptEntry[], open: string[], agentName: string, column?: TaskReportColumn, isolated?: boolean];
const COLUMN: TaskReportColumn = { swimlaneId: 'review', name: 'Code Review', color: '#3b82f6', icon: 'git-merge', role: null };
const called = (input: unknown, open: boolean, ...answers: TranscriptEntry[]): RowCase => [[agent('a', [call('t', 'Tool', input)]), ...answers], open ? ['t'] : [], 'Claude'];

const ROWS: RowCase[] = [
  [[user('u', 'A \x1b[31mred\x1b[0m **question** <b> & `code`')], [], ''],
  [[user('u', 'no time', 0)], [], ''],
  [[user('u', '')], [], 'Claude'],
  [[agent('a', [{ type: 'text', text: 'one\n\n- two\x1b[0m' }], { model: 'claude-opus-4-1-20250805' })], [], 'Claude'],
  [[agent('a', [{ type: 'text', text: 'x' }], { model: 'some-model' })], [], ''],
  [[agent('a', [{ type: 'text', text: 'x' }], { model: '', agentName: 'reviewer', ts: 0 })], [], 'Claude'],
  [[agent('a', [{ type: 'text', text: 'x' }], { agentName: '' })], [], 'Claude'],
  [[agent('a', [])], [], 'Claude'],
  [[agent('a', [{ type: 'thinking', text: '  hm\x1b[1m\nso  ' }, { type: 'text', text: 'x' }, { type: 'thinking', text: 'more' }])], ['a:think:2'], 'Claude'],
  [[agent('a', [{ type: 'thinking', text: '  hm\x1b[1m\nso  ' }])], ['a:think:0'], 'Claude'],
  ...[false, true].flatMap((open): RowCase[] => [
    called({ command: 'ls -l', 10: 1.5, 2: [true, null, {}] }, open),
    called({ command: 'ls' }, open, answer('t', 'a file\x1b[0m\n')),
    called({ command: 'ls' }, open, answer('t', 'no such file', { isError: true })),
    called(EDIT, open),
    called(EDIT, open, answer('t', 'done')),
    called(EDIT, open, answer('t', 'no match', { isError: true })),
    called(EDITS, open),
    called(WHOLE, open),
    called({ content: 'a' }, open),
    called(null, open),
    called('typed text', open),
    called([], open),
    called(12, open),
    called({ text: 'x'.repeat(200) }, open),
  ]),
  called({ command: 'ls' }, true, answer('t', '')),
  called({ command: 'ls' }, true, answer('t', 'x'.repeat(4000))),
  called({ command: 'ls' }, true, answer('t', 'x'.repeat(4001))),
  called({ command: 'ls' }, true, answer('t', `${'x'.repeat(3999)}${smile} and more`)),
  called('y'.repeat(119) + smile, false),
  called(PLAN, false),
  called(PLAN, false, answer('t', 'approved', { approval: 'automatic' })),
  called(PLAN, false, answer('t', 'approved', { approval: 'user', plan: 'Another **plan**' })),
  [[agent('a', [call('t', 'Tool', PLAN)]), answer('t', 'approved', { approval: 'user' })], ['t:collapsed'], 'Claude'],
  [[agent('a', [{ type: 'text', text: 'both' }, call('t', 'Read', { path: 'a' }), call('s', 'Bash', { command: 'b' })]), answer('s', 'second'), answer('t', 'first')], ['s'], 'Claude'],
  [[answer('gone', 'nobody asked')], [], 'Claude'],
  [[answer('gone', 'nobody asked\nfor this')], ['orphan:r-gone'], 'Claude'],
  [[answer('gone', 'z'.repeat(5000), { isError: true })], ['orphan:r-gone'], 'Claude'],
  [[answer('gone', `${'z'.repeat(119)}${smile}`)], [], 'Claude'],
  ...(['compaction', 'command', 'command_output', 'session_boundary', 'truncated', 'something_new'].flatMap((subtype): RowCase[] => [
    [[line(subtype, '  \x1b[1mNew session ')], [], ''],
    [[line(subtype, 'Resumed session')], [], ''],
    [[line(subtype, 'Session resumed')], [], ''],
    [[line(subtype, 'Aider chat started at 2026-10-20 17:51:00')], [], ''],
    [[line(subtype, 'Aider chat started at a\nb')], [], ''],
    [[line(subtype, '/compact now')], [], ''],
  ])),
  [[line('session_boundary', 'Code Review')], [], '', COLUMN, false],
  [[line('session_boundary', 'Code Review')], [], '', { ...COLUMN, icon: null, role: 'done' }, true],
];

const row = (entries: TranscriptEntry[], open: string[], agentName: string, dividerColumn?: TaskReportColumn, dividerIsolated?: boolean) =>
  pieces(drawn(h(ConversationRow, { row: reconcileDisplayRows([], entries)[0], agentName, expandedKeys: new Set(open), toggleExpanded: nothing, dividerColumn, dividerIsolated })));

type Edge = 'loading' | 'error' | null;
interface View {
  entries: TranscriptEntry[];
  degraded?: boolean;
  source?: string;
  unavailableReason?: string;
  agentName?: string;
  archivedAgentName?: string | null;
  searchPlaceholder?: string;
  edges?: [top: Edge, bottom: Edge];
}
const paged = (edges: [Edge, Edge]): ConversationViewPaging => ({
  topEdge: edges[0], bottomEdge: edges[1], reachesTail: edges[1] === null, logicalByUuid: new Map(), logicalStart: 0, logicalEnd: 0, logicalTotal: 0,
  timeAt: () => null, onNearEdge: nothing, onRetry: nothing, onReaderMove: nothing, onJumpToLatest: nothing, onJumpToStart: nothing, onFarSeek: () => Promise.resolve('dropped'),
} as unknown as ConversationViewPaging);
const viewed = ({ edges, source = 'live', degraded = false, ...view }: View) => ({
  ...view, degraded, source, scrollToTurnUuid: null, onConsumedScroll: nothing, autoFollowNewMessages: true, initialPosition: { kind: 'bottom' }, isFocused: true,
  paging: edges && paged(edges),
});
const view = (given: View) => pieces(drawn(h(ConversationView, viewed(given) as never)));
const SOME = [user('u', 'hello'), agent('a', [{ type: 'text', text: 'hi' }])];

interface Body {
  state: { hasResponse: boolean; ready: boolean; route: TaskReportRouteColumn[]; showTabs: boolean; activeTab: string; onScreen?: number; isolated?: string[]; jumping?: boolean; jumpLabelTs?: number | null; archivedAgentName?: string; degraded?: boolean; source?: string };
  entries: TranscriptEntry[];
  tabIdPrefix?: string;
}
const body = ({ state, entries, tabIdPrefix }: Body) => inWindow(0, undefined, () => pieces(drawn(h(ConversationBody, {
  state: {
    response: state.hasResponse ? { entries: [], degraded: state.degraded ?? false, source: state.source ?? 'live', agentName: 'Claude', archivedAgentName: state.archivedAgentName } : null,
    ready: state.ready, route: state.route, showTabs: state.showTabs, activeTab: state.activeTab,
    columnOnScreen: state.onScreen === undefined ? null : state.route[state.onScreen],
    isolatedSwimlaneIds: new Set(state.isolated ?? []),
    selectTab: nothing, consumeScroll: nothing,
    paging: { jumping: state.jumping ?? false, jumpLabelTs: state.jumpLabelTs ?? null, generation: 0 },
    slice: null, visibleEntries: entries, viewScrollTarget: null, viewInitialPosition: { kind: 'bottom' }, searchPlaceholder: 'Search Executing',
  } as unknown as ConversationState,
  isFocused: true, autoFollowNewMessages: true, tabIdPrefix,
}))));
const column = (swimlaneId: string, name: string, icon: string | null, role: string | null): TaskReportRouteColumn => ({ swimlaneId, name, color: '#10b981', icon, role, totalMs: 0, activeMs: null, waitingMs: null, visits: [] } as TaskReportRouteColumn);
const ROUTE = [column('executing', 'Executing', 'square-play', null), column('review', 'Code Review', null, 'done')];
const shows = { hasResponse: true, ready: true, route: ROUTE, showTabs: true, activeTab: 'all' };

const NOTES = [`${'a'.repeat(30)}needle${'b'.repeat(30)}`, `${'a'.repeat(60)}needle${'b'.repeat(60)}`, `${'a'.repeat(41)}needle${smile}${'b'.repeat(40)}`, 'needle', `${smile.repeat(25)}needle${smile.repeat(25)}`];

/** What the search bar finds in these turns for this text: the turn, what shows of it and which part is marked. */
const searched = async (entries: TranscriptEntry[], query: string) => {
  const { render } = ConversationSearchBar as unknown as { render: (props: object, ref: null) => unknown };
  const lines = await play([['type', query], ['wait', 120], ['look']], ({ note }) => {
    const bar = mount((props: object) => {
      // The hooks of the recordings have no handle for a parent, which nothing here takes.
      const { H: hooks } = (React as unknown as Record<string, { H: Record<string, unknown> }>).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
      hooks.useImperativeHandle = nothing;
      (LinguiContext as unknown as { _currentValue: object })._currentValue = { i18n, _: i18n._.bind(i18n) };
      return render(props, null);
    }, { rows: reconcileDisplayRows([], entries), onNavigate: () => true });
    const named = (name: string) => elements(bar.result()).filter(({ props }) => props['data-testid'] === name);
    return {
      type: (text: string) => (named('conversation-search-input')[0].props.onChange as (event: object) => void)({ target: { value: text } }),
      look: () => named('conversation-search-result').forEach(({ key, props }) => {
        const { text, highlightStart, highlightEnd } = (props.children as { props: Record<string, unknown> }).props;
        note(String(key), (text as string).toWellFormed(), highlightStart, highlightEnd);
      }),
    };
  });
  return lines.at(-1);
};

export default {
  'conversation-row': { call: row, inputs: ROWS },
  'conversation-edge': {
    call: (edge: 'top' | 'bottom', status: 'loading' | 'error', top: number, jumps: boolean) =>
      pieces(drawn(h(EdgeRow, { edge, status, top, onRetry: nothing, onJumpToStart: jumps ? nothing : undefined }))),
    inputs: (['top', 'bottom'] as const).flatMap((edge) => (['loading', 'error'] as const).flatMap((status) => [[edge, status, 0, true], [edge, status, 152, false]] as Array<[typeof edge, typeof status, number, boolean]>)),
  },
  'conversation-view': {
    call: view,
    inputs: [
      ...['unsupported_agent', 'no_agent_session_id', 'file_missing', undefined].map((unavailableReason) => ({ entries: [], source: 'none', unavailableReason })),
      { entries: SOME, source: 'none' },
      { entries: [] },
      { entries: [], degraded: true, archivedAgentName: 'Claude' },
      { entries: SOME, archivedAgentName: 'Claude', source: 'archive' },
      { entries: SOME, archivedAgentName: '', searchPlaceholder: 'Search Executing' },
      { entries: SOME, edges: [null, null] },
      { entries: SOME, edges: ['loading', 'error'] },
      { entries: SOME, edges: ['error', null] },
    ].map((given): [View] => [given as View]),
  },
  'conversation-body': {
    call: body,
    inputs: ([
      { state: { ...shows, hasResponse: false }, entries: SOME },
      { state: { ...shows, ready: false }, entries: SOME },
      { state: shows, entries: SOME },
      { state: { ...shows, showTabs: false, archivedAgentName: 'Claude' }, entries: SOME },
      { state: { ...shows, activeTab: 'review', onScreen: 1, isolated: ['review'] }, entries: [] },
      { state: { ...shows, activeTab: 'review', onScreen: 1, isolated: ['review'] }, entries: SOME, tabIdPrefix: 'left' },
      { state: { ...shows, jumping: true }, entries: SOME },
      { state: { ...shows, jumping: true, jumpLabelTs: TS, showTabs: false }, entries: [] },
      { state: { ...shows, jumping: true, activeTab: 'review', onScreen: 1 }, entries: [] },
      { state: { ...shows, degraded: true, source: 'archive', archivedAgentName: 'Claude' }, entries: SOME },
      { state: { ...shows, degraded: true, source: 'archive', archivedAgentName: 'Claude' }, entries: [] },
      { state: { ...shows, source: 'none' }, entries: [] },
    ] as Body[]).map((given): [Body] => [given]),
    now: NOW,
  },
  'skeleton-heights': {
    call: (cover: number) => {
      const heights = inWindow(cover, undefined, skeletonRowHeights);
      const onScreen = inWindow(0, cover, skeletonRowHeights);
      if (heights.join() !== onScreen.join()) throw new Error('the screen counts as the window does');
      return heights;
    },
    inputs: [0, 1, 84, 85, 216, 800, 1080, 2160.5].map((cover): [number] => [cover]),
  },
  skeleton: {
    call: (labelTs: number | null, className?: string) => inWindow(0, undefined, () => pieces(drawn(h(ConversationSkeleton, { labelTs, className })))),
    inputs: [[null], [TS, 'min-h-0 flex-1']] as Array<[number | null, string?]>,
    now: NOW,
  },
  'search-snippet': {
    call: (text: string, start: number, end: number) => {
      const found = buildSnippet(text, start, end);
      return { ...found, snippet: found.snippet.toWellFormed() };
    },
    inputs: NOTES.map((text): [string, number, number] => [text, text.indexOf('needle'), text.indexOf('needle') + 6]),
  },
  'search-matches': {
    call: searched,
    inputs: ([
      [SOME, '  HI '], [SOME, '   '], [SOME, ''], [SOME, 'nobody said this'],
      [Array.from({ length: 201 }, (_, index) => user(`u${index}`, `needle ${index}`)), 'needle'],
      // Small letters can be longer than the text that shows.
      [[user('u', '\u0130\u0130 needle and more'), agent('a', [{ type: 'text', text: 'a needle and a needle' }, call('t', 'Bash', { command: 'needle' })])], 'Needle'],
      [[user('u', 'is\u0130t'), user('v', '\u03a3\u0391\u03a3')], '\u0130t'],
    ] as Array<[TranscriptEntry[], string]>),
  },
  'file-name': { call: basename, inputs: [null, '', '/', '\\\\', 'a.txt', '/a/b.txt', 'C:\\a\\b\\', 'a//b//'].map((path): [string | null] => [path]) },
  'input-summary': {
    call: (input: unknown) => summarizeInput(input).toWellFormed(),
    inputs: [null, '', 'ls', `${'x'.repeat(119)}${smile}`, 'x'.repeat(130), {}, [], 1.0, true, { b: 1, a: [2, 'c\u2028'] }, { text: 'x'.repeat(109) }, { text: 'x'.repeat(110) }, { text: `${'x'.repeat(110)}${smile}` }].map((input): [unknown] => [input]),
  },
};
