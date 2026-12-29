import extensionData from '../../../../../../../tests/fixtures/goose-extension-data.json';
import realExport from '../../../../../../../tests/fixtures/goose-1.57.0-session-export.json';

import { parseGooseVersion } from '../../../../../../../src/main/agent/adapters/goose/detector';
import {
  gooseExportEntries, gooseExportToolCounts, gooseExportToolResultTokens, parseGooseExport,
} from '../../../../../../../src/main/agent/adapters/goose/export-reader';
import { GooseProgramStatusParser } from '../../../../../../../src/main/agent/adapters/goose/program-status-parser';
import {
  gooseConfigPath, gooseDataDirectory, gooseSessionUsage, readGooseSavedExtensions, readGooseSession,
} from '../../../../../../../src/main/agent/adapters/goose/session-store';
import { cleanGooseTranscript } from '../../../../../../../src/main/agent/adapters/goose/transcript-cleanup';
import {
  gooseTimestampMs, mapGooseRows, readGooseTail, readGooseToolCounts, readGooseToolResultTokens, readGooseTranscriptPage,
  readGooseTranscriptUsage, tallyToolRows, toolCountsOf,
} from '../../../../../../../src/main/agent/adapters/goose/transcript-parser';
import type { GooseMessageRow } from '../../../../../../../src/main/agent/adapters/goose/transcript-parser';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import { insert, withStore } from '../../../opencode/fixtures/record/database';
import { entriesInOrder, usageInOrder } from '../../../opencode/fixtures/record/key-order';
import type { SqlValue } from '../../../opencode/fixtures/record/database';

const DB = '/goose/sessions/sessions.db';
const files = { [DB]: '' };

const SESSIONS = `CREATE TABLE sessions (
  id TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', working_dir TEXT NOT NULL, extension_data TEXT DEFAULT '{}',
  total_tokens INTEGER, input_tokens INTEGER, output_tokens INTEGER, cache_read_tokens INTEGER,
  accumulated_input_tokens INTEGER, accumulated_output_tokens INTEGER, accumulated_cost REAL, model_config_json TEXT
)`;
const MESSAGES = `CREATE TABLE messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, role TEXT NOT NULL, content_json TEXT NOT NULL,
  created_timestamp INTEGER NOT NULL, metadata_json TEXT
)`;
const NAME = '6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f';
const ID = '20261103_4';

const text = (value: string) => ({ type: 'text', text: value });
const call = (id: unknown, name?: unknown, args?: unknown) => ({ type: 'toolRequest', id, toolCall: { status: 'success', value: { name, arguments: args } } });
const result = (id: unknown, output: string, isError = false) => ({ type: 'toolResponse', id, toolResult: { status: 'success', value: { content: [text(output)], isError } } });
const failed = (id: string, error?: unknown) => ({ type: 'toolResponse', id, toolResult: { status: 'error', error } });

interface Seed { role: string; content: unknown; at: number; metadata?: unknown }
const CONVERSATION: Seed[] = [
  { role: 'user', content: [text('Fix the login redirect')], at: 1_800_000_000 },
  { role: 'assistant', content: [{ type: 'thinking', thinking: 'Look at the router.', signature: 'x' }, text('Reading the router.'), call('call_1', 'shell', { command: 'rg redirect' })], at: 1_800_000_010 },
  { role: 'user', content: [result('call_1', 'src/router.ts:12: redirect()')], at: 1_800_000_011 },
  { role: 'assistant', content: [call('call_2', 'edit', { path: 'src/router.ts', before: 'a', after: 'b' })], at: 1_800_000_020 },
  { role: 'user', content: [failed('call_2', 'no match')], at: 1_800_000_021 },
  { role: 'assistant', content: [text('Summary kept for the model.')], at: 1_800_000_030, metadata: { userVisible: false, agentVisible: true } },
  { role: 'assistant', content: [call('call_3', 'shell', { command: 'npm test' })], at: 1_800_000_040 },
  { role: 'user', content: [result('call_3', 'all tests passed')], at: 1_800_000_041 },
  { role: 'assistant', content: [text('Fixed. é 🚀 日本語')], at: 1_800_000_050 },
];
const message = (seed: Seed, session = ID) => insert('messages', {
  session_id: session, role: seed.role, content_json: typeof seed.content === 'string' ? seed.content : JSON.stringify(seed.content),
  created_timestamp: seed.at, metadata_json: seed.metadata === undefined ? null : JSON.stringify(seed.metadata),
});
const session = (fields: Record<string, SqlValue> = {}) => insert('sessions', {
  id: ID, name: NAME, working_dir: '/projects/my-app', total_tokens: 12000, input_tokens: 11000, output_tokens: 1000, cache_read_tokens: 4000,
  accumulated_input_tokens: 30000, accumulated_output_tokens: 2500, accumulated_cost: 0.42,
  model_config_json: JSON.stringify({ model_name: 'gpt-4o', context_limit: 128000, temperature: null }), ...fields,
});
const other = [insert('sessions', { id: '20261103_1', name: 'other', working_dir: '/projects/other' }), message({ role: 'user', content: [text('another session')], at: 1000 }, '20261103_1')];
const store = (messages: Seed[], fields?: Record<string, SqlValue>) => [SESSIONS, MESSAGES, session(fields), ...other, ...messages.map((seed) => message(seed))];

