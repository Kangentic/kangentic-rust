// Whole maps over a real database with the app's own tables. The recorder has no sqlite-vec, so the table of vectors is
// a plain one, and all that changes the index is SQL.
import { createHash } from 'node:crypto';
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { buildPercent, createGraphService } from '../../../../../../src/main/retrieval/graph/graph-service';
import {
  buildNodeNeighborLists, computeProjectionSleepMs, isProjectionFresh, readCachedProjection, runProjectionPass,
} from '../../../../../../src/main/retrieval/graph/projection-engine';
import { RetrievalStore } from '../../../../../../src/main/retrieval/retrieval-store';
import { markVecCapable } from '../../../../../../src/main/retrieval/vec-support';
import { onTimeline } from './timeline';

type Json = unknown;
type Step = [string, ...Json[]];

const NOW = '2026-12-24T09:08:07.654Z';
const T = '2026-12-01T00:00:00.000Z';
const LATER = '2026-12-02T00:00:00.000Z';
export const TAG = 'm@8';
const OTHER_TAG = 'n@8';
export const WIDTH = 8;

export const several = <Item>(count: number, make: (index: number) => Item) => Array.from({ length: count }, (_, index) => make(index));
const literal = (value: Json) => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
export const insert = (table: string, row: Record<string, Json>) => `INSERT OR REPLACE INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`;
const sql = (...texts: string[]): Step => ['sql', texts.join(';\n')];

/** A unit vector made from the text and the model, so another text or model has another one. */
function vectorOf(text: string, tag: string, width = WIDTH): string {
  const digest = createHash('sha256').update(`${tag}\n${text}`).digest();
  const values = several(width, (index) => digest[index] / 255 - 0.5);
  const norm = Math.sqrt(values.reduce((sum, value) => sum + value * value, 0));
  return Buffer.from(Float32Array.from(values, (value) => value / norm).buffer).toString('hex');
}

const docIdOf = (document: number) => `doc-${String(document).padStart(3, '0')}`;
const textOf = (docId: string, seq: number, variant = '') => `Chunk ${seq} of ${docId}${variant}: café`;
const chunkId = (document: number, seq: number) => document * 1000 + seq + 1;
const indexed = (document: number, count: number, at = T) => insert('memory_index_state', { corpus: 'conversation', doc_id: docIdOf(document), session_id: `s${document}`, entry_count: count, chunk_count: count, status: 'ok', indexed_at: at });
const chunk = (document: number, seq: number, variant = '') => insert('memory_chunks', {
  id: chunkId(document, seq), corpus: 'conversation', doc_id: docIdOf(document), seq, session_id: `s${document}`, task_id: `t${document}`, role: 'user', text: textOf(docIdOf(document), seq, variant),
  content_hash: `${document}-${seq}${variant}`, token_estimate: 10, ts_start: 1000 * document + seq, ts_end: 1000 * document + seq + 1, created_at: T,
});
const embed = (document: number, seq: number, variant = '', tag = TAG) => [
  `INSERT OR REPLACE INTO memory_vec_conversation (rowid, embedding) VALUES (${chunkId(document, seq)}, x'${vectorOf(textOf(docIdOf(document), seq, variant), tag)}')`,
  `UPDATE memory_chunks SET embedded_model = '${tag}' WHERE id = ${chunkId(document, seq)}`,
].join(';\n');
const drop = (document: number, seq: number) => `DELETE FROM memory_chunks WHERE id = ${chunkId(document, seq)}; DELETE FROM memory_vec_conversation WHERE rowid = ${chunkId(document, seq)}`;

/** Conversations of `chunks` pieces each, the first `embedded` of them with a vector. */
export const conversations = (documents: number, chunks: number, embedded = chunks): Step => sql(...several(documents, (document) => [
  ...several(chunks, (seq) => chunk(document, seq)), indexed(document, chunks), ...several(embedded, (seq) => embed(document, seq)),
]).flat());

