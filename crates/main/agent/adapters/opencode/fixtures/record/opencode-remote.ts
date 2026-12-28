// What OpenCode's CLI and its servers answer: model lists, session lists, exports and messages.
import export119 from '../../../../../../../tests/fixtures/opencode-1.19.5-export.json';
import export225 from '../../../../../../../tests/fixtures/opencode-2.2.5-export.json';
import models245 from '../../../../../../../tests/fixtures/opencode-models-2.4.5.txt';
import modelsVerbose from '../../../../../../../tests/fixtures/opencode-models-verbose.txt';
import ascending from '../../../../../../../tests/fixtures/opencode-v2/session-messages-asc.json';
import refused from '../../../../../../../tests/fixtures/opencode-v2/session-messages-provider-error.json';
import catalog245 from '../../../../../../../tests/fixtures/opencode-v2-catalog-2.4.5.json';
import storedRows225 from '../../../../../../../tests/fixtures/opencode-v2-session-message-rows.json';

import { openCodeV2Inventory, parseOpenCodeCatalog, parseOpenCodeModels } from '../../../../../../../src/main/agent/adapters/opencode/capability-discovery';
import { createOpenCodeCommandInjectionVerifier, findOpenCodeSubmittedText, findOpenCodeSubmittedTextInMessages } from '../../../../../../../src/main/agent/adapters/opencode/command-injection-verifier';
import { distroSessionExportArgs, distroSessionListArgs, isSessionId, parseOpenCodeExport, parseOpenCodeSessionList } from '../../../../../../../src/main/agent/adapters/opencode/distro-sessions';
import { OpenCodeDetector } from '../../../../../../../src/main/agent/adapters/opencode/detector';
import { openCodeExportFrom, openCodeExportToolCounts, openCodeExportToolResultTokens, openCodeExportUsage } from '../../../../../../../src/main/agent/adapters/opencode/export-reader';
import { authHeaders, openCodeMajorVersion, trimTrailingSlash } from '../../../../../../../src/main/agent/adapters/opencode/remote-client';
import type { OpenCodeRemoteMessageEntry } from '../../../../../../../src/main/agent/adapters/opencode/remote-client';
import { mapOpenCodeV2Messages, openCodeV2AuthHeaders } from '../../../../../../../src/main/agent/adapters/opencode/remote-client-v2';
import type { OpenCodeV2Message } from '../../../../../../../src/main/agent/adapters/opencode/remote-client-v2';
import plugin from '../../../../../../../src/main/agent/adapters/opencode/plugin/kangentic-activity-v2.mjs';
import type { AgentExecutionServerAuth, TranscriptEntry } from '../../../../../../../src/shared/types';
import { insert, withStoreLater } from './database';

const ones = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);
const printed = (text: string) => text.replaceAll('\r\n', '\n');
const json = (value: unknown) => JSON.stringify(value);

// A tool call without an input has none here and `null` in the port. The app shows the two alike.
const withInputs = (entries: TranscriptEntry[]) => entries.map((entry) => (entry.kind === 'assistant'
  ? { ...entry, blocks: entry.blocks.map((block) => (block.type === 'tool_use' ? { ...block, input: block.input ?? null } : block)) }
  : entry));

