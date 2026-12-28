import { CONVERSATION_EVENT_SCHEMA_VERSION, normalizeTranscript } from '../../../../../src/shared/conversation/conversation-event';
import * as history from '../../../../../src/shared/conversation/conversation-history';
import * as diffs from '../../../../../src/shared/conversation/tool-diff';
import * as transcripts from '../../../../../src/shared/conversation/transcript-format';
import type { TranscriptView } from '../../../../../src/shared/conversation/transcript-format';
import { englishText } from '../../../../../src/shared/i18n/english';
import type { TranscriptBlock, TranscriptEntry, TranscriptSystemSubtype } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';

const user = (uuid: string, text: string): TranscriptEntry => ({ kind: 'user', uuid, ts: 1, text });
const assistant = (uuid: string, blocks: TranscriptBlock[], model?: string): TranscriptEntry => ({ kind: 'assistant', uuid, ts: 2, ...(model === undefined ? {} : { model }), blocks });
const result = (uuid: string, toolUseId: string, content: string, more: object = {}): TranscriptEntry => ({ kind: 'tool_result', uuid, ts: 3, toolUseId, content, ...more });
const system = (uuid: string, subtype: string, text: string): TranscriptEntry => ({ kind: 'system', uuid, ts: 4, subtype: subtype as TranscriptSystemSubtype, text });
const call = (id: string, name: string, input: unknown): TranscriptBlock => ({ type: 'tool_use', id, name, input });
const say = (text: string): TranscriptBlock => ({ type: 'text', text });

const inputs: unknown[] = [
  null, 1, 'plan', [], ['a'], {}, { file_path: '/a.ts', old_string: 'x', new_string: 'y' }, { old_string: '', new_string: '' }, { file_path: 1, old_string: 'x', new_string: 'y' }, { file_path: '/a.ts', old_string: 'x' }, { file_path: '/a.ts', old_string: 'x', content: 'y' },
  { file_path: '/a.ts', edits: [{ old_string: 'x', new_string: 'y' }, { old_string: 1, new_string: 'z' }, null, [], { other: true }, { old_string: 'p', new_string: 'q' }] }, { file_path: '/a.ts', edits: [], content: 'x' }, { edits: [{ old_string: 'x', new_string: 'y' }] }, { edits: 'x', file_path: 'a', content: 'b' },
  { file_path: '/a.ts', content: 'hello' }, { file_path: '', content: 'hello' }, { content: 'hello' }, { file_path: '/a.ts', content: '' }, { pattern: 'x' }, { plan: '## Context\nShip it.', planFilePath: 'p.md' }, { plan: '  \n' }, { plan: '\uFEFF' }, { plan: 42 }, { plan: 'x', file_path: 'a.md', content: 'y' }, { plan: ' x\n' },
  { file_path: '/a.ts', old_string: 'a', new_string: 'b', edits: [{ old_string: 'c', new_string: 'd' }] },
];

const texts: [string, string][] = [
  ['', ''], ['', 'x\ny'], ['x\ny', ''], ['same', 'same'], ['a\nb\nc', 'a\nB\nc'], ['a\nb', 'a\nc\nd'], ['a\nb\nc\nd', 'b\nd\na\nc'], ['x\nx\ny', 'x\ny\ny'], ['\n', '\n\n'], ['a\r\nb', 'a\nb'], ['one\ntwo\nthree', 'three\ntwo\none'], ['é\n🚀', '🚀\né'],
];

const subtypes = ['compaction', 'command', 'command_output', 'session_boundary', 'truncated', 'later'];
const conversation: TranscriptEntry[] = [
  system('s0', 'session_boundary', ' Session 2 '),
  user('u1', '  \x1b[31mFix\x1b[0m the Parser \n'),
  assistant('a1', [say('On it.'), { type: 'thinking', text: ' The tests\nfail.\n' }, say('  '), call('t1', 'Bash', { command: 'grep -n "é" a.ts', 2: 'b', 1: 'a', timeout: 1e21, nested: { empty: {}, list: [], items: [1.5, null, true] } })], 'claude-opus-5-6'),
  result('r1', 't1', '\x1b[32mok\x1b[0m done\x07\n'),
  assistant('a2', [call('t2', 'Edit', { file_path: '/a.ts', old_string: 'x', new_string: 'y' }), call('t3', 'ExitPlanMode', { plan: ' 1. Do it.\n' }), call('t4', 'ExitPlanMode', {}), call('t9', 'Read', null)], ''),
  result('r2', 't2', 'failed', { isError: true }),
  result('r3', 't3', 'approved', { isError: false, approval: 'automatic' }),
  result('r4', 't4', 'approved', { approval: 'user', plan: '2. Do that.' }),
  result('r5', 'gone', 'lost', { isError: true, approval: 'later', plan: '' }),
  result('r6', '', 'nameless'),
  ...subtypes.map((subtype, index) => system(`s${index + 1}`, subtype, `Text ${index}\n`)),
  assistant('a3', []),
  assistant('a4', [say('All done.')]),
  user('u2', '🚀 Thanks'),
];
const twice = [assistant('a', [call('t', 'Bash', 'ls')]), result('r1', 't', 'first'), result('r2', 't', 'second', { approval: '', plan: 'A plan' })];
const callsOnly = [assistant('a', [say('the summary')]), assistant('b', [call('t', 'Bash', {})]), assistant('a', [say('twin')])];
const odd = [
  result('r1', 't1', 'early'), assistant('a', [call('t1', 'Bash', {}), say('\uFEFF'), say('\u0085'), { type: 'thinking', text: '' }, call('t2', 'ExitPlanMode', { plan: 'Plan A' })]), result('r2', 't2', 'approved', { plan: 'Plan B' }),
];
const transcriptsToRead: TranscriptEntry[][] = [[], [user('u', '')], conversation, twice, callsOnly, [result('r', 't', 'alone')], [user('u', '  '), user('v', 'x')], odd];