const TITLES = [
  'Terminal wheel scroll repaint', 'Fix terminal input lag', 'terminalResize loses rows', 'Terminal scrollback is blank', 'Schema migration for summaries', 'Add schema columns', 'schema_index tuning', 'Schema cleanup',
  'GitHub issues import', 'GitHub pull request state', 'Sync GitHub labels', 'Release notes wording',
];
export const board = (documents: number): Step => sql(
  'DELETE FROM swimlanes', insert('swimlanes', { id: 'work', name: 'Work', role: null, position: 0, created_at: T }), insert('swimlanes', { id: 'done', name: 'Done', role: 'done', position: 1, created_at: T }),
  ...several(documents, (document) => [
    ...(document % 7 === 6 ? [] : [insert('tasks', { id: `t${document}`, display_id: document % 5 === 4 ? null : document + 1, title: TITLES[document % TITLES.length], description: 'd', swimlane_id: document % 3 === 0 ? 'done' : 'work', position: document, created_at: T, updated_at: T })]),
    ...(document % 7 === 6 ? [] : [insert('sessions', {
      id: `s${document}`, task_id: `t${document}`, session_type: document % 4 === 3 ? 'codex_agent' : 'claude_agent', command: 'c', cwd: '/w', started_at: T, agent_session_id: docIdOf(document),
      ...(document % 2 === 0 && { applied_model: 'Opus 5', applied_effort: 'high', total_duration_ms: 60000 + document, total_cost_usd: 0.1 * document, total_input_tokens: 100 * document, total_output_tokens: 10 }),
    })]),
  ]).flat(),
);
export const summaries = (documents: number, words = 'Fixed the wheel scroll repaint in alt screen mode.', at = T): Step => sql(...several(documents, (document) => insert('memory_task_summaries', { task_id: `t${document}`, summary: `${words} It was number ${document}.`, input_hash: 'h', agent: 'claude', created_at: at })));

const VECTORS: Step = ['vectors'];
const SUMS: Step = ['query', 'SELECT doc_id, version, model_tag, dimensions, chunk_count, embedded_count, indexed_at, text_bytes, folded_count, hex(full_sum) AS full_sum, prefix_through_seq, prefix_count, prefix_text_bytes, hex(prefix_sum) AS prefix_sum FROM memory_doc_sums ORDER BY doc_id'];
export const width = (dimensions: number) => sql(insert('memory_meta', { key: 'vec_dims', value: String(dimensions) }));

interface PassOptions { modelTag?: string; dimensions?: number; dutyCycle?: number; scanBatch?: number; abortAt?: number; sqlAt?: [number, string] }

async function run(steps: Step[]): Promise<Json> {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  let store = new RetrievalStore(db);
  let beforeSleep: (count: number) => void = () => undefined;
  let sleeps = 0;
  const answers = await onTimeline(async (timeline) => {
    const { trace } = timeline;
    const graph = createGraphService({
      getDb: () => db,
      onChanged: (projectId) => trace.push(['changed', projectId]),
      onBuildProgress: (projectId, progress) => trace.push(['progress', projectId, progress]),
    });
    // Another step, right after the `left`th piece of work with this label.
    let during: { left: number; label: string; step: Step } | null = null;
    const noted = trace.push.bind(trace);
    trace.push = (entry: Json) => {
      const count = noted(entry);
      const [kind, label] = entry as string[];
      if (during && kind === 'work' && label === during.label) {
        during.left -= 1;
        if (during.left === 0) {
          const [name, ...values] = during.step;
          during = null;
          named[name](...(values as never[]));
        }
      }
      return count;
    };
    let namesOn = false;
    graph.setSummaryNamesOn(() => namesOn);
    let lastKey: string | null = null;
    const named: Record<string, (...values: never[]) => Json> = {
      sql: (text: string) => { db.exec(text); return null; },
      query: (text: string) => db.prepare(text).all(),
      vectors: () => {
        markVecCapable(db);
        db.exec('CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB)');
        store = new RetrievalStore(db);
        return store.hasVec;
      },
      pass: async (options: PassOptions) => {
        const signal = { aborted: false };
        sleeps = 0;
        beforeSleep = (count) => {
          if (options.abortAt === count) signal.aborted = true;
          if (options.sqlAt?.[0] === count) db.exec(options.sqlAt[1]);
        };
        let answer: Json = 'never ended';
        let ended = false;
        void runProjectionPass({
          store, modelTag: options.modelTag ?? TAG, dimensions: options.dimensions ?? WIDTH, dutyCycle: options.dutyCycle, scanBatch: options.scanBatch, signal,
          onProgress: ({ stage, fraction }) => trace.push(['at', stage, fraction]),
        }).then(
          (result) => { answer = result && { map: JSON.stringify(result.projection), counts: result.counts }; },
          (error: Error) => { answer = { error: error.message }; },
        ).finally(() => { ended = true; });
        await timeline.run(() => ended);
        beforeSleep = () => undefined;
        return answer;
      },
      advance: (ms: number) => { timeline.advance(ms); return null; },
      settle: async () => { await timeline.run(); return null; },
      namesOn: (on: boolean) => { namesOn = on; return null; },
      refresh: (modelTag: string, dimensions: number) => graph.markDirty('p', modelTag, dimensions),
      snapshot: (modelTag: string, known: string | null) => {
        const wire = graph.getSnapshotWire('p', modelTag, known === 'last' ? lastKey : known);
        lastKey = wire.projectionKey ?? null;
        return wire;
      },
      projection: () => graph.getProjection('p'),
      requestNames: (urgent: boolean) => { graph.requestRegionNames('p', urgent); return null; },
      forget: () => { graph.forget('p'); return null; },
      during: (left: number, label: string, step: Step) => { during = { left, label, step }; return null; },
    };
    const made: Json[] = [];
    for (const [name, ...values] of steps) {
      let answer: Json;
      try {
        const made = named[name](...values as never[]);
        // Without an await, so that nothing else runs before the trace is cut.
        answer = (made instanceof Promise ? await made : made) ?? null;
      } catch (error) {
        answer = { error: (error as Error).message };
      }
      // The work and the rests since the last step, in their order.
      made.push({ answer, trace: trace.splice(0) });
    }
    return made;
  }, () => { sleeps += 1; beforeSleep(sleeps); });
  db.close();
  return answers;
}

