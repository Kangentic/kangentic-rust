// What the adapter reads from OpenCode's database, and what it writes there when a project moves.
import rows245 from '../../../../../../../tests/fixtures/opencode-2.4.5-session-rows.json';
import { migrateOpenCodeProjectData } from '../../../../../../../src/main/agent/adapters/opencode/project-relocation';
import {
  OpenCodeSessionHistoryParser, __resetSchemaCanaryForTests, openCodeCredentialCount, openCodeSessionRowPresence, verifyOpenCodeSchemaOnce,
} from '../../../../../../../src/main/agent/adapters/opencode/session-history-parser';
import { readOpenCodeSubagentUsageAtPath, statOpenCodeSubagentsAtPath } from '../../../../../../../src/main/agent/adapters/opencode/subagent-usage';
import { readOpenCodeTailAtPath, readOpenCodeTranscriptPage, readOpenCodeTranscriptWindowAtPath, storeOf } from '../../../../../../../src/main/agent/adapters/opencode/transcript-parser';
import { readOpenCodeToolCountsAtPath, readOpenCodeToolResultTokensAtPath, readOpenCodeTranscriptUsageAtPath } from '../../../../../../../src/main/agent/adapters/opencode/transcript-usage';
import { setParseWindowBytesForTests } from '../../../../../../../src/main/agent/shared/transcript-truncation';
import type { TranscriptEntry } from '../../../../../../../src/shared/types';
import { insert, withStore, withStoreLater } from './database';
import type { SqlValue } from './database';
import { entriesInOrder } from './key-order';

const DB = '/opencode/opencode.db';
const files = { [DB]: '' };
const S = 'ses_main';

// A tool call without an input has none here and `null` in the port. The app shows the two alike.
const shown = (entries: TranscriptEntry[]) => entriesInOrder(entries).map((entry) => (entry.kind === 'assistant'
  ? { ...entry, blocks: entry.blocks.map((block) => (block.type === 'tool_use' ? { ...block, input: block.input ?? null } : block)) }
  : entry));

const V1 = [
  'CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL, title TEXT, time_created INTEGER NOT NULL)',
  'CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL)',
  'CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL)',
];
const V2 = [
  'CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, agent TEXT, time_created INTEGER NOT NULL)',
  'CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL)',
];
const V2_PARTS = 'CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL, type TEXT NOT NULL, call_id TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL)';

const json = (data: unknown) => (typeof data === 'string' ? data : JSON.stringify(data));
const session = (id: string, parent: string | null, at: number, directory = '/repo') => insert('session', { id, parent_id: parent, directory, time_created: at });
const session2 = (id: string, parent: string | null, at: number, directory: string | null = '/repo') => insert('session_v2', { id, parent_id: parent, directory, time_created: at });
const message = (id: string, at: number, data: unknown, owner = S) => insert('message', { id, session_id: owner, time_created: at, time_updated: at + 5, data: json(data) });
const part = (id: string, messageId: string, at: number, data: unknown, owner = S) => insert('part', { id, message_id: messageId, session_id: owner, time_created: at, time_updated: at + 7, data: json(data) });
const message2 = (id: string, type: string, seq: number, at: number, data: unknown, owner = S) => insert('session_message', { id, session_id: owner, type, seq, time_created: at, time_updated: at + 5, data: json(data) });
const part2 = (messageId: string, ordinal: number, type: string, at: number, data: unknown, callId: string | null = null, owner = S) => insert('session_part', { message_id: messageId, session_id: owner, ordinal, type, call_id: callId, time_created: at, time_updated: at + 7, data: json(data) });

const tokens = (input: unknown, output: unknown, reasoning: unknown = 0, read: unknown = 0, write: unknown = 0) => ({ input, output, reasoning, cache: { read, write } });
const tool = (callID: unknown, name: unknown, state: unknown) => ({ type: 'tool', callID, tool: name, state });
const tool2 = (id: unknown, name: unknown, state: unknown) => ({ type: 'tool', id, name, state });
const text = (value: string) => ({ type: 'text', text: value });

