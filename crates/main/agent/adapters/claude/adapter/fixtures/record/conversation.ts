import { claudeProjectSlug, locateClaudeTranscriptFile, parseClaudeTranscript, parseClaudeTranscriptToolCounts, parseClaudeTranscriptToolResultTokens, parseClaudeTranscriptWindow, readClaudeTranscriptPage, resetIncrementalParseStateForTests, resetToolCallCursorsForTests, setIncrementalStateBudgetForTests } from '../../../../../../../../src/main/agent/adapters/claude/transcript-parser';
import { setParseWindowBytesForTests } from '../../../../../../../../src/main/agent/shared/transcript-truncation';
import type { CliPlace } from '../../../../../../../../src/main/agent/shared/cli-target';
import type { TranscriptPageReadRequest } from '../../../../../../../../src/main/agent/agent-adapter';
import narrationTurn from '../../../../../../../../tests/fixtures/claude-narration-turn.jsonl';
import parallelResults from '../../../../../../../../tests/fixtures/claude-parallel-tool-results.jsonl';
import pastedLine from '../../../../../../../../tests/fixtures/claude-pasted-content-user-line.jsonl';
import questionBox from '../../../../../../../../tests/fixtures/claude-question-box.jsonl';
import realSession from '../../../../../../../../tests/fixtures/claude-real-session.jsonl';
import advisorTurn from '../../../../../../../../tests/fixtures/claude-transcript-advisor-turn.jsonl';
import toolUse from '../../../../../../../../tests/fixtures/transcripts/claude-tool-use-sample.jsonl';
import { apply, each, inTypeOrder, onDisk, type Step } from './disk';

const FILE = '/s/c-1.jsonl';
const NOW = '2026-01-01T00:00:00.000Z';
const TIME = '2026-10-04T22:52:20.000Z';

type Fields = Record<string, unknown>;
const line = (record: unknown) => `${JSON.stringify(record)}\n`;
const user = (content: unknown, more: Fields = {}) => line({ type: 'user', uuid: 'u-1', timestamp: TIME, ...more, message: { role: 'user', content } });
const usage = { input_tokens: 5, output_tokens: 6, cache_creation_input_tokens: 7, cache_read_input_tokens: 8 };
const assistant = (content: unknown, message: Fields = {}, more: Fields = {}) => line({ type: 'assistant', uuid: 'a-1', timestamp: TIME, ...more, message: { id: 'm-1', model: 'claude-opus-5-5', usage, ...message, content } });
const text = (value: string) => ({ type: 'text', text: value });
const result = (id: string, content: unknown, more: Fields = {}) => ({ type: 'tool_result', tool_use_id: id, content, ...more });
const call = (id: string, name: string, input: unknown = {}) => ({ type: 'tool_use', id, name, input });