const block = (record: unknown) => JSON.stringify(record, null, 2);
const verbose = ['opencode/big-pickle', block({ id: 'big-pickle', name: 'Big Pickle', limit: { context: 200000 } }), 'anthropic/claude-sonnet-4-5', block({ name: 'Claude Sonnet 4.5', cost: { cache: { read: 0.3 } } }), 'openrouter/anthropic/claude-sonnet-4.5', block({ name: ' Claude Sonnet 4.5 ' }), ''];
const listings = [
  '', 'nothing here', verbose.join('\n'), verbose.join('\n').replaceAll('\n', '\r\n'), printed(modelsVerbose), printed(models245), 'Models cache refreshed\nanthropic/claude-sonnet-4-5\nopenai/gpt-5\n',
  'a/one\n{\n  "name": broken\n}\nb/two\n{\n  "name": "Two"\n}', 'a/one\n{\n "name": "One"\n}\na/one\n{\n "name": "Other"\n}\nb/two\n{\n "name": "Other"\n}', 'a/one\n{ "name": "never closed"\nb/two\nc/three', 'a/one\n\n{\n "name": "far"\n}', 'a/one\n{\n "name": 5\n}\nb/two\n{\n "name": "  "\n}\nc/three\n{"name":"on one line"}\nd/four\n}',
  '  a/one  \n\ta/two\n a/b c\n/x\na/\n"a/x"\n[a/x]\n{a/x}\na/{x}\nhttps://example.com/a\n\uFEFFa/bom', 'é/🚀\n{\n "name": "é🚀"\n}', '{\n "name": "no id"\n}\na/one', 'a/x\n[]\nb/y\n{\n}\nz', 'a/b\rc/d',
];
const catalogs = [
  json(catalog245), '', 'null', '[]', '5', '{"kangenticOpenCodeCatalog":1,"models":[{"id":"stub/a"', '{"models":[{"id":"stub/a","variants":["high"]}]}', '{"kangenticOpenCodeCatalog":2,"models":[{"id":"a/b"}]}', '{"kangenticOpenCodeCatalog":1}', '{"kangenticOpenCodeCatalog":1,"models":{"id":"a/b"}}',
  json({ kangenticOpenCodeCatalog: 1, models: [{ id: 'no-provider' }, { id: 'stub/a', variants: ['high', 3, ''], context: -1 }, null, 'a/b', { id: 5 }, { id: 'stub/b', modelId: 'b', name: ' B ', context: 64000 }, { id: 'stub/c', modelId: 5, name: ' ', variants: 'high', context: '9' }, { id: 'stub/d', modelId: '', name: 5, variants: [], context: 0.5 }, { id: 'stub/a', name: 'later', variants: ['low'] }] }),
];
const inventories: [string, string][] = [
  [printed(models245), catalogs[0]], [printed(models245), ''], ['stub/stub-model\n', '{"kangenticOpenCodeCatalog":1,"models":[{"id":"stub/gone","name":"Gone","variants":["high"]}]}'], ['stub/a\nstub/b\nstub/c\nstub/missing', catalogs[catalogs.length - 1]],
  ['x/one\ny/one\nz/two', json({ kangenticOpenCodeCatalog: 1, models: [{ id: 'x/one', name: 'One' }, { id: 'y/one', name: 'One', variants: ['a'] }] })], ['', catalogs[0]],
];

// What the plugin itself writes for models with a key in their settings.
const KEY = 'key-of-the-user';
const withKey = {
  id: 'big-fast', modelID: 'big', providerID: 'keyed', name: 'Big', settings: { apiKey: KEY }, headers: { authorization: KEY }, limit: { context: 64000, note: KEY },
  variants: [{ id: 'default', settings: { apiKey: KEY } }, { id: 'high', settings: { apiKey: KEY } }],
};
catalogs.push(json({ kangenticOpenCodeCatalog: 1, models: plugin.helpers.catalogEntries({ location: { directory: '/work' }, data: [withKey, { ...withKey, id: 'small', variants: [] }] }) }));

const S = 'ses_2349b5c91ffeKd6qajuUTR4clq';
const sessionIds = ['', S, '-x', '_x', 'a-b_C9', 'a b', 'é', 'a\n', 'a/b', 'x', '9', 'a.b', '--help'];
const lists = [
  '', ' \n', 'not json', '{}', 'null', json([{ id: S, title: 't', updated: 2, created: 1, projectId: 'p', directory: '/mnt/c/work' }, { id: 42 }]), `\n${json([{ id: 'a', directory: '', created: 0 }, { id: 'b', directory: '/x', created: '1' }, { id: 'c', created: 1 }, null, 'x', { id: 'd', directory: 5, created: 1 }, { id: 'e', directory: '/é 🚀', created: 1.5 }])}\n`, 'Sessions\n[]',
];

