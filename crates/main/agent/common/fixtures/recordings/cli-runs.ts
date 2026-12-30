import * as reply from '../../../../../../src/main/agent/shared/agent-reply';
import { answerHomeDirectory, answerHomeForPlace } from '../../../../../../src/main/agent/shared/answer-run-directory';
import { buildSummarizePrompt, cleanSummarizeOutput, extractFinalAssistantText, titleFromAnswer } from '../../../../../../src/main/agent/shared/auto-name';
import { cliRunsThroughShell, parseJsonLine, pickStringField, quoteForCmdShell, stderrExcerpt } from '../../../../../../src/main/agent/shared/cli-print';
import type { TranscriptEntry } from '../../../../../../src/shared/types';

const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);
const lines = (...records: unknown[]) => records.map((record) => (typeof record === 'string' ? record : JSON.stringify(record))).join('\n');

const cliPaths = each(['C:\\tools\\fake.cmd', 'C:\\tools\\fake.BAT', 'C:\\tools\\fake.exe', 'fake.cmd ', 'cmd', '/usr/bin/x.cmd', 'x.cmd\n']);

const user = (ts: number, text: string, more = {}) => ({ kind: 'user', uuid: `u${ts}`, ts, text, ...more });
const says = (ts: number, ...texts: string[]) => ({ kind: 'assistant', uuid: `a${ts}`, ts, blocks: texts.map((text) => ({ type: 'text', text })) });
const uses = (ts: number, id: string, asksUser?: boolean) => ({ kind: 'assistant', uuid: `a${ts}`, ts, blocks: [{ type: 'tool_use', id, name: 'Ask', input: {}, ...(asksUser === undefined ? {} : { asksUser }) }] });
const thinks = (ts: number) => ({ kind: 'assistant', uuid: `a${ts}`, ts, blocks: [{ type: 'thinking', text: 'hmm' }] });
const result = (ts: number, toolUseId: string, content: string, more = {}) => ({ kind: 'tool_result', uuid: `r${ts}`, ts, toolUseId, content, ...more });
const system = (ts: number, subtype: string, text = '') => ({ kind: 'system', uuid: `s${ts}`, ts, subtype, text });
const stop = (ts: number) => user(ts, '[Request interrupted by user]', { interrupt: true });
const notice = '<task-notification>\n<task-id>abc</task-id> completed</task-notification>';
const answers = (...pairs: string[][]) => ({ answers: pairs.map(([question, answer]) => ({ question, answer })) });

const conversations: unknown[][] = [
  [],
  [user(1, '/code-review'), says(2, 'Starting the review.'), uses(3, 't1'), result(4, 't1', 'ok'), says(5, 'Verdict: Needs revision.\n\n1. Fix the cap.')],
  [user(1, 'go'), uses(2, 't1'), result(3, 't1', 'ok'), thinks(4), says(5, 'Part one.', 'More.'), says(6, 'Part two.')],
  [user(1, 'first'), says(2, 'Old answer.'), user(3, 'second'), uses(4, 't1'), result(5, 't1', 'ok')],
  [user(1, '/code-review'), says(2, 'Verdict: Clean.'), user(3, notice), uses(4, 't1'), result(5, 't1', 'ok')],
  [says(1, 'Old.'), system(2, 'command', '/compact'), uses(3, 't1')],
  [says(1, 'Old.'), system(2, 'compaction'), says(3, '  '), says(4, ' New. ')],
  [system(1, 'session_boundary'), user(2, 'opening'), says(3, 'On it.'), user(4, 'and this'), stop(5), user(6, ` \n${notice}`), user(6, 'after')],
  [user(9, 'late'), user(2, 'early'), stop(4), stop(3), says(5, 'x')],
  [user(1, 'a'), stop(2)],
  [user(1, 'go'), result(2, 'x', 'saw MARK here'), says(3, 'Shown.', ''), says(4, 'More.'), uses(5, 'q1', true), result(6, 'q1', 'a', answers(['Which?', 'This'])), says(7, 'Next.'), user(8, 'thanks'), stop(9), user(10, notice), says(11, 'End.')],
  [result(1, 'x', 'MARK'), says(2, 'Two.'), uses(3, 'q1', true), uses(4, 'q2', false), result(5, 'q2', 'a', answers(['No?', 'no'])), result(6, 'q1', 'a', answers(['One?', '1'], ['Two?', '2'])), result(7, 'q1', 'plain'), result(8, 'q1', 'a', answers()), user(9, 'done')],
  [{ kind: 'other', ts: 1 }, user(2, 'go'), { kind: 'other', uuid: 'o', ts: 6 }, says(7, 'Yes.')],
  // A kind of entry that is not known yet places a queued message by its time all the same, or not at all without one.
  [result(1, 'x', 'MARK'), { kind: 'other', uuid: 'o', ts: 6 }, says(2, 'After.'), user(10, 'then')],
  [result(1, 'x', 'MARK'), { kind: 'other', uuid: 'o' }, says(2, 'After.'), user(10, 'then')],
];
const queues: unknown[][] = [[], [{ text: 'q5', ts: 5 }, { text: notice, ts: 1 }, { text: 'q1', ts: 1 }, { text: 'q9', ts: 9 }, { text: 'q5 too', ts: 5 }]];
type Entries = TranscriptEntry[];
type Queued = { text: string; ts: number }[];
const withQueues = conversations.flatMap((conversation) => queues.map((queued) => [conversation, queued])) as [Entries, Queued][];