const nothing = { total_tokens: null, input_tokens: null, output_tokens: null, cache_read_tokens: null, accumulated_input_tokens: null, accumulated_output_tokens: null, accumulated_cost: null, model_config_json: null };
const sessions: [string[], string][] = [
  [store([]), NAME], [store([]), ID], [store([]), 'missing'],
  [store([], nothing), NAME],
  ...[{ total_tokens: 200_000 }, { model_config_json: '{"model_name":"llama3.2"}' }, { model_config_json: '{not json' }, { model_config_json: 'null' }, { model_config_json: '[]' },
    { model_config_json: '{"model_name":"","context_limit":-5}' }, { model_config_json: '{"model_name":7,"context_limit":"8"}' }, { model_config_json: '{"model_name":"\\ud83d","context_limit":1000.5}' },
    { name: '', working_dir: '' }, { total_tokens: null }, { accumulated_input_tokens: null, accumulated_output_tokens: null }, { input_tokens: null, accumulated_input_tokens: null },
    { ...nothing, accumulated_cost: 0.5 }, { ...nothing, accumulated_cost: 0 }, { ...nothing, model_config_json: '{"model_name":"gpt-4o"}' }, { ...nothing, output_tokens: 9 }, { total_tokens: 'text' },
  ].map((fields): [string[], string] => [store([], fields), fields.name === '' ? ID : NAME]),
  [['CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT, created_at TIMESTAMP)', insert('sessions', { id: ID, name: NAME, created_at: '2026-11-03' })], NAME],
  [['CREATE TABLE sessions (id INTEGER PRIMARY KEY, name TEXT)', insert('sessions', { id: 5, name: NAME })], NAME],
  [['CREATE TABLE other (id TEXT)'], NAME],
];
const extensions = (state: unknown) => JSON.stringify({ 'todo.v0': { content: '' }, 'enabled_extensions.v0': state });
const relay = { type: 'stdio', name: 'kangentic', cmd: 'node', args: ['/opt/mcp-relay-bridge.js', 5, null, 'x'], timeout: 300 };

const LONG: Seed[] = [{ role: 'user', content: [text('x'.repeat(900))], at: 1 }, ...CONVERSATION, { role: 'user', content: [text('é🚀'.repeat(90))], at: 2 }];
const cursors = [undefined, '', 'g:end', 'g:2', 'g:5', 'g:10', 'g:1', 'g:999', 'g:', 'g:2x', 'x:2', 'g:0005'];
const pageRequests = [
  ...cursors.flatMap((cursor) => ['before', 'after'].flatMap((direction) => [1, 200, 100_000].map((maxBytes) => ({ direction, cursor, maxBytes })))),
  ...[undefined, 0, 1, 60, 300, 420, 5000].flatMap((position) => [1, 150, 400, 100_000].map((maxBytes) => ({ position, maxBytes }))),
  ...[0, 1, 200, 420, 99_999].flatMap((untilPosition) => [
    { direction: 'after', cursor: 'g:2', maxBytes: 100_000, untilPosition }, { position: 300, maxBytes: 200, untilPosition }, { direction: 'before', cursor: 'g:end', maxBytes: 200, untilPosition },
  ]),
  ...['', 'goose:other:1', `goose:${ID}:2`].map((sourceToken) => ({ direction: 'before', cursor: 'g:end', maxBytes: 200, sourceToken })),
];
type PageRequest = Parameters<typeof readGooseTranscriptPage>[2];

