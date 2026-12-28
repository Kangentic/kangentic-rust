import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import rows245 from '../../../../../../../tests/fixtures/opencode-2.4.5-session-rows.json';
import rows225 from '../../../../../../../tests/fixtures/opencode-v2-session-message-rows.json';

import { extractOpenCodeAnswer, openCodeAnswerEvents, openCodeSessionId } from '../../../../../../../src/main/agent/adapters/opencode/answer-stream';
import { OpenCodeCommandBuilder, activityPluginUrl, openCodeModelFromCommand, openCodeV2ModelSelection } from '../../../../../../../src/main/agent/adapters/opencode/command-builder';
import type { OpenCodeCommandOptions } from '../../../../../../../src/main/agent/adapters/opencode/command-builder';
import { mintOpenCodeSessionId } from '../../../../../../../src/main/agent/adapters/opencode/session-id';
import { describeOpenCodeStartupFailure, identifyOpenCodeUserSetupFailure } from '../../../../../../../src/main/agent/adapters/opencode/startup-failure';
import { parseOpenCodeStatus } from '../../../../../../../src/main/agent/adapters/opencode/status-parser';
import { cleanOpenCodeTranscript } from '../../../../../../../src/main/agent/adapters/opencode/transcript-cleanup';
import { mapOpenCodeRemoteEntries, mapOpenCodeRows } from '../../../../../../../src/main/agent/adapters/opencode/transcript-parser';
import type { OpenCodeMessageRow, OpenCodePartRow } from '../../../../../../../src/main/agent/adapters/opencode/transcript-parser';
import type { OpenCodeRemoteMessageEntry } from '../../../../../../../src/main/agent/adapters/opencode/remote-client';
import { groupOpenCodeV2Parts, openCodeV2CreatedMs, openCodeV2RowEntries } from '../../../../../../../src/main/agent/adapters/opencode/v2-messages';
import type { OpenCodeV2MessageRow, OpenCodeV2PartRow } from '../../../../../../../src/main/agent/adapters/opencode/v2-messages';
import {
  isOpenCodeV2, openCodeHasArchivedRun, openCodeHasServerFlag, openCodeMajorVersion, openCodeSpawnWiresV2, openCodeSupportsAutoApprove, openCodeTakesNewSessionId,
} from '../../../../../../../src/main/agent/adapters/opencode/version';
import { resolvePluginScript } from '../../../../../../../src/main/agent/shared/bridge-utils';
import { placeFromStored, targetOfPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import type { StoredCliTarget, TranscriptEntry } from '../../../../../../../src/shared/types';

const ones = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);
const lines = (...records: unknown[]) => records.map((record) => (typeof record === 'string' ? record : JSON.stringify(record))).join('\n');

// A tool call without an input has none here and `null` in the port. The app shows the two alike.
const withInputs = (entries: TranscriptEntry[]) => entries.map((entry) => (entry.kind === 'assistant'
  ? { ...entry, blocks: entry.blocks.map((block) => (block.type === 'tool_use' ? { ...block, input: block.input ?? null } : block)) }
  : entry));

const status = (fields: Record<string, unknown>) => JSON.stringify({ kangenticOpenCodeStatus: 1, model: { id: 'p/m' }, ...fields });
const full = { model: { id: ' anthropic/claude-sonnet-4-5 ', name: ' Claude Sonnet 4.5 ' }, context: { input: 600, output: 50, reasoning: 0, cacheRead: 9600, cacheWrite: 200 }, totals: { input: 9600, output: 350, reasoning: 900, cacheRead: 18000, cacheWrite: 200 }, contextLimit: 200000, costUsd: 0.035 };

const SESSION = 'ses_f19901e1fffekSE4Do8fuQuTEb';
const text = (value: unknown) => ({ type: 'text', sessionID: SESSION, part: { type: 'text', text: value } });
const tool = (name: unknown) => ({ type: 'tool_use', sessionID: SESSION, part: { type: 'tool', tool: name, state: { status: 'completed' } } });
const error = (value: unknown) => ({ type: 'error', sessionID: SESSION, error: value });
const start = { type: 'step_start', sessionID: SESSION, part: { type: 'step-start' } };
const answerLines = [start, text('I\'ll run it.'), text(''), text(5), { type: 'text' }, { type: 'text', part: null }, { type: 'text', part: 'x' }, tool('kangentic_search'), tool(''), tool(7), error('x'), {}, { type: 5 }, { sessionID: 7 }].map((record) => JSON.stringify(record))
  .concat('{"session\\u0049D":"ses_x"}', '', 'not json', '{bad', '[]', ' {"type":"text","part":{"text":"indented"}}', '{"sessionID":"\\ud83d"}', 'sessionID');
