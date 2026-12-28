// The four sweeps and the commit search over a real database with the app's own tables. Only git is scripted.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import type { TreeEntry } from '../../../../../../src/main/retrieval/branch-git';
import { sweepChangeRecords } from '../../../../../../src/main/retrieval/change/change-indexer';
import { batchesBySize, purgeCodeRecords, sweepCodeRecords } from '../../../../../../src/main/retrieval/code/code-indexer';
import { branchSizeOf, codeStatus } from '../../../../../../src/main/retrieval/code/code-status';
import { sweepCommitRecords } from '../../../../../../src/main/retrieval/commit/commit-indexer';
import { searchCommits } from '../../../../../../src/main/retrieval/commit/commit-search';
import type { CommitEntry } from '../../../../../../src/main/retrieval/commit/commit-record';
import { readTaskRecordSources, sweepTaskRecords } from '../../../../../../src/main/retrieval/task/task-indexer';

type Json = unknown;
type Step = [string, ...Json[]];

const NOW = '2026-12-24T09:08:07.654Z';
const NOW_MS = Date.parse(NOW);
const DAY = 24 * 60 * 60 * 1000;
const T = '2026-12-01T00:00:00.000Z';
const ROOT = '/home/dev/repo';
const TOOLS = [{ tool: 'Edit', pathField: 'file_path' }, { tool: 'Write', pathField: 'file_path' }];

interface Git {
  head: { ref: string; sha: string } | null;
  commits: CommitEntry[];
  ancestors: string[];
  /** Path, blob id, content (null for one git lacks), and a size when it is not that of the content. */
  files: Array<[string, string, string | null, number?]>;
  /** What fails: `log`, `tree` or `blobs`. */
  fails: string | null;
}

/** Runs the steps in order. Each answer is what the step returned, with what git was asked. */
async function run(steps: Step[]): Promise<Json> {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  let git: Git = { head: null, commits: [], ancestors: [], files: [], fails: null };
  let calls: Json[] = [];
  const size = (content: string | null, given?: number) => given ?? Buffer.byteLength(content ?? '');
  const fails = (what: string) => { if (git.fails === what) throw new Error('git failed'); };
  const deps = {
    getDb: (projectId: string) => { if (projectId !== 'p') throw new Error('no such project'); return db; },
    toolsFor: (sessionType: string) => (sessionType === 'claude_agent' ? TOOLS : []),
    clock: () => 0,
    yieldToEventLoop: async () => undefined,
    readHead: async (path: string, base: string) => { calls.push(['head', path, base]); return git.head; },
    readLog: async (path: string, head: string, since: string | null, max: number) => {
      calls.push(['log', path, head, since, max]);
      fails('log');
      const stop = since ? git.commits.findIndex((commit) => commit.sha === since) : -1;
      return stop === -1 ? git.commits : git.commits.slice(0, stop);
    },
    isAncestor: async (path: string, ancestor: string, head: string) => { calls.push(['ancestor', path, ancestor, head]); return git.ancestors.includes(ancestor); },
    listTree: async (path: string, commit: string): Promise<TreeEntry[]> => {
      calls.push(['tree', path, commit]);
      fails('tree');
      return git.files.map(([name, blob, content, given]) => ({ path: name, blob, size: size(content, given) }));
    },
    readBlobs: async (path: string, blobs: ReadonlyArray<string>) => {
      calls.push(['blobs', path, [...blobs]]);
      fails('blobs');
      return new Map(git.files.filter(([, blob, content]) => content !== null && blobs.includes(blob)).map(([, blob, content]) => [blob, Buffer.from(content as string)]));
    },
  };
  /** Says to go on `times` times, and then to stop. */
  const going = (times: Json) => { let asked = 0; return () => { asked += 1; return times === null || times === undefined || asked <= (times as number); }; };
  const iso = { ...deps, now: () => NOW };
  const ms = { ...deps, now: () => NOW_MS };
  const named: Record<string, (...values: never[]) => Json> = {
    sql: (sql: string) => { db.exec(sql); return null; },
    query: (sql: string) => db.prepare(sql).all(),
    git: (change: Partial<Git>) => { git = { ...git, ...change }; return null; },
    sources: () => readTaskRecordSources(db),
    tasks: (project: string, times: Json) => sweepTaskRecords(project, going(times), iso),
    changes: (project: string, path: string | null, times: Json) => sweepChangeRecords(project, path, going(times), iso),
    commits: (project: string, path: string | null, allowFullRead: boolean, times: Json) => sweepCommitRecords(project, path, 'main', { allowFullRead, shouldContinue: going(times) }, ms),
    code: (project: string, path: string | null, allowFullRead: boolean, times: Json) => sweepCodeRecords(project, path, 'main', { allowFullRead, shouldContinue: going(times) }, ms),
    purge: (project: string, times: Json) => purgeCodeRecords(project, deps.getDb, going(times)),
    search: (query: string, taskId: string | null, limit: number) => searchCommits(db, query, { taskId: taskId ?? undefined, limit }),
  };
  const answers: Json[] = [];
  for (const [name, ...values] of steps) {
    calls = [];
    let answer: Json;
    try {
      answer = (await named[name](...values as never[])) ?? null;
    } catch (error) {
      answer = { error: (error as Error).message };
    }
    answers.push(['commits', 'code'].includes(name) ? { answer, calls } : answer);
  }
  db.close();
  return answers;
}