const v1Rows = [
  message('msg_user', 1000, { role: 'user' }), part('prt_00', 'msg_user', 1000, text('Fix the login redirect. é🚀')),
  message('msg_a1', 2000, { role: 'assistant', modelID: 'claude-sonnet-4-5', tokens: tokens(1200, 300, 50, 8000, 400) }),
  part('prt_01', 'msg_a1', 2000, { type: 'step-start' }), part('prt_02', 'msg_a1', 2001, { type: 'reasoning', text: 'The redirect drops the query.' }), part('prt_03', 'msg_a1', 2002, text('Looking.')),
  part('prt_04', 'msg_a1', 2100, tool('call_1', 'bash', { status: 'completed', input: { command: 'ls' }, output: 'a'.repeat(401) })),
  message('msg_a0', 2000, { role: 'assistant', tokens: tokens(0, 0) }), part('prt_05', 'msg_a0', 2000, text('Same time, earlier id.')),
  message('msg_a2', 5000, { role: 'assistant', tokens: tokens(600, 900, 0, 9600, 200) }),
  part('prt_06', 'msg_a2', 5100, tool('call_2', 'edit', { status: 'completed', input: { filePath: '/repo/a.ts' }, output: 'é🚀'.repeat(3) })),
  part('prt_08', 'msg_a2', 5200, tool('call_3', 'bash', { status: 'error', error: 'x'.repeat(40) })), part('prt_07', 'msg_a2', 5300, tool('call_3', 'bash', { status: 'completed', output: 'y'.repeat(80) })),
  part('prt_09', 'msg_a2', 5400, tool(7, 'bash', {})), part('prt_10', 'msg_a2', 5400, tool('call_4', null, {})), part('prt_11', 'msg_a2', 5400, tool('call_5', 'Read', {})), part('prt_12', 'msg_a2', 5400, tool('call_6', 'read', { output: 12345 })),
  message('msg_user2', 9000, { role: 'user' }), part('prt_13', 'msg_user2', 9000, text('And the "50%/half" case?')),
  message('msg_a3', 9500, { role: 'assistant', tokens: 5 }), message('msg_a4', 9600, { role: 'user', tokens: tokens(9, 9) }), message('msg_a5', 9700, { role: 'assistant', tokens: tokens('9', -4, 3) }),
];
const v1Other = [message('msg_other', 3000, { role: 'assistant', tokens: tokens(99_999, 99_999) }, 'ses_other'), part('prt_other', 'msg_other', 3000, tool('call_o', 'bash', { output: 'o' }), 'ses_other')];
const v1 = [...V1, session(S, null, 1000), session('ses_other', null, 900), ...v1Rows, ...v1Other];

const v2Rows = [
  message2('msg_1', 'user', 1, 1000, { text: 'Which file holds the router?', time: { created: 1000 } }),
  message2('msg_2', 'assistant', 2, 2000, { agent: 'build', model: { id: 'gpt-5', providerID: 'openai' }, tokens: tokens(100, 20, 5, 1000, 10), content: [
    text('Looking.'), tool2('call_1', 'grep', { status: 'completed', input: { pattern: 'router' }, content: [text('é🚀'.repeat(3)), { type: 'image' }, null, text('b')] }), tool2('call_2', 'read', { status: 'error', error: { message: 'gone' } }),
    tool2('call_2b', 'read', { status: 'error', error: 'denied' }), tool2(5, 'read', {}), tool2('call_x', 5, {}), 'text', tool2('call_3', 'read', null),
  ] }),
  message2('msg_3', 'assistant', 3, 3000, { content: [], tokens: tokens(0, 0) }), message2('msg_4', 'assistant', 4, 3500, { content: 'text' }), message2('msg_5', 'assistant', 5, 3600, '{not json'),
  message2('msg_6', 'user', 6, 4000, { text: 'Go on.' }), message2('msg_7', 'assistant', 7, 5000, { tokens: tokens(40, 4), model: { id: 'gpt-5' }, time: { created: 5000 } }),
];
const v2PartRows = [
  part2('msg_7', 1, 'text', 5000, { text: 'Two parts.' }), part2('msg_7', 0, 'reasoning', 5000, { text: 'Hm.' }),
  part2('msg_7', 3, 'tool', 5200, tool2('call_5', 'shell', { status: 'completed', input: { command: 'ls' }, content: [text('é🚀'.repeat(3)), { type: 'image' }, text('bb')] }), 'call_5'),
  part2('msg_7', 2, 'tool', 5100, tool2('call_4', 'shell', { status: 'completed', output: 'z'.repeat(9) })), part2('msg_7', 4, 'tool', 5300, tool2('inner', 'edit', { status: 'error', error: 'broken' }), 'call_6'),
  part2('msg_7', 5, 'tool', 5400, tool2('call_7', 'Edit', { error: { message: 'why' } }), 'call_7'), part2('msg_7', 6, 'tool', 5500, tool2('call_1', 'grep', { output: 'again' }), 'call_1'), part2('msg_7', 7, 'tool', 5600, '{bad', 'call_8'),
  part2('msg_7', 8, 'tool', 5700, tool2('call_9', 9, {}), 'call_9'), part2('msg_7', 9, 'tool', 5700, tool2('call_10', 'shell', {}), 'call_10'),
  part2('gone', 0, 'tool', 5800, tool2('call_11', 'shell', { output: 'no message' }), 'call_11'),
];
const v2 = [...V2, V2_PARTS, session2(S, null, 1000), ...v2Rows, ...v2PartRows];
const v2Inline = [...V2, session2(S, null, 1000), ...v2Rows];
/** The same database, used by OpenCode 1 and then 2, or the other way round. */
const both = (newest1: number) => [...v1, ...V2, V2_PARTS, ...v2Rows, ...v2PartRows, message('msg_newest', newest1, { role: 'user' }), part('prt_newest', 'msg_newest', newest1, text('newest'))];

