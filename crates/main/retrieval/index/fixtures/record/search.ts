// Searches over a real index, and the ranking of what they find. The recorder has no sqlite-vec, so the
// distances are computed here, with the 32-bit numbers sqlite-vec computes them with.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { markRange, searchConversationMemory } from '../../../../../../src/main/retrieval/memory-search';
import {
  boardRecordTasks, codeFloorFor, forgetConversationOwners, indexedConversationNodes, relatedKeywordQuery, rollUpRelatedWork, searchRelatedWork, searchRelatedWorkAcross, selectCodePassages, selectHandedTasks,
} from '../../../../../../src/main/retrieval/related-work';
import { RetrievalStore } from '../../../../../../src/main/retrieval/retrieval-store';
import { vecTableName } from '../../../../../../src/main/retrieval/corpora';
import { markVecCapable } from '../../../../../../src/main/retrieval/vec-support';

type Json = unknown;
interface Piece { text: string; vector?: number[]; at?: number | null; uuid?: string | null; role?: string }
interface Doc { corpus: string; docId: string; sessionId?: string | null; taskId?: string | null; pieces: Piece[] }
interface World { id: string; sql: string; model: string; docs: Doc[] }

const distanceOf = (left: Float32Array, right: Float32Array): number => {
  let sum = 0;
  left.forEach((value, index) => {
    const step = Math.fround(value - right[index]);
    sum = Math.fround(sum + Math.fround(step * step));
  });
  return Math.fround(Math.sqrt(sum));
};

RetrievalStore.prototype.searchSemantic = function searchSemantic(this: { db: Database.Database; vecHoldsModel(tag: string): boolean }, query, limit, corpora, modelTag) {
  if (!this.vecHoldsModel(modelTag)) return [];
  const merged = corpora.flatMap((corpus) => {
    const rows = this.db.prepare(`SELECT rowid AS id, embedding FROM ${vecTableName(corpus)}`).all() as Array<{ id: number; embedding: Buffer }>;
    return rows
      .map((row) => ({ chunkId: row.id, distance: distanceOf(query, new Float32Array(new Uint8Array(row.embedding).buffer)) }))
      .sort((left, right) => left.distance - right.distance).slice(0, limit);
  });
  return merged.sort((left, right) => left.distance - right.distance).slice(0, limit).map((hit, index) => ({ ...hit, rank: index + 1 }));
} as RetrievalStore['searchSemantic'];

/** Opens the projects of a case. One it does not have cannot be opened. */
function open(worlds: World[]) {
  const databases = new Map(worlds.map((world) => {
    const db = new Database(':memory:');
    runProjectMigrations(db);
    db.exec(world.sql);
    markVecCapable(db);
    for (const corpus of ['conversation', 'task', 'code']) db.exec(`CREATE TABLE memory_vec_${corpus} (rowid INTEGER PRIMARY KEY, embedding BLOB)`);
    const store = new RetrievalStore(db);
    for (const doc of world.docs) {
      const pieces = doc.pieces.map((piece, seq) => ({
        seq, text: piece.text, contentHash: `${doc.docId} ${seq}`, tokenEstimate: 1, role: piece.role ?? 'user', tsStart: piece.at ?? null, tsEnd: null, turnUuidStart: piece.uuid ?? null, turnUuidEnd: null,
      }));
      const { insertedIds } = store.upsertDocument({ corpus: doc.corpus, docId: doc.docId, sessionId: doc.sessionId ?? null, taskId: doc.taskId ?? null, agentSessionId: null, metaJson: null }, pieces);
      const rows = doc.pieces.flatMap((piece, seq) => (piece.vector ? [{ chunkId: insertedIds[seq], vector: new Float32Array(piece.vector), contentHash: `${doc.docId} ${seq}` }] : []));
      store.writeEmbeddings(rows, world.model);
    }
    return [world.id, db] as const;
  }));
  return (projectId: string) => {
    const db = databases.get(projectId);
    if (!db) throw new Error('cannot open it');
    return db;
  };
}

interface Model { modelTag: string; noiseFloor: number; vectors: number[][] | null | 'fails' }
/** A model that answers the same whatever it is asked, and notes what that was. */
function embedderOf(model: Model | null, asked: Json[]) {
  return model && {
    modelTag: model.modelTag, dimensions: 4, noiseFloor: model.noiseFloor,
    embed: async (texts: string[], options: Json) => {
      asked.push([texts, options]);
      if (model.vectors === 'fails') throw new Error('timed out');
      return model.vectors && model.vectors.map((vector) => new Float32Array(vector));
    },
  };
}

