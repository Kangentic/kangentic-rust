// The index store over a real database with the app's own tables. The recorder has no sqlite-vec, so the
// tables of vectors are plain ones here: every write to them is the same, only the search in them is not.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { toBoardTaskFacts } from '../../../../../../src/main/retrieval/board-task-facts';
import { readIndexCounts } from '../../../../../../src/main/retrieval/index-counts';
import { buildRetrievalIndex, missingRetrievalIndexes } from '../../../../../../src/main/retrieval/index-builds';
import { RetrievalStore } from '../../../../../../src/main/retrieval/retrieval-store';
import { readTaskKnowledge } from '../../../../../../src/main/retrieval/task-knowledge';
import { vecLayout } from '../../../../../../src/main/retrieval/vec-layout';
import { markVecCapable } from '../../../../../../src/main/retrieval/vec-support';

type Json = unknown;
type Step = [string, ...Json[]];

const NOW = '2026-12-24T09:08:07.654Z';
const T = '2026-12-01T00:00:00.000Z';

/** Bytes and vectors as lists, and a `Map` or a `Set` in the order of its keys. */
function plain(value: Json): Json {
  if (value instanceof Uint8Array || value instanceof Float32Array || value instanceof Float64Array) return [...value];
  if (value instanceof Map) return [...value].map(plain).sort(([left], [right]) => (left < right ? -1 : 1));
  if (value instanceof Set) return [...value].sort((left, right) => left - right);
  if (Array.isArray(value)) return value.map(plain);
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, plain(member)]));
  return value;
}

/** Each step is a method of the store with its arguments, or one of the names below. Every answer is recorded. */
async function run(steps: Step[]): Promise<Json> {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  let store = new RetrievalStore(db);
  let turns = 0;
  /** Continues until `stopAt` turns were taken. */
  const waiting = (stopAt: Json) => [async () => { turns += 1; }, () => turns < ((stopAt as number | null) ?? Infinity)] as const;
  const sums = (write: Record<string, Json>) => ({
    ...write, fullSum: write.fullSum && new Float64Array(write.fullSum as number[]), prefixSum: write.prefixSum && new Float64Array(write.prefixSum as number[]),
  });
  const named: Record<string, (...values: never[]) => Json> = {
    sql: (sql: string) => { db.exec(sql); return null; },
    query: (sql: string) => db.prepare(sql).all(),
    open: () => { store = new RetrievalStore(db); return null; },
    /** Makes the connection able to open vectors, and plain tables for these. */
    vectors: (...tables: string[]) => {
      markVecCapable(db);
      for (const table of tables) db.exec(`CREATE TABLE ${table} (rowid INTEGER PRIMARY KEY, embedding BLOB)`);
      store = new RetrievalStore(db);
      return vecLayout(db);
    },
    layout: () => vecLayout(db),
    hasVec: () => store.hasVec,
    writeEmbeddings: (rows: Array<{ vector: number[] }>, tag: string) => { store.writeEmbeddings(rows.map((row) => ({ ...row, vector: new Float32Array(row.vector) })) as never, tag); return null; },
    writeDocSums: (corpus: never, writes: Array<Record<string, Json>>) => store.writeDocSums(corpus, writes.map(sums) as never),
    searchLexicalPerCorpus: (query: string, limits: Array<[never, number]>) => store.searchLexicalPerCorpus(query, new Map(limits)),
    boardTaskFacts: () => store.boardTaskFacts().map(toBoardTaskFacts),
    indexCounts: (options: never, fails: boolean) => {
      const read = <Value>(value: Value) => () => { if (fails) throw new Error('gone'); return value; };
      return readIndexCounts(store, { awaitingRewrite: read(2), writtenWith: read([{ agent: 'claude', model: null, effort: 'low', count: 3 }]) }, store.corpusTotals(), options);
    },
    missingIndexes: () => missingRetrievalIndexes(db).map((index) => index.name),
    buildIndexes: () => { for (const index of missingRetrievalIndexes(db)) buildRetrievalIndex(db, index); return null; },
    taskKnowledge: (ids: string[], limits?: never) => readTaskKnowledge(db, ids, limits ?? undefined),
    purgeCorpora: async (corpora: never, stopAt: Json) => { turns = 0; return [await store.purgeCorpora(corpora, ...waiting(stopAt)), turns]; },
    deleteDocSums: async (corpus: never, ids: string[], stopAt: Json) => { turns = 0; return [await store.deleteDocSums(corpus, ids, ...waiting(stopAt)) ?? null, turns]; },
    reconcileVecOrphans: async (stopAt: Json) => { turns = 0; return [await store.reconcileVecOrphans(...waiting(stopAt)) ?? null, turns]; },
  };
  const answers: Json[] = [];
  for (const [name, ...values] of steps) {
    try {
      const method = named[name] ?? (store as unknown as Record<string, (...all: Json[]) => Json>)[name].bind(store);
      answers.push(plain((await method(...values as never[])) ?? null));
    } catch (error) {
      answers.push({ error: (error as Error).message });
    }
  }
  db.close();
  return answers;
}