const sql = (text: string): Step => ['sql', text];
const literal = (value: Json) => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
const insert = (table: string, row: Record<string, Json>): Step => sql(`INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`);
const together = (...steps: Step[]): Step => sql(steps.map(([, text]) => text).join(';\n'));

const BOARD = sql(`DELETE FROM swimlanes; INSERT INTO swimlanes (id, name, role, position, created_at) VALUES ('todo', 'To Do', 'todo', 0, '${T}')`);
const task = (id: string, title: string, more: Record<string, Json> = {}): Step =>
  insert('tasks', { id, display_id: Number(id.replace(/\D/g, '')) || null, title, description: `About ${title}.`, swimlane_id: 'todo', position: 0, created_at: T, updated_at: '2026-12-02T00:00:00.000Z', ...more });
const backlog = (id: string, title: string, more: Record<string, Json> = {}): Step =>
  insert('backlog_tasks', { id, title, description: `Later: ${title}`, position: 0, created_at: T, updated_at: '2026-12-03T00:00:00.000Z', ...more });
const summary = (taskId: string, text: string, at: string): Step =>
  insert('memory_task_summaries', { task_id: taskId, summary: text, input_hash: 'h', agent: 'claude', created_at: at });
const session = (id: string, type: string): Step => insert('sessions', { id, task_id: 't1', session_type: type, command: 'c', cwd: '/w', started_at: T });
/** A passage as another indexer left it. */
const passage = (corpus: string, docId: string, seq: number, text: string, more: Record<string, Json> = {}): Step =>
  insert('memory_chunks', { corpus, doc_id: docId, seq, role: 'assistant', text, content_hash: `${corpus}-${docId}-${seq}`, token_estimate: 5, created_at: T, ...more });
const state = (corpus: string, docId: string, more: Record<string, Json> = {}): Step =>
  insert('memory_index_state', { corpus, doc_id: docId, status: 'ok', indexed_at: '2026-12-10T00:00:00.000Z', ...more });
/** A conversation of a task that says this. */
const mention = (taskId: string, text: string, at: number, indexedAt = '2026-12-10T00:00:00.000Z', name = 'talk'): Step => together(
  passage('conversation', `${name}-${taskId}`, 0, text, { task_id: taskId, session_id: `s-${taskId}`, ts_start: at, ts_end: at }),
  state('conversation', `${name}-${taskId}`, { indexed_at: indexedAt }),
);

const CHUNKS: Step = ['query', 'SELECT corpus, doc_id, seq, session_id, task_id, agent_session_id, role, text, content_hash, token_estimate, ts_start, ts_end, created_at FROM memory_chunks ORDER BY id'];
const STATES: Step = ['query', 'SELECT * FROM memory_index_state ORDER BY corpus, doc_id'];
const META: Step = ['query', "SELECT key, value FROM memory_meta WHERE key LIKE '%head' OR key LIKE '%marker' ORDER BY key"];
const LINKS: Step = ['query', "SELECT s.doc_id, s.entry_count, s.indexed_at, c.task_id FROM memory_index_state s LEFT JOIN memory_chunks c ON c.corpus = s.corpus AND c.doc_id = s.doc_id WHERE s.corpus = 'commit' ORDER BY s.doc_id"];
const COUNTS: Step = ['query', 'SELECT corpus, COUNT(*) AS documents, SUM(chunk_count) AS chunks FROM memory_index_state GROUP BY corpus ORDER BY corpus'];
const HELD: Step = ['query', 'SELECT corpus, doc_id, COUNT(*) AS chunks FROM memory_chunks GROUP BY corpus, doc_id ORDER BY corpus, doc_id'];
/** Fails what `event` does to one document, until the trigger is dropped. */
const refuse = (name: string, event: string, table: string, row: string, docId: string): Step => sql(`CREATE TRIGGER ${name} BEFORE ${event} ON ${table} WHEN ${row}.doc_id = '${docId}' BEGIN SELECT RAISE(ABORT, 'database is locked'); END`);
const drop = (name: string): Step => sql(`DROP TRIGGER ${name}`);