/** Its order is neither the order of the ids nor of the times, and a call beside a message comes before one of the same id in a later message. */
const v2Order = [
  ...V2, V2_PARTS, session2(S, null, 1), message2('msg_z', 'user', 1, 9000, { text: 'first' }), message2('msg_b', 'assistant', 2, 100, { content: [text('second')] }), message2('msg_a', 'user', 2, 50, { text: 'tie' }),
  message2('msg_c', 'assistant', 3, 60, { content: [tool2('call_same', 'shell', { output: 'x'.repeat(400) })] }), part2('msg_b', 0, 'tool', 100, tool2('call_same', 'shell', { output: 'x' }), 'call_same'),
];

const real = Object.values(rows245.sessions as Record<string, string>);
type Table = 'session_v2' | 'session_message' | 'session_part';
const realRows = (table: Table) => (rows245[table] as Record<string, unknown>[]).map((row) => insert(table, Object.fromEntries(Object.entries(row).map(([key, value]) => [key, value !== null && typeof value === 'object' ? JSON.stringify(value) : value as SqlValue]))));
const captured = [...V2, V2_PARTS, ...realRows('session_v2'), ...realRows('session_message'), ...realRows('session_part')];

const stores: [string[], string][] = [
  [v1, S], [v2, S], [v2Inline, S], [v2Order, S], [both(9999), S], [both(4000), S], [both(5000), S], [[...both(9999), message2('msg_late', 'user', 8, 99_000, { text: 'Later.' })], S], [[...v1, ...V2], S], [[...V1, ...v2], S], [v1, 'missing'], [V1, S], [[], S],
  [V1.slice(0, 2).concat(v1Rows.filter((row) => row.startsWith('INSERT INTO message'))), S], [['CREATE TABLE message (id TEXT)'], S], ...real.map((id): [string[], string] => [captured, id]),
];

