import { AntigravityAdapter, antigravityAnswerArgs, antigravityModelDisplayName, extractAntigravityStreamResponse, formatAntigravityUserMessage } from '../../../../../../../src/main/agent/adapters/antigravity/antigravity-adapter';
import * as answers from '../../../../../../../src/main/agent/adapters/antigravity/answer-stream';
import * as discovery from '../../../../../../../src/main/agent/adapters/antigravity/capability-discovery';
import { extractPrintResult } from '../../../../../../../src/main/agent/adapters/antigravity/print-runner';
import { antigravityNamesStartupScreen, antigravityStartupScreenWaitsOnUser, identifyAntigravityUserSetupFailure } from '../../../../../../../src/main/agent/adapters/antigravity/startup-failure';
import { AntigravityStatusParser } from '../../../../../../../src/main/agent/adapters/antigravity/status-parser';
import { cleanAntigravityTranscript } from '../../../../../../../src/main/agent/adapters/antigravity/transcript-cleanup';
import * as transcript from '../../../../../../../src/main/agent/adapters/antigravity/transcript-parser';
import { splitJsonlLines } from '../../../../../../../src/main/agent/shared/jsonl-history-page';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { TranscriptPageReadRequest } from '../../../../../../../src/main/agent/agent-adapter';
import type { AgentStartupScreen } from '../../../../../../../src/shared/types';
import folderTrust from '../../../../../../../tests/fixtures/antigravity-1.6.3-folder-trust.txt';
import signIn from '../../../../../../../tests/fixtures/antigravity-1.6.3-sign-in.txt';
import signedIn from '../../../../../../../tests/fixtures/antigravity-1.6.3-signed-in-start.txt';
import answerLines from '../../../../../../../tests/fixtures/antigravity-answer-title-plan-mode.jsonl';
import help1519 from '../../../../../../../tests/fixtures/antigravity-help-1.5.19.txt';
import help163 from '../../../../../../../tests/fixtures/antigravity-help-1.6.3.txt';
import background from '../../../../../../../tests/fixtures/antigravity-statusline-1.5.28-background-command.jsonl';
import subagent from '../../../../../../../tests/fixtures/antigravity-statusline-1.5.28-subagent.jsonl';
import status1519 from '../../../../../../../tests/fixtures/antigravity-statusline-1.5.19.json';
import statusPayload from '../../../../../../../tests/fixtures/antigravity-statusline-payload.json';
import { each, withOpenFiles } from './app';

const json = JSON.stringify;
const ID = '6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f';
const OTHER = '11111111-2222-4333-8444-555555555555';
const lines = (text: string) => text.split(/\r?\n/).filter((line) => line.trim().length > 0);