const doc = (docId: string, more: object = {}) => ({ corpus: 'conversation', docId, sessionId: 's1', taskId: 't1', agentSessionId: docId, metaJson: null, ...more });
const chunk = (seq: number, text: string, more: object = {}) => ({
  seq, text, contentHash: `hash of ${text}`, tokenEstimate: 10, role: 'user', tsStart: 1000 + seq, tsEnd: 2000 + seq, turnUuidStart: `u${seq}`, turnUuidEnd: `u${seq}`, ...more,
});
const chunks = (count: number, from = 0) => Array.from({ length: count }, (_, index) => chunk(from + index, `piece ${from + index}`));
const upsert = (docId: string, pieces: Json[], more: object = {}, from?: number): Step => (from === undefined ? ['upsertDocument', doc(docId, more), pieces] : ['upsertDocument', doc(docId, more), pieces, from]);
const state = (docId: string, more: object = {}) => ({
  corpus: 'conversation', docId, sessionId: 's1', sourcePath: '/t.jsonl', sourceMtimeMs: 12.5, sourceSize: 34, entryCount: 5, chunkCount: 6, status: 'ok', indexedAt: T, ...more,
});
const CHUNKS: Step = ['query', 'SELECT * FROM memory_chunks ORDER BY id'];
const STATES: Step = ['query', 'SELECT * FROM memory_index_state ORDER BY corpus, doc_id'];
const PLACES: Step = ['query', 'SELECT id, corpus, doc_id, seq, session_id, task_id, turn_uuid_start, embedded_model FROM memory_chunks ORDER BY id'];
const vectorsIn = (table: string): Step => ['query', `SELECT rowid AS id, embedding FROM ${table} ORDER BY rowid`];

const BOARD: Step = ['sql', `DELETE FROM swimlanes;
  INSERT INTO swimlanes (id, name, role, position, created_at) VALUES ('todo', 'To Do', 'todo', 0, '${T}'), ('work', 'Work', NULL, 1, '${T}'), ('done', 'Done', 'done', 2, '${T}');
  INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, created_at, updated_at) VALUES
    ('t1', 1, 'Relay', 'd', 'work', 0, '${T}', '2026-12-05T00:00:00.000Z'), ('t2', 2, 'Phone', 'd', 'done', 0, '${T}', '${T}'), ('t3', NULL, 'None', 'd', 'todo', 0, '${T}', 'no time');
  INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, created_at, updated_at, archived_at, pr_number, pr_state) VALUES
    ('t4', 4, 'Archived', 'd', 'work', 1, '${T}', '${T}', '${T}', 77, 'merged')`];
const session = (id: string, taskId: string, more: Record<string, Json> = {}): Step => {
  const row: Record<string, Json> = { id, task_id: taskId, session_type: 'claude', command: 'claude', cwd: '/w', started_at: T, ...more };
  const literal = (value: Json) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${value}'`);
  return ['sql', `INSERT INTO sessions (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`];
};
const leg = (id: string, taskId: string, agent: string | null, hour: number, cost: number | null, duration: number | null, input: number | null, output: number | null, more: object = {}) =>
  session(id, taskId, { agent_session_id: agent, started_at: `2026-12-02T${String(hour).padStart(2, '0')}:00:00.000Z`, total_cost_usd: cost, total_duration_ms: duration, total_input_tokens: input, total_output_tokens: output, ...more });

const SUM = {
  expectedVersion: null, modelTag: 'm@2', dimensions: 2, chunkCount: 5, embeddedCount: 5, indexedAt: T, textBytes: 40, foldedCount: 5, fullSum: [5, 1.5], prefixThroughSeq: 2, prefixCount: 3, prefixTextBytes: 24, prefixSum: [3, 0.1],
};
const SUMMED: Step[] = [upsert('d1', chunks(5)), ['setIndexState', state('d1')], ['sql', "UPDATE memory_chunks SET embedded_model = 'a'"], ['writeDocSums', 'conversation', [{ docId: 'd1', ...SUM }]]];
const SUMS: Step[] = [['docSumPrefix', 'conversation', 'd1'], ['docSumsPage', 'conversation', '', 10]];
const embedding = (chunkId: number, text: string, vector = [chunkId, 0.1]) => ({ chunkId, vector, contentHash: `hash of ${text}` });