const question = { question: 'Which one?', header: 'Pick', options: [{ label: 'A', description: 'first' }, 'x', { label: 'B' }, { label: 7, description: 'only' }] };
const answered = (more: Fields) => user([result('q', 'ok')], { toolUseResult: more });
const compact = (more: Fields) => line({ type: 'system', subtype: 'compact_boundary', uuid: 's-1', timestamp: TIME, ...more });
const texts: Record<string, string> = {
  real: realSession,
  narration: narrationTurn,
  'parallel results': parallelResults,
  pasted: pastedLine,
  'question box': questionBox,
  advisor: advisorTurn,
  'tool use': toolUse,
  'not a record': 'no json\n42\nnull\n[1]\n"x"\n\n{}\n{"type":7}\n{"type":"user"}\n{"type":"user","message":[]}\n{"type":"summary","summary":"s"}\n{"type":"system","subtype":"other"}\n{"type":"assistant","message":{}}\n{"type":"user","message":{"content":7}}\n',
  'a broken line between two': `${user('before')}{"type":"user","mess\n${user('after')}`,
  'half an emoji': '{"type":"user","uuid":"u","timestamp":"2026-10-04T22:52:20Z","message":{"content":"a\\ud83d"}} \r\n',
  times: ['2026-10-04T22:52:20.123Z', '2026-10-04', 'soon', '', 7, null].map((timestamp) => user('hi', { timestamp })).join('') + line({ type: 'user', message: { content: 'no time, no id' } }) + user('x', { uuid: 7 }),
  'user texts': [
    'plain', '', '  \n ', '<system-reminder>x</system-reminder>', ' a <system-reminder>x\ny</system-reminder> b <system-reminder>open', [text('one'), text('two'), 'three', null, { type: 'text' }, { type: 'image' }], [text(''), text('')], [],
    '<pasted_content id="a">\npasted\n</pasted_content id="a">', '<pasted_content>\n \n</pasted_content>', '\u00A0nbsp\uFEFF',
  ].map((content) => user(content)).join(''),
  meta: user('meta', { isMeta: true }) + user('not meta', { isMeta: 'true' }) + user([result('t', 'x')], { isMeta: true }),
  interrupts: user('[Request interrupted by user]') + user('[Request interrupted by user for tool use]') + user('[Request interrupted by user') + user('[Request interrupted by user]\n]') + user('stop', { interruptedMessageId: 'm' }) + user('go', { interruptedMessageId: 7 }) + user([text('[Request interrupted by user]')]),
  commands: [
    '<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args> opus </command-args>', '<command-name> /clear </command-name><command-args></command-args>', '<command-name>/x</command-name> and more',
    '<command-message>m</command-message>', '<command-args>a</command-args><command-name>/a</command-name><command-name>/b</command-name>', '<command-name>/x<command-args>in</command-args></command-name>', '<command-name>/x</command-args></command-name>', '<command-name></command-name>',
    '<local-command-stdout>printed\n</local-command-stdout>', '<local-command-stdout> \n</local-command-stdout>', ' <local-command-stdout>a</local-command-stdout>b</local-command-stdout> ', '<local-command-stdout>a</local-command-stdout> b', '<local-command-stdout>',
  ].map((content) => user(content)).join(''),
  compaction: compact({}) + compact({ content: '' }) + compact({ content: 'Shorter', compactMetadata: { trigger: 'auto', preTokens: 167_000.5 } }) + compact({ compactMetadata: { trigger: '', preTokens: '5' } }) + compact({ compactMetadata: { preTokens: 0 } }) + compact({ compactMetadata: [] })
    + user('The summary', { isCompactSummary: true }) + user('', { isCompactSummary: true }) + user([result('t', 'x'), text('<command-name>/x</command-name>')], { isCompactSummary: true }) + user('kept', { isCompactSummary: 1 }),
  results: [
    'text', '', undefined, null, 7, {}, [], ['a', text('b'), { type: 'image' }, { type: 'tool_reference', tool_name: 'Grep' }, { type: 'tool_reference' }, { type: 'text' }, { type: 'other', text: 'c' }, null, [1]],
  ].map((content) => user([result('t', content)])).join('') + user([result('t', 'x', { is_error: true }), text('and a text'), result('u', 'y', { is_error: 'true' }), { type: 'tool_result', tool_use_id: 7 }]),
  approvals: [
    { decision: 'accept', source: 'hook' }, { decision: 'accept', source: 'user_temporary' }, { decision: 'accept', source: 'user' }, { decision: 'accept', source: 'config' }, { decision: 'accept', source: 7 }, { decision: 'reject', source: 'user' }, 'accept', null,
  ].map((permissionDecision) => user([result('t', 'x')], { permissionDecision })).join('') + user([result('t', 'x'), result('u', 'y')], { permissionDecision: { decision: 'accept', source: 'hook' }, toolUseResult: { plan: 'p' } }),
  plans: ['# Plan\n', ' \n', 7, undefined].map((plan) => user([result('t', 'x')], { toolUseResult: { plan } })).join('') + user([result('t', 'x')], { toolUseResult: 'text' }) + user([result('t', 'x')], { toolUseResult: [1] }),
  answers: answered({ questions: [question], answers: { 'Which one?': 'A' } }) + answered({ questions: [question, { question: 'No answer?' }, { question: 'Bare?', options: 7 }, null, { header: 'x' }], answers: { 'Which one?': 'B', 'Bare?': '' }, annotations: { 'Which one?': { notes: ' because \n' }, 'Bare?': { notes: '  ' } } })
    + answered({ questions: [question], answers: { 'Which one?': 7 } }) + answered({ questions: [question], answers: [] }) + answered({ questions: 'x', answers: {} }) + answered({ questions: [question], answers: { 'Which one?': 'A' }, annotations: { 'Which one?': 'note' }, plan: 'both' }),
  'assistant blocks': assistant([text('a'), text(''), { type: 'text' }, { type: 'thinking', thinking: '' }, { type: 'thinking' }, { type: 'thinking', thinking: ' \n' }, { type: 'thinking', thinking: 'hm', signature: 'sig' }, { type: 'redacted_thinking', data: 'x' }, null, 'x'])
    + assistant([call('t', 'Read', { b: 1, a: { 2: 'x', 1: 'y', z: [{ 10: 1, 9: 2 }] }, 0: null }), { type: 'tool_use', input: 'text' }, { type: 'tool_use', id: 7, name: 7, input: [] }, call('q', 'AskUserQuestion', { questions: [] }), call('', '', 1.5)]) + assistant([]) + assistant('text') + assistant([{ type: 'other' }]),
  usage: assistant([text('1')]) + assistant([text('2')]) + assistant([], { id: 'm-2' }) + assistant([text('3')], { id: 'm-2' }) + assistant([text('4')], { id: 'm-3', usage: null }) + assistant([text('5')], { id: 'm-3' }) + assistant([text('6')], { id: 'm-3' })
    + assistant([text('7')], { id: '' }) + assistant([text('8')], { id: '' }) + assistant([text('9')], { id: 7, model: 7 }) + assistant([text('10')], { id: 'm-4', usage: { input_tokens: '5', output_tokens: null, cache_read_input_tokens: -1.5 } }) + assistant([text('11')], { id: 'm-5', usage: [] }),
  // Written out, because JavaScript would put the keys and the numbers in its own form.
  'input as written': '{"type":"assistant","uuid":"a","timestamp":"2026-10-04T22:52:20Z","message":{"id":"m","content":[{"type":"tool_use","id":"t","name":"Read","input":{"b":1.0,"2":12345678901234567890,"a":[1e21,-0.0,0.1,1e-7],"1":{"10":1,"9":2.50}}}]}}\n',
};