const cursors = [undefined, '', 'o:end', 'o:2000:msg_a1', 'o:2000:msg_a0', 'o:2000:msg_a9', 'o:9700:msg_a5', 'o:-5:x', 'o:2000', 'o:x:msg_a1', 'o:2000:%', 'o:2000:msg%5Fa1', 'x:2000:msg_a1', 'o:2:msg_2', 'o:7:msg_7'];
const pages = [
  ...cursors.flatMap((cursor) => ['before', 'after'].flatMap((direction) => [1, 700, 100_000].map((maxBytes) => ({ direction, cursor, maxBytes })))),
  ...[undefined, 0, 1, 300, 900, 9000].flatMap((position) => [1, 600, 100_000].map((maxBytes) => ({ position, maxBytes }))),
  ...[0, 1, 500, 99_999].flatMap((untilPosition) => [{ direction: 'after', cursor: 'o:2000:msg_a0', maxBytes: 100_000, untilPosition }, { position: 600, maxBytes: 400, untilPosition }]),
  ...['', 'opencode:other', 'opencode:msg_user', 'opencode:msg_1'].map((sourceToken) => ({ direction: 'before', cursor: 'o:end', maxBytes: 300, sourceToken })),
];
type PageRequest = Parameters<typeof readOpenCodeTranscriptPage>[2];
const oddId = [...V1, message('msg: a/%é', 1, { role: 'user' }), part('p1', 'msg: a/%é', 1, text('odd id')), message('msg_b', 2, { role: 'user' }), part('p2', 'msg_b', 2, text('next'))];

const windows: [number | null, number | null][] = [[null, null], [2050, null], [null, 5200], [5100, 5300], [5600, 5600], [99_999, null]];

const spawned = (callID: unknown, type: unknown, child: unknown) => tool(callID, 'task', { status: 'completed', input: { subagent_type: type }, metadata: { sessionId: child } });
const spawned2 = (id: unknown, name: string, input: unknown, metadata: unknown) => tool2(id, name, { status: 'completed', input, metadata });
const subagents1 = [
  ...V1, session(S, null, 1000), session('child', S, 2000), session('later', S, 3000), session('grand', 'child', 2500), session('alone', null, 1),
  message('m_root', 1100, { role: 'assistant', tokens: tokens(100, 10) }), part('p_root', 'm_root', 1200, spawned('call_root', 'explore', 'child')), part('p_failed', 'm_root', 1210, spawned('call_failed', 'explore', null)), part('p_empty', 'm_root', 1220, spawned('call_empty', 'x', '')), part('p_number', 'm_root', 1230, spawned(5, 'x', 'later')),
  message('m_child_u', 2050, { role: 'user', tokens: tokens(5, 5) }, 'child'), message('m_child_1', 2100, { role: 'assistant', mode: 'explore', modelID: 'claude-haiku-4-5', time: { created: 2099 }, tokens: tokens(500, 50, 1, 1000, 20) }, 'child'),
  part('p_child', 'm_child_1', 2200, spawned('call_child', null, 'grand'), 'child'), message('m_child_2', 2700, { role: 'assistant', tokens: tokens(0, 0) }, 'child'), message('m_child_3', 2800, '{bad', 'child'),
  message('m_grand', 3100, { role: 'assistant', mode: 'general', tokens: tokens(80, 8) }, 'grand'), message('m_later', 3200, { role: 'assistant', tokens: tokens(1, 1) }, 'later'),
];
const subagents2 = (withParts: boolean) => [
  ...V2, ...(withParts ? [V2_PARTS] : []), session2(S, null, 1000), session2('child', S, 2000), session2('second', S, 2100),
  message2('m_root', 'assistant', 1, 1100, { tokens: tokens(9, 9), content: [spawned2('call_inline', 'subagent', { agent: 'explore' }, { sessionID: 'child' }), spawned2('call_old', 'task', { subagent_type: 'general' }, { sessionId: 'second' }), tool2('call_bash', 'bash', {})] }),
  message2('m_root_2', 'assistant', 2, 1200, { content: 'text' }), message2('m_root_3', 'assistant', 3, 1300, '{bad'),
  message2('m_child', 'assistant', 1, 2100, { agent: 'build', model: { id: 'gpt-5' }, time: { created: 2098 }, tokens: tokens(7, 3) }, 'child'), message2('m_child_u', 'user', 2, 2200, { text: 'x', tokens: tokens(7, 3) }, 'child'),
  message2('m_second', 'assistant', 1, 2300, { agent: 'plan', model: 'text', tokens: tokens(2, 2) }, 'second'),
  ...(withParts ? [part2('m_child', 0, 'tool', 2150, spawned2('call_part', 'subagent', { agent: 'deep' }, { sessionID: 'nested' }), 'call_part', 'child'), session2('nested', 'child', 2400), message2('m_nested', 'assistant', 1, 2500, { agent: 'x', tokens: tokens(4, 4) }, 'nested')] : []),
];
const chain = [...V1, session(S, null, 0), ...Array.from({ length: 10 }, (_, index) => [session(`c${index + 1}`, index === 0 ? S : `c${index}`, index + 1), message(`m${index + 1}`, 100 + index, { role: 'assistant', tokens: tokens(1, 1) }, `c${index + 1}`)]).flat()];
const circle = [...V1, session(S, 'child', 0), session('child', S, 1), message('m', 1, { role: 'assistant', tokens: tokens(1, 1) }, 'child')];
const siblings = [
  ...V1, session(S, null, 0), session('zz', S, 10), session('aa', S, 20), message('m_zz', 11, { role: 'assistant', tokens: tokens(1, 1) }, 'zz'), message('m_aa', 21, { role: 'assistant', tokens: tokens(2, 2) }, 'aa'),
  message('m_root', 5, { role: 'assistant' }), part('p_1', 'm_root', 6, spawned('call_first', 'explore', 'zz')), part('p_2', 'm_root', 7, spawned('call_retry', 'general', 'zz')),
];
const inBothTables = [...V1, ...V2, session(S, null, 0), session('dup', S, 1), session2('dup', S, 1), message('m_dup', 2, { role: 'assistant', tokens: tokens(1, 1) }, 'dup')];
const families: [string[], string][] = [
  [siblings, S], [inBothTables, S],
  [subagents1, S], [subagents1, 'child'], [subagents1, 'alone'], [subagents2(true), S], [subagents2(false), S], [chain, S], [circle, S], [[], S], [['CREATE TABLE session (id TEXT)'], S], [[...subagents1, ...V2, session2('v2_child', S, 1), message2('m_v2', 'assistant', 1, 1, { tokens: tokens(6, 6) }, 'v2_child')], S],
  [[...V1, session(S, null, 0), session('child', S, 1), message('m', 1, { role: 'assistant', tokens: tokens(1, 1) }, 'child'), part('p', 'm', 1, '{bad', 'child')], S], ...real.map((id): [string[], string] => [captured, id]),
];