const long = (letter: string, count = 40) => letter.repeat(count);
const paragraphs = [user('u', `${long('a')}\n\n${long('b')}\n\n${long('c')}`)];
const owned = [assistant('a', [say(`OLDEST ${long('x', 200)}`), call('t', 'Bash', {})]), result('r', 't', 'output'), result('o', 'elsewhere', 'orphan'), user('u', `NEWEST ${long('y', 200)}`)];
const emoji = [user('u', `${'🚀'.repeat(20)}\n\n${'🚀'.repeat(30)}`)];

export default {
  'conversation-constants': constant([
    CONVERSATION_EVENT_SCHEMA_VERSION, history.HISTORY_PAGE_BYTES, history.HISTORY_WINDOW_MAX_PAGES, history.HISTORY_WINDOW_MAX_BYTES, transcripts.TRANSCRIPT_DATA_NOTE, transcripts.TRANSCRIPT_CHAR_BUDGET, transcripts.TRANSCRIPT_CHAR_BUDGET_MAX,
    transcripts.TRANSCRIPT_TAIL_MAX,
  ]),
  'truncation-notice-text': { call: history.truncationNoticeText, inputs: pairs([0, 511, 512, 1536, 2560, 1_048_575, 1_048_576], [1_310_720, 1_835_008, 127_822_438, 5_000_000_000]) },
  'to-fixed': { call: (value: number) => [0, 1, 2, 3].map((digits) => value.toFixed(digits)), inputs: each([0, 0.5, 1.5, 2.5, 0.05, 0.15, 0.25, 0.75, 1.005, 1.25, 1.125, 1.375, 1.0625, 8.345, 10.235, 1234.5678, 0.0005, 0.000_1, -1.25, -0.5, -2.5, 99.95, 1e15, 123456789.125]) },
  'tool-inputs': { call: (input: unknown) => [diffs.parseFileEditTool(input), diffs.parsePlanTool(input)?.plan ?? null], inputs: each(inputs) },
  'line-diffs': { call: (oldText: string, newText: string) => [diffs.computeLineDiff(oldText, newText), diffs.diffStats([{ oldText, newText }, { oldText: newText, newText: 'x' }])], inputs: texts },
  'normalize-transcript': { call: normalizeTranscript, inputs: each(transcriptsToRead) },
  'plan-approvals': { call: (approval: 'automatic' | 'user') => [transcripts.planApprovalLabel(approval), englishText(transcripts.planApprovalMessage(approval))], inputs: each(['automatic', 'user', 'later' as 'user']) },
  'results-by-use-id': { call: (entries: TranscriptEntry[]) => Object.fromEntries(transcripts.buildResultsByUseId(entries)), inputs: each(transcriptsToRead) },
  'transcript-to-markdown': { call: transcripts.transcriptToMarkdown, inputs: each(transcriptsToRead) },
  'filter-transcript-view': { call: transcripts.filterTranscriptView, inputs: pairs(transcriptsToRead, ['full', 'responses', 'result'] as TranscriptView[]) },
  'search-transcript': {
    call: (entries: TranscriptEntry[], term: string) => transcripts.searchTranscript(entries, term).map((entry) => entry.uuid),
    inputs: pairs(transcriptsToRead, ['', ' ', 'PARSER', 'bash', 'grep', 'done', 'failed', 'tests', 'first', 'second', 'lost', 'nameless', '"1": "a"', '"empty": {}', '1e+21', 'É', 'text 0', '1. do it', 'zzz']),
  },
  'slice-transcript': { call: (entries: TranscriptEntry[], uuid: string, context: number) => transcripts.sliceTranscriptAroundUuid(entries, uuid, context).map((entry) => entry.uuid), inputs: ['a1', 's0', 'u2', 'none'].flatMap((uuid) => [0, 1, 3, 100].map((context): [TranscriptEntry[], string, number] => [conversation, uuid, context])) },
  'render-transcript-budgeted': {
    call: (entries: TranscriptEntry[], tail?: number, charBudget?: number) => transcripts.renderTranscriptBudgeted(entries, { tail, charBudget }),
    inputs: [
      ...transcriptsToRead.map((entries): [TranscriptEntry[]] => [entries]),
      ...pairs([emoji], [1, 21, 41, 61, 63, 65, 101, 105, 109]).map(([entries, budget]): [TranscriptEntry[], undefined, number] => [entries, undefined, budget]),
      ...pairs([conversation, owned, paragraphs], [0, 1, 20, 41, 60, 88, 90, 100, 130, 133, 300, 440, 500, 700, 1000]).map(([entries, budget]): [TranscriptEntry[], undefined, number] => [entries, undefined, budget]),
      ...[0, 1, 2, 3, 100].flatMap((tail): [TranscriptEntry[], number, number?][] => [[owned, tail], [owned, tail, 250], [conversation, tail]]),
      [[user('a', 'x'), user('b', '🚀'.repeat(10))], undefined, 60],
    ],
  },
};