const answers = [
  lines(start, text('I\'ll run the search now.'), tool('kangentic_search'), start, text('Found 12.\n\nSELECTED: none')), lines(text('one'), text(''), text('two \uFEFF')), '', 'not json\n{bad', lines(tool('x')),
  lines(text('part'), error({ name: 'APIError', data: { message: ' Rate limited ' } })), lines(error('first'), error({})), lines(error({ message: ' ' })), lines(error({ message: ' ', data: { message: 'from data' } })), lines(error(' ')), lines(error(null)),
  lines({ type: 'error' }), lines(error(['x'])), lines(error('gone'), text('recovered')), lines(error('stays'), tool('x')), lines(error('stays'), text(5)), lines(text('a'), text('b')).replaceAll('\n', '\r\n'), lines(text('é🚀')), lines(text('a')).concat('\r', lines(text('b'))),
];

const help = ['opencode completion          generate shell completion script', 'opencode [project]           start opencode tui   [default]', 'Options:', '      --model        model to use in the format of provider/model     [string]', '      --agent        agent to use                                     [string]'];
const ring = (typed: string, ...printed: string[]) => `PS C:\\Users\\dev\\project> ${typed}\r\n${printed.join('\r\n')}\r\nPS C:\\Users\\dev\\project> `;
const expired = 'Authentication is missing or has expired (the endpoint is likely behind an SSO or identity-aware proxy).';
const endings = [
  '', ring('opencode --standalone', ...help), ring('opencode --stand\r\nalone', ...help), ring('opencode --stand\x1b[90malone\x1b[0m', ...help), ring('opencode --agent build', ...help), ring('opencode --standalone', help[1]), ring('opencode --standalone', help[4]),
  ring('opencode --standalone', 'Error: Unexpected error'), ring('opencode --standalone', ...help, ...Array.from({ length: 118 }, (_, index) => `line ${index}`)), ring('opencode --standalone', ...help, ...Array.from({ length: 113 }, (_, index) => `line ${index}`)),
  ring('opencode --standalone', ...help, 'x'.repeat(20_000)), ring('opencode --standalone', 'opencode [project] start opencode tuition', help[4]),
  ring('opencode', expired), ring('opencode', `\x1b[31m  ${expired}  \x1b[0m`), ring('opencode', `Error: ${expired}`), ring('opencode', expired.slice(0, -1)), ring('opencode', expired, ...Array.from({ length: 12 }, (_, index) => `line ${index}`)),
];

const SCREEN = [
  '    ▄     ▀▀▀▀ ▀▀▀▀ ▀▀▀▄┃┃  Tell me about 3 birds. Be brief - one sentence each.┃┃  Build · Big Pickle OpenCode Zen╹▀▀▀▀▀▀▀▀▀tab agentsctrl+p commands● Tip Set any keybind to none~\\projects\\app:mainAsk anything... "What is this?"',
  '┃  ■⬝⬝⬝⬝⬝⬝⬝esc interrupttab agents⬝⬝⬝⬝Thinking: The user is asking about birds.  ▣ Build · Big PickleBald eagles are large raptors native to North America.15.4K (8%)■■■■ · 3.0s   ┃',
  '┃  Tell me about 3 birds. Be brief - one sentence each.   ┃  ▣  Build · Big Pickle · 3.0s   ┃  Context   ┃  15,402 tokens  ┃  8% used  ┃  $0.00 spent  ⬖ Getting started    ✕  ┃',
  'OpenCode includes free models  so you can start immediately.  Connect from 75+ providers to  use other models, including  Claude, GPT, Gemini etc  Connect provider   /connect',
  '  • OpenCode 1.14.25', '███LSP^C', 'Penguins are flightless birds. é 日本語 🚀',
].join('\n');
const terminals = [
  '', '   \n\t\n', SCREEN, SCREEN.replaceAll('\n', '\r\n'), '│ light │ cells ├──────┤ stay', '┃┃┃\n╹▀▀▀▀▀▀\n■⬝⬝⬝⬝⬝⬝⬝\nesc interrupt\n• OpenCode 1.14.25', 'session id: ses_2349b5c91ffeKd6qajuUTR4clq\nsid=ses_2349b5c91ffeKd6qajuUTR4clq\nopencode --session \'ses_2349b5c91ffe\'\nopencode -s "ses_x"\nI ran opencode --session ses_x',
  '/help\n/help   show help\n/help is a command\n  /Models\n/model  pick', '? for shortcuts\n/~\\projects\\app\\\n~/projects/app:main\nC:\\projects\\app:main', 'a line of twenty one!\nother\na line of twenty one!\nother\na line of 20 letters\na line of 20 letters\n🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀\n🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀\n🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀!\n🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀!',
  'ok\nyes\né\n🚀\n🚀.\n==\n===\n•·●\n_=-•', '12.5K (10%) tokens\n1,234,567 tokens\n123 tokens\n12 tokens used\n5% used of it\n$1.25 spent here\nCost · 12.5s and · 3sx', 'two  spaces\u00a0\u00a0here\uFEFF', 'one\n\n\n\ntwo',
];