const AT = Date.parse('2026-12-24T03:00:00.000Z');
const sessionTable = 'CREATE TABLE session (id TEXT, directory TEXT, time_created INTEGER)';
const plain = (id: string, at: number, directory: string | null = '/repo') => insert('session', { id, directory, time_created: AT + at });
type Capture = { sql: string[]; cwd?: string; maxAttempts?: number; stopAfter?: number; later?: [number, string][] };
const captures: Capture[] = [
  { sql: [sessionTable, plain('found', 100)] }, { sql: [sessionTable, plain('old', -5001), plain('early', -5000)] }, { sql: [sessionTable, plain('late', 30_001)], maxAttempts: 2 }, { sql: [sessionTable, plain('last', 30_000)] },
  { sql: [sessionTable, plain('first', 100), plain('second', 200), plain('other', 300, '/other')] }, { sql: [sessionTable, plain('slash', 1, '/repo/'), plain('case', 2, '/REPO')] }, { sql: [sessionTable, plain('dots', 1, '/x/../repo//')], cwd: '/repo/' }, { sql: [sessionTable, plain('x', 1)], maxAttempts: 0 },
  { sql: [...V1, session('child', 'root', AT + 5), session('root', null, AT + 1)] }, { sql: [...V1, ...V2, session('one', null, AT + 5), session2('two', null, AT + 5)] }, { sql: [...V1, ...V2, session('one', null, AT + 6), session2('two', null, AT + 5)] },
  { sql: ['CREATE TABLE session_v2 (id TEXT)', sessionTable, plain('beside', 1)] },
  { sql: [sessionTable], later: [[700, plain('soon', 700)]] }, { sql: [sessionTable], later: [[19_500, plain('slow', 19_500)]] }, { sql: [sessionTable], later: [[29_900, plain('edge', 29_900)]] }, { sql: [sessionTable], later: [[31_500, plain('row_late', 29_000)]] }, { sql: [sessionTable], later: [[32_100, plain('too_late', 29_000)]] },
  { sql: [sessionTable, plain('older', 1, null), plain('newer', 100.5)] }, { sql: [sessionTable, plain('older', 1), plain('newer', 100, null)], maxAttempts: 1 },
  { sql: [sessionTable] }, { sql: [sessionTable], stopAfter: 3 }, { sql: [], maxAttempts: 2 }, { sql: [], maxAttempts: 2, later: [[400, sessionTable], [450, plain('made', 450)]] },
];

