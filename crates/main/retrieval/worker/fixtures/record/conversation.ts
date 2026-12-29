// How a transcript is cut, the ledger of what each turn used, and the search of the Command Terminals.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { searchCommandTerminalConversations } from '../../../../../../src/main/retrieval/conversation/command-terminal-search';
import {
  ConversationUsageStore, extractTurnSpawnLinks, extractTurnUsageRecords,
} from '../../../../../../src/main/retrieval/conversation/conversation-usage-store';
import { chunkTranscript } from '../../../../../../src/main/retrieval/conversation/transcript-chunker';

type Json = unknown;
type Step = [string, ...Json[]];

const T = '2026-12-01T00:00:00.000Z';
const LATER = '2026-12-02T00:00:00.000Z';

const several = <Item>(count: number, make: (index: number) => Item) => Array.from({ length: count }, (_, index) => make(index));
const literal = (value: Json) => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
const insert = (table: string, row: Record<string, Json>) => `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`;

// The transcripts.
const user = (uuid: string, text: string, ts = 1000) => ({ kind: 'user', uuid, ts, text });
const assistant = (uuid: string, blocks: Json[], ts = 2000, more = {}) => ({ kind: 'assistant', uuid, ts, ...more, blocks });
const said = (text: string) => ({ type: 'text', text });
const thought = (text: string) => ({ type: 'thinking', text });
const called = (name: string, input: Json, id = 'call-1') => ({ type: 'tool_use', id, name, input });
const answered = (uuid: string, content: string, more = {}) => ({ kind: 'tool_result', uuid, ts: 3000, toolUseId: 'call-1', content, ...more });
const system = (uuid: string, subtype: string, text: string) => ({ kind: 'system', uuid, ts: 4000, subtype, text });

const words = (count: number, word = 'word') => several(count, (index) => `${word}${index}`).join(' ');
const sentence = (index: number, length: number) => `Sentence ${index} ${'x'.repeat(length)}.`;

const transcripts: Json[][] = [
  [],
  [user('u1', 'Hello')],
  [user('u1', '  \n\t ')],
  [user('u1', '\ufeff caf\u00e9 \u{1f600} \ufeff')],
  [user('u1', 'one'), assistant('a1', [said('two'), thought('three'), called('Read', { file_path: '/a b', limit: 1.5, list: [1, null, true] })]), answered('r1', 'four'), system('s1', 'compaction', 'five')],
  [user('u1', 'one'), assistant('a1', [said('two')])],
  [user('u1', 'one'), user('u2', 'two', 1500), assistant('a1', [said('three')])],
  [user('u1', 'one'), assistant('a1', [said('two')]), assistant('a2', [said('three')]), answered('r1', 'x'), answered('r2', 'y')],
  // Tool calls and their answers.
  [assistant('a1', [called('Bash', 'ls  -la\n\n  /tmp'), called('Empty', {}), called('Nothing', null), called('Blank', ''), called('Spaces', ' \n '), called('', { a: 1 }), called('', '')])],
  [assistant('a1', [called('Write', { content: 'x'.repeat(300) })])],
  [assistant('a1', [called('Write', 'y'.repeat(200)), called('Write', 'y'.repeat(201))])],
  [assistant('a1', [called('Write', `${'z'.repeat(199)}\u{1f600}tail`)])],
  [assistant('a1', [called('Order', { b: 1, 2: 'two', a: 'q"uote', 1: 'one' })])],
  [answered('r1', '\u001b[31mred\u001b[0m\r\nnext\u0007'), answered('r2', 'bad', { isError: true }), answered('r3', 'fine', { isError: false })],
  [answered('r1', 'c'.repeat(401)), answered('r2', `${'d'.repeat(399)}\u{1f600}`), answered('r3', `${' '.repeat(400)}late`)],
  [system('s1', 'command', '/clear'), system('s2', 'command_output', 'done'), system('s3', 'session_boundary', 'new'), system('s4', 'truncated', 'cut'), system('s5', 'other', 'odd'), system('s6', 'command', ' ')],
  // Kinds and blocks nothing knows.
  [{ kind: 'later', uuid: 'x', ts: 1, text: 'new' }, assistant('a1', [{ type: 'image', text: 'pixels' }, said('seen')])],
  // Where a piece ends.
  several(12, (index) => user(`u${index}`, words(20), 1000 + index)),
  several(3, (index) => user(`u${index}`, 'p'.repeat(800), 1000 + index)),
  [user('u1', 'a'.repeat(1590)), user('u2', 'b'.repeat(40))],
  [user('u1', 'a'.repeat(1594)), user('u2', 'b'.repeat(40))],
  [user('u1', 'a'.repeat(1700)), user('u2', 'b'.repeat(40))],
  [user('u1', 'a'.repeat(1880)), user('u2', 'b'.repeat(40))],
  [user('u1', 'a'.repeat(1800)), user('u2', 'b'.repeat(100))],
  [user('u1', 'a'.repeat(1800)), user('u2', 'b'.repeat(300))],
  [user('u1', 'a'.repeat(200)), user('u2', 'b'.repeat(1800))],
  [user('u1', 'a'.repeat(300)), user('u2', 'b'.repeat(1800))],
  [user('u1', 'a'.repeat(1700)), assistant('a1', [said('short')])],
  [user('u1', 'a'.repeat(800)), assistant('a1', [said('c'.repeat(900))]), answered('r1', 'x')],
  // What is too long for one piece.
  [user('u1', 'a'.repeat(1914))],
  [user('u1', 'a'.repeat(1915))],
  [user('u1', 'q'.repeat(6000))],
  [user('u1', `${'q'.repeat(1913)}\u{1f600}${'q'.repeat(1913)}\u{1f600}${'q'.repeat(500)}`)],
  [user('u1', several(5, (index) => `Paragraph ${index} ${words(120)}`).join('\n\n'))],
  [user('u1', several(4, (index) => `Paragraph ${index} ${words(150)}`).join('\n\n\n \n\n'))],
  [user('u1', several(4, (index) => `Paragraph ${index} ${words(150)}`).join('\n\n \t \n\n'))],
  [user('u1', several(4, (index) => `Paragraph ${index} ${words(150)}`).join('\r\n\r\n'))],
  [user('u1', several(30, (index) => sentence(index, 100)).join(' '))],
  [user('u1', several(30, (index) => sentence(index, 100)).join('  \n\t'))],
  [user('u1', `Wait... What?! ${several(20, (index) => sentence(index, 200)).join(' ')}   `)],
  [user('u1', `${sentence(1, 2500)} ${sentence(2, 50)} ${sentence(3, 2500)}`)],
  [user('u1', `3.14 is.not a stop.${'v'.repeat(1890)}. End`)],
  [user('u1', `${'caf\u00e9 \u4f60\u597d. '.repeat(400)}`)],
  [assistant('a1', [thought(several(3, () => words(200)).join('\n\n'))]), user('u1', 'after')],
];