const slugs = [
  'C:\\Users\\dev\\project', '/home/dev/project', 'C:\\Users\\dev\\my.app', '/home/dev/my_project x', 'C:\\x', '', '/é/漢/🙂', `/home/dev/${'a'.repeat(300)}`, `/home/dev/${'a'.repeat(190)}`, `/home/dev/${'a'.repeat(191)}`, `/${'é🙂'.repeat(80)}`, `/home/dev/${'word/'.repeat(60)}`, `/${'z'.repeat(250)}`, `/${'polygenelubricants/'.repeat(12)}`,
];
const wsl: CliPlace = { kind: 'wsl', distro: 'Ubuntu', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } };

const appendLines = (count: number, from = 0) => Array.from({ length: count }, (_, index) => user(`turn ${from + index}`, { uuid: `u-${from + index}` })).join('');
const half = user('é half 🙂');
interface Read { read: string }
type Walk = (Step | Read)[];
const read: Read = { read: FILE };
/** What a parse gives after each change. The bound of a window and what may be kept are small here. */
const walks: [Walk, number | null, number | null][] = [
  [[read, ['put', FILE, '', 0], read, ['put', FILE, appendLines(2), 0], read, read, ['append', FILE, appendLines(1, 2), 1], read, ['remove', FILE], read, ['put', FILE, appendLines(1, 9), 2], read], null, null],
  // The first read takes a line that has no end yet. Its rest is read alone later, and the record is lost.
  [[['put', FILE, appendLines(1) + half.slice(0, 40), 0], read, ['append', FILE, half.slice(40), 1], read, ['append', FILE, appendLines(1, 2), 2], read], null, null],
  [[['put', FILE, appendLines(1) + half.trimEnd(), 0], read, ['append', FILE, `\n${appendLines(1, 2)}`, 1], read], null, null],
  // An append in three parts. What was half written waits for its end.
  [[['put', FILE, appendLines(1), 0], read, ['append', FILE, half.slice(0, 90), 1], read, ['append', FILE, half.slice(90, 100), 2], read, ['append', FILE, half.slice(100) + appendLines(1, 2), 3], read], null, null],
  [[['put', FILE, assistant([text('1')]), 0], read, ['append', FILE, assistant([text('2')]) + assistant([text('3')], { id: 'm-2' }), 1], read], null, null],
  // Shorter, of the same size, and with an older time: each is read again from its start.
  [[['put', FILE, appendLines(3), 5], read, ['put', FILE, appendLines(1, 7), 6], read, ['put', FILE, appendLines(1, 8), 7], read, ['put', FILE, appendLines(4, 3), 6], read, ['append', FILE, appendLines(1, 9), 6], read], null, null],
  [[['put', FILE, appendLines(10), 0], read, ['append', FILE, appendLines(2, 10), 1], read, ['append', FILE, appendLines(4, 12), 2], read, ['append', FILE, appendLines(1, 16), 3], read], 500, null],
  [[['put', FILE, appendLines(10), 0], read], 50, null],
  [[['put', FILE, appendLines(2), 0], ['put', '/s/c-2.jsonl', appendLines(2, 5), 0], read, { read: '/s/c-2.jsonl' }, ['append', FILE, half, 1], read, ['append', '/s/c-2.jsonl', half, 1], { read: '/s/c-2.jsonl' }], null, 300],
];
const walk = async (steps: Walk, windowBytes: number | null, budget: number | null) => {
  resetIncrementalParseStateForTests();
  setParseWindowBytesForTests(windowBytes ?? undefined);
  if (budget !== null) setIncrementalStateBudgetForTests(budget);
  const answers = [];
  for (const step of steps) {
    if (Object.hasOwn(step, 'read')) answers.push(plain(inTypeOrder(await parseClaudeTranscript(step.read))));
    else apply(step);
  }
  resetIncrementalParseStateForTests();
  setParseWindowBytesForTests();
  return answers;
};