const message = (id: string, role: string, created: unknown, parts: unknown[], more: Record<string, unknown> = {}) => ({ info: { id, role, time: { created }, ...more }, parts });
const text = (value: unknown) => ({ type: 'text', text: value });
const tool = (callID: unknown, name: unknown, state: unknown) => ({ type: 'tool', callID, tool: name, state });
const tokens = (input: unknown, output: unknown, reasoning: unknown = 0, read: unknown = 0, write: unknown = 0) => ({ input, output, reasoning, cache: { read, write } });
const conversation = [
  message('m1', 'user', 1000, [text('Fix the login. é🚀')]),
  message('m2', 'assistant', 2000, [{ type: 'step-start' }, text('Looking.'), tool('call_1', 'bash', { status: 'completed', input: { command: 'ls' }, output: 'a'.repeat(41) }), tool('call_2', 'Read', { status: 'error', error: 'é🚀'.repeat(5) })], { tokens: tokens(1200, 300, 50, 8000, 400) }),
  message('m3', 'assistant', 3000, [tool('call_1', 'bash', { output: 'again' }), tool('call_3', 'read', {}), tool('call_4', 'edit', null), tool(7, 'bash', {}), tool('call_5', null, {}), tool('call_6', 'bash', { output: 12 })], { tokens: tokens(0, 0) }),
  message('m4', 'assistant', 'soon', [tool('call_7', 'late', { output: 'x' })], { tokens: tokens('9', -4, 3) }), message('m5', 'user', 5000, [], { tokens: tokens(9, 9) }), message('m6', 'assistant', undefined, [], {}),
  { info: { id: 'm7', role: 'assistant' }, parts: [tool('call_8', 'bash', { output: 'no time' })] },
] as unknown as OpenCodeRemoteMessageEntry[];
const rows225 = (storedRows225 as { id: string; type: string; data: string }[]).map((row) => ({ id: row.id, type: row.type, ...(JSON.parse(row.data) as Record<string, unknown>) }));
const exports = [
  '', 'no json', '{', '{}', '{"messages":5}', '{"messages":[]}', json(export119), json(export225), `Exporting session: ${S}\n${json({ info: { id: S }, messages: conversation })}`, json({ messages: rows225 }), 'odd {brace} first\n{"messages":[]}',
  json({ messages: [null, 'x', 5, [], { info: { id: 5 }, parts: [] }, { info: { id: 'a' }, parts: 'x' }, { info: { id: 'a' } }, { info: 'x', parts: [] }, { id: 'u', type: 'user', text: 'both', info: {}, parts: [] }, { id: 'v', type: 'user', text: 'no time' }, { id: 'w', type: 'synthetic', text: 'x' }, { id: 6, type: 'user', text: 'x' }, { id: 'y', type: 'assistant', content: [text('hi')], time: { created: '5' } }] }),
];
const windows = [{}, { sinceMs: 2000 }, { untilMs: 2000 }, { sinceMs: 2001, untilMs: 3001 }, { sinceMs: null, untilMs: null }, { sinceMs: 9000 }];

const auths: AgentExecutionServerAuth[] = [{ kind: 'none' }, { kind: 'basic', username: 'opencode', password: 'hunter2' }, { kind: 'basic', username: 'alice', password: '' }, { kind: 'basic', username: '', password: 'pä:ss🚀' }, { kind: 'bearer-env', envVarName: 'TOKEN' }];

const call2 = (id: unknown, state: unknown, more: Record<string, unknown> = {}) => ({ type: 'tool', id, name: 'read', state, ...more });
const answer = (content: unknown, more: Record<string, unknown> = {}) => ({ id: 'msg_a', type: 'assistant', time: { created: 9 }, content, ...more });
const messages2 = [
  [], ascending.data, refused.data, rows225,
  [null, 'x', 5, { type: 'user', text: 'no id' }, { id: 7, type: 'user', text: 'x' }, { id: 'a', type: 'user', text: ' \n ' }, { id: 'b', type: 'user', text: ' hi é🚀 ' }, { id: 'c', type: 'user', text: 5 }, { id: 'd', type: 'user' }, { id: 'e', type: 'synthetic', text: 'x' }, { id: 'f', text: 'x' }, { id: '', type: 'user', text: 'empty id' }, { id: 'g', type: 'user', text: 'x', time: { created: '5' } }, { id: 'h', type: 'user', text: 'x', time: null }],
  [answer('x'), answer(undefined), answer([]), answer([null, text('after')]), answer([text(' '), { type: 'reasoning', text: '\n' }]), answer([text(5), { type: 'reasoning', text: ' think ' }, text(' kept ')], { model: { id: 'm' } }), answer([text('x')], { model: { id: 5 } }), answer([text('x')], { model: null }), answer([{ type: 'image' }, 'x', 5, text('y')])],
  [answer([call2('c1', { status: 'streaming', input: '{"path":"a.txt"}' }), call2('c2', { status: 'streaming', input: '{"pa' }), call2('c3', { status: 'running', input: '{"path":1}' }), call2('c4', { status: 'streaming', input: { a: 1 } }), call2('c5', null), call2('c6', { status: 'completed' }), call2('c7', { status: 'completed', input: {}, content: 'x' }), call2('c8', undefined)])],
  [answer([call2('c1', { status: 'completed', input: {}, content: [{ type: 'file', name: null, uri: 'file:///a' }, { type: 'file', name: 'b.txt', uri: 'file:///b' }, { type: 'file' }, text('x'), text(''), text(5), null, { type: 'image', uri: 'z' }, { type: 'file', name: '', uri: 'file:///c' }] })])],
  [answer([call2('c1', { status: 'error', error: { message: 'gone' }, content: [text('x')] }), call2('c2', { status: 'error', error: {}, content: [text('denied')] }), call2('c3', { status: 'error', error: { message: '' }, content: [text('x')] }), call2('c4', { status: 'error' }), call2('c5', { status: 'error', error: null })])],
  [answer([{ type: 'tool', id: 'c1', state: { status: 'running', input: {} } }, call2('c2', { status: 'completed', input: 5 }, { name: '' })])],
] as unknown as OpenCodeV2Message[][];

