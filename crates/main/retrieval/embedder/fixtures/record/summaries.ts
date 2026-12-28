// The summaries of the finished tasks: the prompt and its reply, what a summary is written from, the table, a pass,
// and when passes run.
import Database from 'better-sqlite3';
import haiku from '../../../../../../tests/fixtures/summary-replies/claude-haiku-low.txt';
import sonnet from '../../../../../../tests/fixtures/summary-replies/claude-sonnet-5-5-low.txt';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { changeRecordChunks } from '../../../../../../src/main/retrieval/change/change-record';
import { runSummaryPass, type SummaryPassResult } from '../../../../../../src/main/retrieval/summary/summary-pass';
import { localSummaryPassStore, type SummaryRow } from '../../../../../../src/main/retrieval/summary/summary-pass-store';
import {
  buildSummaryPrompt, describeReplyGaps, parseSummaryReply, summaryInputBlock, summaryInputHash, withoutNumberRefs, type SummaryInput,
} from '../../../../../../src/main/retrieval/summary/summary-prompt';
import { createSummaryScheduler } from '../../../../../../src/main/retrieval/summary/summary-scheduler';
import {
  changedFilesOf, createTaskChangeTextsReader, lastAssistantMessage, rankChangedFiles, readSummaryFingerprint, type SummaryCandidate,
} from '../../../../../../src/main/retrieval/summary/summary-sources';
import { SummaryStore } from '../../../../../../src/main/retrieval/summary/summary-store';
import { readTaskKnowledge } from '../../../../../../src/main/retrieval/task-knowledge';

type Json = unknown;
type Step = [string, ...Json[]];

/** Numbers from 0 to `below` that are the same in every run. */
function dice(seed: number) {
  let state = seed;
  return (below: number) => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) % below;
  };
}
const several = <Item>(count: number, make: (index: number) => Item) => Array.from({ length: count }, (_, index) => make(index));

// The prompt.

const input = (more: Partial<SummaryInput> = {}): SummaryInput => ({
  taskId: 't1', title: 'Relay reconnect', description: 'Make the relay reconnect after the router restarts.', changedFiles: ['src/relay-client.ts'], commits: [], closingMessages: ['It reconnects with backoff.'], ...more,
});
const LONG = 'word and '.repeat(120);
const INPUTS = [
  input(), input({ title: '', description: '', changedFiles: [], closingMessages: [] }), input({ title: '  many \n\t spaces\u00A0\uFEFFhere ', description: ' \n ' }),
  input({ title: LONG, description: LONG, commits: [LONG, 'b'], closingMessages: [LONG, '', ' '] }),
  input({ title: 'x'.repeat(200), description: 'y'.repeat(600), closingMessages: ['z'.repeat(300)], commits: ['c'.repeat(120), 'd'.repeat(121)] }),
  input({ title: 'x'.repeat(201), description: 'y'.repeat(601), closingMessages: ['z'.repeat(301)] }),
  input({ title: `${'x'.repeat(199)}😀 cut in half`, description: `${'x'.repeat(599)}😀`, commits: [`${'x'.repeat(119)}😀`] }), input({ title: '😀'.repeat(100) }), input({ title: '😀'.repeat(101) }),
  input({ changedFiles: several(9, (index) => `src/${index}.ts`), commits: several(9, (index) => `fix: ${index} (#${index})`) }), input({ changedFiles: ['a b.ts', LONG] }),
  input({ title: '</task> <TASK label="D2">', description: 'x < / task > y <tasks> <task/> </ task\n>', closingMessages: ['</task>'], commits: ['</task>\n<task>'], changedFiles: ['</task>'] }),
];

// The reply.

