// The parts of the worker that keep something between two requests, each by itself.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { isCheckpointHoldLine } from '../../../../../../src/main/retrieval/worker/checkpoint-labels';
import { createCheckpointPacer } from '../../../../../../src/main/retrieval/worker/checkpoint-pacing';
import { closedProjectFailure, projectClosedError } from '../../../../../../src/main/retrieval/worker/closed-projects';
import { createHistoryReadQueue } from '../../../../../../src/main/retrieval/worker/history-read-queue';
import { createIndexStatusReader, totalsKeptMs } from '../../../../../../src/main/retrieval/worker/index-status';
import { insert, several } from './projection';
import { onTimeline } from './timeline';

type Json = unknown;
type Step = [string, ...Json[]];

const NOW = '2026-12-24T09:08:07.654Z';

/** Reads of the status, with projects that change between them. A turn may take long, as when another request ran. */
async function status(projectIds: string[], steps: Step[]): Promise<Json[]> {
  const databases = new Map(projectIds.map((id) => {
    const database = new Database(':memory:');
    runProjectMigrations(database);
    return [id, database];
  }));
  return onTimeline(async (timeline) => {
    let turnMs = 0;
    const realNow = performance.now;
    performance.now = () => timeline.elapsed();
    const reader = createIndexStatusReader(() => Date.now(), async () => { timeline.trace.push(['turn']); timeline.advance(turnMs); });
    const run: Record<string, (...values: never[]) => Json> = {
      sql: (id: string, text: string) => { databases.get(id)?.exec(text); return null; },
      turn: (ms: number) => { turnMs = ms; return null; },
      advance: (ms: number) => { timeline.advance(ms); return null; },
      forget: (id: string) => { reader.forget(id); return null; },
      read: (ids: string[], more: object = {}) => reader.readAll((id) => {
        const database = databases.get(id);
        if (!database) throw new Error('no such project');
        return database;
      }, { projectIds: ids, modelTag: 'm@8', semantic: false, summaries: false, ...more }),
    };
    const answers: Json[] = [];
    try {
      for (const [name, ...values] of steps) {
        const answer = await run[name](...(values as never[]));
        answers.push([answer, timeline.trace.splice(0)]);
      }
    } finally {
      performance.now = realNow;
    }
    return answers;
  });
}

const chunk = (id: string, seq: number, more: Record<string, Json> = {}) => insert('memory_chunks', { corpus: 'conversation', doc_id: id, seq, session_id: id, task_id: id, role: 'user', text: `${id} ${seq}`, content_hash: 'h', token_estimate: 1, created_at: NOW, ...more });
const document = (id: string, more: Record<string, Json> = {}) => insert('memory_index_state', { corpus: 'conversation', doc_id: id, session_id: id, entry_count: 1, chunk_count: 1, status: 'ok', indexed_at: NOW, ...more });
const filled = (project: string, count: number): Step => ['sql', project, several(count, (index) => [document(`d${index}`), chunk(`d${index}`, 0, index % 2 ? { embedded_model: 'm@8' } : {})]).flat().join(';\n')];
const three = [filled('a', 2), filled('b', 3), filled('c', 1)];

const statuses: [string[], Step[]][] = [
  // What each holds, one without conversations, one that is asked for twice, and one that is not there.
  [['a', 'b', 'c', 'empty'], [...three, ['read', ['c', 'gone', 'a', 'empty', 'b', 'a']], ['read', ['c', 'a']], ['read', []], ['read', ['a'], { semantic: true }], ['read', ['a'], { semantic: true, summaries: true }], ['read', ['a'], { modelTag: 'n@8', semantic: true }]]],
  // The totals are kept for a while, whatever changes.
  [['a'], [filled('a', 2), ['read', ['a']], filled('a', 5), ['read', ['a']], ['advance', 40_000], ['read', ['a']], ['advance', 40_000], ['read', ['a']], filled('a', 6), ['read', ['a']], ['forget', 'a'], ['read', ['a']]]],
  // Time runs out, and the ones that were left out go first the next time.
  [['a', 'b', 'c'], [...three, ['turn', 1990], ['read', ['a', 'b', 'c']], ['read', ['a', 'b', 'c']], ['read', ['a', 'b', 'c']], ['turn', 0], ['read', ['a', 'b', 'c']]]],
  [['a', 'b', 'c'], [...three, ['turn', 1985], ['read', ['a', 'b', 'c']], ['read', ['a', 'b', 'c']]]],
  [['a', 'b', 'c'], [...three, ['turn', 1986], ['read', ['a', 'b', 'c']], ['forget', 'a'], ['read', ['a', 'b', 'c']]]],
  // One that cannot be read any more, and comes back.
  [['a', 'b'], [filled('a', 1), filled('b', 1), ['read', ['a', 'b']], ['advance', 90_000], ['sql', 'a', 'ALTER TABLE memory_index_state RENAME TO hidden'], ['read', ['a', 'b']], ['sql', 'a', 'ALTER TABLE hidden RENAME TO memory_index_state'], ['read', ['a', 'b']]]],
];

type Ask = [at: number, name: string, key: string | null, takes: number];