const row = (id: number, role: string, content: unknown, at: number, metadata?: string): GooseMessageRow => ({
  id, role, content_json: typeof content === 'string' ? content : JSON.stringify(content), created_timestamp: at, ...(metadata === undefined ? {} : { metadata_json: metadata }),
});
const odd: GooseMessageRow[] = [
  row(1, 'user', [text('one '), text(' two '), { type: 'text' }, 'plain', null, [text('nested')], call('c0', 'x')], 1),
  row(2, 'user', [text(' \uFEFF\n ')], 2),
  row(3, 'user', '{not json', 3), row(4, 'user', '{"type":"text"}', 4), row(5, 'system', [text('system')], 5),
  row(6, 'user', [text('hidden')], 6, '{"userVisible":false}'), row(7, 'user', [text('shown')], 7, '{"userVisible":0}'), row(8, 'user', [text('shown')], 8, ''), row(9, 'user', [text('shown')], 9, '{bad'), row(10, 'user', [text('shown')], 10, '[false]'),
  row(11, 'assistant', [text(' '), { type: 'thinking', thinking: ' ' }, { type: 'reasoning', text: '' }, { type: 'image', data: 'x' }], 11),
  row(12, 'assistant', [text(' kept as it is '), { type: 'thinking', thinking: ' t ' }, { type: 'reasoning', text: ' r ' }, { type: 'thinking', text: 'no' }], 12),
  row(13, 'assistant', [call('c1'), call('c2', ''), call('c3', 'null-arguments', null), call('c4', 'zero', 0), call(5, 'no-id'), { type: 'toolRequest', id: 'c6' }, { type: 'toolRequest', id: 'c7', toolCall: { value: [] } }, call('c8', 'list', [1, 'é'])], 13),
  row(14, 'user', [failed('c1'), failed('c2', 5), failed('c3', ''), result('c4', 'boom', true), { type: 'toolResponse', id: 'c5' }, { type: 'toolResponse', id: 'c6', toolResult: { value: [text('a'), text('b'), { type: 'image' }] } }, { type: 'toolResponse', id: 'c7', toolResult: { value: { content: 'text', isError: 'true' } } }, result(9, 'no id')], 14),
  row(15, 'user', [text('ms')], 1_800_000_000_123), row(16, 'user', [text('\ud83d half')], 10_000_000_000), row(17, 'user', [text('next')], 10_000_000_001),
];
const tallied: GooseMessageRow[] = [
  row(1, 'assistant', [call('a', 'shell'), call('b', 'edit'), call('a', 'renamed')], 100), row(2, 'user', [result('a', 'é🚀'.repeat(3)), result('b', ''), result('zz', 'lost')], 200),
  row(3, 'assistant', [call('a', 'shell'), call('c', ''), call('d', 'shell')], 300), row(4, 'user', [failed('c'), result('d', 'x'.repeat(9))], 400),
];
const windows: [number | null, number | null][] = [[null, null], [200_000, null], [null, 200_000], [200_000, 400_000], [300_000, 300_000], [500_000, null]];

const exportsOf = (document: unknown) => JSON.stringify(document);
const small = { conversation: [{ role: 'user', content: [text('hi')], created: 5 }, 'x', { role: 7 }, { role: 'assistant', content: [text('yes'), call('a', 'shell', { n: 1.5 })], created: 'no', metadata: { userVisible: true } }, { role: 'user', created: 6 }, { role: 'assistant', content: [text('hidden')], metadata: { userVisible: false } }, { role: 'user', content: [result('a', 'done')], created: 7, metadata: 'text' }] };
const exported = ['', 'not json', '[]', 'null', '{"id":"20261105_1"}', '{"conversation":{}}', '{"conversation":[]}', exportsOf(realExport), exportsOf(small),
  exportsOf({ ...small, model_config: { model_name: '' }, usage: { input_tokens: 4, output_tokens: 'x' } }), exportsOf({ ...small, model_config: { model_name: 'm' }, accumulated_usage: { input_tokens: null, output_tokens: 8 }, usage: { input_tokens: 3 } }),
  exportsOf({ ...small, model_config: 'x', accumulated_usage: [1] }), exportsOf({ conversation: [[], { role: 'user' }], model_config: { model_name: 7 } })];