const TASKS: Step = ['tasks', 'p'];
const LONG = 'A paragraph about the relay and the phone. '.repeat(30);
const manyTasks = Array.from({ length: 40 }, (_, index) => task(`t${index + 1}`, `Task number ${index + 1}`));

const tasks: Step[][] = [
  [BOARD, TASKS, task('t1', 'Fix the relay', { labels: '["bug","phone"]' }), task('t2', 'Pair the phone', { description: `${LONG}\n\n${LONG}` }), backlog('b1', 'An idea', { labels: '["later"]' }), summary('t2', 'It pairs by a code.', '2026-12-05T00:00:00.000Z'),
    ['sources'], TASKS, CHUNKS, STATES, TASKS,
    // Moved only: read again, and no passage is written.
    sql(`UPDATE tasks SET updated_at = '2026-12-09T00:00:00.000Z' WHERE id = 't1'`), TASKS, CHUNKS, STATES,
    // A new text, a new summary, one that is gone, and one that left the backlog.
    sql(`UPDATE tasks SET description = 'Other', updated_at = '2026-12-10T00:00:00.000Z' WHERE id = 't2'`), summary('t1', 'The timer was wrong.', '2026-12-11T00:00:00.000Z'), sql('DELETE FROM backlog_tasks'), task('t3', 'An idea'), TASKS, CHUNKS, STATES,
    sql(`DELETE FROM tasks WHERE id = 't2'`), TASKS, HELD, TASKS],
  // A record of another version, times nobody can read, and passages without a state.
  [BOARD, task('t1', 'One', { updated_at: 'never' }), task('t2', 'Two', { updated_at: '2026-12-02' }), TASKS, STATES, TASKS, sql(`UPDATE memory_index_state SET source_path = 'task-record-v0' WHERE doc_id = 't1'`), TASKS,
    passage('task', 'left', 0, 'left behind'), state('task', 'only-state'), passage('conversation', 'c', 0, 'stays'), TASKS, HELD, STATES],
  // Without a backlog, without a project, without tasks.
  [BOARD, task('t1', 'One'), backlog('b1', 'Item'), TASKS, sql('DROP TABLE backlog_tasks'), TASKS, HELD, ['tasks', 'other'], sql('ALTER TABLE tasks RENAME TO gone'), ['sources'], TASKS, HELD],
  // Stopped before each slice and after the last one, then finished.
  ...[0, 1, 2, 3, 4].map((times): Step[] => [BOARD, together(...manyTasks), ['tasks', 'p', times], HELD, TASKS, COUNTS, sql('DELETE FROM tasks'), ['tasks', 'p', times], HELD, TASKS, COUNTS]),
  // One that cannot be written, and one that cannot be removed. The rest are.
  [BOARD, task('t1', 'One'), task('t2', 'Two'), task('t3', 'Three'), refuse('no_two', 'INSERT', 'memory_chunks', 'new', 't2'), TASKS, HELD, STATES, drop('no_two'), TASKS, HELD, refuse('no_state', 'UPDATE', 'memory_index_state', 'new', 't1'), refuse('no_state_insert', 'INSERT', 'memory_index_state', 'new', 't1'),
    sql(`UPDATE tasks SET title = 'New', updated_at = '2026-12-09T00:00:00.000Z'`), TASKS, CHUNKS, STATES, drop('no_state'), drop('no_state_insert'), refuse('no_delete', 'DELETE', 'memory_chunks', 'old', 't3'), sql('DELETE FROM tasks'), TASKS, HELD, STATES, drop('no_delete'), TASKS, HELD, STATES],
  // One text that is more than a slice may write.
  [BOARD, task('t1', 'Long', { description: LONG.repeat(80) }), task('t2', 'Short'), TASKS, COUNTS, sql(`DELETE FROM tasks WHERE id = 't1'`), TASKS, COUNTS],
];