async function conversations(worlds: World[], search: { model: Model | null; projects: string[] } & Record<string, Json>) {
  const asked: Json[] = [];
  const { model, projects, ...rest } = search;
  const hits = await searchConversationMemory({ ...rest, projects: projects.map((id) => ({ id, name: `Project ${id}` })), embedder: embedderOf(model, asked), getDb: open(worlds) } as never);
  return { asked, hits };
}

/** One project when `across` is false. The nodes and tasks come from the index, or are given. */
async function related(worlds: World[], input: { model: Model | null; projects: string[]; across: boolean; withTasks: boolean; pinned?: string[]; vectors?: number[][] } & Record<string, Json>) {
  const asked: Json[] = [];
  const { model, projects, across, withTasks, pinned, vectors, ...rest } = input;
  const getDb = open(worlds);
  const nodesOf = (projectId: string) => {
    forgetConversationOwners(projectId);
    return { projectId, nodes: indexedConversationNodes(projectId, getDb), recordOnlyTasks: withTasks ? boardRecordTasks(projectId, getDb) : undefined };
  };
  const common = {
    ...rest, embedder: embedderOf(model, asked), getDb, pinnedKeys: pinned && new Set(pinned), queryVectors: vectors?.map((vector) => new Float32Array(vector)),
  };
  const work = across
    ? await searchRelatedWorkAcross({ ...common, projects: projects.map(nodesOf) } as never)
    : await searchRelatedWork({ ...common, ...nodesOf(projects[0]) } as never);
  return { asked, work: { ...work, passages: Object.fromEntries(work.passages as Map<string, string>), elapsedMs: 0 } };
}

const T = '2026-12-01T00:00:00.000Z';
const BOARD = `DELETE FROM swimlanes;
  INSERT INTO swimlanes (id, name, role, position, created_at) VALUES ('todo', 'To Do', 'todo', 0, '${T}');
  INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, created_at, updated_at) VALUES
    ('t1', 1, 'Relay', 'd', 'todo', 0, '${T}', '${T}'), ('t2', 2, 'Phone', 'd', 'todo', 0, '${T}', '${T}'), ('t3', NULL, 'Only a card', 'd', 'todo', 0, '${T}', '${T}');
  INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at) VALUES
    ('s1', 't1', 'claude_agent', 'claude', '/w', '${T}'), ('s2', 't2', 'codex_agent', 'codex', '/w', '${T}'), ('s3', 't1', 'mystery', 'x', '/w', '${T}')`;
