import conptyCaptures from '../../../../../../../../tests/fixtures/conpty-cmd-failures.json';
import parallelResults from '../../../../../../../../tests/fixtures/claude-parallel-tool-results.jsonl';
import queuedCommand from '../../../../../../../../tests/fixtures/claude-queued-command.jsonl';
import realSession from '../../../../../../../../tests/fixtures/claude-real-session.jsonl';
import launchCaptures from '../../../../../../../../tests/fixtures/launch-output-captures.json';
import newerCaptures from './claude-new-screens.json';
import rootRefusal from '../../../../../../../../tests/fixtures/claude-root-bypass-refusal.json';
import { CLAUDE_HISTORY_VIEW } from '../../../../../../../../src/main/agent/adapters/claude/history-view';
import { reportRejectedPromptTools } from '../../../../../../../../src/main/agent/adapters/claude/permission-rejection-transcript';
import { QUEUED_READ_MAX_BYTES, queuedHumanMessageOf, readClaudeQueuedUserMessages } from '../../../../../../../../src/main/agent/adapters/claude/queued-user-messages';
import { ClaudeSessionHistoryParser } from '../../../../../../../../src/main/agent/adapters/claude/session-history-parser';
import { claudeNamesMissingConversation, claudeNamesStartupScreen, claudePromptHoldingKeys, describeClaudeStartupFailure, identifyClaudeUserSetupFailure } from '../../../../../../../../src/main/agent/adapters/claude/startup-failure';
import { inheritedCredentialNames, isExternalKeyRejection, withoutExternalCredential } from '../../../../../../../../src/main/agent/adapters/claude/subscription-fallback';
import { TOOL_RESULTS_FIRST_WINDOW_BYTES, TOOL_RESULTS_WINDOW_BYTES, readToolResultsWritten, toolResultsWrittenIn } from '../../../../../../../../src/main/agent/adapters/claude/tool-results-written';
import { cleanClaudeTranscript } from '../../../../../../../../src/main/agent/adapters/claude/transcript-cleanup';
import { each, onDisk, put, withLast } from '../../../adapter/fixtures/record/disk';

type Fields = Record<string, unknown>;
const json = (value: unknown) => JSON.stringify(value);

// ---- transcript-cleanup