const COMMITS: Step[] = [
  ['a1', 3000, 't1', 'fix(relay): dial again (#12)\n\nThe body'], ['a2', 5000, 't1', 'feat: more'], ['ab', 4000, 't1', 'docs: words'], ['ac', 1000, 't1', '  spaces  '], ['b1', 6000, null, 'none'], ['c1', 7000.5, 'gone', 'task is gone'],
].map(([sha, at, taskId, text]) => upsert(sha as string, [chunk(0, text as string, { tsStart: at, tsEnd: at, role: 'commit' })], { corpus: 'commit', sessionId: null, taskId, agentSessionId: null }));

const MIXED: Step[] = [
  upsert('d1', [chunk(0, 'the relay dials the phone'), chunk(1, 'a phone answers the relay, and the relay closes'), chunk(2, 'nothing here')]),
  upsert('d2', [chunk(0, 'relay relay relay', { tsStart: null, tsEnd: 700 }), chunk(1, 'phone', { tsStart: 5 })], { taskId: 't2', sessionId: 's2' }),
  upsert('d3', [chunk(0, 'relay without a task', { tsStart: 1 })], { taskId: null }),
  upsert('t1', [chunk(0, 'Relay\nthe relay of the phone', { tsStart: null, tsEnd: null })], { corpus: 'task', sessionId: null }),
  upsert('src/relay.ts', [chunk(0, 'const relay = 1;')], { corpus: 'code', taskId: null, sessionId: null }),
  upsert('odd', [chunk(0, 'relay in an unknown corpus')], { corpus: 'notes' }),
];
const LEGACY = ['memory_chunks_vec', 'memory_vec_task', 'memory_vec_code'];
const EMBED_ALL: Step[] = [['writeEmbeddings', chunks(5).map((piece, index) => embedding(index + 1, piece.text)), 'm@2']];

