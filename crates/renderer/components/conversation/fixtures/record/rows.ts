// The rows, the tabs of a route, the scrollbar and where to scroll.
import { isSlashCommandRow, reconcileDisplayRows, speakerGroup } from '../../../../../../src/renderer/components/conversation/display-rows';
import type { DisplayRow } from '../../../../../../src/renderer/components/conversation/display-rows';
import {
  columnTimeRanges,
  firstEntryOfStay,
  isolatedSwimlaneIdsFromKey,
  isolatedSwimlaneIdsKey,
  sliceConversationByRoute,
} from '../../../../../../src/renderer/components/conversation/route-slice';
import { computeThumbGeometry, isScrolledToBottom, logicalAtOffset, offsetAtLogical, thumbPositionToOffset } from '../../../../../../src/renderer/components/conversation/scrollbar-math';
import type { MeasuredRow } from '../../../../../../src/renderer/components/conversation/scrollbar-math';
import { computeSettleScrollTop, estimatedOffsetForIndex } from '../../../../../../src/renderer/components/conversation/settle-scroll';
import { matchTuiViewportToRow } from '../../../../../../src/renderer/components/conversation/tui-anchor';
import { __setLocaleForTests } from '../../../../../../src/renderer/lib/datetime';
import type { TaskReportRouteColumn, TranscriptEntry } from '../../../../../../src/shared/types';
import { shown } from './paging';

const user = (uuid: string, text: string, ts = 1): TranscriptEntry => ({ kind: 'user', uuid, ts, text });
const says = (uuid: string, text: string, ts = 2): TranscriptEntry => ({ kind: 'assistant', uuid, ts, blocks: [{ type: 'text', text }] });
const calls = (uuid: string, id: string, input: unknown = { command: 'ls' }, ts = 3): TranscriptEntry => ({ kind: 'assistant', uuid, ts, blocks: [{ type: 'tool_use', id, name: 'Bash', input }] });
const answers = (uuid: string, toolUseId: string, content: string, more: object = {}): TranscriptEntry => ({ kind: 'tool_result', uuid, ts: 4, toolUseId, content, ...more });

/** Each step names entries of the pool, so the same number is the same object. */
function rowsOf(pool: TranscriptEntry[], steps: number[][]) {
  let previous: DisplayRow[] = [];
  return steps.map((step) => {
    const rows = reconcileDisplayRows(previous, step.map((index) => pool[index]));
    const answer = {
      sameList: rows === previous,
      rows: rows.map((row) => ({
        uuid: row.uuid,
        kept: previous.indexOf(row),
        entry: pool.indexOf(row.entry),
        results: Object.fromEntries(row.results),
        estimatedHeight: row.estimatedHeight,
        searchText: row.searchText,
        searchSegments: row.searchSegments,
        signature: row.signature,
      })),
    };
    previous = rows;
    return answer;
  });
}

const EVERYTHING: TranscriptEntry[] = [
  user('u1', 'first \x1b[31mred\x1b[0m question \u{1F600} é'),
  {
    kind: 'assistant', uuid: 'a1', ts: 1759000000000.5, model: 'opus', agentName: 'reviewer', blocks: [
      { type: 'thinking', text: 'hm\x1b[1m, think' }, { type: 'text', text: 'one\ntwo\n\nthree' }, { type: 'text', text: '' },
      { type: 'tool_use', id: 't1', name: 'Read', input: { 10: 'ten', path: '/a\u2028b', 2: 1.0 } }, { type: 'tool_use', id: 't2', name: 'Bash', input: 'ls -l' },
      { type: 'tool_use', id: 't3', name: 'Bash', input: null }, { type: 'tool_use', id: 't4', name: 'Count', input: 12 }, { type: 'tool_use', id: 't1', name: 'Again', input: [] },
    ],
  },
  answers('r1', 't1', 'contents \u{1F600}', { approval: 'automatic' }),
  answers('r2', 't2', 'no such file', { isError: true, plan: 'the plan' }),
  answers('r1b', 't1', 'a later one', { approval: 'user', isError: false }),
  answers('r9', 't9', 'nobody asked'),
  answers('r0', '', 'no id'),
  { kind: 'system', uuid: 's1', ts: 9, subtype: 'compaction', text: 'Compacted' },
  { kind: 'system', uuid: 's2', ts: 9, subtype: 'command_output', text: 'x'.repeat(200) },
];