const parts = (...columns: string[]) => `CREATE TABLE session_part (${columns.join(', ')})`;
const schemas = [
  [], [sessionTable], ['CREATE TABLE session (id TEXT)'], ['CREATE TABLE session (id TEXT, time_created INTEGER)'], ['CREATE TABLE session (other TEXT)'], ['CREATE TABLE session_v2 (id TEXT, directory TEXT)'], [sessionTable, 'CREATE TABLE session_v2 (id TEXT)'],
  ['CREATE TABLE session_v2 (id TEXT, title TEXT)', 'CREATE TABLE session (id TEXT)'], V2, [...V2, V2_PARTS], [...V2, parts('message_id', 'data')], [parts('message_id', 'data')], [sessionTable, parts('message_id', 'session_id', 'ordinal', 'type', 'call_id', 'time_created', 'body')],
];

type Evidence = [string[], string, number | null, string[]];
const evidence: Evidence[] = [
  [[sessionTable, plain('a', 0)], '/repo', null, []], [[sessionTable, plain('a', 0)], '/repo', AT, []], [[sessionTable, plain('a', -1000)], '/repo', AT, []], [[sessionTable, plain('a', -1001)], '/repo', AT, []], [[sessionTable, plain('a', 9_000_000)], '/repo/', AT, []],
  [[sessionTable, plain('a', 0)], '/repo', AT, ['a']], [[sessionTable, plain('a', 0), plain('b', 1)], '/repo', AT, ['a']], [[sessionTable, plain('a', 0, '/other')], '/repo', AT, []], [[sessionTable], '/repo', AT, []], [[], '/repo', AT, []],
  [[...V1, session('child', 'root', AT)], '/repo', AT, []], [['CREATE TABLE session_v2 (id TEXT)', sessionTable], '/repo', AT, []], [['CREATE TABLE session_v2 (id TEXT)', sessionTable, plain('a', 0)], '/repo', AT, []], [['CREATE TABLE session (id TEXT)'], '/repo', AT, []],
  [[sessionTable, plain('nowhere', 1, null), plain('a', 100)], '/repo', AT, []], [[sessionTable, plain('nowhere', 100, null), plain('a', 1.5)], '/repo', AT, ['nowhere']],
];

const presence: [string[], string][] = [[V1, 'a'], [[], 'a'], [[...V1, session('a', null, 1)], 'a'], [[...V1, session('b', null, 1)], 'a'], [[...V1, ...V2, session2('a', null, 1)], 'a'], [[...V1, ...V2, session('a', null, 1), session2('b', null, 1)], 'a'], [['CREATE TABLE session (name TEXT)'], 'a'], [['CREATE TABLE session_v2 (name TEXT)', ...V1, session('a', null, 1)], 'a']];