const PASS: Step = ['pass', {}];
const twelve = [VECTORS, board(12), conversations(12, 4, 3)];
const small = [VECTORS, conversations(3, 5)];
const passes: Step[][] = [
  // Nothing, one, two, and enough for regions.
  [VECTORS, PASS, SUMS], [PASS], [VECTORS, conversations(1, 1), PASS, SUMS], [VECTORS, board(2), conversations(2, 3), PASS],
  [...twelve, PASS, SUMS, PASS, SUMS],
  [VECTORS, board(60), conversations(60, 1), PASS],
  // Read in small pages, and what a page of vectors holds at most.
  [...small, ['pass', { scanBatch: 2 }], SUMS], [VECTORS, conversations(1, 45), PASS, SUMS], [VECTORS, conversations(1, 420), PASS],
  // Longer rests, shorter ones and none.
  [...small, ['pass', { dutyCycle: 0.45 }], ['pass', { dutyCycle: 1, modelTag: OTHER_TAG }], ['pass', { dutyCycle: 0 }]],
  // A width that is not the one of the vectors, and none.
  [...small, ['pass', { dimensions: 4 }], SUMS, PASS, SUMS], [...small, ['pass', { dimensions: 0 }]],
  // A piece without a vector ends the run of the kept sum, and so does one whose vector is gone.
  [VECTORS, conversations(2, 6, 0), sql(...[0, 1, 3, 4, 5].map((seq) => embed(0, seq)), ...several(6, (seq) => embed(1, seq)), `DELETE FROM memory_vec_conversation WHERE rowid = ${chunkId(1, 2)}`), PASS, SUMS],
  [VECTORS, conversations(1, 6, 5), PASS, SUMS], [VECTORS, conversations(1, 6, 4), PASS, SUMS], [VECTORS, conversations(2, 3, 0), PASS, SUMS], [VECTORS, conversations(1, 3), PASS, SUMS],
  // The tail grew, the newest piece was written anew, and a piece inside the kept sum was.
  [...small, PASS, sql(chunk(0, 5), chunk(0, 6), embed(0, 5), embed(0, 6), indexed(0, 7, LATER)), PASS, SUMS],
  [...small, PASS, sql(drop(0, 4), chunk(0, 4, '!'), embed(0, 4, '!'), indexed(0, 5, LATER)), PASS, SUMS],
  [...small, PASS, sql(drop(0, 1), chunk(0, 1, '!'), embed(0, 1, '!'), indexed(0, 5, LATER)), PASS, SUMS],
  // Only the time of the index moved, or it is gone.
  [...small, PASS, sql(indexed(1, 5, LATER)), PASS, SUMS], [...small, PASS, sql('DELETE FROM memory_index_state'), PASS, SUMS, sql(indexed(0, 5, T), indexed(1, 5, LATER)), PASS, SUMS],
  // A conversation that is new, and those that are gone.
  [...small, PASS, sql(chunk(3, 0), embed(3, 0), indexed(3, 1), ...several(5, (seq) => drop(1, seq))), PASS, SUMS],
  [VECTORS, conversations(70, 1), PASS, sql("DELETE FROM memory_chunks WHERE doc_id >= 'doc-003'"), PASS, SUMS],
  // Another model.
  [...small, PASS, sql(...several(3, (document) => several(5, (seq) => embed(document, seq, '', OTHER_TAG))).flat()), ['pass', { modelTag: OTHER_TAG }], SUMS],
  // Stopped after each kind of wait.
  ...[1, 2, 3, 4, 7, 9, 10, 11, 12, 13, 14, 15, 16].map((abortAt): Step[] => [...small, ['pass', { abortAt }], SUMS]),
  [VECTORS, conversations(70, 1), PASS, sql("DELETE FROM memory_chunks WHERE doc_id >= 'doc-003'"), ['pass', { abortAt: 1 }], SUMS],
  // Written to while it is read.
  [...small, ['pass', { sqlAt: [1, [chunk(0, 5), embed(0, 5), indexed(0, 6, LATER)].join(';')] }], SUMS, PASS, SUMS],
  [...small, PASS, sql(chunk(0, 5), embed(0, 5), indexed(0, 6, LATER)), ['pass', { sqlAt: [2, `${drop(0, 1)}`] }], SUMS, PASS, SUMS],
  // A second pass over conversations without vectors, and over more kept sums than one page.
  [VECTORS, conversations(2, 3, 0), PASS, PASS, SUMS], [VECTORS, conversations(130, 1), PASS, sql(chunk(120, 1), embed(120, 1), indexed(120, 2, LATER)), PASS, SUMS],
];