const edit = (path: string) => `Tool: Edit {"file_path":${JSON.stringify(path)},"old_string":"a"}`;
const CHANGES: Step = ['changes', 'p', ROOT];
const talk = (docId: string, seq: number, text: string, more: Record<string, Json> = {}): Step => passage('conversation', docId, seq, text, { session_id: 's1', task_id: 't1', agent_session_id: docId, ts_start: 10 + seq, ts_end: 20 + seq, ...more });
const changes: Step[][] = [
  [BOARD, task('t1', 'One'), CHANGES, session('s1', 'claude_agent'), session('s2', 'other_agent'),
    talk('a1', 0, `${edit(`${ROOT}/src/a.ts`)}\n${edit('src/b.ts')}`), talk('a1', 1, `${edit(`${ROOT}/.kangentic/worktrees/x/src/a.ts`)}\n${edit('/tmp/out.ts')}`, { ts_end: null }), state('conversation', 'a1', { session_id: 's1' }),
    talk('a2', 0, 'only talk'), state('conversation', 'a2', { session_id: 's1' }), talk('a3', 0, edit('src/c.ts'), { session_id: 's2' }), state('conversation', 'a3', { session_id: 's2' }), state('conversation', 'a4', { session_id: 's1' }),
    // Its own session is not on the passages, and one names a session that is gone.
    talk('a5', 0, edit('src/d.ts'), { session_id: null, task_id: null }), state('conversation', 'a5', { session_id: 's1' }), talk('a6', 0, edit('src/e.ts'), { session_id: 'gone' }), state('conversation', 'a6', { session_id: 's1' }), talk('a7', 0, edit('src/f.ts'), { session_id: null }), state('conversation', 'a7'), talk('a8', 0, edit('src/g.ts'), { session_id: '' }), state('conversation', 'a8', { session_id: 's1' }),
    CHANGES, CHUNKS, STATES, CHANGES,
    // Read again when the conversation was, whatever it says now.
    sql(`UPDATE memory_index_state SET indexed_at = '2026-12-12T00:00:00.000Z' WHERE corpus = 'conversation' AND doc_id = 'a1'`), sql(`UPDATE memory_chunks SET text = 'nothing' WHERE corpus = 'conversation' AND doc_id = 'a1'`), CHANGES, HELD, STATES, ['changes', 'p', null], ['changes', 'other', ROOT]],
  // Without a folder of the project, times nobody can read, another version.
  [BOARD, task('t1', 'One'), session('s1', 'claude_agent'), talk('a1', 0, `${edit(`${ROOT}/src/a.ts`)}\n${edit('src/b.ts')}`), state('conversation', 'a1', { indexed_at: 'never' }), ['changes', 'p', null], CHUNKS, STATES, CHANGES, sql(`UPDATE memory_index_state SET source_path = 'change-record-v0' WHERE corpus = 'change'`), CHANGES, CHUNKS],
  // More passages than one page, with a last page that is full.
  ...[400, 401].map((count): Step[] => [BOARD, task('t1', 'One'), session('s1', 'claude_agent'), session('s2', 'other_agent'),
    together(...Array.from({ length: count }, (_, seq) => talk('a1', seq, edit(`src/file${seq % 7}.ts`), { ts_end: seq === 5 ? 9_999 : seq, session_id: seq > 399 ? 's2' : 's1', task_id: seq > 399 ? 't2' : 't1' }))), state('conversation', 'a1'), CHANGES, ['query', "SELECT * FROM memory_index_state WHERE corpus = 'change'"], ['query', "SELECT text, session_id, task_id, ts_end FROM memory_chunks WHERE corpus = 'change'"]]),
  // Stopped after some conversations, and during the writes.
  ...[0, 1, 2, 3, 4].map((times): Step[] => [BOARD, task('t1', 'One'), session('s1', 'claude_agent'), ...['a1', 'a2'].flatMap((id) => [talk(id, 0, edit('src/a.ts')), state('conversation', id)]), ['changes', 'p', ROOT, times], STATES]),
  [BOARD, task('t1', 'One'), session('s1', 'claude_agent'), ...['a1', 'a2'].flatMap((id) => [talk(id, 0, edit('src/a.ts')), state('conversation', id)]), refuse('no_one', 'INSERT', 'memory_index_state', 'new', 'a1'), CHANGES, HELD, drop('no_one'), CHANGES, HELD, sql('ALTER TABLE memory_index_state RENAME TO gone'), CHANGES],
  // The first page is of two sessions and two tasks, and the last passage of it is of another one.
  [BOARD, task('t1', 'One'), session('s1', 'claude_agent'), session('s2', 'claude_agent'), talk('a1', 0, edit('src/a.ts'), { session_id: null, task_id: null }), talk('a1', 1, edit('src/b.ts'), { session_id: 's2', task_id: 't2' }), talk('a1', 2, edit('src/c.ts')), state('conversation', 'a1'), CHANGES, CHUNKS, STATES],
  // One conversation that cannot be read: its text is no text.
  [BOARD, task('t1', 'One'), session('s1', 'claude_agent'), ...['a1', 'a2'].flatMap((id) => [talk(id, 0, edit('src/a.ts')), state('conversation', id)]), sql(`UPDATE memory_chunks SET text = X'00ff' WHERE corpus = 'conversation' AND doc_id = 'a1'`), CHANGES, HELD],
];