const RULE = '─'.repeat(106);
const HI = ['❯ Test: Test', '', '● Hi! I\'m here and ready. What would you like to work on?', ''];
const BIRDS = ['❯ Tell me about 5 birds', '', '● Here are 5 notable birds:', '', '  1. Peregrine Falcon - The fastest animal on Earth, reaching over 240 mph in a hunting dive.', '  2. Arctic Tern - Holds the record for the longest migration.'];
const terminalTexts = [
  [
    '▐▛▜▌▐▛▜▌ Claude Code', '✶Combobulating...', '✻Moseying...', '◐ medium · /effort', '', ...HI, ...HI, ...HI,
    'Tellmeabout5birds❯ Tell me about 5 birds', '* Transmuting…', '  ⎿  Tip: Use /memory to view and manage Claude memory', RULE, '⏸planmodeon (shift+tabtocycle)/buddy✢Transmuting…', '●Here are 5 notablebirds:',
    '1.Peregrine Falcon-ThefastestanimalonEarth,reachingover240mph(386km/h)inahuntingdive(stoop).', '  2. Arctic Tern - Holds the record for the longest migration.', RULE, '', ...HI, ...BIRDS,
  ],
  ['✶Sublimating...', '', '❯ Tell me about 3 colors', '', '● Here are 3 colors:', '', '  1. Red - warm, energetic', '', '❯ Now tell me about 3 shapes', '', '● Here are 3 shapes:', '', '  1. Circle - infinite symmetry'],
  [''], ['  ', '\t'], ['no prompt here', '', '', '', '', 'and an end'], ['❯ no answer'], ['❯ no answer', '', 'plain words after it', '● an answer, too late'], ['❯ far', '', '', 'x', '● an answer that is far'], ['❯ one', '● a first answer in words', '❯ two', 'nothing', '❯ three', '● a third answer in words'],
  ['❯ one', '● a first answer in words', '❯ two', '● a second answer in words', '❯ one', '● a first answer in words'], ['❯ one', '\u00a0\ufeff', '● an answer after odd spaces'], ['❯', '❯ ', '❯\u00a0x', '●\u00a0an answer with an odd space'],
  ['kept', '▐▛ logo', '▐ kept as one', '▀'.repeat(10), `${'▀'.repeat(9)} kept`, '✶Working', '●thinking', '●main', '✻tgx', '●bx', '●b', '●u and more', '✶ Thinking… (thinking) (thinking) ', '  ⏸  plan mode on', ' /buddy ', 'claude --resume abc', '✶ ✻ ·', '✶✻✽✢·●', '(thinking)', 'x Press up to edit queued messages', '⎿Tip: x', '? for shortcuts', 'esc to interrupt', 'escto\u00a0interrupt', 'kept too'],
  ['kept', `* ${'a'.repeat(24)}`, `* ${'a'.repeat(25)}`, `* ${'🚀'.repeat(12)}`, `* ${'🚀'.repeat(13)}`, '* a\rb', '* a\u2028b', '*'],
  ['short,without,spaces', 'x'.repeat(29), 'x'.repeat(30), `${'x'.repeat(28)} ${'x'.repeat(8)} x`, `a b ${'x'.repeat(21)}`, `a b ${'x'.repeat(22)}`, `  a b c ${'x'.repeat(33)}  `, '🚀'.repeat(14), '🚀'.repeat(15), `é b ${'é'.repeat(30)}`],
  ['a', '', '', '', 'a paragraph said twice', '', 'b', '', 'a paragraph said twice'], ['❯ windows\r', '\r', '● an answer with returns\r'],
].map((lines) => lines.join('\n'));

// ---- session-history-parser

const usage = { input_tokens: 5, output_tokens: 6, cache_creation_input_tokens: 7, cache_read_input_tokens: 8 };
const said = (message: Fields = {}, more: Fields = {}) => json({ type: 'assistant', ...more, message: { model: 'claude-opus-5-5', usage, ...message } });
const contents = [
  '', realSession, said(), `${said()}\r\n${said({ usage: { ...usage, input_tokens: 650_398.5 } })}\r\n`, `${said({ model: 'claude-sonnet-5-5' })}\n{"type":"assistant"`, `${said()}\n${said({ model: 'x' }, { isSidechain: true })}`, said({}, { isSidechain: 'true' }), `${said()}\n${said({ model: '<synthetic>' })}`, said({ model: '' }), said({ model: 7 }), said({ usage: null }), said({ usage: [] }), said({ usage: {} }),
  said({ usage: { input_tokens: 0, output_tokens: 9 } }), said({ usage: { input_tokens: -5, cache_read_input_tokens: 2 } }), said({ usage: { input_tokens: '5', cache_read_input_tokens: 2, output_tokens: null } }), said({ model: 'claude-opus-5-5[1m]' }), said({ model: 'claude-sonnet-4-5-20250929' }), said({ model: 'some-model é🚀' }), said({ model: 'opus' }), 'null\n[]\n5\n"x"\n{}\n{"type":"assistant","message":[]}', json({ type: 'user', message: { model: 'claude-opus-5-5', usage } }), said({}, { note: '\ud83d' }),
];

// ---- queued-user-messages

