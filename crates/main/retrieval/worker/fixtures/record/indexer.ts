// How the conversations get into the index, step by step, with the agents and files of `agents.ts`.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { onTimedWork } from '../../../../../../src/main/diagnostics/event-loop-lag';
import { ConversationIndexer } from '../../../../../../src/main/retrieval/conversation/conversation-indexer';
import { agentsWorld, assistant, calls, note, turns, user } from './agents';

type Json = unknown;
type Step = [string, ...Json[]];

const NOW = '2026-12-24T09:08:07.654Z';

const several = <Item>(count: number, make: (index: number) => Item) => Array.from({ length: count }, (_, index) => make(index));
const literal = (value: Json) => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
const insert = (table: string, row: Record<string, Json>) => `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`;
const at = (index: number) => new Date(Date.UTC(2026, 11, 1, 0, index)).toISOString();
const session = (id: string, conversation: string | null, more: Record<string, Json> = {}): Step => ['sql', insert('sessions', { id, task_id: 't', session_type: 'claude_agent', agent_session_id: conversation, command: 'c', cwd: `/w/${id}`, started_at: at(0), ...more })];
const terminal = (id: string, more: Record<string, Json> = {}): Step => ['sql', insert('command_terminal_history', { agent_session_id: id, agent_name: 'claude', cwd: '/home', started_at: at(0), touched_at: at(1), updated_at: at(1), ...more })];

async function indexing(steps: Step[], windowBytes: number): Promise<Json[]> {
  const database = new Database(':memory:');
  runProjectMigrations(database);
  database.exec('PRAGMA foreign_keys = OFF');
  const world = agentsWorld();
  onTimedWork((label) => { world.asked.push(['work', label]); });
  const indexer = new ConversationIndexer({
    getDb: (project) => { if (project !== 'p') throw new Error('no such project'); return database; },
    getAdapter: (type) => world.bySessionType(type) as never,
    getAdapterByName: (name) => world.byName(name) as never,
    stat: (path) => { try { return world.stat(path); } catch { return null; } },
    now: () => NOW,
    windowBytes,
    mayReadPlace: world.mayReadPlace as never,
  });
  let questions = 0;
  const atMost = (allowed: number) => { questions = 0; return () => { questions += 1; return questions <= allowed; }; };
  const run: Record<string, (...values: never[]) => Json> = {
    ...world.steps,
    sql: (text: string) => { database.exec(text); return null; },
    query: (text: string) => database.prepare(text).all(),
    session: (id: string, project = 'p') => indexer.indexSession(project, id),
    subagents: (id: string, project = 'p') => indexer.indexSubagentUsage(project, id),
    terminal: (id: string, project = 'p') => indexer.indexCommandTerminalConversation(project, id),
    offTask: (owner: never, project = 'p') => indexer.recordOffTaskAgentTurns(project, owner),
    terminals: async (allowed: number, project = 'p') => { await indexer.sweepCommandTerminalConversations(project, atMost(allowed)); return questions; },
    sweep: async (allowed: number, project = 'p') => { await indexer.sweepProject(project, atMost(allowed)); return questions; },
    purge: async (allowed: number, fromChunks: boolean, project = 'p') => { const removed = await indexer.purgeDeletedSessions(project, atMost(allowed), { fromChunks }); return [removed, questions]; },
    close: () => { database.close(); return null; },
  };
  const answers: Json[] = [];
  for (const [name, ...values] of steps) {
    let answer: Json;
    try {
      answer = await run[name](...(values as never[])) ?? null;
    } catch {
      answer = 'failed';
    }
    answers.push([answer, world.asked.splice(0)]);
  }
  onTimedWork(null);
  return answers;
}