const sha = (seed: number) => seed.toString(16).padStart(40, '0');
const commit = (seed: number, subject: string, committedMs: number, body = ''): CommitEntry => ({ sha: sha(seed), committedMs, subject, body });
const head = (seed: number, ref = 'origin/main') => ({ ref, sha: sha(seed) });
const COMMITS: Step = ['commits', 'p', ROOT, true];
const FIRST = commit(1, 'feat: first thing on the branch', NOW_MS - 3 * DAY);
const SECOND = commit(2, 'feat: second thing on the branch', NOW_MS - 2 * DAY, 'Why.\n\nCo-Authored-By: A <a@example.com>');
const THIRD = commit(3, 'feat: third thing on the branch', NOW_MS - DAY);
const three: Step = ['git', { head: head(3), commits: [THIRD, SECOND, FIRST] }];
const old = NOW_MS - 15 * DAY;
const orphans = (count: number): Step[] => [
  BOARD, task('t9', 'Doomed'), mention('t9', Array.from({ length: count }, (_, index) => `fix(graph): relabel case ${index + 1} keeps its names`).join('\n'), old - 60_000),
  ['git', { head: head(count), commits: Array.from({ length: count }, (_, index) => commit(index + 1, `fix(graph): relabel case ${index + 1} keeps its names`, old + index)).reverse() }],
  COMMITS, sql(`DELETE FROM memory_chunks WHERE corpus = 'conversation'; DELETE FROM tasks WHERE id = 't9'`),
];
const commits: Step[][] = [
  // Tied to the task that said it first, no later than a minute after the commit.
  [BOARD, task('t1', 'Writer'), task('t2', 'Reviewer'), mention('t1', 'Tool: Write {"content":"feat: second thing on the branch"}', SECOND.committedMs - 60_000), mention('t2', 'abc feat: second thing on the branch', SECOND.committedMs + DAY), mention('t2', 'feat: third thing on the branch', THIRD.committedMs + 60_000, T, 'late'), mention('t2', 'feat: first thing on the branch', FIRST.committedMs + 60_001, T, 'later'),
    three, COMMITS, CHUNKS, STATES, META, COMMITS, META],
  // Moved on, rewritten, another branch, another version, emptied.
  [BOARD, ['git', { head: head(1), commits: [FIRST] }], COMMITS, ['git', { head: head(3), commits: [THIRD, SECOND, FIRST], ancestors: [sha(1)] }], ['commits', 'p', ROOT, false], LINKS, META,
    ['git', { head: head(4), commits: [commit(4, 'feat: the rewritten commit instead', NOW_MS), FIRST] }], ['commits', 'p', ROOT, false], COMMITS, HELD, ['git', { head: head(4, 'origin/trunk') }], ['commits', 'p', ROOT, false], COMMITS, META,
    sql(`UPDATE memory_meta SET value = replace(value, '"version":1', '"version":0') WHERE key = 'commit_index_head'`), COMMITS, sql('DELETE FROM memory_index_state'), ['commits', 'p', ROOT, false], COMMITS, sql(`UPDATE memory_index_state SET source_path = 'commit-record-v0'`), COMMITS, sql(`UPDATE memory_meta SET value = 'no json' WHERE key = 'commit_index_head'`), COMMITS, META],
  // Nothing to read.
  [BOARD, COMMITS, ['commits', 'p', null, true], ['commits', 'p', '', true], ['commits', 'other', ROOT, true], three, ['commits', 'p', ROOT, false], ['commits', 'p', ROOT, true, 0], ['git', { fails: 'log' }], COMMITS, STATES, META, ['git', { fails: null, commits: [] }], COMMITS, META],
  // Says nothing, or too little to find a task by. Two with one subject.
  [BOARD, task('t1', 'One'), mention('t1', 'fix it now please', old), ['git', { head: head(5), commits: [commit(5, '', NOW_MS), commit(4, 'fix it', NOW_MS), commit(3, 'fix it now', NOW_MS), commit(2, 'fix it now', NOW_MS - 1), commit(1, ' ', NOW_MS, 'body')] }], COMMITS, CHUNKS, STATES],
  // Its conversation comes later. It is looked for again only after one came into the index, and not for an old commit.
  [BOARD, task('t1', 'Late'), ['git', { head: head(2), commits: [commit(2, 'fix(memory): drop the stale coverage cache', NOW_MS - DAY), commit(1, 'fix(old): a commit from long ago', NOW_MS - 14 * DAY - 1), commit(3, 'fix(edge): a commit just young enough', NOW_MS - 14 * DAY)] }], COMMITS, META,
    passage('conversation', 'c1', 0, 'fix(memory): drop the stale coverage cache\nfix(old): a commit from long ago\nfix(edge): a commit just young enough', { task_id: 't1', ts_start: 5, ts_end: 5 }), COMMITS, LINKS, state('conversation', 'c1'), ['commits', 'p', ROOT, true, 1], LINKS, META, COMMITS, LINKS, META, COMMITS],
  // Its task was deleted, and another one said it too.
  [BOARD, task('t1', 'First'), task('t2', 'Second'), mention('t1', 'fix(graph): keep region names across', NOW_MS - 2 * DAY), mention('t2', 'fix(graph): keep region names across', NOW_MS - 2 * DAY + 5), ['git', { head: head(1), commits: [commit(1, 'fix(graph): keep region names across', NOW_MS - DAY)] }], COMMITS, LINKS, sql(`DELETE FROM memory_chunks WHERE task_id = 't1' AND corpus = 'conversation'; DELETE FROM tasks WHERE id = 't1'`), COMMITS, LINKS, META],
  // Many of a deleted task, stopped and finished.
  ...[null, 1, 2, 3, 4].map((times): Step[] => [...orphans(33), ['commits', 'p', ROOT, true, times], LINKS, COMMITS, LINKS]),
  // One that fails between its two writes, on either side, and a slice that is undone when it commits.
  [...orphans(3), refuse('no_task', 'UPDATE OF task_id', 'memory_chunks', 'new', sha(2)), COMMITS, LINKS, drop('no_task'), COMMITS, LINKS],
  [...orphans(3), refuse('no_state', 'UPDATE', 'memory_index_state', 'new', sha(2)), COMMITS, LINKS, drop('no_state'), COMMITS, LINKS],
  [...orphans(3), sql(`PRAGMA foreign_keys = ON; CREATE TABLE fault_parent (id INTEGER PRIMARY KEY); CREATE TABLE fault_child (parent_id INTEGER REFERENCES fault_parent (id) DEFERRABLE INITIALLY DEFERRED);
    CREATE TRIGGER fault AFTER UPDATE ON memory_index_state WHEN new.corpus = 'commit' AND new.entry_count = 0 BEGIN INSERT INTO fault_child (parent_id) VALUES (1); END`), COMMITS, LINKS, META, drop('fault'), COMMITS, LINKS],
  // One that cannot be written keeps the head, and so does one that cannot be removed.
  [BOARD, ['git', { head: head(1), commits: [FIRST] }], COMMITS, ['git', { head: head(3), commits: [THIRD, SECOND, FIRST], ancestors: [sha(1)] }], refuse('no_two', 'INSERT', 'memory_chunks', 'new', sha(2)), COMMITS, HELD, META, drop('no_two'), COMMITS, HELD, META,
    ['git', { head: head(4), commits: [FIRST] }], refuse('no_delete', 'DELETE', 'memory_chunks', 'old', sha(3)), COMMITS, HELD, META, drop('no_delete'), COMMITS, HELD, META],
  // A conversation that came later names the commit, and the tie cannot be written.
  [BOARD, task('t1', 'Late'), ['git', { head: head(1), commits: [commit(1, 'fix(memory): drop the stale coverage cache', NOW_MS - DAY)] }], COMMITS, mention('t1', 'fix(memory): drop the stale coverage cache', 5), refuse('no_tie', 'UPDATE', 'memory_chunks', 'new', sha(1)), COMMITS, LINKS, META, drop('no_tie'), COMMITS, LINKS, META],
  // Stopped at every point of a first read.
  ...[1, 2, 3, 4, 5].map((times): Step[] => [BOARD, ['git', { head: head(20), commits: Array.from({ length: 20 }, (_, index) => commit(20 - index, `docs: commit number ${20 - index}`, NOW_MS - index)) }], state('commit', 'gone', { source_path: 'x' }), passage('commit', 'gone', 0, 'gone'), ['commits', 'p', ROOT, true, times], HELD, META, COMMITS, COUNTS, META]),
];