const TIME = '2026-11-12T19:25:31.758Z';
const queued = (attachment: Fields = {}, more: Fields = {}) => ({ type: 'attachment', timestamp: TIME, ...more, attachment: { type: 'queued_command', prompt: 'hello', commandMode: 'prompt', origin: { kind: 'human' }, ...attachment } });
const queuedLines = [
  ...queuedCommand.split('\n').slice(0, -1).flatMap((line: string) => { try { return [JSON.parse(line)]; } catch { return []; } }), queued(), queued({ prompt: '' }), queued({ prompt: 7 }), queued({ type: 'other' }), queued({ commandMode: 'task-notification' }), queued({ origin: { kind: 'agent' } }), queued({ origin: null }), queued({ origin: ['human'] }), queued({}, { type: 'user' }), { type: 'attachment', attachment: null }, {},
  queued({ prompt: '<task-notification>\nx</task-notification>' }), queued({ prompt: '<pasted_content id="a">\npasted é🚀\n</pasted_content id="a">' }), queued({}, { timestamp: 'soon' }), queued({ timestamp: '2026-11-12' }, { timestamp: undefined }), queued({ timestamp: TIME }, { timestamp: 'soon' }), queued({ timestamp: '2026-11-12T19:25:31' }, { timestamp: null }), queued({}, { timestamp: undefined }),
];
const queuedFile = [queuedCommand, `${json(queued())}\r\n`, `{ "type" : "attachment" , "queued_command": 1 }\n`].join('\n');
const readQueued = onDisk((path: string | null, startByte: number) => readClaudeQueuedUserMessages(path, startByte));

// ---- tool-results-written

const toolUse = (messageId: unknown, ...ids: unknown[]) => json({ type: 'assistant', message: { id: messageId, content: ids.map((id) => ({ type: 'tool_use', id, name: 'Read', input: {} })) } });
const toolResult = (...ids: unknown[]) => json({ type: 'user', message: { content: ids.map((id) => ({ type: 'tool_result', tool_use_id: id, content: 'ok' })) } });
const parallelLines: string[] = parallelResults.split('\n');
const parallelIds = [...new Set(parallelResults.match(/toolu_\w+/g) ?? [])];
const toolFiles: Record<string, string> = {
  '/s/empty.jsonl': '', '/s/done.jsonl': `${toolUse('m', 'a')}\n${toolResult('a')}\n`, '/s/open.jsonl': `${toolUse('m', 'a')}\n`,
  '/s/far.jsonl': `${toolUse('m', 'a', 'b')}\n${toolResult('b')}\n${json({ filler: 'x'.repeat(TOOL_RESULTS_FIRST_WINDOW_BYTES) })}\n${toolResult('a')}\n`,
};

// ---- startup-failure

const strings = (value: unknown): string[] => (typeof value === 'string' ? [value] : value && typeof value === 'object' ? Object.values(value).flatMap(strings) : []);
const MISSING_ID = '2451ea6b-0035-47a3-bf0c-d2371074312c';
const MISS = `No conversation found with session ID: ${MISSING_ID}`;
const REFUSED = '--dangerously-skip-permissions cannot be used with root/sudo privileges for security reasons';
const repainted = (text: string) => text.replaceAll(' ', '\x1b[1C');
const BYPASS = 'WARNING: Claude Code running in Bypass Permissions mode\n\n1. No, exit\n2. Yes, I accept\n\nEnter to confirm · Esc to cancel';
const TRUST = 'Quick safety check: Is this a project you created or one you trust?\n\n1. No, exit\n2. Yes, I trust this folder\n\nEnter to confirm · Esc to cancel';
const ACCOUNT = 'This session belongs to another account\n\n1. Exit Claude Code\n2. Change login\n3. Continue\n\nenter to confirm · esc to exit';
const NARROW = ACCOUNT.split('\n').map((row) => row.replace(/(?=.{25})(.{0,24}) /g, '$1\n')).join('\n');
const outputs = [
  ...new Set([...strings(conptyCaptures), ...strings(launchCaptures), ...strings(rootRefusal)]), '', MISS, `${MISS}.`, `> ${MISS}`, repainted(MISS), 'No conversation found with session ID', 'No conversation found with session ID: 1234567', 'No conversation found with session ID:ABCDEF01', `${MISS}\n${'later\n'.repeat(11)}`, `${MISS}\n${'later\n'.repeat(12)}`, `${MISS}\n${'x'.repeat(21_000)}`, `${'🚀'.repeat(10_001)}\n${MISS}`,
  REFUSED, `> ${REFUSED}`, `\x1b[31m${REFUSED}\x1b[0m\r\n`, `${REFUSED}\n${MISS}`, 'Not logged in · Please run /login', 'Not logged in · Please run /login now', repainted('Login expired · Please run /login'), 'OAuth token revoked · Please run /login\nInvalid API key · Fix external API key', 'Login reached its time limit · Please run /login', 'Invalid auth token · Fix external auth token', `Authentication required · Sign in again to continue\n${REFUSED}`,
  BYPASS, repainted(BYPASS), BYPASS.toLowerCase(), TRUST, `${TRUST}\n${BYPASS}`, `${BYPASS}\n${TRUST}`, 'WARNING: Claude Code running in Bypass Permissions mode', ACCOUNT, `${ACCOUNT}\nmore`, repainted(ACCOUNT), 'This session belongs to another account',
  // In a terminal of 24 columns, and under a conversation that quotes it.
  NARROW, repainted(NARROW), `> hello\n\n${NARROW}`, `> ${ACCOUNT.split('\n')[0]}\n\nThat is another login.\n\n> `, `${ACCOUNT}\n${'later\n'.repeat(40)}`,
];