const conversations = [...new Set(rows225.map((row) => row.session_id))].map((session) => [rows225.filter((row) => row.session_id === session).map(({ id, type, time_created, data }) => ({ id, type, time_created, data })), []]) as [OpenCodeV2MessageRow[], OpenCodeV2PartRow[]][];
const parted = Object.values(rows245.sessions).map((session) => [
  rows245.session_message.filter((row) => row.session_id === session).map(({ id, type, time_created, data }) => ({ id, type, time_created, data })),
  rows245.session_part.filter((row) => row.session_id === session).map(({ message_id, ordinal, type, data }) => ({ message_id, ordinal, type, data })),
]) as [OpenCodeV2MessageRow[], OpenCodeV2PartRow[]][];
const row = (id: string, type: string, data: unknown): OpenCodeV2MessageRow => ({ id, type, time_created: 1000, data: typeof data === 'string' ? data : JSON.stringify(data) });
const part = (ordinal: number, type: string, data: unknown, message_id = 'a'): OpenCodeV2PartRow => ({ message_id, ordinal, type, data: typeof data === 'string' ? data : JSON.stringify(data) });
const block = (state: unknown, fields = {}) => ({ type: 'tool', id: 'call', name: 'shell', state, ...fields });
const oddBlocks = [
  { type: 'text', text: ' \uFEFF ' }, { type: 'text', text: ' kept ' }, { type: 'text' }, { type: 'reasoning', text: 'Weigh.' }, { type: 'reasoning', text: '' }, { type: 'image' }, 'x', null, [],
  block({ status: 'completed', input: { b: 1, 2: 'x', 1: 'y' }, content: [{ type: 'text', text: 'first' }, { type: 'text', text: 'second' }, { type: 'image' }, 5] }), block({ status: 'error', input: null, error: { message: 'boom' }, output: 'not this' }),
  block({ status: 5, output: { deep: [1, 2.5, 1e21, 'é'], 10: null, 9: {} } }), block({ content: [], output: null }), block({ content: 'text', output: 0 }), block({ content: [{ type: 'text', text: '' }], output: 'x' }), block('x', { id: 5, name: 7 }), { type: 'tool' }, block({ error: { message: 5 }, output: [] }), block({ output: false }),
  block({ content: [{ type: 'text', text: 'c' }], error: { message: 'e' } }),
];
const odd: OpenCodeV2MessageRow[] = [
  row('u1', 'user', { text: ' hello ' }), row('u2', 'user', { text: '' }), row('u3', 'user', {}), row('u4', 'user', 'not json {'), row('u5', 'user', '[]'), row('u6', 'user', 'null'), row('s', 'synthetic', { text: 'reminder' }),
  row('a', 'assistant', { model: { id: 'm' }, content: oddBlocks, tokens: { input: 100, output: 20, reasoning: 5, cache: { read: 1000, write: 10 } } }), row('b', 'assistant', { model: { id: '' }, content: 'x', tokens: 'x' }), row('c', 'assistant', { model: 'm', content: [{ type: 'text', text: 'x' }], tokens: { input: -1, output: '7', cache: [] } }),
];
const messageRow = (id: string, data: unknown): OpenCodeMessageRow => ({ id, time_created: 2000, data: typeof data === 'string' ? data : JSON.stringify(data) });
const partRow = (message_id: string, data: unknown): OpenCodePartRow => ({ message_id, data: typeof data === 'string' ? data : JSON.stringify(data) });
const remote = [
  { info: { id: 'u', role: 'user', time: { created: 5 } }, parts: [{ type: 'text', text: 'one ' }, { type: 'text', text: 'two' }, { type: 'text' }, { type: 'file' }] }, { info: { id: 'a', role: 'assistant', time: {}, modelID: 'm', tokens: { input: 1 } }, parts: [{ type: 'step-start' }, { type: 'text', text: 'All green.' }, { type: 'tool', callID: 'c', tool: 'bash', state: { input: { command: 'ls' }, output: 'files', status: 'error' } }] },
  { info: null, parts: [] }, { info: { id: 5, role: 'user' }, parts: [] }, { info: { id: 's', role: 'system' }, parts: [{ type: 'text', text: 'no' }] }, { info: { id: 'n', role: 'assistant' }, parts: [] }, { info: { id: 't', role: 'user', time: { created: '5' } }, parts: [{ type: 'text', text: 'now' }] },
] as unknown as OpenCodeRemoteMessageEntry[];