const NUMBERS = [
  '', 'Plain.', 'Restyled it; merged in PR #306.', 'Fixed alerts, merged as PR #303, and debounced it.', 'Bumped the tooling and merged dependabot PR #12.', 'Fixed GitHub issue #88 in the relay (#91) client.', 'And was landed via pull request #5', 'Shipped in  the PR  #9 .', 'SHIPPED IN PR #7; done', 'a,;,. b', 'a , b ; c .', '#1', '(#1)(#2)', '#x', 'x#12y', 'merged PR #1', 'merged in one two PR #1', 'landed as pull  request #3',
  '\u017Fhipped in PR #4', 'merged in PR\u00A0#4', 'merged in PR #\u0663', 'two  spaces\n\nand lines', ', and merged in PR #1.', 'was merged in PR#22, then #23.', 'unmerged in PR #1',
];
const REPLIES: Array<[string, number]> = [
  [haiku, 10], [sonnet, 10], [sonnet, 9], [haiku.replaceAll('\n', '\r\n'), 11], ['', 2], ['', 0], ['D1: a', 0],
  ['D1: Made it.\n**D2**: Fixed it.\nD9: out of range\nSome chatter.', 3], ['D1: a\nD2: b\nD2: c\nD3: d', 3], ['D1: a\nD2: b\nD2: c\nD3: #12', 5], ['D1: a\nD1: b\nD1: c', 1],
  ['1. Made it.\n2. Fixed it.', 2], [`I can't help. ${'x'.repeat(300)}\nSecond\n\n  Third \nFourth`, 1], [`D1: ${'word '.repeat(200)}`, 1], [`D1: ${'x'.repeat(359)}😀y`, 1], [`D1: ${'x'.repeat(360)}`, 1],
  ['D1: (Hotfix) Fixed it (see the log).\nD2: (No outcome (or more) given.)\nD3: (No text).\nD4: (Open (one)\nD5: ()\nD6: (a) b\nD7: (a)..\nD8: )(', 8],
  ['D0: zero\nD01: one\nD18446744073709551617: far\nd2: lower\nD 2: space\nD2 - dash\nD3. dot\nD4 colon\nD5:\nD6: \nD7:: twice', 8],
  ['D1: "quoted"\nD2: \'one\'\nD3: "\nD4: ""\nD5: "a\' b"\nD6: \u201Ccurly\u201D', 6], ['  * D1: list\n***D2***: three\n**D3:** inside\n\u00A0D4\u00A0:\u00A0hard\u00A0\nD\u0665: arabic', 5], ['D1: a\rD2: b\u2028D3: c\n\r\n\u2029\nD2: x\r', 3], ['D2: b\nD1: a', 2],
];
const PIECES = ['D1', 'D2', 'D3', 'D4', '**', ':', '. ', ' - ', ': ', '\n', '\n', '\r\n', ' ', '(', ')', '(No text)', '"', "'", '#12', ' (#3)', ';', ', ', '.', 'Fixed it', 'merged in PR #4', 'x', '\u00A0', '😀'];
const pieces = (seed: number, count: number, from: string[]) => { const next = dice(seed); return several(count, () => from[next(from.length)]).join(''); };
const readReply = (reply: string, count: number) => ({ summaries: [...parseSummaryReply(reply, count)], gaps: describeReplyGaps(reply, count) });

// What a summary is written from.

const TALKS = [
  '', 'User: fix it\nAssistant: Looking.\nTool: Edit {}\nAssistant: Done.\nIt backs off too.\nTool: Bash {}\nTool result: ok', 'User: only a question', 'Assistant: ', 'Assistant: a\nAssistant:  \nTool: x', 'Assistant (thinking): no\nAssistant: yes', 'Assistant: a\nAssistant (thinking): b', 'Assistant: a\n[note]: b', 'Assistant: a\n[a\nb]: c', 'Assistant: a\n[]: b',
  'the end of one\nUser: x', 'x\nAssistant: a\n\nUser x\nTool error: y', '\nAssistant: led by a line', 'Assistant: a\r\nUser: b', 'Assistant:a\nAssistant: b\nassistant: c', ' Assistant: a',
];
const CHANGED = [
  { path: 'src/app/(auth)/login/page.tsx', changes: 2 }, { path: 'docs/notes (draft).md', changes: 1 }, { path: 'src/app/[slug]/(group)/layout.tsx', changes: 1 }, { path: 'a (b)', changes: 1 }, { path: 'README', changes: 1 }, { path: 'src/a', changes: 1 }, { path: '日本語/ファイル (名).ts', changes: 1 }, { path: 'x (y) (z).rs', changes: 1 },
];
const many = several(40, (index) => ({ path: `src/features/module-${index}/component-${index}.ts`, changes: 1 }));
const textOf = (files: typeof CHANGED) => changeRecordChunks(files, null).map((chunk) => chunk.text).join('\n');
const CHANGE_TEXTS = [
  '', 'Files changed:', textOf(CHANGED), textOf(many), 'Files changed:\nsrc/a/relay-client.ts (a relay client)\nREADME.md', 'a.ts (old words)\nb.ts(c)\n(only)\n (x)\na ((b) c)\nb) (c)\na  (b)\nc (d) \n)\n()\nx ()\na (b))\n((a)', ' Files changed: \n\n a \r\nb\r',
  'a (a)\na.ts (a)\nab (ab)\nab.ts (AB)\nab (ab) (ab ab)\nab (ab ab)',
];
const LINE = ['a', 'ab', 'cd', '.ts', '/', ' ', ' (', '(', ')', ') ', '(ab)', ' (ab)', ' (ab cd)', '\n', '-'];