const model = { id: 'gemini-3-5-flash', display_name: 'Gemini 3.5 Flash' };
const window = (members: object) => json({ model, context_window: members });
const quota = (buckets: object) => json({ model, quota: buckets });
const statuses = [
  json(statusPayload), json(status1519), ...lines(background), ...lines(subagent), '', '{', 'null', '[]', '"x"', '{}', json({ model: { id: ' ' } }), json({ model: { id: 5 } }), json({ model: 'x' }),
  json({ model: { id: ' m ', display_name: '  ', effort: ' ' } }), json({ model: { id: 'm', effort: 'high' }, conversation_id: ID, cost: { total_usd: 0.25 } }), json({ model, conversation_id: '', cost: 'x', context_window: null }),
  window({ used_percentage: 250, context_window_size: 1000 }), window({ used_percentage: -5, context_window_size: 1000 }), window({ used_percentage: 12.345, context_window_size: 1001 }), window({ used_percentage: '40', context_window_size: 1000 }),
  window({ used_percentage: 50, context_window_size: 200, total_input_tokens: 7, total_output_tokens: 8, current_usage: { input_tokens: 1, output_tokens: 2, cache_creation_input_tokens: 4, cache_read_input_tokens: 8 } }), window({ used_percentage: 50, context_window_size: 200, current_usage: {} }), window({ used_percentage: 50, context_window_size: 200, current_usage: null }),
  quota({ '5h': { remaining_fraction: 0.25, reset_time: '2026-12-24T10:00:00.900Z' }, weekly: { remaining_fraction: 1.5 }, off: { remaining_fraction: 0.5, disabled: true }, none: { remaining_fraction: null }, text: 'x', '7': { remaining_fraction: -1, reset_time: 'soon' }, odd: { remaining_fraction: 0.1, reset_time: 5, disabled: 'yes' } }), quota({ off: { disabled: true } }), quota({}), json({ model, quota: [] }),
  '{"model":{"id":"m","display_name":"\\ud83d"}}',
];
const state = (members: object) => json({ agent_state: 'working', ...members });
const events: [string, string | null, number][] = [
  ...[background, subagent].flatMap((text) => lines(text).map((line, index, all): [string, string | null, number] => [line, all[index - 1] ?? null, 1000 + index])),
  ['{', null, 1], ['[]', null, 1], ['{}', '{', 2], ['{}', null, 3], [state({ cycle_mode: 'plan' }), null, 4], [state({ cycle_mode: 'plan' }), state({ cycle_mode: 'plan' }), 5], [state({ cycle_mode: 'accept-edits' }), state({ cycle_mode: 'plan' }), 6], [state({}), state({ cycle_mode: 'plan' }), 7], [state({ cycle_mode: 5 }), state({ cycle_mode: 'plan' }), 8],
  [state({ tool_confirmation_pending: true }), null, 9], [state({ tool_confirmation_pending: true }), state({ tool_confirmation_pending: true }), 10], [state({ tool_confirmation_pending: 'true' }), null, 11], [state({ tool_confirmation_pending: true }).slice(0, -2), state({ tool_confirmation_pending: true }), 11], [state({ tool_confirmation_pending: true }), state({ tool_confirmation_pending: true }).slice(0, -2), 11],
  ...[{ task_count: 0, subagents: [] }, { task_count: 1 }, { subagents: [{ status: 'running' }] }, { subagents: [{ status: 'done' }, null, 'running'] }, { subagents: 'x' }, {}].flatMap((now) => [null, { agent_state: 'idle' }, { agent_state: 'working' }, { agent_state: 'working', task_count: 2 }, { agent_state: 'idle', task_count: 2 }]
    .map((before): [string, string | null, number] => [json({ agent_state: 'idle', ...now }), before && json(before), 12])),
];

const step = (step_index: number, type: string, members: object = {}) => json({ step_index, type, created_at: '2026-12-24T10:00:00Z', ...members });
const conversation = [
  step(0, 'USER_INPUT', { content: '<USER_REQUEST>\nFix it \u{1F680}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nx\n</ADDITIONAL_METADATA>' }),
  step(2, 'PLANNER_RESPONSE', { thinking: ' think ', content: ' text\n', tool_calls: [{ name: 'run_command', args: { CommandLine: '"echo \\"hi\\""', Cwd: 'C:\\x', Count: '5', Raw: 5, Deep: '{"b":1,"2":0}', '7': 'true' } }, { args: {} }, null, { name: 'view_file' }, { name: 'list', args: 'x' }] }),
  step(3, 'ERROR_MESSAGE', { content: ' it failed\n' }), step(1, 'CONVERSATION_HISTORY', { content: 'x' }), step(4, 'PLANNER_RESPONSE', { content: '  ', thinking: '' }), step(5, 'ERROR_MESSAGE', { content: 'nothing ran' }),
  step(6, 'PLANNER_RESPONSE', { tool_calls: [{ name: 'list' }] }), step(6, 'PLANNER_RESPONSE', { content: 'written again', created_at: 'never' }), step(7, 'CHECKPOINT', { content: ' summary ' }), step(8, 'CHECKPOINT'), step(9, 'USER_INPUT', { content: 'no tag', created_at: undefined }),
  step(10.5, 'USER_INPUT', { content: '<USER_REQUEST></USER_REQUEST>' }), json({ type: 'USER_INPUT', content: 'no index' }), 'not json', '[1]', '  ' + step(-1, 'USER_INPUT', { content: 'first' }), '{"step_index":11,"type":"USER_INPUT","content":"half \\ud83d"}',
];
const transcripts: [string, string | null][] = [conversation.join('\n') + '\n', conversation.join('\r\n'), '', '\n\n', conversation[0]].flatMap((text): [string, string | null][] => [[text, ID], [text, null]]);

const FILE = '/s/transcript.jsonl';
const fileOf = (text: string | null): Record<string, string> => (text === null ? {} : { [FILE]: text });
const whole = conversation.join('\n') + '\n';
/** Where each line starts, in bytes. */
const starts = conversation.reduce((found, line) => [...found, found[found.length - 1] + Buffer.byteLength(line) + 1], [0]);
const pages: TranscriptPageReadRequest[] = [
  { direction: 'after', cursor: 'j:0:0', maxBytes: 600 }, { direction: 'after', cursor: `j:${starts[4]}`, maxBytes: 600 }, { direction: 'before', cursor: `j:${starts[7]}`, maxBytes: 600 },
  { direction: 'around', position: starts[6], maxBytes: 600 }, { direction: 'before', cursor: `j:${starts[2]}`, maxBytes: 16 * 1024 },
];