const versions = [null, '', ' ', 'dev build', '2beta', '1beta', '0.9.0', '1', 'v1', '1.16.20', '1.17', '1.17.11', '1.17.12', '1.18.0', '1.19.5', '2', 'V2', 'v2.', '2.0.0', '2.1.9', '2.2', '2.2.4', 'v2.2.5', '2.2.6', '2.2.5-beta.1', '2.3', '2.4.0', '3', '3.0.0', 'opencode v2.2.5', ' OpenCode\uFEFF 1.18.31\n', 'opencode2.2.5', 'update available\nopencode v9', '1.17.x', '2..5'];

type Options = Omit<Partial<OpenCodeCommandOptions>, 'cliTarget'> & { stored?: StoredCliTarget };
const launch = ({ stored, ...options }: Options) => {
  const builder = new OpenCodeCommandBuilder();
  const script = resolvePluginScript('opencode', 'kangentic-activity');
  const whole = { taskId: 'task-1', permissionMode: 'default', ...options, cliTarget: stored && targetOfPlace(placeFromStored(stored)) } as OpenCodeCommandOptions;
  const answered = <Value>(run: () => Value) => { try { return run(); } catch (thrown) { return { error: (thrown as Error).message }; } };
  // With an events file the command also installs the plugin, and then the disk holds this checkout's path.
  const command = answered(() => builder.buildOpenCodeCommand({ ...whole, eventsOutputPath: undefined }));
  fs.mkdirSync(path.dirname(script), { recursive: true });
  fs.writeFileSync(script, '');
  try {
    const env = answered(() => builder.buildOpenCodeEnv(whole));
    return { command, env: JSON.parse(JSON.stringify(env).replaceAll(pathToFileURL(script).href, 'PLUGIN')), model: typeof command === 'string' ? openCodeModelFromCommand(command) : null };
  } finally { fs.rmSync(script); }
};
const PROMPT = 'Fix the "broken" test\r\nit\'s 100% $HOME `x` é🚀\\';
const SHELLS = [undefined, '', 'bash', '/usr/bin/zsh', 'fish', 'nu', 'powershell', 'pwsh.exe', 'cmd', 'C:\\Windows\\System32\\cmd.exe', 'wsl.exe -d Ubuntu'];
const mcp = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/project/session', mcpServerToken: 'token-7d20' };
const MODES = ['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions', 'someRetiredMode'] as OpenCodeCommandOptions['permissionMode'][];
const basic = { url: 'http://10.0.0.5:4096', auth: { kind: 'basic', username: 'open code', password: 'hunter 2' }, workingDirectory: '/srv/my project' };
const targets = [basic, { ...basic, auth: { kind: 'none' }, workingDirectory: null }, { ...basic, auth: { kind: 'basic', username: 'u', password: '' }, workingDirectory: '' }, { ...basic, auth: { kind: 'bearer-env', envVarName: 'TOKEN' } }] as unknown as OpenCodeCommandOptions['executionTarget'][];
const basicTarget = targets[0];
const elsewhere: StoredCliTarget[] = [
  { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', linuxCliPath: '/home/dev/my bin/opencode' },
  { kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'bash', localHome: '/mirror', roots: [], linuxCliPath: 'opencode' },
];
const launches = (opencodePath: string): [Options][] => {
  const base = { opencodePath, cwd: '/projects/my-app', eventsOutputPath: '/sessions/s1/events.jsonl' };
  const cases: Options[] = ['1.17.11', '1.18.31', 'v2.1.0', 'v2.2.5', null].flatMap((cliVersion) => {
    const on = (options: Options): Options => ({ ...base, shell: 'bash', cliVersion, ...options });
    return [
      ...MODES.map((permissionMode) => on({ permissionMode, prompt: 'go', model: ' anthropic/claude-sonnet ', effort: 'high' })), on({ sessionId: 'ses_new', prompt: 'go', permissionMode: 'plan' }), on({ sessionId: 'ses_old', resume: true, prompt: 'dropped', model: 'p/m', permissionMode: 'bypassPermissions', ...mcp }),
      on({ sessionId: '', resume: true, prompt: '', model: '  ' }), on({ resume: true, prompt: 'go', model: 'p/m', permissionMode: 'plan' }),
      ...elsewhere.flatMap((stored) => [undefined, basicTarget].map((executionTarget) => on({ stored, executionTarget, sessionId: 'ses_x', prompt: 'go', eventsOutputPath: undefined }))), on({ ...mcp }), on({ ...mcp, mcpServerEnabled: undefined }), on({ ...mcp, mcpServerUrl: '' }), on({ ...mcp, mcpServerToken: undefined }), on({ eventsOutputPath: undefined }), on({ eventsOutputPath: '', ...mcp }),
      ...targets.flatMap((executionTarget) => [on({ executionTarget, permissionMode: 'bypassPermissions', prompt: 'go', model: 'p/m', ...mcp }), on({ executionTarget, permissionMode: 'plan', prompt: 'go', sessionId: 'ses_x' }), on({ executionTarget, sessionId: 'ses_x', resume: true, prompt: 'dropped' })]),
    ];
  });
  return ones([...SHELLS.flatMap((shell) => ['1.18.31', 'v2.2.5'].map((cliVersion) => ({ ...base, shell, cliVersion, prompt: PROMPT, model: 'my model', sessionId: 'ses x', permissionMode: 'plan' }) as Options)), ...cases]);
};

const scripts = ['/app/plugins/opencode/kangentic-activity.mjs', 'C:\\Program Files\\App\\a#b?c%20.mjs', '\\\\FileServer\\apps\\x.mjs', '/opt/é🚀 [x]{y}^`|~"<>\'()&=+$,;:@!*\\z.mjs', 'C:/mixed\\é.mjs'];

export default {
  'opencode-versions': {
    call: (version: string | null) => [openCodeMajorVersion(version), isOpenCodeV2(version), openCodeSpawnWiresV2(version), openCodeSupportsAutoApprove(version), openCodeTakesNewSessionId(version), openCodeHasServerFlag(version), openCodeHasArchivedRun(version)],
    inputs: ones<string | null>(versions),
  },
  'opencode-session-ids': { call: (times: number[]) => times.map((time) => mintOpenCodeSessionId(time).slice(0, 16)), inputs: ones([[1_796_494_678_331], [1_796_495_831_000, 1_796_495_831_000, 1_796_495_831_000, 1_796_495_832_000, 1_796_495_831_000], [1, 0, 281_474_976_710_655]]) },
  'opencode-status': {
    call: parseOpenCodeStatus,
    inputs: ones(['', ' \n', '{not json', 'null', '[]', '5', JSON.stringify({ model: { id: 'x' } }), status({ kangenticOpenCodeStatus: '1' }), status({ kangenticOpenCodeStatus: 1.0 }), status({ model: {} }), status({ model: { id: ' ' } }), status({ model: 'p/m' }), status({ model: { id: 5 } }), status({}), status(full), status({ ...full, contextLimit: 0 }),
      status({ context: { input: 150000, cacheRead: 100000 }, contextLimit: 200000 }), status({ context: { input: -5, output: 'many', cacheRead: '1000', cacheWrite: null }, totals: [1], contextLimit: '200000', costUsd: -3 }), status({ model: { id: 'p/m', name: '   ' } }), status({ model: { id: 'p/m', name: 7 } }), status({ model: { id: '\uFEFFé🚀 ' }, context: { input: 1.5 }, contextLimit: 3 })]),
  },
  'opencode-answer-lines': { call: (line: string) => [openCodeAnswerEvents(line), openCodeSessionId(line)], inputs: ones(answerLines) },
  'opencode-answers': { call: extractOpenCodeAnswer, inputs: ones(answers) },
  'opencode-endings': { call: (output: string) => [describeOpenCodeStartupFailure(output, 1), identifyOpenCodeUserSetupFailure(output)], inputs: ones(endings) },
  'opencode-cleanup': { call: cleanOpenCodeTranscript, inputs: ones(terminals) },
  'opencode-v2-rows': {
    call: (rows: OpenCodeV2MessageRow[], parts: OpenCodeV2PartRow[]) => {
      const folded = openCodeV2RowEntries(rows, groupOpenCodeV2Parts(parts));
      return { folded, entries: withInputs(mapOpenCodeRemoteEntries(folded)) };
    },
    inputs: [...conversations, ...parted, [odd, []], [[row('a', 'assistant', { content: [{ type: 'text', text: 'inline' }] }), row('b', 'user', { text: 'hi' }), row('c', 'assistant', {})], [part(2, 'text', { type: 'x', text: 'second' }), part(0, 'reasoning', { text: 'first' }), part(1, 'text', '{bad'), part(3, 'text', '[]'), part(0, 'text', { text: 'x' }, 'b'), part(0, 'text', { text: 'only' }, 'c'), part(0, 'text', { text: 'lost' }, 'z')]]] as [OpenCodeV2MessageRow[], OpenCodeV2PartRow[]][],
  },
  'opencode-v1-rows': {
    call: (messages: OpenCodeMessageRow[], parts: OpenCodePartRow[]) => withInputs(mapOpenCodeRows(messages, parts)),
    inputs: [[[], []], [
      [messageRow('u', { role: 'user' }), messageRow('a', { role: 'assistant', modelID: 'm', tokens: { input: 10, output: 5, reasoning: 1, cache: { read: 3, write: 2 } } }), messageRow('b', { role: 'assistant', modelID: 5 }), messageRow('s', { role: 'system' }), messageRow('x', '{bad'), messageRow('y', 'null'), messageRow('e', { role: 'user' })],
      [partRow('u', { type: 'text', text: ' ask ' }), partRow('u', { type: 'text', text: 'more ' }), partRow('a', { type: 'reasoning', text: 'Weigh.' }), partRow('a', { type: 'tool', callID: 'c1', tool: 'edit', state: { status: 'completed', input: { filePath: 'a.ts' }, output: 'done' } }), partRow('a', { type: 'text', text: 'Fixed.' }), partRow('a', { type: 'tool', state: 'x' }), partRow('a', '{bad'), partRow('b', { type: 'step-start' }), partRow('b', '[]'), partRow('s', { type: 'text', text: 'no' })],
    ]] as [OpenCodeMessageRow[], OpenCodePartRow[]][],
  },
  'opencode-remote-entries': { now: '2026-12-24T03:00:00.000Z', call: (messages: OpenCodeRemoteMessageEntry[]) => withInputs(mapOpenCodeRemoteEntries(messages)), inputs: ones([[], remote]) },
  'opencode-created-ms': { call: openCodeV2CreatedMs, inputs: [[{ time: { created: 42 } }, 7], [{ time: {} }, 7], [{}, 7], [{ time: { created: '42' } }, 7], [{ time: [] }, 7]] as [Record<string, unknown>, number][] },
  'opencode-model-selection': {
    call: openCodeV2ModelSelection,
    inputs: [['stub/m', undefined], ['stub/m', ' '], ['openrouter/anthropic/claude-sonnet-4.5', ' high '], ['m', 'high'], ['stub/', 'high'], ['/m', 'high'], ['/a/b', 'high'], ['', 'high'], ['é/🚀', 'x']] as [string, string | undefined][],
  },
  'opencode-model-from-command': {
    call: openCodeModelFromCommand,
    inputs: ones(['', 'opencode', 'opencode --model p/m --prompt x', "opencode --model 'my model'", 'opencode --model "my model"', 'opencode --model ""', "opencode --model ' '", 'opencode --prompt --model p/m', "opencode --prompt 'use --model x'", 'opencode --model p/m\n--prompt', '--model x', 'opencode --prompts --model x', 'opencode x--model y', 'opencode --model=x', 'opencode --model\uFEFFx', 'opencode --model "open', "opencode --model a'b", 'opencode --model a --model b']),
  },
  'opencode-launch-linux': { platform: 'linux', files: { '/kept': '' }, call: launch, inputs: launches('/opt/my apps/opencode') },
  'opencode-launch-win32': { platform: 'win32', files: { 'C:/kept': '' }, call: launch, inputs: launches('C:\\Program Files\\opencode.cmd') },
  'opencode-plugin-urls-linux': { platform: 'linux', call: (script: string) => pathToFileURL(script, { windows: false }).href, inputs: ones(scripts.filter((script) => script.startsWith('/'))) },
  'opencode-plugin-urls-win32': { platform: 'win32', call: (script: string) => activityPluginUrl(script, null), inputs: ones(scripts.filter((script) => !script.startsWith('/'))) },
};
