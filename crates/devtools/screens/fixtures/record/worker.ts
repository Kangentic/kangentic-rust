// What a development build adds to the search worker, over a real database with the app's own tables. The recorder
// has no sqlite-vec, so the tables of vectors are plain ones here: every write to them is the same.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../src/main/db/migrations/project-schema';
import { RetrievalStore } from '../../../../../src/main/retrieval/retrieval-store';
import { markVecCapable } from '../../../../../src/main/retrieval/vec-support';
import { devIndexHandlers } from '../../../../../src/devtools/worker/dev-index-methods';

type Json = unknown;
/** A method and its parameters, or `sql` with a statement for the project's database. */
type Step = [string, Json];
interface World {
  /** False for a database that cannot open vectors. */
  vectors?: boolean;
  /** What is in the index to copy from: its documents, as `dev.writeDocuments` takes them. */
  source?: { documents: Json[]; sql?: string };
  graph?: { nodes: Json[]; edges: Json[] } | null;
}

const NOW = '2026-12-24T09:08:07.654Z';
const page = globalThis as unknown as { graphNotes: Json[]; graphAnswer: Json };

const prototype = Database.prototype as unknown as { exec(sql: string): Json; loadExtension(file: string): Json; handle: Json };
const exec = prototype.exec;
prototype.exec = function (sql: string) {
  return exec.call(this, sql.replace(/CREATE VIRTUAL TABLE ((?:IF NOT EXISTS )?\w+) USING vec0\([^)]*\)/g, 'CREATE TABLE $1 (rowid INTEGER PRIMARY KEY, embedding BLOB)'));
};

const plain = (value: Json): Json => {
  if (value instanceof Uint8Array) return [...value];
  if (Array.isArray(value)) return value.map(plain);
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, plain(member)]));
  return value;
};

/** The vectors of a message, as the worker gets them. */
const asSent = (params: Json): never => {
  const { documents, ...rest } = params as { documents?: Array<{ vectors?: Array<number[] | null> }> };
  if (!documents) return params as never;
  return { ...rest, documents: documents.map((document) => (document.vectors ? { ...document, vectors: document.vectors.map((vector) => vector && new Float32Array(vector)) } : document)) } as never;
};

function project(vectors: boolean): Database.Database {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  if (vectors) markVecCapable(db);
  return db;
}

const TABLES = ['memory_vec_conversation', 'memory_vec_task', 'memory_vec_code'];