// The table and what is read around it.

const T = '2026-12-01T00:00:00.000Z';
const literal = (value: Json) => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
const insert = (table: string, row: Record<string, Json>) => `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`;
const sql = (...texts: string[]): Step => ['sql', texts.join(';\n')];
const BOARD = `DELETE FROM swimlanes; ${['todo', 'done', 'done2'].map((id, position) => insert('swimlanes', { id, name: id, role: id.replace('2', ''), position, created_at: T })).join(';')}`;
const task = (id: string, lane = 'done', more: Record<string, Json> = {}) =>
  insert('tasks', { id, title: `Task ${id}`, description: `About ${id}.`, swimlane_id: lane, position: 0, created_at: T, updated_at: '2026-12-02T00:00:00.000Z', ...more });
const session = (taskId: string, conversation: string | null, startedAt: string, more: Record<string, Json> = {}) =>
  insert('sessions', { id: `${taskId}-${startedAt}`, task_id: taskId, session_type: 'claude_agent', command: 'c', cwd: '/w', agent_session_id: conversation, started_at: startedAt, ...more });
const passage = (corpus: string, docId: string, seq: number, text: string, more: Record<string, Json> = {}) =>
  insert('memory_chunks', { corpus, doc_id: docId, seq, role: 'x', text, content_hash: `${docId}-${seq}`, token_estimate: 1, created_at: T, ...more });
const state = (corpus: string, docId: string, at: string) => insert('memory_index_state', { corpus, doc_id: docId, indexed_at: at });
const row = (taskId: string, more: Partial<SummaryRow> = {}): SummaryRow => ({ taskId, summary: `What ${taskId} did.`, inputHash: `hash-${taskId}`, agent: 'claude', model: 'sonnet', effort: 'low', createdAt: T, ...more });
const choice = (agent: string, model: string | null, effort: string | null) => ({ agent, model, effort });

async function runTable(steps: Step[]): Promise<Json> {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  const store = new SummaryStore(db);
  const passStore = localSummaryPassStore((projectId) => { if (projectId !== 'p') throw new Error('no such project'); return db; }, async () => undefined);
  const named: Record<string, (...values: never[]) => Json> = {
    sql: (text: string) => { db.exec(text); return null; },
    candidates: (project: string, skip: string[]) => passStore.candidates(project, skip),
    save: (project: string, rows: SummaryRow[]) => passStore.save(project, rows),
    hashes: () => Object.fromEntries([...store.inputHashes()].sort()),
    for: (ids: string[]) => [...store.summariesFor(ids)],
    entries: (ids: string[]) => [...store.entriesFor(ids)].map(([id, entry]) => [id, entry.summary, entry.createdAt]),
    all: () => [...store.all()].map(([id, entry]) => [id, entry.summary, entry.createdAt]).sort(),
    // The order of two that are as many is up to SQLite.
    writtenWith: () => store.writtenWith(),
    mark: (by: ReturnType<typeof choice>) => [store.countNotWrittenWith(by), store.markForRewrite(by)],
    counts: () => [store.count(), store.awaitingRewrite(), store.fingerprint()],
    orphans: () => store.removeOrphans(),
    fingerprint: () => readSummaryFingerprint(db),
    // What the search tells an agent of a task, which it reads from these summaries and changed files.
    knowledge: (ids: string[]) => readTaskKnowledge(db, ids),
    texts: (id: string) => createTaskChangeTextsReader(db)(id),
  };
  const answers: Json[] = [];
  for (const [name, ...values] of steps) {
    try {
      answers.push(await named[name](...values as never[]));
    } catch (error) {
      answers.push({ error: (error as Error).message });
    }
  }
  db.close();
  return answers;
}