const help = (line: string) => `Usage:\n${line}\n  --other  text\n`;
const helps = [help1519, help163, '', help('  --effort'), help('  --effort  Reasoning effort (low|medium|high|max)'), help('  --effort  One of (LOW|high)'), help('\t--effort string  (a)'), help('  --effort-level (a|b)'), help('x --effort (a|b)'), help('  --mode  Mode (plan, accept-edits,auto)'), help('  --mode (plan)'), help('  --settings\r'), help('  --settings-file x'), help('  login  Sign in'), help('  login'), help('  --effort (a|b)').replaceAll('\n', '\r\n')];
const modelLists = ['', 'gemini-3-5-flash\tGemini 3.5 Flash\r\nclaude-x\tClaude X\ngemini-3-5-flash\tagain\n', 'no tab\nid\t\nid\t \n\ttext\na b\tc', 'x\t  Name \u00e9 \nx2\ty\tz'];

const result = (members: object) => json({ event: 'result', ...members });
const streamLines = [
  ...lines(answerLines), '', 'x', '{', 'null', ' {"event":"result"}', result({}), result({ response: 'a' }), result({ result: { response: 'b', usage: { input_tokens: 1, output_tokens: 2 }, conversation_id: ID } }), result({ response: 5, result: { response: 'c' } }), result({ response: '', result: { response: 'd' } }), result({ result: 'x', usage: { input_tokens: 3, output_tokens: 4, cache_read_tokens: -1 } }), result({ result: { usage: null }, usage: { input_tokens: 3, output_tokens: 4, cache_read_tokens: 2 } }),
  result({ usage: { input_tokens: 3 } }), result({ usage: { input_tokens: -3, output_tokens: 1 } }), json({ event: 'other', response: 'no', usage: { input_tokens: 1, output_tokens: 1 }, note: 'result' }), json({ conversation_id: OTHER, result: { conversation_id: ID } }), json({ conversation_id: '', step_update: { conversation_id: OTHER } }), json({ conversation_id: 5 }),
  ...[{ step_type: 'agent_response', text_delta: 'hi' }, { step_type: 'agent_response', text_delta: '' }, { step_type: 'agent_response' }, { step_type: 'tool', state: 'ACTIVE', tool_name: 'list' }, { step_type: 'tool', state: 'DONE', tool_name: 'list' }, { step_type: 'tool', state: 'ACTIVE' }, null, 'x'].map((step_update) => json({ event: 'step_update', step_update })), json({ event: 'x', step_update: { step_type: 'agent_response', text_delta: 'hi' } }),
];
const streams = [answerLines, '', streamLines.join('\n'), [result({ response: 'one', usage: { input_tokens: 1, output_tokens: 1 } }), result({ response: 'two' })].join('\r\n'), [result({ response: 'one' }), result({ usage: { input_tokens: 1, output_tokens: 1 } })].join('\n')];

const printed = (members: object) => json({ response: 'hi', conversation_id: ID, ...members }, null, 2);
const prints = ['', 'no json', printed({}), `\x1b[2J${printed({ usage: { input_tokens: 5, output_tokens: 6, cache_read_tokens: 7 } })}\r\n\x1b[0m`, `{"response":"first"}\n{"response":"second"}`, `{"response":"first"} {"other":1}`, 'x {"response":"a {b} c"} y', '{"response":5}', '}{', `{"a":{"response":"inner"}}`, '{"response":"open', printed({ conversation_id: 5, usage: 'x' }), '{"response":"caf\u00e9 \\ud83d"}'];

const screens = [folderTrust, signIn, signedIn, '', 'No authentication methods available.\nADC authentication failed.\nPress ctrl+c or ctrl+d twice to exit.', 'Error: authentication required. Run \'agy login\' to log in.', "Error: authentication required. Run '/opt/my apps/agy login' to log in, then retry.\r\n", 'x Error: authentication required. Run \'agy login\' to log in.', 'Print mode: not logged in and no controlling terminal; cannot complete interactive login', 'Select login method:'];