// ---- history-view

const FOOTER = 'Showing detailed transcript · ctrl+o to toggle';
const screens = [
  [], [''], [FOOTER], ['✻ Crunched for 32m 38s', '─'.repeat(60), `  ${FOOTER}`, '', ' \u00a0'], [`  The footer reads ${FOOTER}`], [FOOTER, '? for shortcuts'], [`working · ${FOOTER}`], [`${'x'.repeat(40)} · ${FOOTER}`], [`${'x'.repeat(41)} · ${FOOTER}`], [`${'🚀'.repeat(20)} · ${FOOTER}`], [`${'🚀'.repeat(21)} · ${FOOTER}`],
  [`see x · y · ${FOOTER}`], [`· ${FOOTER}`], [` · ${FOOTER}`], [`x· ${FOOTER}`], [`x ·${FOOTER}`], [`x ·  ${FOOTER}`], [`x\u00a0·\u00a0${FOOTER}`], [`x  · ${FOOTER}`], ['showing detailed transcript'],
];

// ---- permission-rejection-transcript

const CWD = '/repo';
const PROJECT = '/home/dev/.claude/projects/-repo';
const MAIN = `${PROJECT}/c-1.jsonl`;
const AGENTS = `${PROJECT}/c-1/subagents`;
const STAMP = '2026-01-01T00:00:10.000Z';
const block = (id: unknown, more: Fields = {}) => ({ type: 'tool_result', tool_use_id: id, is_error: true, content: 'refused', ...more });
const refusal = (content: unknown, more: Fields = {}) => `${json({ type: 'user', timestamp: STAMP, message: { role: 'user', content }, ...more })}\n`;
const padding = `${json({ type: 'user', message: { content: 'x'.repeat(900) } })}\n`.repeat(320);
type Refused = { files: Record<string, string>; toolIds?: string[]; sinceMs?: number; seconds?: number; transcriptPath?: string };
const rejections: Refused[] = [
  { files: { [MAIN]: refusal([block('a')]) } }, { files: { [MAIN]: refusal([block('a')]) }, toolIds: [] }, { files: { [MAIN]: refusal([block('a'), block('b'), block('c')]) }, toolIds: ['c', 'b', 'c'] }, { files: { [MAIN]: refusal([block('a', { is_error: false })]) } }, { files: { [MAIN]: refusal([block('a', { is_error: 'true' })]) } }, { files: { [MAIN]: refusal([block('a', { type: 'text' }), null, 'a']) } }, { files: { [MAIN]: refusal('a') } }, { files: { [MAIN]: refusal([block('a')], { type: 'assistant' }) } }, { files: { [MAIN]: refusal([block('a')], { message: ['a'] }) } },
  { files: { [MAIN]: `not json with a\n5 a\n"a"\n["a"]\n\n${refusal([block('a')]).trimEnd()}\r\n` } }, { files: { [MAIN]: refusal([block('a')], { timestamp: undefined }) } }, { files: { [MAIN]: refusal([block('a')], { timestamp: undefined }) }, sinceMs: 0 }, { files: { [MAIN]: refusal([block('a')], { timestamp: 'soon' }) }, sinceMs: 0 },
  { files: { [MAIN]: refusal([block('a')]) }, sinceMs: Date.parse(STAMP) }, { files: { [MAIN]: refusal([block('a')]) }, sinceMs: Date.parse(STAMP) + 1 }, { files: { [MAIN]: refusal([block('a')], { timestamp: '2026-01-01T00:00:57.500Z' }) } }, { files: { [MAIN]: refusal([block('a')], { timestamp: '2026-01-01T00:00:57.501Z' }) } },
  { files: { [MAIN]: '', [`${AGENTS}/agent-1.jsonl`]: refusal([block('a')]), [`${AGENTS}/agent-2.meta.json`]: refusal([block('b')]) }, toolIds: ['a', 'b'] }, { files: { [MAIN]: refusal([block('a')]), [`${AGENTS}/agent-1.jsonl`]: refusal([block('b')]) }, toolIds: ['a', 'b'], seconds: 5, sinceMs: Date.UTC(2026, 0, 1) + 5000 }, { files: { [MAIN]: refusal([block('a')]), [`${AGENTS}/agent-1.jsonl`]: refusal([block('b')]) }, toolIds: ['a', 'b'], seconds: 5, sinceMs: Date.UTC(2026, 0, 1) + 5001 },
  { files: { [MAIN]: padding + refusal([block('a')]) } }, { files: { [MAIN]: refusal([block('a')]) + padding } }, { files: { [MAIN]: `${'x'.repeat(300_000)}a` } }, { files: { '/elsewhere/c-1.jsonl': refusal([block('a')]), [MAIN]: '' }, transcriptPath: '/elsewhere/c-1.jsonl' },
];
const reportRejections = onDisk(({ files, toolIds = ['a'], sinceMs = Date.UTC(2026, 0, 1), seconds = 0, transcriptPath }: Refused) => {
  for (const [file, text] of Object.entries(files)) put(file, text, seconds);
  return reportRejectedPromptTools({ cwd: CWD, agentSessionId: 'c-1', toolIds, sinceMs, transcriptPath });
});

