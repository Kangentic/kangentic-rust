import { createCursorAnswerReducer, cursorInitSessionId, extractCursorAnswer } from '../../../../../../../src/main/agent/adapters/cursor/answer-stream';
import { parseCursorModelsOutput, resolveCursorModelId, type CursorModelCatalog } from '../../../../../../../src/main/agent/adapters/cursor/capability-discovery';
import { CursorAdapter } from '../../../../../../../src/main/agent/adapters/cursor/cursor-adapter';
import { cursorProjectSlug } from '../../../../../../../src/main/agent/adapters/cursor/session-paths';
import { CursorStreamParser } from '../../../../../../../src/main/agent/adapters/cursor/stream-parser';
import { cursorAssistantBlocks, cursorDisplayedUserText, cursorMinuteMark, cursorUserTimestampMs, parseCursorClock } from '../../../../../../../src/main/agent/adapters/cursor/transcript-parser';
import type { SessionHistoryParseResult } from '../../../../../../../src/shared/types';
import documentedStream from '../../../../../../../tests/fixtures/cursor-docs/output-format-example-sequence.jsonl';
import { each } from '../../../copilot/fixtures/record/computer';
import { inEventOrder, inReadingOrder } from '../../../copilot/fixtures/record/plain';

const line = (value: unknown) => `${JSON.stringify(value)}\n`;
const adapter = new CursorAdapter();
const { statusFile, sessionId, activity, reportsTurnEnd } = adapter.runtime;
const { config } = (adapter as unknown as { detector: { config: { binaryName: string; binaryAliases: string[]; parseVersion: (raw: string) => string | null } } }).detector;
const ID = 'c6b62c6f-7ead-4fd6-9922-e952131177ff';

const versions = ['2026.09.23-abc', 'agent 2026.09.23', 'Cursor Agent 1.2.3\n', 'cursor  AGENT1.0', 'grok 1.0.0 (abc)', 'agent grok 1', 'cursor 1.0', '', ' 1.0 ', '\nagent 1.0', 'agent agent 1', 'not a version', '\u0661.0'];

const init = (model: unknown) => line({ type: 'system', subtype: 'init', session_id: ID, model });
const call = (subtype: string, tool_call: unknown) => line({ type: 'tool_call', subtype, tool_call });
const ended = (duration_ms?: unknown, subtype = 'success') => line({ type: 'result', subtype, duration_ms });
const bar = '  Composer 2.5 \u00b7 42%\n';
const streams: string[][] = [
  [''], [init('Claude 4 Sonnet')], [init('')], [init(5)], [ended(10)], [init('a') + ended(10)], [init('a'), ended(10), ended()], [init('a') + ended(0) + ended(-1) + ended('5') + ended(0.5)], [init('a') + ended(5, 'error')], [documentedStream], documentedStream.split(/(?<=\n)/), [documentedStream.replaceAll('\n', '\r\n')], [documentedStream.trimEnd()],
  [call('started', { readToolCall: { args: {} } }) + call('completed', { readToolCall: {} })], [call('started', {}) + call('started', null) + call('started', ['x']) + call('started', { mcp: {} }) + call('started', { ToolCall: {} }) + call('started', { b: 1, 1: 2 }) + call('other', { a: 1 })], [line({ type: 'tool_call', subtype: 'started' })],
  [init('Auto').slice(0, 40), init('Auto').slice(40)], ['\x1b[?25l\x1b]0;title\x07' + init('Auto')], ['[1]\nnull\n{broken}\nx {"type":"system","subtype":"init","model":"m"}\n'], ['x'.repeat(32 * 1024), `\n${init('Auto')}`], [`{"type":"system","subtype":"init","pad":"${'x'.repeat(8300)}`, '","model":"lost"}\n'], [`{"type":"system","subtype":"init","pad":"${'x'.repeat(8000)}`, '","model":"kept"}\n'],
  [bar], [bar, bar, bar.replace('42', '43')], [bar.replace('42%', '9.2%')], ['\x1b[2mAuto\x1b[0m \u00b7 \x1b[1m17%\x1b[0m \u00b7 main\n'], [init('Auto') + bar], [' \u00b7 50% of tests pass\n'], [ended(5) + bar],
];