const terminals = [
  signedIn, '', 'Welcome to the Antigravity CLI\n> first\nanswer one\n\n\n\n> second question\nanswer two\n? for shortcuts', 'text only\n\u28fe  Generating...\nWorking...\nleft', '> \nno prompt text', '  > indented\n\u2500\u2500\u2500\u2500\u2500\u2500\u2500\u2500\u2500\u2500\u2500\u2500\nkept\nResume with -c\n  agy --conversation=x',
  '\u2580\u2584\u2580\nAntigravity CLI 1.1.13\ndev@example.com\nGemini \u00b7 fast \u00b7 high\n\u2514 Tip: x\n\u2191/\u2193 Navigate\nHow\'s the CLI experience so far\n[1] Good  [2] Fine\npress ctrl+c again to exit\nkept?  for shortcuts and more\nesc to cancel tail\n',
];

const hookContexts = [json({ conversationId: ID }), json({ conversationId: 'anything' }), json({ conversationId: '' }), json({ conversationId: 5 }), '{}', 'null', '5', `{"conversationId": "${ID}", "cut`, `{"conversationId" : "${ID.toUpperCase()}", "cut`, `{"rootConversationId":"${OTHER}","conversationId":"${ID}`, `{"conversationId":"${ID}","x":"\\ud83d"}`, ''];
const outputs = ['', `Resume with -c\n  agy --conversation=${ID}`, `agy\n--conversation=${ID}`, `{"conversation_id" : "${OTHER}"} agy --conversation=${ID}`, `{"conversation_id":"${OTHER}"}`, 'agy --conversation=short'];
const idles = ['\x1b[2m\x1b[38;5;244m? for shortcuts\x1b[0m', '\x1b[2mesc to cancel\x1b[0m', '?\x1b[1C for shortcuts', '\x1b]0;title\x07?\n for shortcuts', '\x1b]0;? for shortcuts\x07', '? for\x1b[Kshortcuts', ''];
const commands = ['', 'agy --model gemini-3-5-flash-high', 'agy --model "my model" -i x', "agy --model 'gpt-oss-120b-medium' -p x", 'agy -i "use --model gpt-4"', 'agy -p x --model y', 'agy --model=x', 'agy --model "open', 'agy --model\uFEFFx', 'agy --model ""', 'agy -init --model claude-opus-4-6'];
const slugs = ['', '-', 'gemini-3-5-flash-high', 'gemini-3.1-pro-low', 'claude-opus-4-6', 'gpt-oss-120b-medium', 'gpt-5-4-1-high', 'oss-gpt', 'high', 'low-high', '4-1', 'x--y', 'v2-1', '3x-4B', '7bb', '\u00e9clair-\u{1F680}x', '1.-2', '1..2-3', '12-low-5'];

const idleDetector = (data: string) => {
  const { activity } = new AntigravityAdapter().runtime;
  if (activity.kind !== 'hooks_and_pty' || !activity.detectIdle) throw new Error('no idle detector');
  return activity.detectIdle(data);
};