const REFRESH: Step = ['refresh', TAG, WIDTH];
const SETTLE: Step = ['settle'];
const SNAPSHOT: Step = ['snapshot', TAG, null];
const AGAIN: Step = ['snapshot', TAG, 'last'];
const NAMES: Step = ['query', "SELECT value FROM memory_meta WHERE key = 'graph_region_names'"];
const ready = [...twelve, width(WIDTH)];
const NAMED = [...ready, summaries(6), ['namesOn', true], REFRESH, SETTLE] as Step[];
const LAST = '2026-12-03T00:00:00.000Z';
const REBUILT = sql("UPDATE memory_meta SET value = replace(value, '\"signature\":\"m@8:', '\"signature\":\"m@8:9') WHERE key = 'graph_projection_v11'");
const services: Step[][] = [
  // The first build, what is said of it meanwhile, and what is there after it.
  [...ready, SNAPSHOT, REFRESH, SNAPSHOT, REFRESH, SETTLE, SNAPSHOT, AGAIN, SNAPSHOT, ['snapshot', TAG, 'other'], NAMES, ['projection']],
  // A refresh says nothing of how far it is.
  [...ready, REFRESH, SETTLE, sql(chunk(12, 0), embed(12, 0), indexed(12, 1)), SNAPSHOT, REFRESH, SNAPSHOT, SETTLE, SNAPSHOT],
  // With summaries, and when they change, go off and come on.
  [...ready, summaries(6), ['namesOn', true], REFRESH, SETTLE, SNAPSHOT, NAMES, summaries(8, 'Reworked the schema migration.', LATER), AGAIN, SETTLE, NAMES, AGAIN, ['namesOn', false], AGAIN, SETTLE, AGAIN, NAMES, ['namesOn', true], AGAIN, SETTLE, NAMES],
  [...ready, summaries(6), ['namesOn', true], REFRESH, SETTLE, summaries(7, 'Capped it.', LATER), ['requestNames', false], ['requestNames', false], ['requestNames', true], SETTLE, NAMES, ['requestNames', true], SETTLE],
  // Names that do not fit are made again.
  [...ready, REFRESH, SETTLE, sql("UPDATE memory_meta SET value = '{}' WHERE key = 'graph_region_names'"), AGAIN, SETTLE, NAMES, sql("DELETE FROM memory_meta WHERE key = 'graph_region_names'"), ['projection'], SETTLE, NAMES],
  // No vectors at all, a map that cannot be read, and a request for names with no map.
  [conversations(0, 0), REFRESH, SNAPSHOT, SETTLE], [...ready, sql(insert('memory_meta', { key: 'graph_projection_v11', value: '{' })), SNAPSHOT, REFRESH, SETTLE, SNAPSHOT], [...ready, ['requestNames', true], SETTLE],
  // A first build that fails holds the next one off for a minute.
  [VECTORS, ['refresh', TAG, 0], SETTLE, SNAPSHOT, REFRESH, ['advance', 59_000], REFRESH, ['advance', 1_000], REFRESH, SETTLE, SNAPSHOT],
  [VECTORS, ['refresh', TAG, 0], SETTLE, ['forget'], REFRESH, SETTLE],
  // Nothing in the index, and a width and a model of its own.
  [VECTORS, REFRESH, SETTLE, SNAPSHOT, AGAIN], [...ready, ['refresh', 'asked@4', 4], SETTLE, ['snapshot', 'asked@4', null]], [...twelve, ['refresh', 'asked@8', WIDTH], SETTLE, ['snapshot', 'asked@8', null]],
  // Forgotten while it is built, and asked for again at once.
  [...ready, REFRESH, ['forget'], SNAPSHOT, SETTLE, SNAPSHOT], [...ready, REFRESH, ['forget'], REFRESH, SETTLE, SNAPSHOT], [...ready, REFRESH, SETTLE, ['requestNames', true], ['forget'], SETTLE],
  // Names that can wait are made five minutes after the last ones, unless somebody cannot wait meanwhile.
  [...NAMED, summaries(7, 'Capped it.', LATER), ['requestNames', true], SETTLE, summaries(8, 'Reworked the schema.', LAST), ['requestNames', false], ['advance', 100_000], ['requestNames', false], SETTLE, NAMES],
  [...NAMED, summaries(7, 'Capped it.', LATER), ['requestNames', true], SETTLE, summaries(8, 'Reworked the schema.', LAST), ['advance', 100_000], ['requestNames', false], ['requestNames', true], SETTLE, NAMES, ['advance', 400_000], ['requestNames', false], SETTLE],
  // While they are made: asked for again, forgotten, written about, and the map built anew.
  ...([['requestNames', false], ['requestNames', true], ['forget'], summaries(8, 'Reworked the schema.', LAST), REBUILT] as Step[]).flatMap((step) => [1, 3].map((left): Step[] => [
    ...NAMED, summaries(7, 'Capped it.', LATER), ['during', left, 'graph:region-names', step], ['requestNames', true], SETTLE, NAMES, AGAIN, SETTLE, NAMES,
  ])),
  [...ready, ['during', 2, 'graph:region-names', ['forget']], REFRESH, SETTLE, SNAPSHOT], [...ready, ['during', 2, 'graph:region-names', REBUILT], REFRESH, SETTLE, NAMES],
  // Another project's work in the index.
  [...ready, sql(insert('memory_chunks', { corpus: 'task', doc_id: 't0', seq: 0, task_id: 't0', role: 'task', text: 'Wörter', content_hash: 'h', token_estimate: 2, embedded_model: TAG, created_at: T }), insert('memory_chunks', { corpus: 'code', doc_id: 'src/a.ts', seq: 0, role: 'code', text: 'let a;', content_hash: 'h', token_estimate: 2, created_at: T })), SNAPSHOT, REFRESH, SETTLE, SNAPSHOT],
];