const CODE: Step = ['code', 'p', ROOT, true];
const pacer: Git['files'][number] = ['src/pacer.ts', 'b1', 'export const one = 1;\n'];
const files = (...entries: Git['files']): Step => ['git', { head: head(1), files: entries }];
const code: Step[][] = [
  [BOARD, files(pacer, ['docs/pacing.md', 'b2', '---\ndescription: How it paces\n---\n# Pacing\n'], ['tests/a.test.ts', 'b3', 'it()'], ['package.json', 'b4', '{}'], ['src/binary.ts', 'b5', 'a\u0000b'], ['src/copy.ts', 'b1', 'export const one = 1;\n'], ['src/empty.ts', 'b6', '']), ['code', 'p', ROOT, false], CODE, CHUNKS, STATES, META, CODE,
    // Moved with one changed, one gone. Then the same files on another branch.
    ['git', { head: head(2), files: [['src/pacer.ts', 'b7', 'export const one = 2;\n'], ['src/copy.ts', 'b1', 'export const one = 1;\n']] }], ['code', 'p', ROOT, false], CHUNKS, STATES, META, ['git', { head: head(2, 'origin/trunk') }], CODE, META,
    // Emptied by a rebuild, and by switching it off.
    sql('DELETE FROM memory_index_state'), ['code', 'p', ROOT, false], CODE, HELD, ['purge', 'p'], HELD, STATES, META, ['purge', 'p'], ['purge', 'other'], CODE, HELD],
  // Nothing to read.
  [BOARD, CODE, ['code', 'p', null, true], ['code', 'p', '', true], ['code', 'other', ROOT, true], files(pacer), ['code', 'p', ROOT, true, 0], ['code', 'p', ROOT, true, 1], ['code', 'p', ROOT, true, 2], ['git', { fails: 'tree' }], CODE, ['git', { fails: 'blobs' }], CODE, STATES, META, ['git', { fails: null, files: [] }], CODE, META],
  // One that git does not have is passed over, and the head is kept.
  [BOARD, files(pacer, ['src/partial.ts', 'b2', null, 30]), CODE, HELD, META, CODE],
  // One that cannot be written or removed: the head stays where it was.
  [BOARD, files(pacer, ['src/kept.ts', 'b2', 'export {};\n']), refuse('no_pacer', 'INSERT', 'memory_chunks', 'new', 'src/pacer.ts'), CODE, HELD, META, drop('no_pacer'), CODE, META, ['git', { head: head(2), files: [pacer] }], refuse('no_delete', 'DELETE', 'memory_chunks', 'old', 'src/kept.ts'), CODE, HELD, META, drop('no_delete'), CODE, HELD, META],
  // More than one batch, by the sizes git reports, and one that is just too large.
  [BOARD, files(...Array.from({ length: 90 }, (_, index): Git['files'][number] => [`src/m${index}.ts`, `b${index}`, `export const v${index} = ${index};\n`, 200_000]), ['src/huge.ts', 'h1', 'x', 200 * 1024], ['src/huger.ts', 'h2', 'x', 256 * 1024], ['src/hugest.ts', 'h3', 'x', 256 * 1024 + 1]), ['code', 'p', ROOT, true, 60], COUNTS, CODE, COUNTS, META],
  ...[2, 3, 4, 5, 6].map((times): Step[] => [BOARD, files(...Array.from({ length: 12 }, (_, index): Git['files'][number] => [`src/m${index}.ts`, `b${index}`, `export const v${index} = ${index};\n`])), state('code', 'src/gone.ts', { source_path: 'x' }), ['code', 'p', ROOT, true, times], HELD, META, CODE, HELD, META]),
  ...[0, 1, 2, 3].map((times): Step[] => [BOARD, together(...Array.from({ length: 200 }, (_, index) => passage('code', `src/m${index % 5}.ts`, index, 'x'))), ['purge', 'p', times], HELD, ['purge', 'p'], HELD]),
  [BOARD, state('code', 'src/a.ts'), ['purge', 'p'], STATES],
  // Records of another version, by the head and by the file.
  [BOARD, files(pacer), CODE, sql(`UPDATE memory_meta SET value = replace(value, '"version":', '"version":9') WHERE key = 'code_index_head'`), ['code', 'p', ROOT, false], CODE, META, sql(`UPDATE memory_index_state SET source_path = 'code-record-v0'`), CODE, STATES, META, sql(`UPDATE memory_meta SET value = 'no json' WHERE key = 'code_index_head'`), CODE, META],
];