export default {
  'agy-status': { call: AntigravityStatusParser.parseStatus, inputs: each(statuses) },
  'agy-status-events': { call: AntigravityStatusParser.parseStatusEvents, inputs: events },
  'agy-transcript': { call: (text: string, id: string | null) => transcript.parseAntigravityLines(splitJsonlLines(text, 0, null), id ?? undefined), inputs: transcripts },
  'agy-transcript-file': {
    files: fileOf,
    call: (_text: string | null, id: string | null, cap: number) => withOpenFiles(async () => {
      setParseWindowBytesForTests(cap);
      try {
        return await transcript.parseAntigravityTranscriptFile(FILE, id ?? undefined);
      } finally {
        setParseWindowBytesForTests();
      }
    }),
    inputs: [whole, conversation.join('\r\n'), ''].flatMap((text) => [ID, null].flatMap((id) => [600, 16 * 1024 * 1024].map((cap): [string | null, string | null, number] => [text, id, cap]))),
  },
  'agy-transcript-page': {
    files: fileOf,
    now: '2026-12-24T12:00:00.000Z',
    call: (_text: string | null, request: TranscriptPageReadRequest) => withOpenFiles(() => transcript.readAntigravityTranscriptPage(ID, FILE, request)),
    inputs: pages.map((request): [string | null, TranscriptPageReadRequest] => [whole, request]),
  },
  'agy-user-turn': { call: transcript.extractAntigravityUserTurn, inputs: each(conversation) },
  'agy-help': { call: (text: string) => ({ efforts: discovery.parseEffortLevels(text), features: discovery.parseHelpFeatures(text) }), inputs: each(helps) },
  'agy-models': { call: (text: string) => { const { models, displayNames } = discovery.parseModelsOutput(text); return [models, displayNames]; }, inputs: each(modelLists) },
  'agy-answer-line': { call: (line: string) => ({ events: answers.antigravityAnswerEvents(line), conversation: answers.antigravityStreamConversationId(line), isResult: answers.isAntigravityResultLine(line) }), inputs: each(streamLines) },
  'agy-answer-stream': { call: (stdout: string) => ({ usage: answers.antigravityStreamUsage(stdout), response: extractAntigravityStreamResponse(stdout) }), inputs: each(streams) },
  'agy-answer-args': { call: (name: string | null, effort: string | null) => antigravityAnswerArgs(name, effort), inputs: [[null, null], ['', ''], ['m', null], ['m x', 'low']] as [string | null, string | null][] },
  'agy-user-message': { call: formatAntigravityUserMessage, inputs: each(['', 'say "hi"\r\n\u00e9\u{1F680}\u2028\x07']) },
  'agy-print-result': { call: extractPrintResult, inputs: each(prints) },
  'agy-startup': { call: (text: string) => ({ screen: antigravityNamesStartupScreen(text), failure: identifyAntigravityUserSetupFailure(text) }), inputs: each(screens) },
  'agy-startup-waits': { call: antigravityStartupScreenWaitsOnUser, inputs: each<AgentStartupScreen>(['sign_in', 'trust_prompt']) },
  'agy-cleanup': { call: cleanAntigravityTranscript, inputs: each(terminals) },
  'agy-hook-conversation': { call: (context: string) => new AntigravityAdapter().runtime.sessionId?.fromHook?.(context), inputs: each(hookContexts) },
  'agy-output-conversation': { call: (output: string) => new AntigravityAdapter().runtime.sessionId?.fromOutput?.(output), inputs: each(outputs) },
  'agy-idle': { call: idleDetector, inputs: each(idles) },
  'agy-model-from-command': { call: (command: string) => new AntigravityAdapter().configuredModelFromCommand(command), inputs: each(commands) },
  'agy-model-name': { call: antigravityModelDisplayName, inputs: each(slugs) },
  'agy-injection': {
    call: (spec: Parameters<AntigravityAdapter['getInjectionSequence']>[0]) => new AntigravityAdapter().getInjectionSequence(spec),
    inputs: each([{ model: 'm', modelChanged: true, effort: 'low', effortChanged: true }, { model: 'm', modelChanged: false, effort: 'low', effortChanged: false }, { model: null, modelChanged: true, effort: '', effortChanged: true }]),
  },
  'agy-facts': {
    call: () => {
      const adapter = new AntigravityAdapter();
      const { runtime } = adapter;
      return {
        name: adapter.name, displayName: adapter.displayName, sessionType: adapter.sessionType, processNames: adapter.processNames, supportsCallerSessionId: adapter.supportsCallerSessionId, resumePromptDelivery: adapter.resumePromptDelivery, capturesInteractiveSessionId: adapter.capturesInteractiveSessionId,
        kangenticMcp: adapter.kangenticMcp, kangenticMcpMissesFirstTurn: adapter.kangenticMcpMissesFirstTurn, supportsWslCli: adapter.supportsWslCli, remoteCliName: adapter.remoteCliName, remoteFiles: adapter.remoteFiles(), remoteSessionFiles: adapter.remoteSessionFiles(),
        permissions: adapter.permissions, defaultPermission: adapter.defaultPermission, reportsRateLimits: adapter.reportsRateLimits, fileChangeTools: adapter.fileChangeTools, answerCapabilities: adapter.answerCapabilities, exitSequence: adapter.getExitSequence(), telemetry: adapter.liveTelemetryUnsupported,
        slash: [adapter.canVerifySlashSubmission(), adapter.canEscalateOnVerificationFailure()], firstOutput: ['', 'x'].map((data) => adapter.detectFirstOutput(data)), template: adapter.interpolateTemplate('{{name}} - {{unknown}}', { name: 'test' }),
        reportsTurnEnd: runtime.reportsTurnEnd, idlePromptEndsOpenTurn: runtime.idlePromptEndsOpenTurn, activity: runtime.activity.kind, isFullRewrite: runtime.statusFile?.isFullRewrite, conversationStartsAtFirstPrompt: runtime.sessionId?.conversationStartsAtFirstPrompt,
      };
    },
    inputs: [[]] as [][],
  },
};