const lists = (neighbors: Array<[number, Array<[number, number]>]>, rowCount: number, perNode: number) => buildNodeNeighborLists(neighbors.map(([row, near]) => ({ row, neighbors: near.map(([other, similarity]) => ({ row: other, similarity })) })), rowCount, perNode);
const fresh = (signature: string | null, tag: string, chunks: number, newest: number) => isProjectionFresh(signature === null ? null : { signature } as never, tag, chunks, newest);
const cached = (value: string | null) => {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  if (value !== null) db.exec(insert('memory_meta', { key: 'graph_projection_v11', value }));
  return readCachedProjection(new RetrievalStore(db)) !== null;
};

export default {
  'map-pass': { now: NOW, call: run, inputs: passes.map((steps) => [steps]) },
  'map-service': { now: NOW, call: run, inputs: services.map((steps) => [steps]) },
  'map-rest': { call: computeProjectionSleepMs, inputs: [[100, 0.2], [100, 0.45], [0, 0.2], [33.5, 0.2], [100, 1], [100, 2], [100, 0], [100, -1]] },
  'map-percent': { call: buildPercent, inputs: (['reading', 'placing', 'naming'] as const).flatMap((stage) => [-1, 0, 0.0105, 0.5, 0.99, 0.334, 2 / 3, 1, 2].map((share) => [stage, share])) },
  'map-fresh': { call: fresh, inputs: [[null, 'm', 1, 2], ['m:1:2', 'm', 1, 2], ['m:1:2', 'm', 0, 2], ['m:1:2', 'm', 1, 3], ['m:1:2', 'n', 1, 2]] },
  'map-near': { call: lists, inputs: [[[[0, [[1, 0.9], [2, 0.5]]], [2, [[0, 0.5]]], [5, [[0, 1]]]], 4, 1], [[], 0, 6], [[[1, [[0, 0.25], [2, 0.125]]]], 2, 6]] },
  'map-unread': { call: cached, inputs: [[null], ['{'], ['null'], ['']] },
};