const at = (seed: number, text: string, taskId: string | null, ms: number | null): Step => passage('commit', sha(seed), 0, text, { task_id: taskId, role: 'commit', ts_start: ms, ts_end: ms });
const SEARCHABLE: Step[] = [
  BOARD, task('t1', 'Relay'), task('t2', 'Phone', { display_id: null }),
  at(0xabc1, 'fix(relay): dial again (#12)\n\nThe relay came back.', 't1', 3_000), at(0xabc2, 'feat: relay pairing\nrelay relay', 't2', 5_000), at(0xabc3, 'docs: a word', 'gone', 4_000), at(0xabc4, 'relay without a time', null, null),
  passage('commit', 'deadbeef12', 0, 'fix: number 1234567 of the relay', { ts_start: 9_000 }), passage('commit', '1234567890ab', 0, 'chore: other', { ts_start: 1, task_id: 't1' }), passage('commit', '1234567890ac', 0, 'chore: newer', { ts_start: 2, task_id: 't2' }), passage('conversation', 'c', 0, 'the relay again', { task_id: 't1' }),
];
const QUERIES: Array<[string, string | null, number]> = [
  ['relay', null, 10], ['relay', 't1', 10], ['relay', '', 10], ['relay', null, 2], ['relay', null, 0], ['  relay  ', 't2', 10], ['', null, 10], ['"', null, 10], ['nothing at all', null, 10], ['a word', null, 10],
  ['1234567', null, 10], ['1234567', 't1', 10], ['1234567', null, 1], ['1234567', 't1', 1], ['DEADBEEF12', null, 10], ['deadbee', null, 10], ['deadbe', null, 10], [sha(0xabc1), null, 10], [`${sha(0xabc1)}0`, null, 10], ['relay OR phone*', null, 10], ['deadbeef12\n', null, 10],
];