const relocated = (old: string, separator: string) => {
  const inside = [old, '.kangentic', 'worktrees', 'feat-x'].join(separator);
  const values = [old, inside, `${old}2`, old.replaceAll('\\', '/'), inside.replaceAll('\\', '/'), old.toUpperCase(), '', 'relative', '/elsewhere', `${old}${separator}`, `${old}/sub\\deeper`];
  const table = (name: string, columns: string[], unique = '') => [`CREATE TABLE ${name} (id TEXT PRIMARY KEY, ${columns.map((column) => `${column} TEXT${unique}`).join(', ')})`, ...values.map((value, index) => insert(name, { id: `${name}${index}`, ...Object.fromEntries(columns.map((column) => [column, value])) }))];
  return { values, all: [...table('session', ['directory', 'path']), ...table('session_v2', ['directory', 'path']), ...table('project', ['worktree']), ...table('project_directory', ['directory']), ...table('worktree', ['directory']), ...table('unrelated', ['directory'])], some: [...table('session', ['directory']), insert('session', { id: 'null', directory: null }), ...table('project', ['name'])] };
};
const TABLES = ['session', 'session_v2', 'project', 'project_directory', 'worktree', 'unrelated'];
async function relocate(db: string, sql: string[], from: string, to: string) {
  return withStoreLater(sql, async (database) => {
    const warn = console.warn;
    console.warn = () => undefined;
    try { await migrateOpenCodeProjectData(from, to, db); } finally { console.warn = warn; }
    const tables = TABLES.filter((name) => database.prepare('SELECT 1 FROM sqlite_master WHERE name = ?').get(name));
    return tables.map((name) => [name, database.prepare(`SELECT * FROM ${name} ORDER BY id`).raw().all()]);
  });
}
const moves = (old: string, next: string, separator: string): [string[], string, string][] => {
  const { all, some } = relocated(old, separator);
  const taken = ['CREATE TABLE worktree (id TEXT PRIMARY KEY, directory TEXT UNIQUE)', insert('worktree', { id: 'a', directory: old }), insert('worktree', { id: 'b', directory: next }), insert('worktree', { id: 'c', directory: `${old}${separator}sub` })];
  return [[all, old, next], [some, old, next], [taken, old, next], [[], old, next], [all, old, old], [some, `${old}${separator}`, next],
    [['CREATE TABLE session (id TEXT, directory TEXT)', insert('session', { id: 'a', directory: old }), "INSERT INTO session VALUES ('b', CAST(X'2F656C73652FFF' AS TEXT))"], old, next], [['CREATE TABLE session (id TEXT, directory)', insert('session', { id: 'a', directory: old }), insert('session', { id: 'b', directory: 5 })], old, next]];
};