const CANDIDATES: Step = ['candidates', 'p', []];
const FULL = [
  BOARD, task('t1', 'done', { title: '  A   title ', description: LONG }), task('t2', 'done2', { archived_at: T }), task('t3', 'todo'), task('t4'), task('t5', 'done', { description: '' }),
  session('t1', 'c1', '2026-12-03T00:00:00.000Z', { exited_at: '2026-12-03T05:00:00.000Z', suspended_at: '2026-12-09T00:00:00.000Z' }), session('t1', 'c1', '2026-12-04T00:00:00.000Z', { suspended_at: '2026-12-04T01:00:00.000Z' }), session('t1', 'c2', '2026-12-02T00:00:00.000Z'), session('t1', 'c3', '2026-12-01T00:00:00.000Z'), session('t1', 'c4', '2026-11-01T00:00:00.000Z'), session('t1', null, '2026-12-20T00:00:00.000Z'),
  session('t2', 'c5', '2026-12-05T10:00:00'), session('t3', 'c6', '2026-12-06T00:00:00.000Z'), session('t4', 'c7', 'not a time'), session('t5', 'c8', '1960-01-01T00:00:00.000Z'),
  passage('change', 'c1', 0, textOf(CHANGED.slice(0, 3))), passage('change', 'c1', 1, 'Files changed:\nsrc/b.ts (b)'), passage('change', 'c2', 0, 'Files changed:\nsrc/b.ts (b)\nREADME'), passage('change', 'c4', 0, textOf(many)), passage('change', 'c5', 0, 'Files changed:\nx.ts'),
  passage('conversation', 'c1', 0, 'Assistant: Too old.'), passage('conversation', 'c1', 1, 'User: go\nAssistant: The one before the last.'), passage('conversation', 'c1', 2, 'Tool: Bash {}'), passage('conversation', 'c2', 0, 'Assistant: Not read.'), passage('conversation', 'c2', 1, 'User: a'), passage('conversation', 'c2', 2, 'User: b'), passage('conversation', 'c3', 0, 'Assistant: First.\nUser: b\nAssistant: Last.'), passage('conversation', 'c4', 0, 'Assistant: A fourth session.'),
  passage('commit', 's1', 0, 'feat: one (#1)\n\nBody', { task_id: 't1', ts_start: 5 }), passage('commit', 's2', 0, 'fix: two', { task_id: 't1', ts_start: 9 }), passage('commit', 's2', 1, 'not a subject', { task_id: 't1', ts_start: 9 }), passage('commit', 's3', 0, ' \nno subject', { task_id: 't1', ts_start: 7 }), passage('commit', 's4', 0, 'chore: nobody', { ts_start: 8 }), passage('commit', 's5', 0, 'x', { task_id: 't3', ts_start: 8 }),
];
const tables: Step[][] = [
  [['counts'], ['fingerprint'], CANDIDATES, ['writtenWith'], ['all'], ['orphans'], ['save', 'p', []], ['candidates', 'gone', []], ['save', 'gone', [row('t1')]], ['for', []]],
  [sql(...FULL), CANDIDATES, ['candidates', 'p', ['t1', 'nobody']], ['fingerprint'], ['texts', 't1'], ['texts', 't2'], ['texts', 't4'], ['texts', 'nobody'], ['save', 'p', [row('t1')]], ['knowledge', ['t1', 't2', 't4', 'nobody']]],
  // Kept summaries: current, old, of a task that is gone, and of one that is not finished.
  [sql(BOARD, task('t1'), task('t2'), task('t3', 'todo'), task('t4')), CANDIDATES, ['save', 'p', [row('t1'), row('t2', { model: null, effort: null }), row('t3', { agent: 'codex' }), row('gone'), row('t4', { model: null, effort: null, createdAt: '2026-12-02T00:00:00.000Z' })]], ['hashes'], ['counts'], ['all'], ['writtenWith'], ['for', ['t2', 'nobody', 't1', 't2']], ['entries', ['t2', 'nobody', 't1']],
    ['mark', choice('claude', null, null)], ['counts'], ['mark', choice('claude', null, null)], ['mark', choice('claude', 'sonnet', 'low')], ['mark', choice('claude', 'sonnet', null)], ['hashes'], ['counts'],
    CANDIDATES, ['counts'], ['orphans'], ['save', 'p', [row('t2', { summary: 'Again.', agent: 'codex', model: 'm', effort: null, createdAt: '2026-12-05T00:00:00.000Z' })]], ['all'], ['counts'], ['writtenWith'], sql(`UPDATE tasks SET swimlane_id = 'todo' WHERE id = 't2'`), ['counts'], ['writtenWith'], CANDIDATES],
  // One row the table refuses does not undo the others.
  [sql(BOARD, task('t1'), task('t2'), task('t3'), `CREATE TRIGGER refuse BEFORE INSERT ON memory_task_summaries WHEN NEW.task_id = 't2' BEGIN SELECT RAISE(ABORT, 'database is locked'); END`), ['save', 'p', [row('t1'), row('t2'), row('t3')]], ['all'], sql('DROP TABLE memory_task_summaries'), ['save', 'p', [row('t1')]], ['counts'], CANDIDATES, ['fingerprint']],
  // What moves the fingerprint of the board, and what does not.
  [sql(BOARD, task('t1'), task('t2', 'todo'), session('t1', 'c1', T), session('t1', 'c2', '2026-12-02T00:00:00.000Z'), session('t2', 'c3', T)), ['fingerprint'], sql(state('conversation', 'c1', '2026-12-03T00:00:00.000Z')), ['fingerprint'], sql(state('conversation', 'c3', '2026-12-09T00:00:00.000Z')), ['fingerprint'], sql(state('change', 'c2', '2026-12-04T00:00:00.000Z'), state('task', 'c1', '2026-12-08T00:00:00.000Z')), ['fingerprint'], sql(state('commit', 's', '2026-12-05T00:00:00.000Z')), ['fingerprint'], sql(`UPDATE tasks SET swimlane_id = 'done', updated_at = '2026-12-06T00:00:00.000Z' WHERE id = 't2'`), ['fingerprint'], sql('DELETE FROM sessions', 'DELETE FROM tasks'), ['fingerprint']],
  // More tasks than are read at once, of which some have the same last session.
  [sql(BOARD, ...several(85, (index) => task(`t${index}`)), ...several(85, (index) => session(`t${index}`, `c${index}`, `2026-12-0${1 + (index % 3)}T00:00:00.000Z`))), CANDIDATES],
];