export const recordings = {
  'quote-for-cmd-shell': {
    call: quoteForCmdShell,
    inputs: each(['--print', '', 'hello world', 'say "hi"', '"quoted"', '%APPDATA%', '100% done', '%PATH% and "value"', 'path\\"x y', 'x C:\\dir\\', 'C:\\dir\\ x', 'a&b', 'a<b', 'a>b', 'a|b', 'a^b', '(flag)', 'C:\\dir\\', 'a\nb', 'a\u00a0b', '\\\\"\\\\', 'caf\u00e9', "it's", 'a\ufeffb', 'a!b']),
  },
  'stderr-excerpt': {
    call: stderrExcerpt,
    inputs: each([
      '', '  fatal: not a git repo  ', '   \n  ', 'E'.repeat(500), 'a\nb\nc\nd', 'a\r\n\r\nb', 'ERROR: one\nplain\nerror: two\nlast', 'Access DENIED\nx', 'unauthorised\nx', 'Unauthorized\nx', 'forbidden\nx', 'model not found\nx', 'not available\nx', 'nothing\nx', 'rate limit\nx', 'not  found\nx\ny\nz', `error ${'x'.repeat(234)}`, `error ${'x'.repeat(235)}`, 'acce\u017f\u017f\ndenied\u017f\nz',
    ]),
  },
  'parse-json-line': {
    call: parseJsonLine,
    inputs: each(['', '{}', ' {"a":1} ', '[1]', '{"a":', 'text', 'null', '{"a":1}{"b":2}', '\ufeff{"b":2,"a":[null,"x"]}', '{"a":1,"a":2}', '{"a":"\\ud83d\\ude00 \\\\ud83d \\u00e9"}']),
  },
  'pick-string-field': {
    call: pickStringField,
    inputs: [{ a: 'x' }, { a: ' x ' }, { a: '' }, { a: ' \n' }, { a: 1 }, { a: null }, { b: 'x' }].map((record): [Record<string, unknown>, string] => [record, 'a']),
  },
  'cli-runs-through-shell-win32': { platform: 'win32' as const, call: cliRunsThroughShell, inputs: cliPaths },
  'cli-runs-through-shell-linux': { platform: 'linux' as const, call: cliRunsThroughShell, inputs: cliPaths },
  'summarize-prompt': { call: buildSummarizePrompt, inputs: each(['My description here', '   trimmed input   ', '', 'x'.repeat(4100), `  ${'y'.repeat(3999)} z`]) },
  'summarize-output': {
    call: cleanSummarizeOutput,
    inputs: each([
      'Toast Reappears On Reopen\n\nextra content', '"Fix Login Bug"', "'Fix Login Bug'", '\u201cFix Login Bug\u201d', '\u2018Fix\u2019', '# Fix Login Bug', '- Fix Login Bug.', '* Fix Login Bug!!', '```\nFix Login Bug\n```\nFinal Title', 'Fix `auth` Token Refresh', 'A'.repeat(120), '', '   ', '```\nunclosed\nTitle',
      '```a``` ```b``` Two Blocks', '\r\n \r\nAfter Blank\r\nmore', '"**Bold Title**"', '**"Quoted"**', '> - _x_', `${'B'.repeat(78)} - more words`, `${'C'.repeat(79)}, d`, 'Why? Because.', '...', '"""', '\u201d wrong way \u201c', 'Ends "Here".', 'Say \'x\'', 'a\u2028b', '\u00a0 Space \u00a0',
    ]),
  },
  'final-assistant-text': {
    call: extractFinalAssistantText,
    inputs: each([
      lines({ type: 'init', text: 'Initializing' }, { type: 'tool_call', name: 'shell', text: 'ls' }, { type: 'assistant', text: 'Fix Login Race Condition' }), lines({ type: 'message', text: 'first' }, { type: 'message', text: 'final message' }), lines({ type: 'completion', text: 'A' }), lines({ type: 'result', text: 'B' }), lines({ type: 'final', text: 'C' }), lines({ text: 'untagged' }),
      'plain text response\n', lines({ type: 'assistant', message: { content: 'Nested Title' } }), lines('not json', '{this is broken', { type: 'assistant', text: 'Real Title' }), lines({ type: 'tool_call', text: 'ls -la' }), lines({ type: 'assistant', text: 'Refactor' }, { type: 'tool_call', text: 'cat auth.ts' }), lines({ type: 'assistant', text: 'Kept' }, { type: 'assistant', text: ' ' }, { type: 'result' }),
      lines({ type: 'assistant', finalText: 'f', content: 'c' }), lines({ type: 'assistant', content: 'c', delta: 'd' }), lines({ type: 'assistant', delta: 'd', message: 'm' }), lines({ type: 'assistant', message: 'm' }), lines({ type: 'assistant', message: { content: ' ', text: 't' } }), lines({ type: 'assistant', message: { content: [{ text: 'no' }] } }), lines({ type: 'assistant', message: null }), lines({ type: 5, text: 'number' }), '', '\r\n{"type":"result","text":"crlf"}\r\n', '[{"type":"result","text":"list"}]',
    ]),
  },
  'title-from-answer': { call: titleFromAnswer, inputs: each(['"A Title."', ' \n', '```x```']) },
  'answer-home-win32': { platform: 'win32' as const, call: answerHomeDirectory, inputs: each(['C:\\Temp', 'C:\\Temp\\']) },
  'answer-home-linux': {
    platform: 'linux' as const,
    call: (root: string, userId: number) => {
      const original = process.getuid;
      process.getuid = () => userId;
      try {
        return answerHomeDirectory(root);
      } finally {
        process.getuid = original;
      }
    },
    inputs: [['/tmp', 1000], ['/tmp/', 0]] as [string, number][],
  },
  'answer-home-for-place': {
    call: (home: string, place: unknown) => answerHomeForPlace(home, place as never),
    inputs: [null, { kind: 'wsl', distro: 'Ubuntu-24.04' }, { kind: 'wsl', distro: 'My Distro/\u00e9\u{1f600}' }, { kind: 'ssh', hostId: 'dev@host:22' }].map((place): [string, unknown] => ['/tmp/home', place]),
  },
  'reply-notification-text': { call: reply.isTaskNotificationText, inputs: each([notice, `\n\u00a0${notice}`, 'x <task-notification>', '<task-notification', '']) },
  'reply-turn-messages': {
    call: (entries: Entries, queued: Queued) => [reply.turnUserMessages(entries, queued), reply.turnUserMessages(entries, queued, { skipsOpening: true })],
    inputs: withQueues,
  },
  'reply-latest-turn': { call: reply.latestTurnMessages, inputs: withQueues },
  'reply-owner': { call: (entries: Entries, queued: Queued) => reply.ownerRepliesAfter(entries, queued, 'MARK'), inputs: withQueues },
  'reply-final': { call: reply.finalAgentReply, inputs: each(conversations as Entries[]) },
};