// The ledger.
const usage = (inputTokens: number, outputTokens = 1, cacheCreationInputTokens = 2, cacheReadInputTokens = 3) => ({ inputTokens, outputTokens, cacheCreationInputTokens, cacheReadInputTokens });
const turn = (turnUuid: string, ts: number | null, model: string | null, used = usage(10), more = {}) => ({ turnUuid, ts, model, usage: used, ...more });
const sub = (turnUuid: string, subagentId: string, agentType: string | null, spawnDepth: number | null, parentToolUseId: string | null, ts: number | null = 5000, used = usage(10)) => turn(turnUuid, ts, 'opus', used, { subagentId, agentType, spawnDepth, parentToolUseId });
const owner = (task: string | null, session: string | null = 's1', agentSession: string | null = 'c1') => ({ agentSessionId: agentSession, sessionId: session, taskId: task });
const cost = (session: string, usd: number, startedAt: string) => insert('usage_history', { session_record_id: session, session_started_at: startedAt, total_cost_usd: usd, recorded_at: T });

const readings = (tasks: string[]): Step[] => [
  ...tasks.flatMap((task): Step[] => [['forTask', task], ['conversations', task], ['fanOuts', task], ['byType', null, null, task]]),
  ['earliest'], ['rows'],
];

const ledgers: Step[][] = [
  [['turns', owner('t1'), [], T], ['links', [], T], ['forTurns', []], ...readings(['t1'])],
  // One turn, again, changed, and with another owner.
  [
    ['turns', owner('t1'), [turn('a', 1000, 'opus'), turn('b', null, null), turn('c', 500.5, 'opus', usage(1.5, 0, 0, 0))], T], ['rows'],
    ['turns', owner('t1'), [turn('a', 1000, 'opus')], LATER], ['rows'],
    ['turns', owner('t1'), [turn('a', 1000, 'opus', usage(11))], LATER], ['rows'],
    ['turns', owner('t2', 's2', 'c2'), [turn('a', 1000, 'opus', usage(11)), turn('b', null, 'haiku')], LATER],
    ...readings(['t1', 't2']), ['forSession', 's1'], ['forSession', 's2'], ['forSession', 'none'], ['forTurns', ['a', 'c', 'zz']],
  ],
  [['turns', owner(null, null, null), [turn('a', 1, 'opus')], T], ...readings(['t1'])],
  [['turns', owner('t1'), several(401, (index) => turn(`turn-${index}`, index, 'opus')), T], ['count'], ['conversations', 't1']],
  [['links', several(401, (index) => ({ toolUseId: `call-${index}`, turnUuid: `turn-${index}` })), T], ['count']],
  // Models that are no model, and turns without tokens.
  [
    ['turns', owner('t1'), [turn('a', 5, '<synthetic>'), turn('b', 6, 'opus', usage(0, 0, 0, 0)), turn('c', 7, '<odd'), turn('d', 8, null), turn('e', 9, 'x>')], T],
    ['turns', owner('t1', 's2', 'c2'), [turn('f', 4, 'opus'), turn('g', null, 'opus')], T],
    ['turns', owner('t1', 's3', null), [turn('h', null, 'opus')], T],
    ...readings(['t1']),
  ],
  // Subagents.
  [
    ['turns', owner('t1'), [turn('main-1', 100, 'opus'), turn('main-2', 200, 'opus'), turn('main-3', null, 'opus')], T],
    ['turns', owner('t1'), [
      sub('s-a1', 'A', 'finder', 1, 'call-a', 110), sub('s-a2', 'A', 'finder', 1, 'call-a', 120, usage(20, 5, 6, 700)),
      sub('s-b1', 'B', 'builder', 1, 'call-b', 210), sub('s-c1', 'C', 'finder', 2, 'call-c', 130),
      sub('s-d1', 'D', null, null, 'call-gone', 140), sub('s-e1', 'E', 'odd,comma', 1, null, null), sub('s-f1', 'F', '', 3, 'call-f', 150), sub('s-g1', 'G', 'late', 1, 'call-g', 160),
    ], T],
    ['links', [{ toolUseId: 'call-a', turnUuid: 'main-1' }, { toolUseId: 'call-b', turnUuid: 'main-2' }, { toolUseId: 'call-c', turnUuid: 's-a1' }, { toolUseId: 'call-f', turnUuid: 's-c1' }, { toolUseId: 'call-g', turnUuid: 'main-3' }], T],
    ...readings(['t1', 't2']), ['forTurns', ['main-1', 's-a1']], ['forSession', 's1'],
    ['byType', 120, null, null], ['byType', null, 150, null], ['byType', 120, 150, 't1'], ['byType', 120, 150, 't2'],
    ['grouped', null, 1000, null, null, null], ['links', [{ toolUseId: 'call-a', turnUuid: 'main-1' }, { toolUseId: 'call-b', turnUuid: 'main-1' }], LATER], ['fanOuts', 't1'], ['rows'],
  ],
  // A chain deeper than is followed, and one that goes round.
  [
    ['turns', owner('t1'), [turn('main', 1, 'opus'), ...several(10, (index) => sub(`turn-${index}`, `agent-${index}`, `type-${index}`, index + 1, `call-${index}`, index + 2))], T],
    ['links', several(10, (index) => ({ toolUseId: `call-${index}`, turnUuid: index === 0 ? 'main' : `turn-${index - 1}` })), T],
    ['fanOuts', 't1'],
  ],
  [
    ['turns', owner('t1'), [sub('x', 'X', 'one', 1, 'call-x'), sub('y', 'Y', 'two', 2, 'call-y')], T],
    ['links', [{ toolUseId: 'call-x', turnUuid: 'y' }, { toolUseId: 'call-y', turnUuid: 'x' }], T],
    ['fanOuts', 't1'],
  ],
  // By time.
  [
    ['turns', owner('t1', 's1'), [turn('a', 0, 'opus', usage(100, 50)), turn('b', 999, 'opus', usage(10, 5)), turn('c', 1000, 'haiku', usage(1, 1)), turn('d', 1500, 'opus', usage(7, 3)), turn('e', null, 'opus', usage(9999))], T],
    ['turns', owner('t2', 's2'), [turn('f', 500, 'sonnet', usage(30, 10)), turn('g', 1500.75, null, usage(4, 4)), turn('h', 3600000, 'opus', usage(0, 0))], T],
    ['turns', owner('t3', 's3'), [turn('i', 10, 'opus', usage(5, 5)), turn('j', -1500, 'opus', usage(6, 6))], T],
    ['sql', [cost('s1', 1.25, T), cost('s2', 0.3, LATER), cost('s3', 0, T)].join(';\n')],
    ['grouped', null, 1000, null, null, null], ['grouped', 500, 1000, null, null, null], ['grouped', null, 1000, 1500, null, null], ['grouped', 999, 250.5, 1501, null, null],
    ['grouped', null, 3600000, null, LATER, null], ['grouped', null, 3600000, null, null, LATER], ['grouped', 0, 3600000, 4000000, T, LATER], ['grouped', 0, 3600000, 4000000, '', ''],
    ['earliest'],
  ],
];