const environments: [Record<string, string>, NodeJS.Platform, string][] = [
  [{ GOOSE_PATH_ROOT: '/opt/goose' }, 'linux', '/home/dev'], [{ GOOSE_PATH_ROOT: ' /opt/goose ' }, 'darwin', '/Users/dev'], [{ GOOSE_PATH_ROOT: 'relative' }, 'linux', '/home/dev'], [{ GOOSE_PATH_ROOT: ' ' }, 'linux', '/home/dev'],
  [{ XDG_DATA_HOME: '/data', XDG_CONFIG_HOME: '/cfg' }, 'darwin', '/Users/dev'], [{ XDG_DATA_HOME: 'data', XDG_CONFIG_HOME: '' }, 'linux', '/home/dev'], [{}, 'linux', '/home/dev'], [{}, 'darwin', '/Users/dev'],
  [{ APPDATA: 'C:\\Users\\dev\\AppData\\Roaming' }, 'win32', 'C:\\Users\\dev'], [{}, 'win32', 'C:\\Users\\dev'], [{ APPDATA: '  ' }, 'win32', 'C:\\Users\\dev'], [{ APPDATA: 'relative' }, 'win32', 'C:\\Users\\dev'],
  [{ GOOSE_PATH_ROOT: 'D:\\goose', APPDATA: 'C:\\x' }, 'win32', 'C:\\Users\\dev'], [{ GOOSE_PATH_ROOT: '/goose' }, 'win32', 'C:\\Users\\dev'], [{ XDG_DATA_HOME: '/data' }, 'win32', 'C:\\Users\\dev'],
];

const status = (body: string, end = '\x1b\\') => `\x1b]7501;${body}${end}`;
const blocked = status('state=blocked:kind=question:app=goose');
const SCROLLBACK = ['  __( O)>  new session · openai · gpt-4o', ' \\____)    20261103_4 · /projects/my-app', '   L L     goose is ready', '', 'Fix the login redirect', '', 'I found the redirect and changed it.', '',
  '  ━━━━━━━━╌╌╌╌╌╌╌╌╌╌╌╌ 9% 12k/128k', '', 'Anything else?', 'context usage unavailable (context limit is 0)'].join('\n');