const long = (count: number, unit = 'a') => unit.repeat(count);

const MINUTE = 60_000;
const T0 = Date.parse('2026-10-20T17:51:00.000Z');
const at = (minutes: number) => T0 + minutes * MINUTE;
const iso = (minutes: number) => new Date(at(minutes)).toISOString();
const visit = (startedAt: string) => ({ startedAt, durationMs: 0, activeMs: null, waitingMs: null });
const column = (swimlaneId: string, name: string, starts: Array<number | string>): TaskReportRouteColumn => ({
  swimlaneId, name, color: '#3b82f6', icon: swimlaneId === 'merge' ? 'git-merge' : null, role: swimlaneId === 'todo' ? 'todo' : null, totalMs: 0, activeMs: null, waitingMs: null,
  visits: starts.map((start) => visit(typeof start === 'string' ? start : iso(start))),
});
const ROUTE = [column('executing', 'Executing', [0, 30]), column('review', 'Code Review', [20]), column('merge', 'Merge', [50])];
const say = (uuid: string, minutes: number, more: object = {}): TranscriptEntry => ({ kind: 'assistant', uuid, ts: at(minutes), blocks: [{ type: 'text', text: uuid }], ...more });
const boundary = (uuid: string, minutes: number): TranscriptEntry => ({ kind: 'system', uuid, ts: at(minutes), subtype: 'session_boundary', text: 'New session' });
const ENTRIES: TranscriptEntry[] = [
  { kind: 'user', uuid: 'before', ts: at(-5), text: 'from before' }, say('exec-1', 1), say('exec-2', 10), boundary('review-boundary', 21), say('review-1', 21),
  boundary('mid-review', 25), say('review-2', 26), say('exec-again', 31), { kind: 'user', uuid: 'no-time', ts: 0, text: 'no time' }, say('merge-1', 55),
];
const CALL: TranscriptEntry = { kind: 'assistant', uuid: 'call', ts: at(19), blocks: [{ type: 'tool_use', id: 'tool', name: 'Bash', input: {} }] };
const RESULT: TranscriptEntry = { kind: 'tool_result', uuid: 'result', ts: at(22), toolUseId: 'tool', content: 'ok' };
const minute = { tsPrecision: 'minute' };

function slice(entries: TranscriptEntry[], route: TaskReportRouteColumn[], tab: string, isolated: string[] = [], loadedFromMs?: number) {
  // Drops the formatters the original keeps, which hold the time zone they were made in.
  __setLocaleForTests(undefined);
  const { entries: sliced, dividerColumns, isolatedDividers } = sliceConversationByRoute(entries, route, tab, new Set(isolated), loadedFromMs);
  return {
    entries: sliced.map((entry) => (entries.includes(entry) ? entries.indexOf(entry) : entry)),
    dividerColumns: Object.fromEntries(dividerColumns),
    isolatedDividers: [...isolatedDividers],
    firstOfStays: route.map((stay) => stay.visits.map((one) => firstEntryOfStay({ entries: sliced, dividerColumns, isolatedDividers }, stay.swimlaneId, one.startedAt))),
  };
}