function ledger(steps: Step[]): Json[] {
  const database = new Database(':memory:');
  runProjectMigrations(database);
  const store = new ConversationUsageStore(database);
  const [count, rows] = ['COUNT(*) AS found', '*'].map((columns) => () => ['conversation_turn_usage', 'turn_spawn_links'].map((table) => database.prepare(`SELECT ${columns} FROM ${table} ORDER BY rowid`).all()));
  const run: Record<string, (...values: never[]) => Json> = {
    turns: (...values) => store.recordTurns(...(values as unknown as Parameters<typeof store.recordTurns>)),
    links: (...values) => store.recordSpawnLinks(...(values as unknown as Parameters<typeof store.recordSpawnLinks>)),
    sql: (text) => { database.exec(text); },
    forTask: (task) => store.getForTask(task),
    forSession: (session) => store.getForSession(session),
    forTurns: (turns) => store.getForTurns(turns),
    grouped: (since, group, until, costSince, costUntil) => store.getGroupedUsageSince(since, group, until, costSince, costUntil),
    conversations: (task) => store.getTaskConversationUsage(task),
    byType: (since, until, task) => store.getSubagentTotalsByType(since, until, task),
    fanOuts: (task) => store.getTaskFanOuts(task),
    earliest: () => store.getEarliestTurnMs(),
    count, rows,
  };
  return steps.map(([name, ...values]) => run[name](...(values as never[])) ?? null);
}