export default {
  'goose-paths': { call: (...values: Parameters<typeof gooseDataDirectory>) => [gooseDataDirectory(...values), gooseConfigPath(...values)], inputs: environments },
  'goose-session': {
    files,
    call: (sql: string[], name: string) => withStore(sql, () => {
      const found = readGooseSession(DB, name);
      return { session: found, usage: found && usageInOrder(gooseSessionUsage(found)), lifetime: readGooseTranscriptUsage(DB, name) };
    }),
    inputs: sessions,
  },
  'goose-saved-extensions': {
    files,
    call: (sql: string[], name: string) => withStore(sql, () => readGooseSavedExtensions(DB, name)),
    inputs: [
      ...[JSON.stringify(extensionData), extensions({ extensions: [{ type: 'platform', name: 'developer' }, relay] }), '{}', '[]', 'null', '5', '{not json', extensions(null), extensions('x'), extensions({}), extensions({ extensions: 'all' }),
        extensions({ extensions: [] }), extensions({ extensions: [{ type: 'stdio' }] }), extensions({ extensions: [null] }), extensions({ extensions: [{ name: 'x', args: 'y' }, { name: '' }] })].map((data): [string[], string] => [store([], { extension_data: data }), NAME]),
      [store([], { extension_data: null }), NAME], [store([]), 'missing'],
    ] as [string[], string][],
  },
  'goose-map-rows': {
    call: (rows: GooseMessageRow[], model: string | null, conversationId?: string, positions: [number, number][] = []) => mapGooseRows(rows, { conversationId, model, positionOf: (id) => new Map(positions).get(id) }),
    inputs: [[[], null], [odd, 'gpt-4o'], [odd, ''], [odd, null, NAME, [[1, 0], [12, 40], [14, 77]]]] as [GooseMessageRow[], string | null, string?, [number, number][]?][],
  },
  'goose-timestamp': { call: gooseTimestampMs, inputs: [[0], [1], [-5], [1.5], [10_000_000_000], [10_000_000_001], [1_800_000_000_123]] as [number][] },
  'goose-tally': {
    call: (rows: GooseMessageRow[], since: number | null, until: number | null) => {
      const tally = tallyToolRows(rows, since, until);
      return { calls: tally.callCountByTool, tokens: tally.resultTokensByTool, counts: toolCountsOf(tally) };
    },
    inputs: [...windows.map(([since, until]) => [tallied, since, until]), [odd, null, null], [[], null, null]] as [GooseMessageRow[], number | null, number | null][],
  },
  'goose-tail': {
    files,
    call: (sql: string[], name: string, windowBytes: number) => withStore(sql, () => {
      setParseWindowBytesForTests(windowBytes);
      try {
        const { entries, totalPosition } = readGooseTail(DB, name);
        return { entries: entriesInOrder(entries), totalPosition };
      } finally { setParseWindowBytesForTests(); }
    }),
    inputs: [1, 200, 500, 100_000].flatMap((size) => [[store(CONVERSATION), NAME, size], [store(LONG), NAME, size]]).concat([[store(CONVERSATION), 'missing', 200], [store([]), NAME, 200], [store(CONVERSATION), ID, 200], [[SESSIONS, session()], NAME, 200]]) as [string[], string, number][],
  },
  'goose-pages': {
    files,
    call: (sql: string[], name: string, requests: PageRequest[]) => withStore(sql, () => requests.map((request) => readGooseTranscriptPage(DB, name, request))),
    inputs: [[store(CONVERSATION), NAME, pageRequests], [store(CONVERSATION), 'missing', pageRequests.slice(6, 7)], [store([]), NAME, pageRequests.slice(6, 7)], [[SESSIONS, session()], NAME, pageRequests.slice(6, 7)]] as [string[], string, PageRequest[]][],
  },
  'goose-tool-counts': {
    files,
    call: (sql: string[], name: string, since: number | null, until: number | null) => withStore(sql, () => [readGooseToolCounts(DB, name, since, until), readGooseToolResultTokens(DB, name, since, until)]),
    inputs: [[store(CONVERSATION), NAME, null, null], [store(CONVERSATION), NAME, 1_800_000_020_000, 1_800_000_040_000], [store(CONVERSATION), NAME, 1_800_000_040_000, null], [store(CONVERSATION), NAME, 1_800_000_041_000, null],
      [store(CONVERSATION), 'missing', null, null], [store(CONVERSATION.slice(0, 1)), NAME, null, null]] as [string[], string, number | null, number | null][],
  },
  'goose-export': {
    call: (document: string, windowBytes: number, since: number | null, until: number | null) => {
      const parsed = parseGooseExport(document);
      if (!parsed) return null;
      setParseWindowBytesForTests(windowBytes);
      try {
        return { rows: parsed.rows.map(({ id, role, created_timestamp }) => [id, role, created_timestamp]), model: parsed.model, usage: parsed.usage, entries: entriesInOrder(gooseExportEntries(parsed)), counts: gooseExportToolCounts(parsed, since, until), tokens: gooseExportToolResultTokens(parsed, since, until) };
      } finally { setParseWindowBytesForTests(); }
    },
    inputs: exported.flatMap((document) => [[document, 100_000, null, null], [document, 400, 6000, null], [document, 100_000, null, 6000]]) as [string, number, number | null, number | null][],
  },
  'goose-program-status': {
    now: '2026-12-24T03:00:00.000Z',
    call: (chunks: string[]) => {
      const parser = new GooseProgramStatusParser();
      return chunks.map((chunk) => parser.parseTelemetry(chunk)?.events ?? []);
    },
    inputs: [
      [[status('state=blocked:kind=permission:app=goose:msg=cnVu')]], [[blocked]], [[status('state=blocked:app=goose')]], [[status('state=blocked:kind=constructor:app=goose')]], [[status('state=blocked:kind=plan')]],
      [[blocked, 'some output', status('state=working:app=goose')]], ...['idle', 'done', 'error', 'clear'].map((state) => [[blocked, status(`state=${state}:app=goose`)]]),
      [[status('state=working'), status('state=idle'), status('state=done'), 'plain', '\x1b[32mcolored\x1b[0m']], ...[1, 3, 8, 20, blocked.length - 1].map((cut) => [[`before ${blocked.slice(0, cut)}`, `${blocked.slice(cut)} after`]]),
      [[`${status('state=blocked:kind=permission', '\x07')}x${status('state=working', '\x07')}`]], [[`\x1b]7501;state=blocked:msg=${'A'.repeat(5000)}`, blocked]], [[`\x1b]7501;state=blocked:msg=${'A'.repeat(4000)}`, '\x07']],
    ] as [string[]][],
  },
  'goose-cleanup': {
    call: cleanGooseTranscript,
    inputs: [[''], [SCROLLBACK], ['goose is a good name for a bird'], ['  __( O)>  resuming\n   L L     goose is ready\n'], ['━━ 9% 12k/128k x\n━╌ 100% 1/2 \n9% 1/2'], [' \\____) \n\\___)\nL L goose is ready\nLL goose is ready']] as [string][],
  },
  'goose-version': {
    call: parseGooseVersion,
    inputs: ['', '1.57.0', ' goose 1.57.0\n', 'goose-cli v1.2.3-beta.1+5 extra', 'Goose 2', 'v1.57.0', '1.57', 'goose version 1.0', 'goose  \uFEFF1.0', 'pressly goose version: v3.1.0', 'goose version:v3.24.1', '1.2.3é', 'x 1.2.3', 'goose 1\n2.3.4'].map((raw): [string] => [raw]),
  },
};