const environments: Record<string, string>[] = [{}, { ANTHROPIC_API_KEY: 'k', Anthropic_Auth_Token: 't', ANTHROPIC_BASE_URL: 'https://example.invalid', CLAUDE_CODE_OAUTH_TOKEN: 'o' }, { ANTHROPIC_API_KEY: '' }, { anthropic_api_key: 'k', ANTHROPIC_API_KEY: 'k' }, { 'anthrop\u0131c_api_key': 'k' }];

const ending = (output: string) => [describeClaudeStartupFailure(output, 1), claudeNamesMissingConversation(output, MISSING_ID), claudeNamesMissingConversation(output, conptyCaptures.resumedId), identifyClaudeUserSetupFailure(output), claudeNamesStartupScreen(output), claudePromptHoldingKeys(output)];
/** The screens that Claude Code 2.1.358 draws before it starts. The first three are captures of the real program. */
export const newScreens = {
  'claude-new-screens': {
    call: ending,
    inputs: each([
      ...Object.values(newerCaptures), 'Trust this folder?\r\n> Yes\r\n', 'Do you trust this folder?', 'New MCP server found in this project: docs\r\n', '2 new MCP servers found in this project\r\n', '12 new MCP servers found in this project',
      'a new MCP server found in another project', 'Trust this folder?\r\n2 new MCP servers found in this project\r\n', '2 new MCP servers found in this project\r\nTrust this folder?\r\n',
    ]),
  },
};