const records = (...all: unknown[]) => all.map(line).join('');
const said = (text: unknown, more: object = {}) => ({ type: 'assistant', message: { content: [{ type: 'text', text }] }, ...more });
const part = (text: unknown, timestamp_ms: unknown = 5) => said(text, { timestamp_ms });
const started = (tool_call: unknown) => ({ type: 'tool_call', subtype: 'started', tool_call });
const finished = (is_error: unknown, result?: unknown) => ({ type: 'result', subtype: 'success', is_error, result });
const search = started({ mcpToolCall: { args: { name: 'kangentic-kangentic_search', toolName: 'kangentic_search' } } });
const answers = [
  '', records({ type: 'thinking', text: 'x' }, part("I'll look up"), part(' the tool.'), search, { type: 'tool_call', subtype: 'completed', tool_call: {} }, part('It returned'), part(' 13 hits.'), said('It returned 13 hits.'), finished(false, 'all')), records(part('One'), search, part(' Two ')), records(said('One.'), said('Two.')), records(said('One.'), said('  ')), records(said(' padded \n')), records(part('')), records(said('')), records(part('x', '5'), part('y', null)),
  records(said(5), { type: 'assistant' }, { type: 'assistant', message: {} }, { type: 'assistant', message: { content: [] } }, { type: 'assistant', message: { content: [{ type: 'image' }, { text: 'no type' }, { type: 'text', text: 'a' }, { type: 'text', text: 'b' }] } }),
  records(started({ readToolCall: { args: { path: 'x' } } }), started({ a: { args: { name: 'grep' } } }), started({ a: { args: { name: 'x', toolName: '' } } }), started({ a: { args: { name: 'x', toolName: null } } }), started({ a: { args: { toolName: 5, name: 'x' } } }), started({ a: {} }), started({}), started(undefined), started({ b: { args: { name: 'b' } }, 1: { args: { name: 'one' } } })),
  records(finished(true, ' Rate limited ')), records(finished(true, '')), records(finished(true)), records(finished('true', 'x')), records(part('One'), finished(true, 'after')), records(said('One.'), finished(true, 'after')), records(finished(true, 'first'), finished(true, 'second')),
  ` ${records(said('indented'))}`, records(said('One.')).trim(), records(said('One.'), finished(false)).replaceAll('\n', '\r\n'), 'not json\n{broken\n[1]\n"x"\nnull\n{}\n', records(said('Half \ud83d')), records(said('\u00a0nbsp\u00a0')),
];
const reduced = (text: string) => {
  const reduce = createCursorAnswerReducer();
  return text.split('\n').map((one) => reduce(one));
};
const initLines = [init('Auto').trim(), ` ${init('Auto').trim()}`, line({ type: 'system', subtype: 'init', session_id: 5 }), line({ type: 'system', subtype: 'init', session_id: '' }), line({ type: 'user', subtype: 'init', session_id: ID }), line({ type: 'system', subtype: 'other', x: 'init', session_id: ID }), '{"init"', '', '{"type":"system","subtype":"\\u0069nit","session_id":"a"}'];

const outputs = ["Error: Authentication required. Run 'cursor-agent login', pass --api-key/--auth-token, or set CURSOR_API_KEY/CURSOR_AUTH_TOKEN.", "x\r\n  Error: Authentication required. Run 'agent login', pass --api-key/--auth-token, or set CURSOR_API_KEY/CURSOR_AUTH_TOKEN.  \r\n", "Error: Authentication required. Run ' login', pass --api-key/--auth-token, or set CURSOR_API_KEY/CURSOR_AUTH_TOKEN.", 'Error: Authentication required.', '\u26a0 Warning: The provided API key is invalid.', '\x1b[33m\u26a0 Warning: The provided API key is invalid.\x1b[0m\n', 'Warning: The provided API key is invalid.', 'a b Warning: The provided API key is invalid.', ''];
const eventLines = ['{"ts":1,"type":"tool_start","tool":"Read"}', ' {"ts":1,"type":"idle"} \r', '{"type":"idle"}', '{"ts":"1","type":"idle"}', '{"ts":1}', '[1]', 'null', 'not json', ''];
const hookContexts = [`{"session_id":"${ID}"}`, `{"conversation_id" : "${ID.toUpperCase()}","prompt":"x`, `{"session_id":"x","conversation_id":"${ID}"}`, `{"generation_id":"${ID}"}`, `{\\"session_id\\":\\"${ID}\\"}`, ''];
const screens = [init('Auto'), `{"session_id" : "${ID}"}`, `{"session_id":"${ID.toUpperCase()}"}`, `session_id: ${ID}`, 'not json', ''];