const many = Array.from({ length: 20 }, (_, index) => assistant([text(`${index}`)], { id: `m-${index % 18}` })).join('');
const windows = async (_text: string | null, asked: [number, number][]) => {
  const seen = new Set<string>();
  const answers = [];
  for (const [startByte, maxBytes] of asked) answers.push({ window: await parseClaudeTranscriptWindow(FILE, startByte, maxBytes, seen), seen: [...seen] });
  return answers;
};
const lineBytes = Buffer.byteLength(assistant([text('0')], { id: 'm-0' }));
const pageText = appendLines(12) + assistant([text('1')]) + assistant([text('2')]);
const pages = async (_text: string | null, requests: TranscriptPageReadRequest[]) => {
  const answers = [];
  for (const request of requests) answers.push(await readClaudeTranscriptPage(FILE, request));
  return answers;
};

// The counts of tool calls.
const png = (width: number, height: number) => {
  const header = Buffer.alloc(24);
  header.writeUInt32BE(0x89504e47, 0);
  header.writeUInt32BE(0x0d0a1a0a, 4);
  header.writeUInt32BE(width, 16);
  header.writeUInt32BE(height, 20);
  return header.toString('base64');
};
const at = (second: number) => ({ timestamp: new Date(Date.UTC(2026, 9, 4, 22, 0, second)).toISOString() });
const ms = (second: number) => Date.UTC(2026, 9, 4, 22, 0, second);
const calls = assistant([call('r1', 'Read'), call('b1', 'Bash')], {}, at(1)) + user([result('r1', 'x'.repeat(400)), result('b1', [text('y'.repeat(41)), { type: 'image', source: { data: png(1000, 600) } }])], at(1))
  + user([result('r1', 'again, longer')]) + user([result('none', 'x')]) + assistant([call('r2', 'Read')], {}, at(5)) + user([result('r2', 'z'.repeat(80))], at(5));