const SLICES = [
  [ENTRIES, ROUTE, 'all'], [ENTRIES, ROUTE, 'all', ['review']], [ENTRIES, ROUTE, 'review', ['review']], [ENTRIES, ROUTE, 'executing'], [ENTRIES, ROUTE, 'merge'], [ENTRIES, ROUTE, 'nowhere'],
  [ENTRIES, [], 'all'], [ENTRIES, [], 'executing'], [[], ROUTE, 'all'],
  [ENTRIES, ROUTE, 'all', [], at(5)], [ENTRIES, ROUTE, 'review', [], at(22)], [ENTRIES, ROUTE, 'all', ['review', 'merge'], at(20)],
  [[CALL, RESULT, say('after', 23)], ROUTE, 'executing'], [[CALL, RESULT, say('after', 23)], ROUTE, 'all'], [[RESULT, CALL], ROUTE, 'review'],
  [[say('exact', 20), say('before', 19.999)], ROUTE, 'review'],
  [[say('coarse', 19.5, minute), say('fine', 19.5)], ROUTE, 'review'], [[say('coarse', 29.5, minute), say('far', 19, minute), say('early', -0.5, minute), say('earlier', -1, minute)], ROUTE, 'all'],
  [[boundary('lone', 21)], ROUTE, 'all'], [[boundary('lone', 21)], ROUTE, 'review'], [[boundary('one', 21), boundary('two', 22), say('turn', 23)], ROUTE, 'all'],
  [ENTRIES, [column('executing', 'Executing', ['not a date', 0]), column('todo', 'To Do', ['2025-12-31T23:30:00.000Z'])], 'all'], [ENTRIES, [column('executing', 'Executing', ['never'])], 'executing'],
  [[say('old', -500_000)], [column('todo', 'To Do', ['2025-10-31T23:30:00.000Z'])], 'todo'],
  [[say('same', 1)], [column('executing', 'Executing', [0]), column('review', 'Code Review', [0])], 'all'],
  // A result whose call came before the first stay, and a boundary whose next turn has no time or came later.
  [[{ ...CALL, ts: at(-5) }, RESULT], ROUTE, 'all'], [[boundary('b', 21), say('z', 23, { ts: 0 }), say('t', 23)], ROUTE, 'all'], [[boundary('b', 21), say('after', 31)], ROUTE, 'all'],
];

const ROWS: MeasuredRow[] = [{ index: 0, start: 10, size: 100 }, { index: 1, start: 110, size: 50 }, { index: 2, start: 160, size: 0 }, { index: 3, start: 160, size: 240 }, { index: 4, start: 400, size: 0 }];
const LOGICAL = [1000, 1500, 1500, 1800];
const itemAt = (index: number) => ROWS[index];
const itemForOffset = (offset: number) => ROWS.findLast((row) => row.start <= offset);
const heightsToRows = (heights: number[]) => heights.map((estimatedHeight) => ({ estimatedHeight }) as DisplayRow);

const LINES = ['The quick brown fox jumps over the lazy dog', '│ Another   LINE that is long enough │', 'short', '-----------------------------------', 'The parser reads every line of the file twice'];
const POOL = [user('q', LINES[0]), says('w', `Well. ${LINES[1].toLowerCase()} and more`), says('p', LINES[4]), says('p2', `${LINES[4]} again`), user('empty', '')];
const filler = (count: number) => Array.from({ length: count }, (_, index) => `filler number ${index} that nobody wrote`);