const LONG = `${'long  words\n'.repeat(30)}😀`;
const HOME: World = {
  id: 'home', sql: BOARD, model: 'm@4', docs: [
    { corpus: 'conversation', docId: 'd1', sessionId: 's1', taskId: 't1', pieces: [
      { text: 'the relay dials the phone', vector: [1, 0, 0, 0], at: 100, uuid: 'u1' }, { text: 'a phone answers the Relay, and the relay closes', vector: [0.8, 0.6, 0, 0], at: 300.5, role: 'assistant' }, { text: 'nothing here', vector: [0, 0, 1, 0], at: 200 }] },
    { corpus: 'conversation', docId: 'd2', sessionId: 's2', taskId: 't2', pieces: [{ text: 'the phone rings twice', vector: [0.6, 0.8, 0, 0], at: 50, uuid: 'u2' }, { text: LONG, vector: [0.7, 0.1, 0.7, 0] }] },
    { corpus: 'conversation', docId: 'd3', sessionId: 's3', taskId: 't1', pieces: [{ text: 'relay relay relay', vector: [0.9, 0.3, 0.1, 0.2] }] },
    { corpus: 'conversation', docId: 'd4', sessionId: 'gone', taskId: null, pieces: [{ text: 'a relay of no task', vector: [0.5, 0.5, 0.5, 0.5], uuid: 'u4' }] },
    { corpus: 'conversation', docId: 'd5', sessionId: null, taskId: 'missing', pieces: [{ text: 'relay without a session', vector: [0.95, 0.1, 0, 0] }] },
    { corpus: 'task', docId: 't1', taskId: 't1', pieces: [{ text: 'Relay\nthe relay of the phone', vector: [0.99, 0.1, 0, 0] }] },
    { corpus: 'task', docId: 't3', taskId: 't3', pieces: [{ text: 'Only a card\nabout the phone relay', vector: [0.7, 0.7, 0.1, 0] }] },
    { corpus: 'task', docId: 'backlog', taskId: null, pieces: [{ text: 'a relay idea', vector: [0.9, 0.2, 0, 0] }] },
    { corpus: 'commit', docId: 'abc', taskId: 't2', pieces: [{ text: 'fix(relay): dial again', at: 900 }] }, { corpus: 'commit', docId: 'def', taskId: null, pieces: [{ text: 'relay: unlinked' }] },
    { corpus: 'code', docId: 'src/relay.ts', pieces: [
      { text: 'src/relay.ts\n\n\nconst relay = 1;  \n\n', vector: [1, 0.05, 0, 0] }, { text: 'src/relay.ts\nfunction dial() {}', vector: [0.97, 0.2, 0, 0] }, { text: 'src/relay.ts\nthird', vector: [0.9, 0.35, 0, 0] }] },
    { corpus: 'code', docId: 'src/phone.ts', pieces: [{ text: 'no path line', vector: [0.72, 0.69, 0, 0] }] }, { corpus: 'code', docId: 'src/far.ts', pieces: [{ text: 'src/far.ts\nfar', vector: [0, 0, 0, 1] }] },
  ],
};
const AWAY: World = {
  id: 'away', sql: BOARD.replace("'Phone'", "'Away phone'"), model: 'm@4', docs: [
    { corpus: 'conversation', docId: 'd1', sessionId: 's1', taskId: 't1', pieces: [{ text: 'another relay', vector: [0.98, 0.15, 0, 0], at: 1 }] },
    { corpus: 'conversation', docId: 'd9', sessionId: 's2', taskId: 't2', pieces: [{ text: 'phone', vector: [0.1, 0.9, 0, 0] }] },
    { corpus: 'code', docId: 'src/relay.ts', pieces: [{ text: 'src/relay.ts\naway', vector: [0.99, 0.12, 0, 0] }] },
  ],
};
const EMPTY: World = { id: 'empty', sql: '', model: 'm@4', docs: [] };
const OTHER_MODEL: World = { ...AWAY, id: 'other', model: 'old@4' };
const MANY: World = {
  id: 'many', sql: '', model: 'm@4', docs: Array.from({ length: 30 }, (_, index) => ({ corpus: 'conversation', docId: `d${index}`, sessionId: `s${index}`, taskId: null, pieces: [{ text: `relay ${'word '.repeat(index)}`, vector: [1, index / 40, 0, 0], at: index }] })),
};
/** Its cards match far less than its conversations, or far more. */
const uneven = (id: string, conversation: number[], card: number[]): World => ({
  id, sql: BOARD, model: 'm@4', docs: [
    { corpus: 'conversation', docId: 'd1', sessionId: 's1', taskId: 't1', pieces: [{ text: 'a talk', vector: conversation, at: 1 }] }, { corpus: 'task', docId: 't3', taskId: 't3', pieces: [{ text: 'a card', vector: card }] },
  ],
});
const LOW_CARDS = uneven('low-cards', [1, 0, 0, 0], [0.4, 0.9, 0, 0]);
const HIGH_CARDS = uneven('high-cards', [0.3, 0.95, 0, 0], [1, 0, 0, 0]);
/** Forty better matches of no task come before those of the task. */
const BUSY: World = {
  id: 'busy', sql: BOARD, model: 'm@4', docs: [
    ...Array.from({ length: 40 }, (_, index) => ({ corpus: 'conversation', docId: `x${index}`, sessionId: `x${index}`, taskId: null, pieces: [{ text: 'relay relay', vector: [1, index / 100, 0, 0], at: index }] })),
    { corpus: 'conversation', docId: 'd1', sessionId: 's1', taskId: 't1', pieces: [{ text: `relay ${'word '.repeat(60)}`, vector: [0.5, 0.8, 0, 0], at: 1 }] },
  ],
};
/** The cut of a snippet and that of a passage go through an emoji. */
const SPLIT: World = {
  id: 'split', sql: BOARD, model: 'm@4', docs: [159, 219].map((length, index) => ({ corpus: 'conversation', docId: `d${index}`, sessionId: `s${index + 1}`, taskId: `t${index + 1}`, pieces: [{ text: `${'x'.repeat(length)}😀 end`, vector: [1, index / 10, 0, 0], at: 1 }] })),
};
const WORLDS = [HOME, AWAY, EMPTY, OTHER_MODEL, MANY, LOW_CARDS, HIGH_CARDS, BUSY, SPLIT];
const model = (noiseFloor = 0, vectors: Model['vectors'] = [[1, 0, 0, 0]], modelTag = 'm@4'): Model => ({ modelTag, noiseFloor, vectors });