const countTexts: (string | null)[] = [
  null, '', toolUse, calls, assistant([call('r1', 'Read')]) + assistant([call('r1', 'Read'), text('x')]),
  assistant([call('s', 'Read')], {}, { isSidechain: true }) + user([result('s', 'x'.repeat(40))], { isSidechain: true }) + assistant([call('t', 'Read')], {}, { isSidechain: 'true' }) + user([result('t', 'x'.repeat(40))]),
  assistant([{ type: 'tool_use', id: 't' }, { type: 'tool_use', name: '' }, { type: 'tool_use', id: 7, name: 7 }, null, 'tool_use']) + assistant({ type: 'tool_use', id: 'u', name: 'Bash' }) + line({ type: 'user', message: { content: [call('v', 'Bash')] } }) + '{"tool_use"\n["tool_use"]\n{"a":"tool_use"}\n',
  assistant([call('n', 'Read')], {}, { timestamp: undefined }) + assistant([call('o', 'Bash')], {}, { timestamp: 'soon' }) + user([result('n', ''), result('o', undefined), { type: 'tool_result', tool_use_id: 7, content: 'x' }]),
  user([result('late', 'x')]) + assistant([call('late', 'Read')]), calls + assistant([call('h', 'Grep')]).slice(0, -20),
];
const spans: [number | null, number | null][] = [[null, null], [ms(2), null], [null, ms(5)], [ms(1), ms(5)], [ms(60), null]];
const counts = async (_text: string | null, asked: [number | null, number | null][]) => {
  resetToolCallCursorsForTests();
  const answers = [];
  for (const [since, until] of asked) answers.push([await parseClaudeTranscriptToolCounts(FILE, since, until), await parseClaudeTranscriptToolResultTokens(FILE, since, until)]);
  return answers;
};

const oneFile = (value: string | null): Record<string, string> => (value === null ? {} : { [FILE]: value });
const plain = <Value>(value: Value): Value => JSON.parse(JSON.stringify(value)) as Value;

export default {
  'project-slug': { call: claudeProjectSlug, inputs: each(slugs) },
  'transcript-file-linux': { platform: 'linux', files: () => ({}), call: onDisk((id: string, cwd: string) => locateClaudeTranscriptFile(id, cwd)), inputs: [['c-1', '/home/dev/my.app']] as [string, string][] },
  'transcript-file-win32': { platform: 'win32', files: () => ({}), call: onDisk((id: string, cwd: string, place: CliPlace | null) => locateClaudeTranscriptFile(id, cwd, place)), inputs: [['c-1', 'C:\\Users\\dev\\my.app', null], ['c-1', 'C:\\Users\\dev\\my.app', wsl], ['c-1', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\my.app', wsl]] as [string, string, CliPlace | null][] },
  'parse-transcript': {
    now: NOW,
    files: oneFile,
    call: onDisk(async (_text: string, _name: string) => { resetIncrementalParseStateForTests(); return plain(inTypeOrder(await parseClaudeTranscript(FILE))); }),
    inputs: Object.entries(texts).map(([name, value]): [string, string] => [value, name]),
  },
  'parse-transcript-again': { now: NOW, files: () => ({}), call: onDisk(walk), inputs: walks },
  'parse-transcript-window': {
    files: oneFile,
    call: onDisk(async (value: string | null, asked: [number, number][]) => plain(await windows(value, asked))),
    inputs: [[null, [[0, 100]]], [many, [[0, 1e6], [0, 1e6]]], [many, [[0, lineBytes * 6], [lineBytes * 6, lineBytes * 13], [10, 300], [0, 5], [1e6, 5]]]] as [string | null, [number, number][]][],
  },
  'read-transcript-page': {
    files: oneFile,
    call: onDisk(async (value: string | null, requests: TranscriptPageReadRequest[]) => plain(await pages(value, requests))),
    inputs: [
      [null, [{ direction: 'after', cursor: 'j:0', maxBytes: 100 }]],
      [pageText, [{ direction: 'after', cursor: 'j:0', maxBytes: 400 }, { direction: 'before', cursor: `j:${Buffer.byteLength(pageText)}`, maxBytes: 700 }, { direction: 'around', position: 600, maxBytes: 400 }, { direction: 'before', cursor: 'j:3', maxBytes: 400 }]],
    ] as [string | null, TranscriptPageReadRequest[]][],
  },
  'transcript-tool-counts': { files: oneFile, call: onDisk(async (value: string | null, asked: [number | null, number | null][]) => plain(await counts(value, asked))), inputs: countTexts.map((value): [string | null, [number | null, number | null][]] => [value, spans]) },
};