export default {
  'display-rows': {
    call: rowsOf,
    inputs: [
      [[], [[], []]],
      [EVERYTHING, [[0, 1, 5, 6, 7, 8], [0, 1, 2, 5, 6, 7, 8], [0, 1, 2, 3, 5, 6, 7, 8], [0, 1, 2, 3, 4, 5, 6, 7, 8], [0, 1, 2, 3, 4, 5, 6, 7, 8], [1, 2, 3, 4]]],
      [[user('u1', 'hello'), says('a1', 'hi'), user('u1', 'hello'), user('u1', 'hallo'), user('u1', 'hello!'), says('a2', 'more')], [[0, 1], [2, 1], [3, 1], [4, 1], [4, 1, 5], [0, 4, 1], [5, 4, 1]]],
      [[calls('a1', 't1'), answers('r1', 't1', 'ok'), answers('r1', 't1', 'ok'), answers('r1', 't1', 'no')], [[0], [0, 1], [0, 2], [0, 3], [1, 0]]],
      [[user('long', long(15_999)), says('emoji', `${long(15_999)}\u{1F600}${long(9)}`), user('over', long(16_001)), user('newlines', '\n\n'), user('eighty', long(80)), user('eighty-one', long(81))], [[0, 1, 2, 3, 4, 5]]],
      [[{ kind: 'assistant', uuid: 'cut', ts: 5, blocks: [{ type: 'text', text: long(15_998) }, { type: 'thinking', text: 'xyz' }, { type: 'text', text: 'dropped' }, { type: 'text', text: 'dropped too' }] }], [[0]]],
      [[{ kind: 'assistant', uuid: 'full', ts: 5, blocks: [{ type: 'text', text: long(15_999) }, { type: 'thinking', text: 'xyz' }, { type: 'text', text: 'dropped' }] }], [[0]]],
      // A failure nobody asked for, and a change of only that.
      [[calls('a1', 't1'), answers('r1', 't1', 'ok'), answers('r1', 't1', 'ok', { isError: true }), answers('r9', 't9', 'lost'), answers('r9', 't9', 'lost', { isError: true })], [[0, 1, 3], [0, 2, 3], [0, 2, 4], [0, 1, 4]]],
      // Colors of a terminal in every kind of text, and a line counted in UTF-16 units.
      [[says('a1', 'one \x1b[31mred\x1b[0m'), { kind: 'system', uuid: 's1', ts: 9, subtype: 'command_output', text: '\x1b[1mbold\x1b[0m out' }, answers('r9', 't9', '\x1b[32mgreen\x1b[0m'), user('emoji', long(41, '\u{1F600}'))], [[0, 1, 2, 3]]],
    ],
  },
  'is-slash-command-row': {
    call: isSlashCommandRow,
    inputs: ['/commit', '  /commit now', '/a\nb', '/commit/now', '/1', '/', '', 'commit', '/übung', '/com-mit_2 x', '/x\u00a0y', '/x.y', '/x\ufeff'].map((text) => user('u', text))
      .concat(says('a', '/commit'), { kind: 'system', uuid: 's', ts: 1, subtype: 'compaction', text: '/compact' }, answers('r', 't', '/commit')).map((entry) => [entry]),
  },
  'speaker-group': { call: speakerGroup, inputs: [[EVERYTHING[0]], [EVERYTHING[1]], [EVERYTHING[2]], [EVERYTHING[7]]] },
  'slice-by-route': { call: slice, now: '2026-10-21T10:00:00.000Z', inputs: SLICES },
  'slice-by-route-kolkata': { call: slice, now: '2026-01-01T01:00:00.000Z', timeZone: 'Asia/Kolkata', inputs: SLICES },
  'column-time-ranges': {
    call: (route: TaskReportRouteColumn[], swimlaneId: string) => shown(columnTimeRanges(route, swimlaneId)),
    inputs: [[ROUTE, 'executing'], [ROUTE, 'review'], [ROUTE, 'merge'], [ROUTE, 'nowhere'], [[], 'merge']],
  },
  'isolated-swimlane-ids': {
    call: (ids: Array<string | null>) => {
      const key = isolatedSwimlaneIdsKey(ids.map((isolatedSwimlaneId) => ({ isolatedSwimlaneId })));
      return [key, [...isolatedSwimlaneIdsFromKey(key)]];
    },
    inputs: [[[]], [[null]], [['b', 'a', 'b', null]], [['\u{1F600}', '\uFF5E', '']]],
  },
  'is-scrolled-to-bottom': {
    call: isScrolledToBottom,
    inputs: [[900, 1000, 100], [896, 1000, 100], [895.9, 1000, 100], [0, 1000, 100], [0, 50, 100]].map(([scrollTop, scrollHeight, clientHeight]) => [{ scrollTop, scrollHeight, clientHeight }, 4])
      .concat([[{ scrollTop: 880, scrollHeight: 1000, clientHeight: 100 }, 20]]),
  },
  'thumb-geometry': {
    call: (scrollOffset: number, totalSize: number, viewportSize: number, railSize: number) => {
      const thumb = computeThumbGeometry({ scrollOffset, totalSize, viewportSize, railSize });
      return { thumb, back: thumbPositionToOffset({ ...thumb, totalSize, viewportSize, railSize }) };
    },
    inputs: [[0, 1000, 500, 400], [250, 1000, 500, 400], [500, 1000, 500, 400], [9999, 1000, 500, 400], [-5, 1000, 500, 400], [1234, 100_000, 500, 400], [0, 0, 500, 400], [0, 10, 0, 400], [0, 10, 10, -4], [3, 1000, 500, 30], [0, 400, 500, 400]],
  },
  'logical-at-offset': {
    call: (offset: number, rowLogical: number[]) => logicalAtOffset({ offset, rowLogical, itemAt, itemForOffset, logicalEnd: 2600 }),
    inputs: [[0, LOGICAL], [10, LOGICAL], [60, LOGICAL], [110, LOGICAL], [130, LOGICAL], [160, LOGICAL], [280, LOGICAL], [900, LOGICAL], [60, []], [280, LOGICAL.slice(0, 2)], [390, LOGICAL], [450, [...LOGICAL, 2000]]],
  },
  'offset-at-logical': {
    call: (logical: number, rowLogical: number[], startLoaded: boolean, endLoaded: boolean, maxOffset: number) => offsetAtLogical({ logical, rowLogical, itemAt, logicalEnd: 2600, startLoaded, endLoaded, maxOffset }),
    inputs: [[500, LOGICAL, true, true, 350], [500, LOGICAL, false, true, 350], [2700, LOGICAL, true, true, 350], [2700, LOGICAL, true, false, 350], [1000, LOGICAL, false, false, 350], [1250, LOGICAL, false, false, 350], [1500, LOGICAL, false, false, 350], [2200, LOGICAL, false, false, 350], [2600, LOGICAL, false, false, 350], [5, [], true, true, 350], [1900, [...LOGICAL, 1850], true, true, 350], [2100, [...LOGICAL, 1850, 2000], false, false, 350]],
  },
  'settle-scroll-top': {
    call: (align: 'center' | 'start', index: number, heights: number[], virtualItem: MeasuredRow | null, clientHeight: number) => [
      estimatedOffsetForIndex(heightsToRows(heights), index),
      computeSettleScrollTop({ align, index, rows: heightsToRows(heights), virtualItem: virtualItem ?? undefined, clientHeight }),
    ],
    inputs: [
      ['start', 2, [100, 200, 300], null, 500], ['center', 2, [100, 200, 300], null, 500], ['center', 1, [100, 700, 300], null, 500], ['start', 0, [100], null, 500], ['start', 5, [100, 50.5], null, 500], ['center', 5, [100, 500], null, 97],
      ['center', 2, [100, 200, 300], { index: 2, start: 5000, size: 41 }, 500], ['start', 2, [100, 200, 300], { index: 2, start: 5000.5, size: 40 }, 500], ['center', 0, [], null, 500],
    ],
  },
  'match-tui-viewport': {
    call: (lines: string[], pool: TranscriptEntry[]) => matchTuiViewportToRow(lines, reconcileDisplayRows([], pool)),
    inputs: [
      [[], POOL], [LINES, []], [LINES, POOL], [[LINES[0]], POOL], [[LINES[1]], POOL], [[LINES[2], LINES[3]], POOL], [[LINES[4]], POOL], [filler(12), POOL],
      [[LINES[0], ...filler(30), LINES[4], ...filler(30)], POOL], [[LINES[0], ...filler(40)], POOL], [[...filler(9), LINES[0], ...filler(5)], POOL],
      [[...filler(40), LINES[0], ...filler(48)], POOL], [[...filler(7), LINES[0], ...filler(13)], POOL], [[LINES[0], LINES[4], LINES[4], LINES[0], LINES[0]], POOL],
      // One character too short to count, and just long enough.
      ...['abcdefgh ijklmn', 'abcdefgh ijklmno'].map((line) => [[line], [says('near', `so ${line} it is`)]]),
    ],
  },
};