const entry = (path: string, size: number): TreeEntry => ({ path, blob: `b${size}`, size });
const status = (on: boolean, documents: number, chunks: number, embedded: number, branchSize: Json, chunksPerMinute: number | null) => [{ on, progress: { documents, chunks, embedded }, branchSize, chunksPerMinute }];
const SIZE = { branch: 'origin/main', files: 1_488, passages: 12_186 };

const steps = (cases: Step[][]) => ({ call: run, inputs: cases.map((list) => [list]), now: NOW, platform: 'win32' });
export default {
  'sweep-tasks': steps(tasks),
  'sweep-changes': steps(changes),
  'sweep-commits': steps(commits),
  'sweep-code': steps(code),
  'search-commits': steps([[...SEARCHABLE, ...QUERIES.map((query): Step => ['search', ...query])]]),
  batches: {
    call: (sizes: number[], limit: number) => batchesBySize(sizes.map((size, index) => entry(`${index}`, size)), limit).map((batch) => batch.map((item) => [item.path, item.size])),
    inputs: [[[], 10], [[4, 4, 4, 4, 4], 10], [[5, 5], 10], [[5, 5, 1], 10], [[30], 10], [[30, 3], 10], [[3, 30, 3], 10], [[0, 0, 0], 0], [[0, 1, 0], 0]],
  },
  'branch-size': {
    call: branchSizeOf,
    inputs: [['main', []], ['origin/main', [entry('src/a.ts', 646), entry('a.png', 9_999)]], ['main', [entry('src/a.ts', 645)]], ['main', [entry('src/a.ts', 256 * 1024), entry('src/b.ts', 256 * 1024 + 1), entry('docs/a.md', 1_938)]]],
  },
  'code-status': {
    call: codeStatus,
    inputs: [
      status(false, 0, 0, 0, SIZE, 435), status(false, 0, 0, 0, SIZE, null), status(false, 0, 0, 0, undefined, 435), status(false, 0, 0, 0, null, 435), status(true, 0, 0, 0, SIZE, 435), status(true, 0, 0, 0, undefined, 435), status(true, 0, 0, 0, null, 435),
      status(true, 0, 5, 1, { ...SIZE, passages: 0 }, 435), status(true, 10, 100, 40, SIZE, 30), status(true, 10, 100, 100, SIZE, 30), status(true, 10, 100, 140, undefined, 30), status(true, 10, 100, 40, null, 0), status(true, 10, 100, 40, null, -3), status(true, 10, 0, 0, null, 5), status(false, 10, 100, 40, undefined, 30),
    ],
  },
};