export default {
  'opencode-store-kinds': {
    call: (sql: string[], id: string) => withStoreLater(sql, async (database) => { try { return storeOf(database as never, id); } catch { return null; } }), inputs: stores,
  },
  'opencode-tail': {
    files,
    call: (sql: string[], id: string, windowBytes: number) => withStore(sql, () => {
      setParseWindowBytesForTests(windowBytes);
      try {
        const { entries, totalPosition } = readOpenCodeTailAtPath(DB, id);
        return { entries: shown(entries), totalPosition };
      } finally { setParseWindowBytesForTests(); }
    }),
    inputs: stores.flatMap(([sql, id]) => [1, 700, 1_000_000].map((size): [string[], string, number] => [sql, id, size])),
  },
  'opencode-windows': {
    files,
    call: (sql: string[], id: string, spans: [number, number][]) => withStore(sql, () => spans.map(([start, size]) => { const read = readOpenCodeTranscriptWindowAtPath(DB, id, start, size); return { ...read, entries: shown(read.entries) }; })),
    inputs: [[v1, S], [v2, S], [v2Order, S], [v1, 'missing'], [[], S]].map(([sql, id]) => [sql, id, [0, 1, 60, 700, 99_999].flatMap((start) => [0, 1, 600, 1_000_000].map((size) => [start, size]))]) as [string[], string, [number, number][]][],
  },
  'opencode-pages': {
    files,
    call: (sql: string[], id: string, requests: PageRequest[]) => withStore(sql, () => requests.map((request) => {
      const read = readOpenCodeTranscriptPage(DB, id, request);
      return read.status === 'ok' ? { ...read, page: { ...read.page, entries: shown(read.page.entries) } } : read;
    })),
    inputs: [[v1, S, pages], [v2, S, pages], [v2Order, S, pages], [v1, 'missing', pages.slice(0, 1)], [[], S, pages.slice(0, 1)], [['CREATE TABLE message (id TEXT)'], S, pages.slice(0, 1)],
      [oddId, S, ['o:1:msg%3A%20a%2F%25%C3%A9', 'o:2:msg_b'].flatMap((cursor) => ['before', 'after'].map((direction) => ({ direction, cursor, maxBytes: 1 })))]] as [string[], string, PageRequest[]][],
  },
  'opencode-usage': { files, call: (sql: string[], id: string) => withStore(sql, () => readOpenCodeTranscriptUsageAtPath(DB, id)), inputs: stores },
  'opencode-tool-counts': {
    files,
    call: (sql: string[], id: string, sinceMs: number | null, untilMs: number | null) => withStore(sql, () => [readOpenCodeToolCountsAtPath(DB, id, { sinceMs, untilMs }), readOpenCodeToolResultTokensAtPath(DB, id, { sinceMs, untilMs })]),
    inputs: [...stores.map(([sql, id]) => [sql, id, null, null]), ...[v1, v2].flatMap((sql) => windows.map((window) => [sql, S, ...window]))] as [string[], string, number | null, number | null][],
  },
  'opencode-subagents': { files, call: (sql: string[], id: string) => withStore(sql, () => { const { sourcePath, ...usage } = readOpenCodeSubagentUsageAtPath(DB, id); return [statOpenCodeSubagentsAtPath(DB, id), usage, sourcePath === DB]; }), inputs: families },
  'opencode-capture': {
    files, platform: 'linux',
    call: (capture: Capture) => withStoreLater(capture.sql, async (database) => {
      let waited = 0;
      let asked = 0;
      const later = [...(capture.later ?? [])];
      const warn = console.warn;
      console.warn = () => undefined;
      try {
        const id = await OpenCodeSessionHistoryParser.captureSessionIdFromFilesystem({
          spawnedAt: new Date(AT), cwd: capture.cwd ?? '/repo', maxAttempts: capture.maxAttempts, store: { dbPath: DB, logTag: 'opencode', verifiedAgainst: 'x' },
          shouldContinue: () => { asked += 1; return capture.stopAfter === undefined || asked < capture.stopAfter; },
          sleep: async (milliseconds) => { waited += milliseconds; while (later.length > 0 && later[0][0] <= waited) database.exec(later.shift()![1]); },
        });
        return { id, waited };
      } finally { console.warn = warn; }
    }),
    inputs: captures.map((capture) => [capture]) as [Capture][],
  },
  'opencode-schema': {
    platform: 'linux',
    call: (sql: string[], version: string | null) => withStoreLater(sql, async (database) => {
      const warned: string[] = [];
      const warn = console.warn;
      console.warn = (line: string) => { warned.push(line); };
      __resetSchemaCanaryForTests();
      try {
        const store = { dbPath: '/data/kilo/kilo.db', logTag: 'kilo', verifiedAgainst: '7.0' };
        for (let time = 0; time < 2; time += 1) verifyOpenCodeSchemaOnce(database as never, () => version, store);
      } finally { console.warn = warn; }
      return warned;
    }),
    inputs: [...schemas.map((sql) => [sql, null]), [schemas[0], '2.4.5'], [schemas[10], '2.4.5'], [schemas[0], '']] as [string[], string | null][],
  },
  'opencode-evidence': {
    files, platform: 'linux',
    call: (sql: string[], cwd: string, at: number | null, claimed: string[]) => withStoreLater(sql, () => OpenCodeSessionHistoryParser.storeEvidence({ cwd, spawnedAt: at === null ? undefined : new Date(at), claimedSessionIds: new Set(claimed), dbPath: DB })),
    inputs: evidence,
  },
  'opencode-presence': {
    files,
    call: (sql: string[], id: string) => withStoreLater(sql, async () => [openCodeSessionRowPresence(DB, id), await OpenCodeSessionHistoryParser.locate({ agentSessionId: id, cwd: '/repo', dbPath: DB }) === DB]),
    inputs: presence,
  },
  'opencode-credentials': { files, call: (sql: string[]) => withStore(sql, () => openCodeCredentialCount(DB)), inputs: [[[]], [['CREATE TABLE credential (id TEXT)']], [['CREATE TABLE credential (id TEXT)', "INSERT INTO credential VALUES ('a'), ('b')"]]] as [string[]][] },
  'opencode-relocation-linux': { files, platform: 'linux', call: (sql: string[], from: string, to: string) => relocate(DB, sql, from, to), inputs: moves('/projects/old-app', '/projects/new-app', '/') },
  'opencode-relocation-win32': { files: { 'C:/opencode/opencode.db': '' }, platform: 'win32', call: (sql: string[], from: string, to: string) => relocate('C:/opencode/opencode.db', sql, from, to), inputs: moves('C:\\Projects\\old-app', 'D:\\new-app', '\\') },
};