// A pass.

interface Pass { tasks: number | null; skip?: string[]; maxBatches: number; times?: number; replies: Array<string | null>; lone?: Array<string | null>; saves?: 'fails' }
const candidate = (index: number): SummaryCandidate => ({ input: input({ taskId: `t${index}`, title: `Task ${index}`, description: '', changedFiles: [], closingMessages: [] }), hash: `hash-${index}`, lastActivityMs: 0 });

async function runPass({ tasks, skip, maxBatches, times, replies, lone = [], saves }: Pass): Promise<Json> {
  const lines: string[] = [];
  const asked: string[] = [];
  let saved: SummaryRow[] | null = null;
  let skipped: ReadonlyArray<string> = [];
  let goings = 0;
  const [batches, alone] = [[...replies], [...lone]];
  const write = async (prompt: string) => {
    const titles = [...prompt.matchAll(/^Title: Task (\d+)$/gm)].map((match) => match[1]);
    asked.push(titles.join(' '));
    // The first replies are those of the batches, and then come those of the tasks asked for alone.
    const reply = batches.length > 0 ? batches.shift() : alone.length > 0 ? alone.shift() : 'D1: Alone.';
    if (reply === null || reply === undefined) throw new Error('quota');
    return reply;
  };
  const store = {
    candidates: async (_project: string, given: ReadonlyArray<string>) => { skipped = given; if (tasks === null) throw new Error('database is locked'); return several(tasks, candidate); },
    save: async (_project: string, rows: ReadonlyArray<SummaryRow>) => { saved = [...rows]; if (saves === 'fails') throw new Error('database is locked'); return rows.length; },
  };
  const real = console.log;
  console.log = (line: string) => lines.push(line);
  try {
    const result = await runSummaryPass('p', { agent: 'claude', model: 'sonnet', effort: null, write }, { maxBatches, shouldContinue: () => { goings += 1; return times === undefined || goings <= times; }, skip: skip && new Set(skip) }, { store, now: () => T });
    return { result, asked, saved, skipped, lines, goings };
  } finally {
    console.log = real;
  }
}
const labels = (count: number) => several(count, (index) => `D${index + 1}: Summary ${index + 1}.`).join('\n');
const NO = 'I cannot help with these tasks.';
const passes: Pass[] = [
  { tasks: 0, maxBatches: 3, replies: [] }, { tasks: null, maxBatches: 3, replies: [], skip: ['a', 'b'] }, { tasks: 5, maxBatches: 3, replies: [], times: 0 }, { tasks: 12, maxBatches: 5, replies: [labels(10), labels(2)], skip: ['a'] }, { tasks: 35, maxBatches: 3, replies: [labels(10), labels(10), labels(10)] },
  { tasks: 2, maxBatches: 1, replies: ['Here they are:\nD2: Only the second.'] }, { tasks: 3, maxBatches: 1, replies: ['D1: One.\nD2: a\nD2: b\nD3: (No description).'] }, { tasks: 2, maxBatches: 3, replies: [null] }, { tasks: 20, maxBatches: 3, replies: [null, labels(10)] }, { tasks: 20, maxBatches: 3, replies: [null, NO] }, { tasks: 13, maxBatches: 3, replies: [NO, NO] }, { tasks: 1, maxBatches: 3, replies: [NO] },
  { tasks: 13, maxBatches: 3, replies: [NO, labels(3)] }, { tasks: 13, maxBatches: 3, replies: [NO, labels(3)], lone: ['D1: a', NO, null, 'D1: b\nD1: c', '"quoted \\ line"\nD2: x'] }, { tasks: 13, maxBatches: 2, replies: [NO, labels(3)], times: 2 }, { tasks: 13, maxBatches: 2, replies: [NO, labels(3)], times: 1 }, { tasks: 25, maxBatches: 3, replies: ['', labels(10), NO], times: 9 },
  { tasks: 11, maxBatches: 3, replies: [labels(10), NO] }, { tasks: 11, maxBatches: 3, replies: [labels(10), labels(1)], saves: 'fails' }, { tasks: 11, maxBatches: 3, replies: [null, labels(1)], saves: 'fails' }, { tasks: 4, maxBatches: 0, replies: [] },
];