function contents(db: Database.Database): Json {
  const rows = (sql: string) => plain(db.prepare(sql).all());
  const made = TABLES.filter((table) => db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?").get(table));
  return {
    chunks: rows('SELECT * FROM memory_chunks ORDER BY id'),
    states: rows('SELECT * FROM memory_index_state ORDER BY corpus, doc_id'),
    meta: rows("SELECT key, value FROM memory_meta WHERE key LIKE 'vec%' ORDER BY key"),
    vectors: Object.fromEntries(made.map((table) => [table, rows(`SELECT rowid AS id, embedding FROM ${table} ORDER BY rowid`)])),
  };
}

async function run(world: World, steps: Step[]): Promise<Json> {
  const db = project(world.vectors ?? true);
  page.graphNotes = [];
  page.graphAnswer = world.graph ?? null;
  const context = {
    getDb: () => db,
    vecLoadablePath: () => 'vec0.dll',
    emit: (event: string, projectId: string) => page.graphNotes.push([event, projectId]),
  } as never;

  // The index to copy from is a file, which the recorder does not open. The extension is loaded right after, so
  // that is where the real one takes the place of an empty one.
  if (world.source) {
    const source = project(true);
    await devIndexHandlers['dev.writeDocuments'](asSent({ projectId: 'source', dimensions: 2, modelTag: 'm@2', documents: world.source.documents }), { getDb: () => source } as never);
    if (world.source.sql) source.exec(world.source.sql);
    prototype.loadExtension = function () { (this as { handle: Json }).handle = (source as unknown as { handle: Json }).handle; return this; };
  }

  const answers: Json[] = [];
  for (const [method, params] of steps) {
    if (method === 'sql') { db.exec(params as string); continue; }
    try {
      const answer = await (devIndexHandlers as unknown as Record<string, (params: never, context: never) => Json>)[method](asSent(params), context);
      answers.push(answer && typeof answer === 'object' && 'elapsedMs' in answer ? { ...answer, elapsedMs: 0 } : answer ?? null);
    } catch (error) {
      answers.push({ error: (error as Error).message });
    }
  }
  return { answers, notes: page.graphNotes, ...(contents(db) as object) };
}

const chunk = (seq: number, text: string, more: object = {}) => ({
  seq, text, contentHash: `hash of ${text}`, tokenEstimate: 10, role: 'user', tsStart: 1000 + seq, tsEnd: null, turnUuidStart: `u${seq}`, turnUuidEnd: null, ...more,
});
const chunks = (count: number, name = 'piece') => Array.from({ length: count }, (_, index) => chunk(index, `${name} ${index}`));
const vector = (seed: number) => [seed, seed + 0.5];
const document = (docId: string, pieces: Json[], vectors: Json[], more: object = {}, status = 'ok') => ({
  ref: { corpus: 'conversation', docId, sessionId: `session of ${docId}`, taskId: 't1', agentSessionId: docId, metaJson: '{"devSeed":"knowledge-graph"}', ...more },
  chunks: pieces, vectors, status, entryCount: 7,
});
const write = (documents: Json[], more: object = {}): Step => ['dev.writeDocuments', { projectId: 'p1', dimensions: 2, modelTag: 'm@2', documents, ...more }];
const mirror = (documents: Json[], more: object = {}): Step => ['dev.mirrorIndex', { projectId: 'p1', sourceDbPath: ':memory:', sourceName: 'Other "one"', dimensions: 2, modelTag: 'm@2', documents, ...more }];
const copy = (docId: string, pending: number) => ({ docId, previewSessionId: `here ${docId}`, previewTaskId: 't9', pending });
const usage = { inputTokens: 1, outputTokens: 2, cacheCreationInputTokens: 3, cacheReadInputTokens: 4 };

const three = document('a', chunks(3), [vector(1), null, vector(3)]);
const SOURCE = {
  documents: [
    document('a', chunks(4), [vector(1), vector(2), vector(3), vector(4)]),
    document('b', chunks(3, 'other'), [vector(5), null, vector(7)]),
    document('same', [chunk(0, 'twice'), chunk(1, 'twice'), chunk(2, 'once')], [vector(8), vector(9), vector(10)]),
    document('none', chunks(2, 'bare'), [null, null]),
    document('task', chunks(1, 'record'), [vector(11)], { corpus: 'task' }),
  ],
};
const OLD_LAYOUT = `CREATE VIRTUAL TABLE memory_chunks_vec USING vec0(embedding float[2]);
INSERT INTO memory_chunks_vec(rowid, embedding) SELECT rowid, embedding FROM memory_vec_conversation;
DROP TABLE memory_vec_conversation;`;
const GRAPH = { nodes: [{}, {}, {}], edges: [{}, {}] };

const cases: Array<[World, Step[]]> = [
  [{}, [write([three, document('b', chunks(1, 'other'), [vector(4)], { sessionId: null, taskId: null, metaJson: null }, 'missing-source')])]],
  [{}, [write([])]],
  [{ vectors: false }, [write([three])]],
  // Fewer vectors than chunks, two chunks with one place in the order, and another kind of document.
  [{}, [write([document('a', chunks(3), [vector(1)]), document('t', chunks(1, 'record'), [vector(2)], { corpus: 'task' }), document('c', chunks(1, 'commit'), [vector(3)], { corpus: 'commit' })])]],
  // Again with the same size, then with another, which forgets the vectors there were.
  [{}, [write([three]), write([document('b', chunks(2, 'other'), [vector(5), vector(6)])]), write([document('c', chunks(1, 'third'), [[1, 2, 3]])], { dimensions: 3, modelTag: 'm@3' })]],
  // A document that is written again with other chunks.
  [{}, [write([three]), write([document('a', [...chunks(1), chunk(1, 'changed')], [null, vector(9)])])]],
  [{ source: SOURCE }, [mirror([copy('a', 0), copy('b', 0), copy('same', 0)])]],
  [{ source: SOURCE }, [mirror([copy('a', 2), copy('b', 2), copy('same', 2), copy('none', 0), copy('gone', 0), copy('task', 0)])]],
  [{ source: SOURCE }, [mirror([])]],
  // As many left out as there are, and one more: what went in before the error stays.
  [{ source: SOURCE }, [mirror([copy('a', 4)])]],
  [{ source: SOURCE }, [mirror([copy('b', 0), copy('a', 5), copy('same', 0)])]],
  // Over an index with vectors of another size.
  [{ source: SOURCE }, [write([document('c', chunks(1, 'third'), [[1, 2, 3]])], { dimensions: 3, modelTag: 'm@3' }), mirror([copy('a', 0)])]],
  // From an index whose vectors are still in the table of before.
  [{ source: { ...SOURCE, sql: OLD_LAYOUT } }, [mirror([copy('a', 0)])]],
  // From a database that is no index.
  [{ source: { ...SOURCE, sql: 'DROP TABLE memory_chunks' } }, [mirror([copy('a', 0)])]],
  [{ source: { ...SOURCE, sql: 'DELETE FROM memory_vec_conversation WHERE rowid = 2' } }, [mirror([copy('a', 0)])]],
  [{ source: SOURCE, vectors: false }, [mirror([copy('a', 0)])]],
  [{ graph: GRAPH }, [['dev.buildGraphNow', { projectId: 'p1' }]]],
  [{ vectors: false, graph: GRAPH }, [['dev.buildGraphNow', { projectId: 'p1' }]]],
  [{ graph: GRAPH }, [write([]), ['dev.buildGraphNow', { projectId: 'p1' }]]],
  [{ graph: GRAPH }, [write([three]), ['dev.buildGraphNow', { projectId: 'p1' }]]],
  [{ graph: null }, [write([three]), ['dev.buildGraphNow', { projectId: 'p1' }]]],
  [{}, [write([three, document('c', chunks(2, 'commit'), [], { corpus: 'commit' })]), ['dev.purgeCorpora', { projectId: 'p1', corpora: ['commit'] }]]],
  [{}, [write([three]), ['dev.purgeCorpora', { projectId: 'p1', corpora: ['commit', 'conversation'] }], ['dev.purgeCorpora', { projectId: 'p1', corpora: [] }]]],
  [{}, [['dev.recordTurns', { projectId: 'p1', sessions: [
    { sessionId: 's1', turns: [{ turnUuid: 'u1', ts: 1767225600000, model: 'claude-opus', usage }, { turnUuid: 'u2', ts: null, model: null, usage }], indexedAt: '2026-01-02T03:04:05.678Z' },
    { sessionId: 's3', turns: [{ turnUuid: 'u3', ts: 5, model: null, usage, subagentId: 'agent-1', agentType: 'review', spawnDepth: 2, parentToolUseId: 'tool-1' }], indexedAt: '2026-01-02T03:04:05.678Z' },
    { sessionId: 's2', turns: [], indexedAt: '2026-01-03T03:04:05.678Z' },
  ] }], ['dev.recordTurns', { projectId: 'p1', sessions: [] }]]],
  [{}, [['dev.syncWork', {}]]],
];

export default {
  'worker-methods': { now: NOW, call: run, inputs: cases },
};

// The store is what the methods write through. Naming it keeps its source in the list of the recording.
void RetrievalStore;