const cases: Step[][] = [
  // Writing a document anew.
  [upsert('d1', chunks(2)), upsert('d1', [chunk(0, 'piece 0'), chunk(1, 'other')]), CHUNKS, upsert('d1', chunks(3)), upsert('d1', chunks(1)), upsert('d1', []), CHUNKS],
  [upsert('d1', chunks(35)), upsert('d1', chunks(3, 33), {}, 33), upsert('d1', chunks(1, 34), {}, 34), upsert('d1', [chunk(9, 'far away')], {}, 9), PLACES],
  // The same text: only the owner and the anchors change.
  [upsert('d1', chunks(3)), upsert('d1', chunks(3)), upsert('d1', chunks(3), { sessionId: 's2', taskId: null }), PLACES,
    upsert('d1', [chunk(0, 'piece 0', { turnUuidStart: 'v0' }), chunk(1, 'piece 1', { turnUuidEnd: null }), chunk(2, 'new')], { sessionId: 's2', taskId: null }), CHUNKS],
  // Only the task changes, only the session does, and both from a later piece on.
  [upsert('d1', chunks(3)), upsert('d1', chunks(3), { taskId: 't2' }), PLACES, upsert('d1', chunks(3), { taskId: 't2', sessionId: 's2' }), PLACES, upsert('d1', chunks(2, 1), { taskId: 't3', sessionId: 's3' }, 1), PLACES],
  // Pieces whose places have a gap, or do not start where the call says.
  [upsert('d1', [chunk(0, 'a'), chunk(2, 'c')]), upsert('d1', [chunk(0, 'a'), chunk(2, 'c')]), PLACES, upsert('d1', [chunk(1, 'b')], {}, 1), PLACES],
  [upsert('d1', [chunk(0, 'x', { tsStart: 1.5, tsEnd: null, turnUuidStart: null }), chunk(1, 'ünï 😀')], { metaJson: '{"a":1}', agentSessionId: null }), CHUNKS],
  // Deleting, and what the state says.
  [upsert('d1', chunks(70)), upsert('d2', chunks(2)), ['setIndexState', state('d1')], ['setIndexState', state('d2', { sourcePath: null, sourceMtimeMs: null, sourceSize: null, sessionId: null, resumePoint: '{"x":1}' })], STATES,
    ['getIndexState', 'conversation', 'd1'], ['getIndexState', 'conversation', 'd2'], ['getIndexState', 'task', 'd1'], ['deleteDocument', 'conversation', 'd1'], ['getIndexState', 'conversation', 'd1'],
    ['documentChunkCount', 'conversation', 'd1'], ['documentChunkCount', 'conversation', 'd2'], ['documentChunkCountBelow', 'conversation', 'd2', 1], ['setIndexState', state('d2', { status: 'error', entryCount: 9 })], STATES,
    ['listIndexState', 'conversation'], ['indexSignatures', 'conversation'], ['documentIndexTimes', 'conversation'], ['documentIds', 'conversation'], ['resetIndexState'], STATES, PLACES],
  // More states than one transaction deletes, and a state that is written anew in full.
  [['sql', "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 150) INSERT INTO memory_index_state (corpus, doc_id, session_id, source_path, source_mtime_ms, source_size, entry_count, chunk_count, status, indexed_at) SELECT 'conversation', 'd' || i, NULL, NULL, NULL, NULL, 0, 0, 'ok', 'x' FROM n"],
    ['resetIndexState'], STATES, ['setIndexState', state('d1', { resumePoint: '{"x":1}' })], ['setIndexState', { corpus: 'conversation', docId: 'd1', sessionId: 's9', sourcePath: '/u.jsonl', sourceMtimeMs: 99, sourceSize: 98, entryCount: 97, chunkCount: 96, status: 'error', indexedAt: NOW, resumePoint: '{"y":2}' }], STATES],
  // Sessions and Command Terminals that are gone.
  [BOARD, session('s1', 't1', { agent_session_id: 'd1' }), upsert('d1', chunks(1)), upsert('d2', chunks(1), { sessionId: 's2' }), upsert('d3', chunks(1), { sessionId: 's3' }), upsert('d4', chunks(1), { sessionId: 'old' }), upsert('d5', chunks(1), { sessionId: null }),
    ['setIndexState', state('d1')], ['setIndexState', state('d2', { sessionId: 's2' })], ['setIndexState', state('d4')], ['setIndexState', state('d5', { sessionId: null })],
    ['deletedSessionDocuments', 10], ['deletedSessionDocuments', 0], ['deletedSessionChunkDocuments', 10], ['deletedSessionChunkDocuments', 1], ['knownConversationDocIds']],
  [upsert('c1', chunks(1), { corpus: 'command_terminal' }), upsert('c2', chunks(1), { corpus: 'command_terminal' }), ['setIndexState', state('c3', { corpus: 'command_terminal' })], ['setIndexState', state('d1')],
    ['orphanedCommandTerminalDocuments', 10], ['orphanedCommandTerminalDocuments', 2]],
  // Notes about the index itself.
  [['getMeta', 'k'], ['setMeta', 'k', 'one'], ['setMeta', 'k', 'two'], ['getMeta', 'k'], ['storedEmbeddingSignature'], ['setMeta', 'vec_dims', '4'], ['storedEmbeddingSignature'], upsert('d1', chunks(3)),
    ['sql', "UPDATE memory_chunks SET embedded_model = CASE seq WHEN 0 THEN 'x' ELSE 'y' END"], ['storedEmbeddingSignature'], ['setMeta', 'vec_dims', 'wide'], ['storedEmbeddingSignature'], ['setMeta', 'vec_dims', '-1'], ['storedEmbeddingSignature']],
  // Searching by words.
  [...MIXED, ['searchLexical', '"relay"', 10, ['conversation']], ['searchLexical', '"relay"', 2, ['conversation', 'task']], ['searchLexical', '"relay" "phone"*', 10, ['task', 'conversation'], 't1'], ['searchLexical', '"relay"', 10, ['conversation'], ''],
    ['searchLexical', '"relay"', 10, []], ['searchLexical', '"relay"', 10, ['code', 'commit']], ['searchLexical', 'AND', 10, ['conversation']], ['searchLexical', '"nope"', 10, ['conversation']],
    ['searchLexicalPerCorpus', '"relay"', [['task', 5], ['conversation', 2], ['code', 5]]], ['searchLexicalPerCorpus', '"relay"', [['conversation', 0]]], ['searchLexicalPerCorpus', '"relay"', []],
    ['firstTaskMentioning', '"relay"', 5000], ['firstTaskMentioning', '"relay"', 699.5], ['firstTaskMentioning', '"relay"', 0], ['firstTaskMentioning', '"nope"', 5000]],
  // Reading pieces.
  [...MIXED, ['getChunks', []], ['getChunks', [3, 1, 99]], ['getChunksForDoc', 'conversation', 'd2'], ['chunkTextPage', 'conversation', 'd1', -1, 2], ['chunkTextPage', 'conversation', 'd1', 1, 2], ['getChunkIdsForTask', 't1'], ['getChunkIdsForTask', 'none'],
    ['getChunkPlacements', []], ['getChunkPlacements', [6, 1, 99]], ['maxChunkId', 'conversation'], ['maxChunkId', 'commit']],
  [upsert('d1', chunks(1_002)), ['getChunkPlacements', Array.from({ length: 1_002 }, (_, index) => index + 1)]],
  // Commits.
  [BOARD, ...COMMITS, ['commitsForTask', 't1'], ['commitsForTask', 't2'], ['commitsByShaPrefix', 'a', 10], ['commitsByShaPrefix', 'A', 2], ['commitsByShaPrefix', 'c', 5], ['commitsByShaPrefix', 'f', 5], ['commitsOfDeletedTasks'],
    ['setDocumentTask', 'commit', 'c1', null], ['setDocumentTask', 'commit', 'b1', 't2'], ['commitsOfDeletedTasks'], ['commitsForTask', 't2']],
  // Counting.
  [BOARD, session('s1', 't1', { agent_session_id: 'd1' }), session('s2', 't2', { agent_session_id: 'd2' }), session('s3', 't2', { agent_session_id: 'd2' }), ...MIXED, ['corpusTotals'], ['corpusFingerprint'], ['coverageFingerprint'], ['setIndexState', state('d1')], ['setIndexState', state('d2', { status: 'error', indexedAt: NOW })],
    ['setIndexState', state('t1', { corpus: 'task' })], ['sql', "UPDATE memory_chunks SET embedded_model = 'm' WHERE seq = 0"], ['corpusTotals'], ['corpusFingerprint'], ['coverageFingerprint'], ['corpusProgress', 'conversation', 'm'], ['corpusProgress', 'task', 'other'],
    ['corpusTextBytes', ['conversation', 'task']], ['corpusTextBytes', []], ['projectIndexSummary'], ['documentChunkTotals', ['conversation', 'code']], ['documentChunkTotals', []], ['conversationOwners'], ['boardTaskTitles'], ['summaryCounts'],
    ['sql', `INSERT INTO memory_task_summaries (task_id, summary, input_hash, agent, created_at) VALUES ('t2', 'S', 'h', 'claude', '${T}'), ('t1', 'S', 'h', 'claude', '${T}')`], ['summaryCounts']],
  [['corpusTotals'], ['coverageFingerprint'], ['projectIndexSummary']],
  // What the board says of a conversation.
  [BOARD, leg('s1', 't1', 'd1', 9, 1.25, 1000, 10, null, { applied_model: 'opus', model_display_name: 'Opus', applied_effort: 'high' }), leg('s2', 't2', 'd2', 9, null, null, null, null, { model_display_name: 'Sonnet' }), ...MIXED, upsert('d4', chunks(1), { taskId: 't4' }),
    ['documentMetadata'], ['documentMetadata', 'd1', 1], ['documentMetadata', 'd9', -1]],
  // What each task cost.
  [BOARD, leg('l1', 't1', 'main', 9, 1.85, 722_000, 10, 1, { model_display_name: 'Opus' }), leg('l2', 't1', 'main', 10, 26.04, 4_622_000, 20, 2, { model_display_name: 'Opus' }), leg('l3', 't1', 'main', 12, 30.84, 5_629_000, 30, 3, { model_display_name: 'Sonnet', lines_added: 789, lines_removed: 103, files_changed: 13 }),
    leg('review', 't1', 'review', 11, 16.74, 1_415_000, 5, 1, { applied_model: 'claude-opus', model_display_name: 'Opus', lines_added: 1, files_changed: 20 }), leg('orphan', 't1', null, 8, 0.5, 60_000, 7, 1), leg('l4', 't1', 'main', 14, null, 9_999_000, 500, 50),
    leg('n1', 't2', 'null', 9, 1, null, 10, 1, { exited_at: '2026-12-03T00:00:00' }), leg('n2', 't2', 'null', 10, 2, null, null, null), leg('empty', 't4', 'x', 9, null, null, null, null), ['boardTaskFacts']],
  // The files, commits and summary of a task.
  [BOARD, ...COMMITS, leg('s1', 't1', 'd1', 9, 1, 1, 1, 1), upsert('d1', [chunk(0, 'Files changed:\nsrc/a.ts\nsrc/b.ts')], { corpus: 'change' }), ['sql', `INSERT INTO memory_task_summaries (task_id, summary, input_hash, agent, created_at) VALUES ('t1', 'It dials.', 'h', 'claude', '${T}')`],
    ['taskKnowledge', []], ['taskKnowledge', ['t1', 't2']], ['taskKnowledge', ['t1'], { commits: null, files: 1 }], ['taskKnowledge', ['t1'], { commits: 0, files: null }]],
  // The counts of the Index panel.
  [BOARD, ...MIXED, ['sql', "UPDATE memory_chunks SET embedded_model = 'm' WHERE id IN (1, 4, 7)"], ['indexCounts', { modelTag: 'm', semantic: true, summaries: true }, false], ['indexCounts', { modelTag: 'm', semantic: true, summaries: false }, false],
    ['vectors', 'memory_vec_conversation', 'memory_vec_task', 'memory_vec_code'], ['indexCounts', { modelTag: 'm', semantic: true, summaries: true }, true], ['indexCounts', { modelTag: 'm2', semantic: true, summaries: true }, false], ['indexCounts', { modelTag: 'm2', semantic: false, summaries: false }, false]],
  [['missingIndexes'], ['buildIndexes'], ['missingIndexes'], ['sql', 'DROP INDEX idx_memory_chunks_corpus'], ['missingIndexes']],
  // Vectors: written, replaced, refused, read and deleted with their piece.
  [upsert('d1', chunks(5)), ['hasVec'], ...EMBED_ALL, ['vectors', 'memory_vec_conversation', 'memory_vec_task'], ['hasVec'], ['chunksNeedingEmbedding', 'm@2', 2], ['countChunksNeedingEmbedding', 'm@2'], ...EMBED_ALL, PLACES, vectorsIn('memory_vec_conversation'),
    ['writeEmbeddings', [embedding(1, 'piece 0', [7, 8]), embedding(2, 'stale'), embedding(99, 'gone')], 'm@3'], ['readVectors', [1, 2, 99], 'conversation'], ['readVectors', [], 'conversation'], ['readVectors', [1], 'code'],
    ['vecHoldsModel', 'm@2'], ['vecHoldsModel', 'm@3'], ['hasEmbeddingsFromOtherModel', 'm@2'], ['setMeta', 'vec_model', 'm@3'], ['vecHoldsModel', 'm@2'], ['vecHoldsModel', 'm@3'], ['countChunksNeedingEmbedding', 'm@3'], ['chunksNeedingEmbedding', 'm@3', 10],
    upsert('d1', [chunk(0, 'piece 0'), chunk(1, 'changed')]), vectorsIn('memory_vec_conversation'), PLACES, ['deleteDocument', 'conversation', 'd1'], vectorsIn('memory_vec_conversation')],
  // Which pieces are embedded first, and which never are.
  [...MIXED, ['vectors', 'memory_vec_conversation', 'memory_vec_task', 'memory_vec_code'], ['chunksNeedingEmbedding', 'm', 100], ['chunksNeedingEmbedding', 'm', 7], ['countChunksNeedingEmbedding', 'm'], ['writeEmbeddings', [embedding(7, 'Relay\nthe relay of the phone'), embedding(9, 'relay in an unknown corpus')], 'm'],
    ['sql', "UPDATE memory_chunks SET embedded_model = 'old' WHERE corpus = 'notes' OR seq = 1"], ['chunksNeedingEmbedding', 'm', 100], ['chunksNeedingEmbedding', 'm', 0], vectorsIn('memory_vec_task'), ['deleteDocument', 'notes', 'odd'], ['deleteDocument', 'task', 't1'], vectorsIn('memory_vec_task')],
  // A table of vectors made after the store was opened.
  [upsert('d1', chunks(2)), ['vectors'], ['hasVec'], ['sql', "CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB); INSERT INTO memory_vec_conversation VALUES (1, x'00'), (2, x'01')"], ['deleteDocument', 'conversation', 'd1'], ['hasVec'], vectorsIn('memory_vec_conversation')],
  // A connection that cannot open them leaves them.
  [['sql', 'CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB)'], ['open'], upsert('d1', chunks(2)), ['sql', "INSERT INTO memory_vec_conversation VALUES (1, x'00')"], ...EMBED_ALL, upsert('d1', [chunk(0, 'new')]), ['deleteDocument', 'conversation', 'd1'],
    vectorsIn('memory_vec_conversation'), ['purgeCorpora', ['conversation'], null], vectorsIn('memory_vec_conversation'), ['layout']],
  // Vectors without a piece, and at an id a new piece took.
  [upsert('d1', chunks(5)), ['vectors', 'memory_vec_conversation', 'memory_vec_task'], ...EMBED_ALL, ['sql', "UPDATE memory_chunks SET embedded_model = NULL WHERE id = 2; DELETE FROM memory_chunks WHERE id = 4; INSERT INTO memory_vec_conversation VALUES (900, x'00'); INSERT INTO memory_vec_task VALUES (1, x'00')"],
    ['reconcileVecOrphans', 0], vectorsIn('memory_vec_conversation'), ['reconcileVecOrphans', 1], vectorsIn('memory_vec_conversation'), vectorsIn('memory_vec_task'), ['reconcileVecOrphans', null], vectorsIn('memory_vec_task')],
  [['vectors', 'memory_vec_conversation'], ['sql', "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 130) INSERT INTO memory_vec_conversation SELECT i, x'00' FROM n"], ['reconcileVecOrphans', 2], ['query', 'SELECT COUNT(*) AS count FROM memory_vec_conversation']],
  // Purging, a page at a time.
  [upsert('d1', chunks(150)), upsert('t1', chunks(1), { corpus: 'task' }), ['setIndexState', state('d1')], ['setIndexState', state('t1', { corpus: 'task' })], ['vectors', 'memory_vec_conversation', 'memory_vec_task'], ['sql', "INSERT INTO memory_vec_conversation VALUES (1, x'00'), (999, x'00')"],
    ['writeDocSums', 'conversation', Array.from({ length: 6 }, (_, index) => ({ docId: `x${index}`, ...SUM, chunkCount: 0, embeddedCount: 0 }))], ['writeDocSums', 'task', [{ docId: 't1', ...SUM, chunkCount: 1, embeddedCount: 0 }]],
    ['purgeCorpora', [], null], ['purgeCorpora', ['conversation'], 1], PLACES, STATES, ['purgeCorpora', ['conversation', 'change'], null], PLACES, STATES, vectorsIn('memory_vec_conversation'), ['query', 'SELECT corpus, doc_id FROM memory_doc_sums ORDER BY 1, 2']],
  // Stopped at each turn a purge takes, up to the one after its sums.
  ...[0, 1, 2, 3, 4, 5].map((stopAt): Step[] => [upsert('d1', chunks(2)), ['setIndexState', state('d1')], ['writeDocSums', 'conversation', Array.from({ length: 9 }, (_, index) => ({ docId: `x${index}`, ...SUM, chunkCount: 0, embeddedCount: 0 }))],
    ['purgeCorpora', ['conversation'], stopAt], ['query', 'SELECT doc_id FROM memory_chunks'], ['query', 'SELECT doc_id FROM memory_index_state'], ['query', 'SELECT doc_id FROM memory_doc_sums ORDER BY 1']]),
  // The sums of a document, and the triggers that empty them.
  [...SUMMED, ...SUMS, ['sql', 'DELETE FROM memory_chunks WHERE seq = 3'], ...SUMS, ['sql', 'DELETE FROM memory_chunks WHERE seq = 2'], ...SUMS, ['docSumPrefix', 'conversation', 'none'], ['docSumsPage', 'conversation', 'd1', 10]],
  [...SUMMED, ['sql', "UPDATE memory_chunks SET embedded_model = 'b' WHERE seq = 4"], ...SUMS, ['chunkStatesAfter', 'conversation', 'd1', 1, 2], ['sql', "UPDATE memory_chunks SET text = 'café', embedded_model = NULL WHERE seq = 4"], ['chunkStatesAfter', 'conversation', 'd1', 3, 10], ['sql', "UPDATE memory_doc_sums SET full_sum = x'0011', prefix_sum = x''"], ...SUMS],
  [...SUMMED, ...[{ expectedVersion: 7 }, { expectedVersion: 0, chunkCount: 4 }, { expectedVersion: 0, embeddedCount: 4 }, { expectedVersion: 0, indexedAt: NOW }, { expectedVersion: 0, indexedAt: null }, { expectedVersion: null }, { expectedVersion: 0, prefixThroughSeq: 3, fullSum: null }].flatMap((fields): Step[] => [
    ['writeDocSums', 'conversation', [{ docId: 'd1', ...SUM, ...fields }]], SUMS[0]]), ['sql', 'DELETE FROM memory_index_state'], ['writeDocSums', 'conversation', [{ docId: 'd1', ...SUM, expectedVersion: 1, indexedAt: null }]], ...SUMS],
  [['writeDocSums', 'conversation', Array.from({ length: 9 }, (_, index) => ({ docId: `x${index}`, ...SUM, chunkCount: 0, embeddedCount: 0 }))], ...[0, 1, null].map((stopAt): Step => ['deleteDocSums', 'conversation', Array.from({ length: 9 }, (_, index) => `x${index}`), stopAt]), ['docSumsPage', 'conversation', '', 10], ['deleteDocSums', 'conversation', [], null]],
  // Sums past what one transaction takes.
  [['writeDocSums', 'conversation', Array.from({ length: 5 }, (_, index) => ({ docId: `x${index}`, ...SUM, chunkCount: 0, embeddedCount: 0, fullSum: Array.from({ length: 3_000 }, () => 1), prefixSum: null }))], ['query', 'SELECT doc_id, length(full_sum) AS bytes FROM memory_doc_sums ORDER BY doc_id']],
  // The move to a table with smaller blocks, up to where the real extension makes the new one.
  [upsert('d1', chunks(5)), ['vectors', ...LEGACY], ['hasVec'], ...EMBED_ALL, vectorsIn('memory_chunks_vec'), ['copyConversationVecBatch', 2], ['finishConversationVecCopy'], ['layout'], ['freeLegacyConversationVecStep']],
  [upsert('d1', chunks(5)), ['setMeta', 'vec_conversation_copy_through', '0'], ['vectors', ...LEGACY, 'memory_vec_conversation'], ...EMBED_ALL, ['sql', 'DELETE FROM memory_vec_conversation'], ['beginConversationVecCopy'], ['copyConversationVecBatch', 2], ['getMeta', 'vec_conversation_copy_through'], vectorsIn('memory_vec_conversation'),
    ['writeEmbeddings', [embedding(5, 'piece 4', [9, 9])], 'm@2'], upsert('d1', chunks(4)), vectorsIn('memory_vec_conversation'), ['copyConversationVecBatch', 2], ['copyConversationVecBatch', 2], ['finishConversationVecCopy'], ['layout'], ['getMeta', 'vec_conversation_copy_through'], vectorsIn('memory_vec_conversation'), vectorsIn('memory_chunks_vec'),
    ['sql', "CREATE TABLE memory_chunks_vec_vector_chunks00 (rowid INTEGER PRIMARY KEY, vectors BLOB); INSERT INTO memory_chunks_vec_vector_chunks00 VALUES (1, x'00'), (2, x'00')"], ['freeLegacyConversationVecStep'], ['freeLegacyConversationVecStep'], ['freeLegacyConversationVecStep'],
    ['query', "SELECT name FROM sqlite_master WHERE name LIKE 'memory_chunks_vec%' ORDER BY name"], ['freeLegacyConversationVecStep']],
  [upsert('d1', chunks(5)), ['setMeta', 'vec_conversation_copy_through', 'far'], ['vectors', ...LEGACY, 'memory_vec_conversation'], ...EMBED_ALL, ['copyConversationVecBatch', 2], ['purgeCorpora', ['conversation'], null], vectorsIn('memory_vec_conversation'), vectorsIn('memory_chunks_vec')],
  // A connection that cannot open vectors starts no copy, and frees the blocks of an old table but not the table.
  [upsert('d1', chunks(2)), ['sql', 'CREATE TABLE memory_chunks_vec (rowid INTEGER PRIMARY KEY, embedding BLOB)'], ['open'], ['layout'], ['beginConversationVecCopy'], ['layout'], ['freeLegacyConversationVecStep']],
  [['sql', "CREATE TABLE memory_chunks_vec (rowid INTEGER PRIMARY KEY, embedding BLOB); CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB); CREATE TABLE memory_chunks_vec_vector_chunks00 (rowid INTEGER PRIMARY KEY, vectors BLOB); INSERT INTO memory_chunks_vec_vector_chunks00 VALUES (1, x'00')"],
    ['open'], ['layout'], ['freeLegacyConversationVecStep'], ['freeLegacyConversationVecStep'], ['query', "SELECT name FROM sqlite_master WHERE name LIKE 'memory_chunks_vec%' ORDER BY name"]],
  // Both tables, and no copy under way: the new one counts.
  [['vectors', ...LEGACY, 'memory_vec_conversation'], ['copyConversationVecBatch', 2], ['beginConversationVecCopy'], ['freeLegacyConversationVecStep'], ['query', "SELECT name FROM sqlite_master WHERE name LIKE 'memory_%vec%' ORDER BY name"]],
  [['vectors', 'memory_chunks_vec'], ['beginConversationVecCopy'], ['layout'], ['hasVec'], ['query', "SELECT name FROM sqlite_master WHERE name LIKE 'memory_%vec%'"]],
];

/** A time without a zone is one of the computer's own, in winter and in summer. */
const LOCAL_TIMES: Step[] = [BOARD, leg('l1', 't1', 'a', 9, 1, null, 10, 1, { exited_at: '2026-12-03T00:00:00' }), leg('l2', 't2', 'b', 9, 1, null, 10, 1, { exited_at: '2027-07-03T00:00:00' }), ['boardTaskFacts']];

export default {
  store: { now: NOW, call: run, inputs: cases.map((steps) => [steps]) },
  'store-new-york': { now: NOW, timeZone: 'America/New_York', call: run, inputs: [[LOCAL_TIMES]] },
};