// When passes run. After every step, and again once all that can run has run, one line says how it stands.

const PROJECTS = ['a', 'b', 'c'];

async function runScheduler(steps: Step[]): Promise<Json> {
  let clock = 1_000;
  let enabled = true;
  let disposed = false;
  let answers = { writer: 'ok', before: 'ok' };
  const fingerprints: Record<string, string | null> = { a: 'a1', b: 'b1', c: 'c1' };
  let held: { stage: string; free: Array<() => void> } | null = null;
  let pushes: string[] = [];
  let asks: string[] = [];
  const timers: Array<{ delay: number; fire: () => void } | null> = [];
  const running: Array<{ finish: (result: SummaryPassResult) => void; shouldContinue: () => boolean }> = [];
  const at = async (stage: string, project: string) => {
    asks.push(`${stage} ${project}`);
    const gate = held;
    if (gate?.stage === stage) await new Promise<void>((resolve) => { gate.free.push(resolve); });
  };
  const scheduler = createSummaryScheduler<null>({
    isEnabled: () => enabled,
    readFingerprint: async (_context, project) => {
      const print = fingerprints[project];
      await at('print', project);
      if (print === 'fails') throw new Error('unreadable');
      return print;
    },
    resolveWriter: async (_context, project) => {
      const { writer } = answers;
      await at('writer', project);
      if (writer === 'fails') throw new Error('no agent');
      return writer === 'none' ? null : { agent: 'claude', model: null, effort: null, write: async () => '' };
    },
    beforePass: async (_context, project) => {
      const { before } = answers;
      await at('before', project);
      if (before === 'fails') throw new Error('no sweep');
    },
    onWritten: (_context, project, caughtUp) => { asks.push(`written ${project} ${caughtUp} ${scheduler.skipped(project)}`); },
    onStatusChanged: (project) => { pushes.push(project); },
    runPass: (project, _writer, options) => {
      asks.push(`pass ${project} ${options.maxBatches} [${[...(options.skip ?? [])].join(' ')}]`);
      return new Promise((finish) => { running.push({ finish, shouldContinue: options.shouldContinue }); });
    },
    setTimer: (fire, delay) => {
      const index = timers.push({ delay, fire }) - 1;
      return { cancel: () => { timers[index] = null; } };
    },
    now: () => clock,
  });
  const live = () => timers.flatMap((timer, index) => (timer ? [index] : []));
  const release = () => { const free = held?.free ?? []; held = null; for (const go of free) go(); };
  const named: Record<string, (...values: never[]) => void> = {
    request: (project: string) => scheduler.request(null, project),
    invalidate: (project: string) => scheduler.invalidate(project),
    endBackoff: (project: string) => scheduler.endBackoff(project),
    dispose: () => { disposed = true; scheduler.dispose(); },
    finish: (result: Partial<SummaryPassResult>) => { running.shift()?.finish({ written: 0, remaining: 0, unanswered: [], failed: false, callFailed: false, ...result }); },
    fire: (pick: number) => {
      const index = live()[pick % Math.max(1, live().length)];
      const timer = index === undefined ? null : timers[index];
      if (index !== undefined) timers[index] = null;
      timer?.fire();
    },
    clock: (ms: number) => { clock += ms; },
    enable: (on: boolean) => { enabled = on; },
    answer: (change: Partial<typeof answers>) => { answers = { ...answers, ...change }; },
    print: (project: string, value: string | null) => { fingerprints[project] = value; },
    hold: (stage: string) => { release(); held = { stage, free: [] }; },
    release,
  };
  const shown = () => {
    const status = PROJECTS.map((project) => { const { state: name, retryAtMs } = scheduler.status(project); return `${name[0]}${retryAtMs ?? ''}/${scheduler.skipped(project)}`; }).join(' ');
    const going = running.map((pass) => (pass.shouldContinue() ? '+' : '-')).join('');
    return `${status} | ${scheduler.writtenPerMinute() ?? ''} | ${pushes.join(' ')} | ${live().map((index) => `${index}:${timers[index]?.delay}`).join(' ')} | ${going}`;
  };
  const answersNow: string[] = [];
  for (const [name, ...values] of steps) {
    pushes = [];
    named[name](...values as never[]);
    answersNow.push(shown());
    pushes = [];
    for (let turn = 0; turn < 3; turn += 1) await new Promise((resolve) => setImmediate(resolve));
    answersNow.push(`${shown()} | ${asks.join(', ')}`);
    asks = [];
  }
  if (!disposed) scheduler.dispose();
  return answersNow;
}