const wrapped = (tag: string, text = 'x') => `<${tag}>\n${text}\n</${tag}>\n`;
const CLOCK = '<timestamp>Sunday, Nov 1, 2026, 9:05 AM (UTC+1)</timestamp>\n';
const query = wrapped('user_query', 'Fix it');
const skills = wrapped('manually_attached_skills');
const commands = wrapped('cursor_commands');
const stored = [
  `${CLOCK}${query}`, query, 'plain', '  plain  ', '', ' ', '<tag>', wrapped('available_subagent_types'), wrapped('user_query', ''), wrapped('user_query', ' \n '), wrapped('user_query', wrapped('task', 'Do\nit').trim()), wrapped('user_query', `${wrapped('task', 'Do it')}and more`), skills + CLOCK + query, commands + CLOCK + query, skills + commands + query, commands + skills + skills + query, `${skills}${wrapped('other')}${query}`, CLOCK + skills + query, CLOCK, `${CLOCK}plain`, `${CLOCK}${CLOCK}plain`, `${query}after`, '<user_query>one line</user_query>', '<user_query>\r\nwindows\r\n</user_query>', '<user_query>\n\ntwo\n\n</user_query>', '<user_query>a</user_query> <user_query>b</user_query>', '<manually_attached_skills>open', `\u00a0${query}`, 'see <timestamp>Sunday, Nov 1, 2026, 9:05 AM (UTC+1)</timestamp>',
];
const clocks = [
  'Sunday, Nov 1, 2026, 9:05 AM (UTC+1)', ' Sunday, Nov 1, 2026, 12:00 AM (UTC-5) ', 'x, Nov 1, 2026, 12:59 PM (UTC+5:30)', 'Sunday, Nov 1, 2026, 1:00 PM (UTC-14:59)', 'Sunday, Nov 1, 2026, 1:00 PM (UTC+15)', 'Sunday, Nov 1, 2026, 1:00 PM (UTC+1:60)', 'Sunday, Nov 1, 2026, 0:00 AM (UTC+1)', 'Sunday, Nov 1, 2026, 13:00 AM (UTC+1)', 'Sunday, Nov 1, 2026, 9:60 AM (UTC+1)', 'Sunday, Nov 31, 2026, 9:05 AM (UTC+1)', 'Sunday, Feb 29, 2028, 9:05 AM (UTC+0)', 'Sunday, Feb 29, 2027, 9:05 AM (UTC+0)', 'Sunday, Nov 0, 2026, 9:05 AM (UTC+1)', 'Sunday, November 1, 2026, 9:05 AM (UTC+1)', 'Sunday, nov 1, 2026, 9:05 AM (UTC+1)', 'Sunday, Nov 1, 2026, 9:05 (UTC+1)', 'Sunday, Nov 1, 2026, 9:05 AM', 'Thursday, Jan 1, 1970, 12:00 AM (UTC+0)', 'Thursday, Jan 1, 1960, 9:05 AM (UTC+0)', 'x, Jan 1, 0050, 9:05 AM (UTC+0)', 'x, Dec 31, 9999, 11:59 PM (UTC-14)', '', '2026-11-01T09:05:00Z',
];

const contents: unknown[] = [' text ', '', 5, null, [], [{ type: 'text', text: ' a ' }, { type: 'text', text: ' ' }, { type: 'text' }, { type: 'tool_use', name: 'Read' }, { type: 'tool_use', name: 'Read', id: 'x', input: { a: 1 } }, { type: 'tool_use', name: 'Read', id: '', input: 'text' }, { type: 'tool_use', name: '' }, { type: 'tool_use' }, { type: 'tool_use', name: 'Read', input: null }, [1], null, { type: 'thinking', text: 'x' }]];
const folders = ['C:\\Users\\dev\\my project', '/home/dev/shop', '/mnt/c/shop', '', '///', '/a--b__c.d/', '\u00e9t\u00e9/x', 'a\ud83d\ude00b'];

const lists = ['', 'Available models\n\nauto - Auto (default)\r\ncomposer-2.5 - Composer 2.5 (current)\nx - Name (NO ZDR)\n\nTip: use --model <id> (or /model <id>) - to switch.\n', 'a - One\na - Two\nb - (default)\nc -  \nd  -\tTab\n e - indented\nf- no\ng - h - i\n', 'a - One (current) (default)\nb - Two(default)\nc - (current) x\n', 'a - One\rb - Two\n'];
const catalog: CursorModelCatalog = { models: ['auto', 'gpt-5.3-codex-high', 'cursor-grok-4.5-high', 'gemini-3.8-flash-low', 'composer-2.5', 'claude-fable-5-high', 'a_b', 'a-b', 'same-1', 'same-2'], displayNames: { auto: 'Auto', 'gpt-5.3-codex-high': 'Codex 5.3 High', 'cursor-grok-4.5-high': 'Cursor Grok 4.5 High', 'composer-2.5': 'Composer  2.5', 'same-1': 'Same', 'same-2': 'same' } };
const wanted = ['auto', ' auto ', 'AUTO', 'codex 5.3   high', 'Grok 4.5 High', 'grok-4.5-high', 'grok_4.5__high', 'high', 'Flash Low', 'composer 2.5', 'a b', 'same', '1', 'b', '', ' ', 'unknown  one', 'GEMINI-3.8-FLASH-LOW'];