const usedTranscripts: Json[][] = [
  [],
  [user('u1', 'hi'), assistant('a1', [said('x')], 1, { usage: usage(1), model: 'opus' }), assistant('a2', [said('y')], 2, { usage: usage(2) }), assistant('a3', [said('z')], 3, { model: 'opus' }), answered('r1', 'q')],
  [assistant('a1', [called('Task', {}, 'call-1'), called('Agent', {}, 'call-2'), called('Task', {}, ''), called('Read', {}, 'call-3'), said('Task')]), assistant('a2', [called('Task', {}, 'call-4')])],
];

// The search.
interface Piece { conversation: string | null; text: string; corpus?: string }
const search = (pieces: Piece[], query: string, before = '') => {
  const database = new Database(':memory:');
  runProjectMigrations(database);
  for (const [index, { conversation, text, corpus }] of pieces.entries()) {
    database.exec(insert('memory_chunks', { corpus: corpus ?? 'command_terminal', doc_id: `doc-${index}`, seq: 0, agent_session_id: conversation, role: 'user', text, content_hash: String(index), token_estimate: 1, created_at: T }));
  }
  database.exec(before);
  return searchCommandTerminalConversations(database, query);
};
const pieces: Piece[] = [
  { conversation: 'c1', text: 'The terminal\nrepaints\tafter a scroll' }, { conversation: 'c1', text: 'terminal terminal terminal' }, { conversation: 'c2', text: `${words(60)} terminal ${words(60)}` },
  { conversation: 'c3', text: 'nothing here' }, { conversation: null, text: 'terminal of nobody' }, { conversation: '', text: 'terminal of an empty name' }, { conversation: 'c4', text: 'terminal of a task', corpus: 'conversation' },
  { conversation: 'c5', text: 'Caf\u00e9 \u{1f600} terminal\u00a0\ufeffwidth' },
];

export default {
  'chunk-transcript': { call: chunkTranscript, inputs: transcripts.map((entries) => [entries]) },
  'turn-usage-records': { call: extractTurnUsageRecords, inputs: usedTranscripts.map((entries) => [entries]) },
  'turn-spawn-links': {
    call: extractTurnSpawnLinks,
    inputs: usedTranscripts.flatMap((entries) => [[], ['Task'], ['Task', 'Agent'], ['']].map((names) => [entries, names])),
  },
  'usage-ledger': { call: ledger, inputs: ledgers.map((steps) => [steps]) },
  'terminal-search': {
    call: search,
    inputs: [
      ...['', '   ', 'terminal', 'TERMINAL', 'scroll terminal', 'caf\u00e9', 'width', 'missing', '"', 'terminal OR nothing', 'term', '\u{1f600}'].map((query) => [pieces, query]),
      [several(60, (index) => ({ conversation: `c${index}`, text: `terminal ${words(index)}` })), 'terminal'],
      [several(230, (index) => ({ conversation: `c${index < 210 ? 0 : index}`, text: `terminal ${words(index % 210)}` })), 'terminal'],
      [pieces, 'terminal', 'DROP TABLE memory_chunks_fts'],
    ],
  },
};