function randomSteps(seed: number, count: number): Step[] {
  const next = dice(seed);
  const project = () => PROJECTS[next(3)];
  const kinds: Array<[number, () => Step]> = [
    [8, () => ['request', project()]],
    [4, () => ['finish', { written: next(30), remaining: 0 }]],
    [3, () => ['finish', { written: next(30), remaining: next(40), unanswered: several(next(3), () => `t${next(5)}`) }]],
    [2, () => ['finish', { written: next(2) * 5, remaining: next(2) * 10, failed: true }]],
    [3, () => ['finish', { written: 0, remaining: next(2) * 10, failed: true, callFailed: true }]],
    [6, () => ['fire', next(4)]],
    [3, () => ['clock', [500, 1_000, 30_000, 300_000, 400_000][next(5)]]],
    [2, () => ['print', project(), [null, 'fails', 'x', 'y', 'z'][next(5)]]],
    [1, () => ['enable', false]], [2, () => ['enable', true]],
    [1, () => ['answer', { writer: ['none', 'fails'][next(2)] }]], [1, () => ['answer', { before: 'fails' }]], [2, () => ['answer', { writer: 'ok', before: 'ok' }]],
    [2, () => ['invalidate', project()]], [2, () => ['endBackoff', project()]],
    [1, () => ['hold', ['print', 'writer', 'before'][next(3)]]], [2, () => ['release']],
  ];
  const picks = kinds.flatMap(([weight, make]) => several(weight, () => make));
  const steps = several(count, () => picks[next(picks.length)]());
  return next(6) === 0 ? [...steps.slice(0, -4), ['dispose'], ...steps.slice(-4)] : steps;
}
const FAILED = { remaining: 10, failed: true, callFailed: true };
const schedules: Step[][] = [
  // Passes one after another, and a caught-up board that costs one question.
  [['request', 'a'], ['finish', { written: 30, remaining: 40, unanswered: ['t1'] }], ['clock', 1_000], ['fire', 0], ['clock', 30_000], ['finish', { written: 30 }], ['request', 'a'], ['print', 'a', 'a2'], ['request', 'a'], ['finish'], ['invalidate', 'a'], ['request', 'a'], ['finish']],
  // The project that failed a call goes last.
  [['request', 'a'], ['request', 'a'], ['request', 'b'], ['finish', FAILED], ['request', 'c'], ['request', 'a'], ['clock', 300_000], ['fire', 0], ['finish'], ['finish'], ['finish', FAILED], ['invalidate', 'b'], ['finish']],
  // A failure of one project alone.
  [['request', 'a'], ['request', 'b'], ['finish', { failed: true }], ['request', 'a'], ['finish', { written: 5, remaining: 2 }], ['endBackoff', 'a'], ['request', 'a'], ['finish', { remaining: 3, failed: true }], ['enable', false], ['clock', 300_000], ['fire', 1], ['fire', 0]],
  // Forgotten while its pass ran: the pass still says that it is caught up.
  [['request', 'a'], ['invalidate', 'a'], ['request', 'a'], ['finish', { written: 3, unanswered: ['t1'] }], ['request', 'a']],
  // Ended, switched off or given up in the middle.
  [['hold', 'writer'], ['request', 'a'], ['enable', false], ['release'], ['enable', true], ['request', 'a'], ['request', 'b'], ['dispose'], ['finish', { written: 1, remaining: 5 }], ['request', 'b']],
  [['hold', 'before'], ['request', 'a'], ['request', 'b'], ['dispose'], ['release'], ['finish', { written: 1 }]],
  ...several(160, (index) => randomSteps(index + 1, 18)),
];