export default {
  'claude-cleanup': { call: cleanClaudeTranscript, inputs: each(terminalTexts) },
  'claude-history-usage': {
    // The shared type has the window after the model.
    call: (content: string) => { const { usage: read, ...rest } = ClaudeSessionHistoryParser.parse(content, 'append'); return { usage: read && withLast(read, 'contextWindow'), ...rest }; },
    inputs: each(contents),
  },
  'claude-queued-messages': { call: queuedHumanMessageOf, inputs: each(queuedLines) },
  'claude-queued-reads': { files: { '/s/c-1.jsonl': queuedFile, '/s/empty.jsonl': '' }, call: readQueued, inputs: [['/s/c-1.jsonl', 0], ['/s/c-1.jsonl', queuedFile.indexOf('\n')], ['/s/c-1.jsonl', 5], ['/s/c-1.jsonl', Buffer.byteLength(queuedFile)], ['/s/empty.jsonl', 0], ['/s/gone.jsonl', 0], ['', 0], [null, 0]] as [string | null, number][] },
  'claude-tool-results': {
    call: toolResultsWrittenIn,
    inputs: [
      ...parallelLines.map((_line, index) => [parallelLines.slice(0, index), parallelIds[0]]), ...parallelIds.map((id) => [parallelLines, id]),
      [[], 'a'], [[toolUse('m', 'a')], 'a'], [[toolUse('m', 'a'), toolResult('a')], 'a'], [[toolUse('m', 'a'), toolResult('a')], 'b'], [[toolUse('m', 'a'), toolUse('m', 'b'), toolResult('a')], 'a'], [[toolUse('m', 'a'), toolResult('a'), toolUse('n', 'b')], 'b'], [[toolResult('a'), toolUse('m', 'a')], 'a'], [[toolUse('', 'a'), toolResult('a')], 'a'], [[toolUse(7, 'a'), toolResult('a')], 'a'], [[toolUse('m', 7, 'a'), toolResult(7, 'a')], 'a'],
      [[toolUse('m', 'a'), toolUse('n', 'a', 'c'), toolResult('a')], 'a'], [[toolUse('m', 'a'), toolResult('a').slice(0, -1)], 'a'], [[toolUse('m', 'a').replace('assistant', 'user'), toolResult('a')], 'a'], [['["tool_use"]', '{"tool_use":1,"message":[]}', '{"message":{"content":{"type":"tool_use"}},"x":"tool_use"}', '{"message":{"id":"m","content":[null,"tool_use"]}}'], 'a'],
    ] as [string[], string][],
  },
  'claude-tool-result-files': { files: toolFiles, call: onDisk(readToolResultsWritten), inputs: [['/s/empty.jsonl', 'a'], ['/s/gone.jsonl', 'a'], ['/s/done.jsonl', 'a'], ['/s/done.jsonl', 'b'], ['/s/open.jsonl', 'a'], ['/s/far.jsonl', 'a'], ['/s/far.jsonl', 'c']] as [string, string][] },
  'claude-endings': { call: ending, inputs: each(outputs) },
  'claude-history-view': { call: (rows: string[]) => CLAUDE_HISTORY_VIEW.isShowing(rows), inputs: each(screens) },
  'claude-rejections': { platform: 'linux', now: '2026-01-01T00:01:00.000Z', files: { '/kept': '' }, call: reportRejections, inputs: each(rejections) },
  'claude-credentials': {
    call: (environment: Record<string, string>) => { const names = inheritedCredentialNames(environment); return [names, Object.keys(withoutExternalCredential(names))]; },
    inputs: each(environments),
  },
  'claude-key-rejections': { call: (message: string) => isExternalKeyRejection(new Error(message)), inputs: each(['Invalid API key · Fix external API key', 'x INVALID api KEY', 'Invalid API  key', 'the agent timed out', 'Failed to authenticate. API Error: 401 Invalid bearer token', '']) },
  'claude-parser-constants': { call: () => [QUEUED_READ_MAX_BYTES, TOOL_RESULTS_FIRST_WINDOW_BYTES, TOOL_RESULTS_WINDOW_BYTES, CLAUDE_HISTORY_VIEW.toggleKeys, CLAUDE_HISTORY_VIEW.writeOutKeys], inputs: [[]] as [][] },
};