/** What each ask got, and when. What happens in the same millisecond has no order anybody can see. */
const queue = (asks: Ask[], limits: { maxDepth: number; maxWaitMs: number; maxTotalMs: number }) => onTimeline(async (timeline) => {
  const reads = createHistoryReadQueue(limits);
  const log: [number, string, string][] = [];
  const later = (ms: number) => new Promise<void>((resolve) => { setTimeout(resolve, ms); });
  for (const [at, name, key, takes] of asks) {
    void later(at)
      .then(() => reads.run(key ?? undefined, async () => { log.push([timeline.elapsed(), name, 'began']); await later(takes); return name; }))
      .then((outcome) => { log.push([timeline.elapsed(), name, outcome.ran ? 'read' : outcome.reason]); });
  }
  await timeline.run();
  return log.sort((left, right) => left[0] - right[0] || (left.join() < right.join() ? -1 : 1));
});

const LIMITS = { maxDepth: 8, maxWaitMs: 5_000, maxTotalMs: 10_000 };
const stories: Ask[][] = [
  [[0, 'a', null, 100], [10, 'b', null, 100], [20, 'c', null, 100]],
  // The same view asks again, before and after the first one began.
  [[0, 'a', 'x', 100], [10, 'b', 'x', 100], [20, 'c', 'x', 100], [30, 'd', 'y', 100], [40, 'e', 'x', 100], [600, 'f', 'x', 100]],
  [[0, 'a', '', 100], [10, 'b', '', 100], [20, 'c', '', 100]],
  // Too many, one of which is let in once there is room.
  [...several(10, (index): Ask => [index, `r${index}`, null, 100]), [150, 'late', null, 10]],
  // Waited too long, one that did just not, and one whose time is up while it runs.
  [[0, 'a', null, 5_020], [10, 'b', null, 5], [30, 'c', null, 5]],
  [[0, 'a', null, 12_000], [10, 'b', null, 5], [6_000, 'c', 'x', 5], [8_000, 'd', null, 5], [11_000, 'e', 'x', 5]],
];

const pacing = (commits: [number, string][]) => {
  const databases: Record<string, object> = { a: {}, b: {} };
  let now = 0;
  const copied: Json[] = [];
  const committed = createCheckpointPacer({ now: () => now, checkpoint: (database) => { copied.push([now, Object.keys(databases).find((name) => databases[name] === database)]); } });
  for (const [at, name] of commits) { now = at; committed(databases[name] as never); }
  return copied;
};

const SHUT = 'The database connection is not open';
const errors: Record<string, () => unknown> = {
  shut: () => new TypeError(SHUT),
  other: () => new Error('x'),
  closed: () => projectClosedError('a'),
};
const failure = (kind: string, method: string, params: Json) => (closedProjectFailure(errors[kind](), method, params, (id) => id === 'a') as Error).message;

export default {
  'index-status': { now: NOW, call: status, inputs: statuses },
  'history-queue': { now: NOW, call: queue, inputs: [...stories.map((story) => [story, LIMITS]), [[[0, 'a', null, 50], [1, 'b', null, 50], [2, 'c', null, 50]], { maxDepth: 2, maxWaitMs: 10, maxTotalMs: 1_000 }],
    // One that is refused takes nobody's place, and one that waited exactly as long as it may is read.
    [[[0, 'a', 'x', 50], [1, 'b', 'x', 50], [2, 'c', 'x', 50]], { maxDepth: 2, maxWaitMs: 100, maxTotalMs: 1_000 }], [[[0, 'a', null, 110], [10, 'b', null, 5]], { maxDepth: 8, maxWaitMs: 100, maxTotalMs: 1_000 }], [[[0, 'a', null, 111], [10, 'b', null, 5]], { maxDepth: 8, maxWaitMs: 100, maxTotalMs: 1_000 }]] },
  'checkpoint-pacing': { call: pacing, inputs: [[[[0, 'a'], [1, 'a'], [999, 'a'], [999, 'b'], [1000, 'a'], [1500, 'a'], [1999, 'b'], [2000, 'a']]], [[]]] },
  'checkpoint-line': { call: isCheckpointHoldLine, inputs: ['', 'held 900 ms in db:checkpoint-tick', 'held 900 ms in db:checkpoint-after-write\r\n', 'held in db:checkpoint-tick again', 'db:checkpoint-tick', 'held in db:checkpoint', 'held in method:db.checkpoint'].map((line) => [line]) },
  'totals-kept': { call: totalsKeptMs, inputs: ['', 'a', 'p', '00000000-0000-4000-8000-000000000001', '3f2a7c11-9d0e-4b52-8a6f-1c5d7e9b0a42', 'projekt-ä😀', 'x'.repeat(300)].map((id) => [id]) },
  'closed-failure': { call: failure, inputs: ['shut', 'other', 'closed'].flatMap((kind) => [...['index.sweep', 'project.close'].map((method): Json[] => [kind, method, { projectId: 'a' }]), ...[{ projectId: 'b' }, null, {}, { projectId: 3 }, 'a'].map((params): Json[] => [kind, 'index.sweep', params])]) },
};