const row = (id: string, at: number, data: unknown) => ({ id, time_created: at, data: typeof data === 'string' ? data : json(data) });
const partRow = (message_id: string, data: unknown) => ({ message_id, data: typeof data === 'string' ? data : json(data) });
type Rows = [ReturnType<typeof row>[], ReturnType<typeof partRow>[], string, number];
const user = { role: 'user' };
const submitted: Rows[] = [
  [[row('m1', 1020, user)], [partRow('m1', text('/pull-')), partRow('m1', text('request'))], '/pull-request', 1000], [[row('m1', 1020, user)], [partRow('m1', text(' /go \n'))], '\t/go ', 1000], [[row('m1', 1020, user)], [partRow('m1', text('instead /go'))], '/go', 1000],
  [[row('m1', 1020, { role: 'assistant' })], [partRow('m1', text('/go'))], '/go', 1000], [[row('m1', 950, user)], [partRow('m1', text('/go'))], '/go', 1000], [[row('m1', 949, user)], [partRow('m1', text('/go'))], '/go', 1000], [[row('m1', 1020, user)], [partRow('m1', { type: 'reasoning', text: '/go' })], '/go', 1000],
  [[], [], '/go', 1000], [[row('m1', 1020, user)], [], ' ', 1000], [[row('m0', 1020, '{bad'), row('m1', 1020, '[]'), row('m2', 1020, user)], [partRow('m2', '{bad'), partRow('m2', text(5)), partRow('m2', 'null'), partRow('m2', text('/go'))], '/go', 1000], [[row('m1', 1020, user)], [partRow('m2', text('/go'))], '/go', 1000],
];
const turn = (created: unknown, value: unknown, role = 'user') => message('m', role, created, [{ type: 'step-start' }, text(value)]);
const newer = Array.from({ length: 12 }, () => turn(3000, 'x', 'assistant'));
const submittedMessages = [
  [[turn(2000, ' run the tests ')], 'run the tests', 1990], [[turn(2000, 'run the tests')], 'run the tests', 5000], [[turn(2000, 'x', 'assistant')], 'x', 0], [[turn(1950, 'x')], 'x', 2000], [[turn(1949, 'x')], 'x', 2000], [[turn('soon', 'x')], 'x', 50], [[turn('soon', 'x')], 'x', 51], [[], 'x', 0], [[turn(2000, 'x')], ' ', 0],
  [[turn(2000, 'x'), ...newer.slice(1)], 'x', 0], [[turn(2000, 'x'), ...newer], 'x', 0], [[message('m', 'user', 1, [text('a'), text(5), { type: 'file' }, text('b')])], 'ab', 0], [[{ info: { role: 'user' }, parts: [text('x')] }], 'x', 0],
] as unknown as [OpenCodeRemoteMessageEntry[], string, number][];

const V1 = ['CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT)', 'CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT)'];
const V2 = 'CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, data TEXT)';
const stored = (id: string, at: number, value: string, owner = S, role = 'user') => [insert('message', { id, session_id: owner, time_created: at, data: json({ role }) }), insert('part', { id: `p_${id}`, message_id: id, session_id: owner, time_created: at, data: json(text(value)) })];
const stored2 = (id: string, seq: number, at: number, value: string, owner = S, type = 'user') => insert('session_message', { id, session_id: owner, type, seq, time_created: at, data: json({ text: value }) });
const many = Array.from({ length: 12 }, (_, index) => stored(`n${index}`, 3000 + index, 'other')).flat();
const databases: [string[], string][] = [
  [[...V1, ...stored('m', 2000, '/go')], '/go'], [[...V1, ...stored('m', 1950, '/go')], '/go'], [[...V1, ...stored('m', 1949, '/go')], '/go'], [[...V1, ...stored('m', 2000, '/go', 'ses_other')], '/go'], [[...V1, ...stored('m', 2000, '/go', S, 'assistant')], '/go'], [[...V1, ...stored('m', 2000, '/go'), ...many.slice(2)], '/go'], [[...V1, ...stored('m', 2000, '/go'), ...many], '/go'],
  [[...V1, insert('message', { id: 'm', session_id: S, time_created: 2000, data: json(user) }), ...[['2', 2002, 'b'], ['1', 2001, 'a']].map(([id, at, value]) => insert('part', { id: String(id), message_id: 'm', session_id: S, time_created: Number(at), data: json(text(value)) }))], 'ab'],
  [[...V1, V2, stored2('m', 1, 2000, '/go')], '/go'], [[...V1, V2, ...stored('m', 2000, 'other'), stored2('m', 1, 2000, '/go')], '/go'], [[...V1, V2, stored2('m', 1, 1949, '/go')], '/go'], [[...V1, V2, stored2('m', 1, 2000, '/go', 'ses_other')], '/go'], [[...V1, V2, stored2('m', 1, 2000, '/go', S, 'synthetic')], '/go'],
  [[...V1, V2, stored2('m', 1, 2000, '/go'), ...Array.from({ length: 12 }, (_, index) => stored2(`n${index}`, index + 2, 2000, 'other'))], '/go'], [[V2, stored2('m', 1, 2000, '/go')], '/go'], [V1, '/go'], [[], '/go'], [V1.slice(0, 1).concat(stored('m', 2000, '/go')[0]), '/go'],
];
const DB = '/data/opencode/opencode.db';