const C = '/t/c1.jsonl';
const SUBAGENTS = `${C}.subagents`;
const STATE: Step = ['query', 'SELECT * FROM memory_index_state ORDER BY corpus, doc_id'];
const CHUNKS: Step = ['query', 'SELECT corpus, doc_id, seq, session_id, task_id, agent_session_id, role, text, ts_start, turn_uuid_start FROM memory_chunks ORDER BY corpus, doc_id, seq'];
const TURNS: Step = ['query', 'SELECT turn_uuid, agent_session_id, session_id, task_id, model, ts, input_tokens, subagent_id, agent_type, spawn_depth, parent_tool_use_id, recorded_at FROM conversation_turn_usage ORDER BY turn_uuid'];
const LINKS: Step = ['query', 'SELECT * FROM turn_spawn_links ORDER BY tool_use_id'];
const COUNTS: Step = ['query', 'SELECT (SELECT COUNT(*) FROM memory_chunks) AS chunks, (SELECT COUNT(*) FROM memory_index_state) AS states, (SELECT COUNT(*) FROM conversation_turn_usage) AS turns'];
const all: Step[] = [STATE, CHUNKS, TURNS, LINKS];
const wide = { cli_target: '{"kind":"wsl","distro":"Ubuntu","home":"/home/dev"}' };
const stopped = { cli_target: '{"kind":"wsl","distro":"Stopped"}' };

const subagent = (uuid: string, more: Record<string, Json> = {}) => ({ turnUuid: uuid, subagentId: 'sub-1', agentType: 'Explore', spawnDepth: 1, parentToolUseId: 'call-1-0', ts: 5000, model: 'opus', usage: { inputTokens: 7, outputTokens: 1, cacheCreationInputTokens: 0, cacheReadInputTokens: 0 }, ...more });
const read = (complete: boolean, turnsOf: Json[], spawnLinks?: Json[]) => JSON.stringify({ complete, turns: turnsOf, spawnLinks });

/** One read, a change, and the read after it. */
const resumed = (...change: Step[]): Step[] => [session('s1', 'c1'), ['file', C, turns(6), 1000.5], ['session', 's1'], STATE, ...change, ['session', 's1'], STATE, CHUNKS, TURNS];
const grown: Step = ['append', C, turns(2, 6), 2000];