const commandLines = ['agent --trust "do it" --model gpt-5', 'agent --trust "do it" --model gpt-5 --output-format stream-json', 'agent --model gpt-5 "prompt"', 'agent --model "a b"  ', "agent --model 'a b' --output-format stream-json", 'agent --model ""', 'agent --model "  "', '--model x', 'agent "try --model gpt-5"', 'agent --model x --output-format text', 'agent --model\tx', "agent --model 'it'\\''s'", ''];

export default {
  'cursor-version': { call: config.parseVersion, inputs: each(versions) },
  'cursor-stream': {
    call: (parts: string[]) => {
      const parser = new CursorStreamParser();
      return parts.map((one) => {
        const answer = parser.parseTelemetry(one);
        return answer && inReadingOrder({ usage: answer.usage ?? null, events: answer.events ?? [], activity: null } as unknown as SessionHistoryParseResult);
      });
    },
    now: '2026-01-01T00:00:00.000Z',
    inputs: each(streams),
  },
  'cursor-answer-events': { call: reduced, inputs: each(answers) },
  'cursor-answer': { call: extractCursorAnswer, inputs: each(answers) },
  'cursor-init-line': { call: cursorInitSessionId, inputs: each(initLines) },
  'cursor-setup-failure': { call: (output: string) => adapter.identifyUserSetupFailure(output), inputs: each(outputs) },
  'cursor-event-line': { call: (text: string) => { const event = statusFile?.parseEvent(text); return event ? inEventOrder(event) : null; }, inputs: each(eventLines) },
  'cursor-hook-session': { call: (context: string) => sessionId?.fromHook?.(context), inputs: each(hookContexts) },
  'cursor-output-session': { call: (data: string) => sessionId?.fromOutput?.(data), inputs: each(screens) },
  'cursor-first-output': { call: (data: string) => adapter.detectFirstOutput(data), inputs: each(['', 'x']) },
  'cursor-user-text': { call: (text: string) => [cursorDisplayedUserText(text), cursorUserTimestampMs(text)], inputs: each(stored) },
  'cursor-clock': { call: (raw: string) => parseCursorClock(raw), inputs: each(clocks) },
  'cursor-minute-mark': { call: (ts: number) => cursorMinuteMark(ts).tsPrecision ?? null, inputs: each([0, 1, -1]) },
  'cursor-blocks': { call: (content: unknown) => cursorAssistantBlocks(content, 'u'), inputs: each(contents) },
  'cursor-slug': { call: cursorProjectSlug, inputs: each(folders) },
  'cursor-models-list': { call: parseCursorModelsOutput, inputs: each(lists) },
  'cursor-resolve-model': { call: (input: string, known: boolean) => resolveCursorModelId(input, known ? catalog : { models: [], displayNames: {} }), inputs: wanted.flatMap((input): [string, boolean][] => [[input, true], [input, false]]) },
  'cursor-catalog': { call: (given: CursorModelCatalog) => given.models.map((id) => resolveCursorModelId(id, given)), inputs: each([catalog]) },
  'cursor-command-model': { call: (command: string) => adapter.configuredModelFromCommand(command), inputs: each(commandLines) },
  'cursor-injection': { call: (modelChanged: boolean, model: string | null, effortChanged: boolean, effort: string | null) => adapter.getInjectionSequence({ modelChanged, model, effortChanged, effort }), inputs: [[true, 'gpt-5', true, 'high'], [false, 'gpt-5', true, 'high'], [true, null, true, null], [true, '', false, null], [true, ' ', false, null]] as [boolean, string | null, boolean, string | null][] },
  'cursor-facts': {
    call: () => ({
      name: adapter.name, displayName: adapter.displayName, reportsCompaction: adapter.reportsCompaction, sessionType: adapter.sessionType, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery, kangenticMcp: adapter.kangenticMcp, transcriptHasTimestamps: adapter.transcriptHasTimestamps,
      accounts: adapter.accounts, permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), isFullRewrite: statusFile?.isFullRewrite, status: statusFile?.parseStatus('{}'), reportsTurnEnd, activity: activity.kind,
      verifies: (['paste', 'command-injection'] as const).map((type) => adapter.getSubmissionVerifier(type)), injectionVerifier: adapter.getCommandInjectionVerifier(), exitSequence: adapter.getExitSequence(), answerCapabilities: adapter.answerCapabilities, binaries: [config.binaryName, ...config.binaryAliases],
    }),
    inputs: [[]] as [][],
  },
};