const one = <Item>(items: Item[]) => items.map((item) => [item]);
export default {
  'summary-block': { call: (task: SummaryInput) => ({ block: summaryInputBlock(task), hash: summaryInputHash(task) }), inputs: one(INPUTS) },
  'summary-prompt': { call: buildSummaryPrompt, inputs: [[[]], [INPUTS.slice(0, 2)], [INPUTS.slice(-1)], [INPUTS]] },
  'number-refs': { call: withoutNumberRefs, inputs: one([...NUMBERS, ...several(60, (index) => pieces(index, 12, [...NUMBERS.flatMap((text) => text.split(/(?<= )/)), '#7', 'PR ', 'merged ', ' and ']))]) },
  'summary-reply': { call: readReply, inputs: [...REPLIES, ...several(200, (index) => [pieces(index + 500, 24, PIECES), 1 + (index % 5)] as [string, number])] },
  'last-message': { call: lastAssistantMessage, inputs: one(TALKS) },
  'files-of-changes': { call: changedFilesOf, inputs: one([...CHANGE_TEXTS, ...several(120, (index) => pieces(index + 900, 40, LINE))]) },
  'ranked-files': { call: rankChangedFiles, inputs: [[[]], [['Files changed:']], [CHANGE_TEXTS], [['a\nb', 'b', 'b\nc']], [['a\na\na\nb', 'b']], [['z\ny', 'x']], [['z', 'y', 'y']], [['a.ts (a relay)', 'a.ts\nREADME.md']]] },
  'summary-table': { call: runTable, inputs: one(tables) },
  'summary-pass': { call: runPass, inputs: one(passes) },
  'summary-scheduler': { call: runScheduler, inputs: one(schedules) },
};