const search = (query: string, projects: string[], used: Model | null, more: object = {}) => ({ query, projects, model: used, ...more });
const ask = (question: string, projects: string[], used: Model | null, more: object = {}) => ({ question, projects, model: used, across: projects.length > 1, withTasks: true, ...more });

const placement = (id: number, docId: string, more: object = {}) => ({ id, corpus: 'conversation', docId, sessionId: `session of ${docId}`, taskId: null, tsStart: id * 10, turnUuidStart: `u${id}`, ...more });
const node = (docId: string, taskId: string | null, more: object = {}) => ({ docKey: `conversation::${docId}`, taskId, displayId: 7, title: `Title of ${docId}`, ...more });
const rollUp = (semantic: Json[], lexical: Json[], placements: Array<{ id: number }>, nodes: Array<{ docKey: string }>, tasks: Array<{ taskId: string }> = []) => rollUpRelatedWork({
  semantic, lexical, placements: new Map(placements.map((entry) => [entry.id, entry])), nodesByDocKey: new Map(nodes.map((entry) => [entry.docKey, entry])), recordOnlyTasks: new Map(tasks.map((entry) => [entry.taskId, entry])),
} as never);
const near = (chunkId: number, relevance: number) => ({ chunkId, relevance });
const word = (chunkId: number, rank: number) => ({ chunkId, rank });
/** Tasks whose scores fall from 1 by `step`. */
const falling = (count: number, step: number) => Array.from({ length: count }, (_, index) => ({ key: `k${index}`, score: 1 - index * step }));
const passage = (path: string, relevance: number) => ({ path, text: 't', relevance });