export default {
  'opencode-detected-versions': { call: (raw: string) => (new OpenCodeDetector() as unknown as { config: { parseVersion(raw: string): string | null } }).config.parseVersion(raw), inputs: ones(['', ' ', '1.14.25', 'opencode v2.2.5\n', 'OpenCode  1.2.3', ' opencode 1.2', 'opencode', 'opencode ', '\uFEFF1.2']) },
  'opencode-models': { call: parseOpenCodeModels, inputs: ones(listings) },
  'opencode-catalogs': { call: parseOpenCodeCatalog, inputs: ones(catalogs) },
  'opencode-inventories': { call: (listing: string, catalog: string) => openCodeV2Inventory(listing, parseOpenCodeCatalog(catalog)), inputs: inventories },
  'opencode-safe-session-ids': { call: isSessionId, inputs: ones(sessionIds) },
  'opencode-session-lists': { call: parseOpenCodeSessionList, inputs: ones(lists) },
  'opencode-session-args': { call: (openCode2: boolean) => [distroSessionListArgs(openCode2), distroSessionExportArgs(S, openCode2)], inputs: ones([false, true]) },
  'opencode-exports': {
    call: (stdout: string, asked: typeof windows) => {
      const messages = parseOpenCodeExport(stdout);
      return [messages, openCodeExportUsage(messages), asked.map((window) => [openCodeExportToolCounts(messages, window), openCodeExportToolResultTokens(messages, window)])];
    },
    inputs: exports.map((stdout): [string, typeof windows] => [stdout, windows]),
  },
  'opencode-export-parts': {
    call: (messages: OpenCodeRemoteMessageEntry[], starts: number[]) => starts.map((start) => { const part = openCodeExportFrom(messages, start); return [part.messages.length, part.firstPosition, part.totalPosition]; }),
    inputs: [[conversation, [0, 1, 104, 105, 500, 99_999]], [[], [0, 5]]] as [OpenCodeRemoteMessageEntry[], number[]][],
  },
  'opencode-server-versions': { call: openCodeMajorVersion, inputs: ones(['', '1', '1.', 'v2.0', ' V12.3 ', 'opencode 2.1', 'x1.2', '2.x', '١.٢']) },
  'opencode-auth-headers': { call: (auth: AgentExecutionServerAuth) => [authHeaders(auth), openCodeV2AuthHeaders(auth)], inputs: ones(auths) },
  'opencode-server-urls': { call: trimTrailingSlash, inputs: ones(['', '/', 'http://a', 'http://a/', 'http://a//']) },
  'opencode-v2-server-messages': { now: '2026-12-24T03:00:00.000Z', call: (messages: OpenCodeV2Message[]) => withInputs(mapOpenCodeV2Messages(messages)), inputs: ones(messages2) },
  'opencode-submitted': { call: findOpenCodeSubmittedText, inputs: submitted },
  'opencode-submitted-messages': { call: findOpenCodeSubmittedTextInMessages, inputs: submittedMessages },
  'opencode-submitted-stored': {
    files: { [DB]: '' }, platform: 'linux',
    call: (sql: string[], value: string) => withStoreLater(sql, async () => {
      process.env.XDG_DATA_HOME = '/data';
      try { return await createOpenCodeCommandInjectionVerifier()({ type: 'command-injection', text: value, agentSessionId: S, cwd: '/repo', sentAt: 2000, mode: 'submitted' }); } finally { delete process.env.XDG_DATA_HOME; }
    }),
    inputs: databases,
  },
};