const cases: [Step[], number][] = [
  // From its first window to one that goes on, is torn, and shrinks.
  [[...resumed(grown), ['session', 's1'], ['session', 'c1'], ['append', C, '{"kind":"user","uuid":"torn', 3000], ['session', 's1'], STATE, ['append', C, '","ts":9,"text":"whole"}\n', 4000], ['session', 's1'], ...all, ['file', C, turns(1), 5000], ['session', 's1'], ...all], 300],
  [[session('s1', 'c1'), ['file', C, turns(6), 1], ['session', 's1'], ...all, grown, ['session', 's1'], STATE, CHUNKS], 1000000],
  // What makes a place to go on from useless.
  ...([
    [['file', C, `${turns(1, 50)}${turns(8, 1)}`, 2000]],
    [['sql', 'DELETE FROM memory_chunks WHERE seq = 0'], grown],
    [['sql', "UPDATE sessions SET transcript_path = '/told/c1.jsonl'"], ['file', '/told/c1.jsonl', turns(8), 2000]],
    [['sql', "UPDATE sessions SET task_id = 't2'"], grown],
    [['sql', insert('sessions', { id: 's2', task_id: 't2', session_type: 'claude_agent', agent_session_id: 'c1', command: 'c', cwd: '/w/s2', started_at: at(5) })], grown, ['session', 's2'], TURNS],
    ...['NULL', "''", "'no json'", "'{}'", "'{\"offset\":\"1\",\"carry\":[]}'"].map((point): Step[] => [['sql', `UPDATE memory_index_state SET resume_point = ${point}`], grown]),
    [['sql', "UPDATE memory_index_state SET status = 'error'"], grown],
    // One the source did not change since.
    [['sql', "UPDATE memory_index_state SET status = 'error'"]], [['sql', "UPDATE memory_index_state SET status = 'unsupported'"], grown], [['sql', 'UPDATE memory_index_state SET source_size = 7']],
    [['sql', "UPDATE memory_index_state SET source_path = NULL"]],
    // Only its time is another one.
    [['file', C, turns(6), 2000]],
  ] as Step[][]).map((change): [Step[], number] => [resumed(...change), 300]),
  // Far into a file, and one that is parsed from another path than it was found at.
  [[session('s1', 'c1'), ['file', C, turns(40), 1], ['session', 's1'], STATE, ['append', C, turns(2, 40), 2], ['session', 's1'], STATE, CHUNKS], 2000],
  [[session('s1', 'moved'), ['file', '/t/moved-from.jsonl', turns(1), 1], ['file', '/t/moved.jsonl', turns(3), 2], ['session', 's1'], STATE, ['append', '/t/moved.jsonl', turns(1, 3), 3], ['session', 's1'], STATE, ['append', '/t/moved-from.jsonl', turns(1, 3), 4], ['session', 's1'], STATE, CHUNKS], 300],
  // A window that does not go on, and one that fails.
  [[session('s1', 'stuck'), ['file', '/t/stuck.jsonl', turns(3), 1], ['session', 's1'], STATE, ['append', '/t/stuck.jsonl', turns(1, 3), 2], ['session', 's1'], STATE, CHUNKS], 300],
  [[session('s1', 'c1'), ['file', C, `${turns(3)}THROW\n`, 1], ['session', 's1'], ...all, ['session', 's1'], ['file', C, turns(3), 2], ['session', 's1'], STATE], 300],
  // Nothing to index, and what is left out.
  [[session('s1', 'c1'), ['file', C, '', 1], ['session', 's1'], STATE, ['file', C, `${note('truncated')}\n`, 2], ['session', 's1'], STATE, ['file', C, `${note('truncated')}\n${note('compaction')}\n${user(1)}\n`, 3], ['session', 's1'], ...all], 300],
  // Agents of all kinds.
  [[
    session('none', null), session('empty', ''), session('other', 'c2', { session_type: 'unknown' }), session('aider', 'c3', { session_type: 'aider' }), session('nameless', null, { session_type: 'aider' }),
    session('broken', 'broken'), session('blank', 'blank'), session('vanished', 'vanished'), session('missing', 'missing'), session('stopped', 'c4', stopped), session('running', 'c5', wide), session('odd', 'c6', { cli_target: 'no json' }),
    session('whole', 'c7', { session_type: 'whole_agent', cli_target: '{"kind":"ssh","server":"s"}' }), session('told', 'c8', { session_type: 'whole_agent', transcript_path: '/told/c8.jsonl' }), session('gone', 'c9', { session_type: 'whole_agent' }),
    ...['c4', 'c5', 'c6', 'c7'].map((id, index): Step => ['file', `/t/${id}.jsonl`, turns(1, index), index]), ['file', '/told/c8.jsonl', `${user(8)}\n${calls(9, [['Task', { prompt: 'x' }]])}\n`, 8],
    ...['nobody', 'none', 'empty', 'other', 'aider', 'nameless', 'broken', 'blank', 'vanished', 'missing', 'stopped', 'running', 'odd', 'whole', 'told', 'gone', 'whole'].map((id): Step => ['session', id]), ['session', 'running', 'elsewhere'], ...all,
    // Its file came later.
    ['file', '/t/missing.jsonl', turns(1, 9), 9], ['session', 'missing'], ['session', 'other'], STATE,
  ], 5000],
  // Agents it started.
  [[session('s1', 'c1'), ['file', C, `${user(1)}\n${calls(1, [['Task', { prompt: 'x' }], ['Read', {}], ['Agent', { prompt: 'y' }]])}\n${assistant(2)}\n`, 1], ['session', 's1'], ...all], 100],
  // What the subagents used.
  [[
    session('s1', 'c1'), ['file', SUBAGENTS, read(true, [subagent('x'), subagent('y', { agentType: null, spawnDepth: null, parentToolUseId: null, ts: null, model: null })], [{ toolUseId: 'call-9', turnUuid: 'x' }]), 5.5],
    ['subagents', 's1'], ...all, ['subagents', 'c1'], ['file', SUBAGENTS, read(false, [subagent('x'), subagent('z')]), 6], ['subagents', 's1'], ['subagents', 's1'], ...all,
    ['file', SUBAGENTS, 'THROW', 7], ['subagents', 's1'], STATE, ['file', SUBAGENTS, read(true, []), 8], ['subagents', 's1'], STATE, ['file', SUBAGENTS, null, 0], ['subagents', 's1'], STATE, ['subagents', 's1'], ['session', 's1'], STATE,
    ['file', SUBAGENTS, read(true, [subagent('w')]), 9], ['sql', 'DROP TABLE turn_spawn_links'], ['subagents', 's1'], STATE, ['file', SUBAGENTS, read(true, [subagent('v')], [{ toolUseId: 'a', turnUuid: 'b' }]), 10], ['subagents', 's1'], STATE, TURNS,
  ], 300],
  [[
    session('none', null), session('empty', ''), session('other', 'c2', { session_type: 'unknown' }), session('whole', 'c3', { session_type: 'whole_agent' }), session('stopped', 'c4', stopped), session('running', 'c5', wide), session('told', 'c6', { transcript_path: '/told/c6.jsonl' }),
    ['file', '/told/c6.jsonl.subagents', read(true, [subagent('x')]), 1], ...['nobody', 'none', 'empty', 'other', 'whole', 'stopped', 'running', 'told'].map((id): Step => ['subagents', id]), ['subagents', 'told', 'elsewhere'], STATE, TURNS,
  ], 300],
  // The agent deleted the file of a session, twice looked for, and writes it again.
  [[session('s1', 'c1'), ['file', C, turns(3), 1], ['sweep', 99], ['session', 's1'], COUNTS, ['file', C, null, 0], ['session', 's1'], STATE, CHUNKS, TURNS, ['session', 's1'], ['sweep', 99], COUNTS, ['file', C, turns(5), 2], ['session', 's1'], STATE, CHUNKS], 300],
  // The ledger does not take what was read, which the index does not mind.
  [[session('s1', 'c1'), ['file', C, turns(2), 1], ['sql', 'DROP TABLE conversation_turn_usage'], ['session', 's1'], STATE, CHUNKS], 300],
  // Runs of no task.
  [[
    ['file', C, turns(2), 1], ['file', '/told/x.jsonl', turns(1, 5), 1], ['file', '/t/bad.jsonl', 'THROW\n', 1], ['file', '/t/empty.jsonl', '', 1],
    ...([
      { sessionType: 'claude_agent' }, { sessionType: 'whole_agent' }, { sessionType: 'aider' }, { sessionType: 'unknown' }, { sessionType: 'claude_agent', agentSessionId: 'missing' }, { sessionType: 'claude_agent', agentSessionId: 'empty' }, { sessionType: 'claude_agent', agentSessionId: 'bad' },
      { sessionType: 'whole_agent', agentSessionId: 'x', transcriptPath: '/told/x.jsonl', cliTarget: { kind: 'wsl', distro: 'Stopped' } }, { sessionType: 'whole_agent', transcriptPath: null, cliTarget: null },
    ] as object[]).map((owner): Step => ['offTask', { sessionId: 'run-1', agentSessionId: 'c1', cwd: '/w', ...owner }]),
    ['offTask', { sessionId: 'run-1', agentSessionId: 'c1', cwd: '/w', sessionType: 'claude_agent' }, 'elsewhere'], ...all,
    // A session of a task takes them over.
    session('s1', 'c1'), ['session', 's1'], TURNS, ['close'], ['offTask', { sessionId: 'run-1', agentSessionId: 'c1', cwd: '/w', sessionType: 'claude_agent' }],
  ], 300],
  // Command Terminals.
  [[
    terminal('c1'), terminal('unused', { touched_at: null }), terminal('blank-touch', { touched_at: '' }), terminal('mute', { agent_name: 'aider' }), terminal('other', { agent_name: 'nobody' }), terminal('stopped', stopped), terminal('running', wide), terminal('whole', { agent_name: 'whole' }), terminal('missing'), terminal('bad'), terminal('empty'),
    ['file', C, turns(3), 1], ['file', '/t/running.jsonl', turns(1), 2], ['file', '/t/whole.jsonl', turns(1), 3], ['file', '/t/bad.jsonl', 'THROW\n', 4], ['file', '/t/empty.jsonl', '', 5],
    ...['c1', 'nobody', 'unused', 'blank-touch', 'mute', 'other', 'stopped', 'running', 'whole', 'missing', 'bad', 'empty', 'c1'].map((id): Step => ['terminal', id]), ['terminal', 'c1', 'elsewhere'], ...all,
    ['append', C, turns(1, 3), 9], ['terminal', 'c1'], STATE, CHUNKS, ['file', C, null, 0], ['terminal', 'c1'], STATE, COUNTS, ['sql', "UPDATE command_terminal_history SET touched_at = NULL WHERE agent_session_id = 'c1'"], ['terminal', 'c1'], STATE, COUNTS, ['close'], ['terminal', 'c1'],
  ], 300],
  ...[0, 1, 2, 3, 4, 5, 6, 99].map((allowed): [Step[], number] => [[
    terminal('c1', { ended_at: at(1) }), terminal('c2', { ended_at: at(3) }), terminal('c3', { updated_at: at(2) }), terminal('c4', { touched_at: null }), ...['c1', 'c2', 'c3', 'c4', 'c5', 'c6'].map((id): Step => ['file', `/t/${id}.jsonl`, turns(1), 1]),
    terminal('c5'), terminal('c6'), ['terminal', 'c5'], ['terminal', 'c6'], ['sql', "DELETE FROM command_terminal_history WHERE agent_session_id IN ('c5', 'c6'); DELETE FROM memory_index_state WHERE doc_id = 'c5'"],
    ['terminals', allowed], ['query', 'SELECT corpus, doc_id, status FROM memory_index_state ORDER BY doc_id'], COUNTS,
  ], 5000]),
  [[...several(30, (index) => terminal(`c${index}`, { ended_at: at(index) })), ['terminals', 999], ['terminals', 999], COUNTS, ['terminals', 999, 'elsewhere'], ['sql', 'DROP TABLE command_terminal_history'], ['terminals', 999]], 5000],
  // The 25 newest cannot be read, and hold up none of the others.
  [[
    ...several(30, (index) => terminal(`c${index}`, { ended_at: at(index) })), ...several(30, (index): Step => ['file', `/t/c${index}.jsonl`, index < 5 ? turns(1) : 'THROW\n', 1]),
    ['terminals', 999], ['query', 'SELECT status, COUNT(*) AS count FROM memory_index_state GROUP BY status ORDER BY status'], ['terminals', 999], ['query', 'SELECT status, COUNT(*) AS count FROM memory_index_state GROUP BY status ORDER BY status'], COUNTS,
  ], 5000],
  // More of them gone than one page holds.
  ...[1, 22, 999].map((allowed): [Step[], number] => [[...several(23, (index): Step => ['sql', insert('memory_index_state', { corpus: 'command_terminal', doc_id: `d${String(index).padStart(2, '0')}`, session_id: `d${index}`, status: 'ok', indexed_at: NOW })]), ['terminals', allowed], COUNTS], 5000]),
  // Sessions that are gone.
  ...[0, 1, 2, 3, 4, 5, 6, 99].flatMap((allowed) => [true, false].map((fromChunks): [Step[], number] => [[
    ...['s1', 's2', 's3', 's4'].flatMap((id): Step[] => [session(id, `c-${id}`), ['file', `/t/c-${id}.jsonl`, turns(1), 1], ['session', id]]), ['sql', "DELETE FROM sessions WHERE id <> 's1'; DELETE FROM memory_index_state WHERE doc_id = 'c-s4'"],
    ['purge', allowed, fromChunks], ['query', 'SELECT doc_id FROM memory_index_state ORDER BY doc_id'], COUNTS,
  ], 5000])),
  [[...several(23, (index): Step => ['sql', insert('memory_index_state', { corpus: 'conversation', doc_id: `d${String(index).padStart(2, '0')}`, session_id: `gone${index}`, status: 'ok', indexed_at: NOW })]), ['purge', 999, false], COUNTS, ['purge', 999, true, 'elsewhere'], ['sql', 'DROP TABLE memory_index_state'], ['purge', 999, true], ['close'], ['purge', 999, true]], 5000],
  // Whole projects.
  ...[0, 1, 2, 3, 4, 5, 6, 99].map((allowed): [Step[], number] => [[
    ...['s1', 's2', 's3'].flatMap((id, index): Step[] => [session(id, `c-${id}`, { started_at: at(index) }), ['file', `/t/c-${id}.jsonl`, turns(1, index), 1]]), session('none', null), session('empty', '', { started_at: at(9) }),
    ['sweep', allowed], ['query', "SELECT * FROM memory_meta WHERE key = 'chunker_version'"], ['query', 'SELECT doc_id, status FROM memory_index_state ORDER BY doc_id'], COUNTS,
  ], 5000]),
  // The pieces were cut another way.
  ...[1, 2, 3, 99].map((allowed): [Step[], number] => [[
    session('s1', 'c1'), terminal('c2'), ['file', C, turns(1), 1], ['file', '/t/c2.jsonl', turns(1), 1], ['session', 's1'], ['terminal', 'c2'], ['sql', insert('memory_meta', { key: 'chunker_version', value: '1' })],
    ['sql', insert('memory_chunks', { corpus: 'task', doc_id: 't', seq: 0, role: 'user', text: 'kept', content_hash: 'h', token_estimate: 1, created_at: NOW })],
    ['sweep', allowed], ['query', "SELECT * FROM memory_meta WHERE key = 'chunker_version'"], ['query', 'SELECT corpus, doc_id FROM memory_index_state ORDER BY corpus'], ['query', 'SELECT corpus, doc_id, seq FROM memory_chunks ORDER BY corpus, seq'], ['sweep', 99], COUNTS,
  ], 5000]),
  [[
    session('s1', 'c1'), ['file', C, turns(1), 1], ['session', 's1'], ['sql', insert('memory_meta', { key: 'chunker_version', value: '1' })],
    ['sql', insert('memory_chunks', { corpus: 'change', doc_id: 'c1', seq: 0, session_id: 's1', task_id: 't', role: 'user', text: 'src/a.ts', content_hash: 'h', token_estimate: 1, created_at: NOW })], ['sql', insert('memory_index_state', { corpus: 'change', doc_id: 'c1', session_id: 's1', status: 'ok', indexed_at: NOW })],
    ['sweep', 99], ['query', 'SELECT corpus, doc_id, status FROM memory_index_state ORDER BY corpus'], ['query', 'SELECT corpus, doc_id, seq FROM memory_chunks ORDER BY corpus, seq'],
  ], 5000],
  // More sessions than one sweep reads, and more subagents.
  [[...several(130, (index) => session(`s${index}`, `c${index}`, { started_at: at(index) })), ['sweep', 999], COUNTS, ['sweep', 999], COUNTS, ['sweep', 999, 'elsewhere']], 5000],
  [[session('s1', 'c1'), ['file', C, turns(1), 1], ['sql', 'DROP TABLE memory_index_state'], ['session', 's1'], ['subagents', 's1'], ['sweep', 99], ['close'], ['session', 's1'], ['subagents', 's1'], ['sweep', 99], ['terminals', 99]], 5000],
];

export default {
  indexer: { call: indexing, inputs: cases, now: NOW, files: {} },
};