export default {
  'search-conversations': {
    call: conversations,
    inputs: [
      search('relay', ['home'], null), search('  relay ph ', ['home'], null), search(' ', ['home'], model()), search('"" "', ['home'], null), search('nothing-matches', ['home'], null),
      search('relay', ['home'], model(0.6), { embedWaitMs: 250 }), search('zzz', ['home'], model(0)), search('zzz', ['home'], model(0.6)), search('zzz', ['home'], model(1)), search('zzz', ['home'], model(0.95, [[0, 0, 0.1, 0.9]])),
      search('relay', ['home'], model(0.6, null)), search('relay', ['home'], model(0.6, 'fails')), search('relay', ['home'], model(0.6, [])), search('relay', ['home'], model(0, [[1, 0, 0, 0]], 'other@4')),
      search('relay', ['home', 'none', 'away', 'empty', 'other'], model(0.3)), search('relay', ['home'], model(0.3), { taskId: 't1' }), search('relay', ['away', 'home'], model(0.3), { taskId: 't2' }), search('relay', ['home'], null, { taskId: 'nobody' }), search('relay', ['home'], null, { taskId: '' }),
      search('relay', ['many'], model()), search('relay', ['many'], null, { k: 3 }), search('relay', ['many', 'home'], null, { k: 0 }),
      search('relay', ['busy'], model(), { taskId: 't1' }), search('relay', ['busy'], null, { taskId: 't1' }), search('zzz', ['busy'], model(), { taskId: 't1' }), search('zzz', ['split'], model()),
    ].map((input) => [WORLDS.filter((world) => input.projects.includes(world.id)), input]),
  },
  'related-work': {
    call: related,
    inputs: [
      ask('What did the relay cost?', ['home'], null), ask('relay', ['home'], model(0.6)), ask('relay', ['home'], model(0)), ask('relay', ['home'], model(1)), ask('relay', ['home'], model(0.6), { withTasks: false }), ask('what is it', ['home'], null), ask('what is it', ['home'], model(0.3)),
      ask('relay', ['home'], model(0.3, 'fails')), ask('relay', ['home'], model(0.3, null)), ask('relay', ['home'], model(0.3, [[1, 0, 0, 0]], 'other@4')), ask('and that?', ['home'], model(0.3, [[1, 0, 0, 0], [0, 1, 0, 0]]), { anchorQuestions: ['Which phone rings?', 'relay'], embedWaitMs: 40 }),
      ask('relay', ['home'], model(0.3), { code: true }), ask('where is dialRelay', ['home'], model(0.3), { code: true }), ask('relay', ['home'], null, { code: true }), ask('relay', ['home'], model(0.3), { keywordText: 'phone' }), ask('relay', ['home'], model(0.3), { keywordText: '' }),
      ask('relay', ['home'], model(0.3), { vectors: [[0, 1, 0, 0]] }), ask('relay', ['none'], model()), ask('relay', ['empty'], model()), ask('relay', ['many'], model(0), { pinned: ['conversation:conversation::d29', 'nobody'] }),
      ask('relay', ['home', 'away', 'none', 'empty'], model(0.3), { code: true, pinned: ['t2'], keywordText: 'phone' }), ask('relay phone', ['away', 'home'], null), ask('phone', ['home', 'other'], model(0.6), { code: true, anchorQuestions: ['relay'] }), ask('relay', ['none', 'empty'], null),
      ask('relay', ['many', 'home'], model(0.9), { code: true, pinned: ['conversation:conversation::d29'] }),
      ask('zzz', ['low-cards'], model()), ask('zzz', ['high-cards'], model()), ask('zzz', ['split'], model()),
    ].map((input) => [WORLDS.filter((world) => input.projects.includes(world.id)), input]),
  },
  'mark-range': {
    call: (snippet: string, query: string) => { const range = markRange(snippet, query); return [range.start, range.end]; },
    inputs: [
      ['the Relay dials', 'relay'], ['the relay', '"the relay" dials'], ['a relay', '" relay'], ['a " b', '"'], ['the relay', 'phone'], ['the relay', ' '], ['😀 Größe', 'GRÖSSE größe'], ['😀 Größe', 'größe'], ['İ relay', 'relay'], ['ΟΔΟΣ', 'οδος'], ['a\u00A0b', '\u00A0b'],
    ],
  },
  'keyword-query': {
    call: relatedKeywordQuery,
    inputs: [['What did the relay cost?'], ['what is it'], [''], ['NEAR(a "b") -relay größe'], [Array.from({ length: 40 }, (_, index) => `word${index}`).join(' ')]],
  },
  'code-floor': { call: codeFloorFor, inputs: [['how does the relay dial'], ['where is dialRelay']] },
  'roll-up': {
    call: rollUp,
    inputs: [
      [[near(1, 0.9), near(2, 0.7), near(3, 0.95), near(4, 0.1), near(5, 0.15), near(99, 1)], [word(2, 3), word(1, 5), word(6, 1), word(7, 300)],
        [placement(1, 'a'), placement(2, 'b', { tsStart: 5 }), placement(3, 'c', { tsStart: null, turnUuidStart: null }), placement(4, 'c'), placement(5, 'c', { tsStart: 1 }), placement(6, 'd', { sessionId: null }), placement(7, 'out')],
        [node('a', 't1'), node('b', 't1', { title: 'Second' }), node('c', null, { title: null, displayId: null }), node('d', 't4')]],
      [[near(1, 0.8), near(2, 0.9)], [word(3, 1), word(4, 2), word(5, 2)],
        [placement(1, 'a', { taskId: 't1' }), placement(2, 't1', { corpus: 'task', taskId: 't1' }), placement(3, 'sha', { corpus: 'commit', taskId: 't2' }), placement(4, 'loose', { corpus: 'commit' }), placement(5, 'sha2', { corpus: 'commit', taskId: 't9' })],
        [node('a', 't1')], [{ taskId: 't1', displayId: 1, title: 'Board one' }, { taskId: 't2', displayId: null, title: 'Board two' }] as never],
      [[near(1, 0.5), near(2, 0.5)], [], [placement(1, 'a'), placement(2, 'b')], [node('a', 't1'), node('b', 't2')]], [[], [], [], []], [[near(1, 0)], [word(1, 201)], [placement(1, 'a')], [node('a', 't1')]],
      // What the original's logarithm adds for each count of pieces from 1 to 50.
      [Array.from({ length: 1_275 }, (_, index) => near(index, 0.5)), [], Array.from({ length: 1_275 }, (_, index) => placement(index, `d${Math.floor((Math.sqrt(8 * index + 1) - 1) / 2)}`, { tsStart: null })), Array.from({ length: 50 }, (_, index) => node(`d${index}`, null))],
    ],
  },
  'hand-over': {
    call: (count: number, step: number, pinned: string[]) => selectHandedTasks(falling(count, step) as never, new Set(pinned)).map((task) => (task as { key: string }).key),
    inputs: [[0, 0.1, []], [5, 0.3, []], [30, 0.05, ['k3', 'k25', 'k99']], [30, 0.02, []], [100, 0.001, ['k90']], [15, 0, []]],
  },
  'code-passages': {
    call: selectCodePassages,
    inputs: [
      [[], 0.4], [[passage('a', 0.5), passage('b', 0.9), passage('a', 0.8), passage('a', 0.7), passage('c', 0.4), passage('d', 0.39)], 0.4], [Array.from({ length: 9 }, (_, index) => passage(`f${index}`, 0.5)), 0.4],
    ],
  },
};
