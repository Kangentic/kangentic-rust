// The worker's own table of methods, asked step by step over several projects, with the agents and files of `agents.ts`.
import Database from 'better-sqlite3';
import { useAgents } from '../../../../../../src/main/agent/agent-registry';
import { resetForTests } from '../../../../../../src/main/agent/transcript-service';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import { resetArchiveReadCacheForTests } from '../../../../../../src/main/retrieval/archive/transcript-archive';
import { useBranch } from '../../../../../../src/main/retrieval/branch-git';
import { vecLayout } from '../../../../../../src/main/retrieval/vec-layout';
import { markVecCapable } from '../../../../../../src/main/retrieval/vec-support';
import { retrievalHandlers, type WorkerContext } from '../../../../../../src/main/retrieval/worker/methods';
import { agentsWorld, assistant, calls, turns, user } from './agents';
import { TAG, WIDTH, board, conversations, insert, several, summaries, width } from './projection';
import { onTimeline } from './timeline';

type Json = unknown;
type Step = [string, ...Json[]];
interface Hook { left: number; asked: string; step: Step }

const NOW = '2026-12-24T09:08:07.654Z';
/** The recorder gives every file this time. */
const FILE_MS = 1_767_225_600_000;

/** What crosses to the app: a map is an object there. How long something took is nobody's to compare. */
const plain = (value: Json): Json => (value === undefined ? null : JSON.parse(JSON.stringify(value, (key, inner: Json) => {
  if (inner instanceof Map) return Object.fromEntries(inner);
  return key === 'elapsedMs' || key === 'ms' ? 0 : inner;
})));

/** The app parses what it is sent, a conversation as text of its own. The order of the members is nobody's to compare. */
const sorted = (value: Json): Json => {
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, inner]) => [key, sorted(inner)]));
};
const parsed = (answer: Json): Json => (typeof answer === 'string' && answer.startsWith('{') ? { text: sorted(JSON.parse(answer)) } : sorted(answer));

/** The app sends vectors as numbers of their own kind. */
function typed(params: Record<string, Json>): Json {
  const { queryVectors, rows } = params as { queryVectors?: { vectors: [string, number[]][] }; rows?: Json };
  return {
    ...params,
    ...(queryVectors && { queryVectors: { ...queryVectors, vectors: queryVectors.vectors.map(([text, vector]) => [text, Float32Array.from(vector)]) } }),
    ...(Array.isArray(rows) && { rows: rows.map((row: { vector?: number[] }) => (row.vector ? { ...row, vector: Float32Array.from(row.vector) } : row)) }),
  };
}

async function asking(steps: Step[]): Promise<Json[]> {
  const handlers = retrievalHandlers as unknown as Record<string, (params: Json, context: WorkerContext) => Json>;
  const databases = new Map(['p', 'q'].map((id) => {
    const database = new Database(':memory:');
    runProjectMigrations(database);
    database.exec('PRAGMA foreign_keys = OFF');
    return [id, database];
  }));
  const closed = new Set<string>();
  const world = agentsWorld();
  const { files } = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles;
  useAgents(world.adapters);
  useBranch(null, () => undefined);
  resetForTests();
  resetArchiveReadCacheForTests();
  let hook: Hook | null = null;
  let vecError: string | null = null;
  const copies = new Map<string, Json>();
  const context: WorkerContext = {
    getDb: (id) => { const database = databases.get(id); if (!database || closed.has(id)) throw new Error('no such project'); return database; },
    closeDb: (id) => { closed.add(id); databases.get(id)?.close(); },
    isClosed: (id) => closed.has(id),
    checkpointDb: async (id) => { if (!copies.has(id)) throw new Error('no such project'); return copies.get(id) as never; },
    vecLoadError: () => vecError,
    emit: (event, id, progress) => { world.asked.push([event, id, progress ?? null]); },
    appNapSelfCheck: async () => ({ outcome: 'passed', errorName: null }) as never,
  };
  const ask = (method: string, params: Record<string, Json>) => handlers[method](typed(params), context);

  /** What a step does at once, so that a hook can do it in the middle of another one. */
  const now: Record<string, (...values: never[]) => Json> = {
    sql: (id: string, text: string) => { databases.get(id)?.exec(text); return null; },
    query: (id: string, text: string) => databases.get(id)?.prepare(text).all(),
    file: (path: string, text: string | null) => { world.steps.file(path, text, FILE_MS); if (text === null) files.delete(path); else files.set(path, Buffer.from(text)); return null; },
    append: (path: string, text: string) => { world.steps.append(path, text, FILE_MS); files.set(path, world.files.get(path)?.bytes as Buffer); return null; },
    ask: (method: string, params: Record<string, Json>) => { void ask(method, params); return null; },
    vectors: (id: string) => {
      const database = context.getDb(id);
      markVecCapable(database);
      database.exec('CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB)');
      return null;
    },
    // An index from before the smaller blocks. The app makes the new table, which the recorder cannot, so it is there.
    olderVectors: (id: string, sql: string) => {
      const database = context.getDb(id);
      markVecCapable(database);
      database.exec(sql);
      vecLayout(database);
      database.exec('CREATE TABLE IF NOT EXISTS memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB)');
      return null;
    },
    branch: (branch: never) => { useBranch(branch, (question) => { world.asked.push(question); }); return null; },
    vecError: (text: string) => { vecError = text; return null; },
    copies: (id: string, row: Json) => { copies.set(id, row); return null; },
    /** Another step, at the `left`th time something is asked or a turn is taken. */
    at: (left: number, asked: string, step: Step) => { hook = { left, asked, step }; return null; },
  };
  const happened = (what: string) => {
    if (hook?.asked !== what) return;
    hook.left -= 1;
    if (hook.left > 0) return;
    const [name, ...values] = hook.step;
    hook = null;
    now[name](...(values as never[]));
  };
  const note = world.asked.push.bind(world.asked);
  world.asked.push = (question: Json) => { const count = note(question); happened((question as string[])[0]); return count; };

  const answers = await onTimeline(async (timeline) => {
    const real = { setImmediate: globalThis.setImmediate, now: performance.now };
    globalThis.setImmediate = ((run: () => void) => { happened('turn'); return real.setImmediate(run); }) as never;
    performance.now = () => timeline.elapsed();
    const caught = async (work: () => Json) => {
      try {
        return parsed(plain(await work()));
      } catch (error) {
        const { message } = error as Error;
        return { failed: message.startsWith('Unknown') ? message : true };
      }
    };
    const later: Record<string, (...values: never[]) => Promise<Json>> = {
      call: (method: string, params: Record<string, Json>) => caught(() => ask(method, params)),
      // One that rests in between.
      wait: async (method: string, params: Record<string, Json>) => {
        let ended = false;
        const answer = caught(() => ask(method, params)).finally(() => { ended = true; });
        for (let round = 0; round < 1000 && !ended; round += 1) await timeline.run(() => ended);
        return answer;
      },
      // Several at once, each with its own answer.
      together: (asks: [string, Record<string, Json>][]) => Promise.all(asks.map(([method, params]) => caught(() => ask(method, params)))),
      settle: async () => { await timeline.run(); return null; },
      advance: async (ms: number) => { timeline.advance(ms); return null; },
      labels: async () => timeline.trace.splice(0).flatMap((entry) => ((entry as string[])[0] === 'work' ? [(entry as string[])[1]] : [])),
    };
    const made: Json[] = [];
    try {
      for (const [name, ...values] of steps) {
        const answer = name in later ? await later[name](...(values as never[])) : now[name](...(values as never[]));
        made.push([answer ?? null, world.asked.splice(0)]);
      }
      // What the worker keeps would reach into the next case.
      for (const id of databases.keys()) await ask('project.close', { projectId: id });
      for (const id of ['one', 'two']) await ask('transcript.mobileRelease', { syncId: id });
      await timeline.run();
    } finally {
      globalThis.setImmediate = real.setImmediate;
      performance.now = real.now;
    }
    return made;
  });
  useAgents(null);
  return answers;
}

const P = { projectId: 'p' };
const GONE = { projectId: 'gone' };
const NOBODY = { ...P, remoteTargets: [] };
const call = (method: string, params: object = P): Step => ['call', method, params];
const wait = (method: string, params: object = P): Step => ['wait', method, params];
const query = (text: string, id = 'p'): Step => ['query', id, text];
const sql = (...texts: string[]): Step => ['sql', 'p', texts.join(';\n')];
/** A step of the map's recording, on a project. */
const on = (id: string, [, text]: [string, ...Json[]]): Step => ['sql', id, text];
const LABELS: Step = ['labels'];

const session = (id: string, conversation: string | null, more: Record<string, Json> = {}) => insert('sessions', { id, task_id: 't0', session_type: 'claude_agent', agent_session_id: conversation, command: 'c', cwd: '/w', started_at: '2026-12-01T00:00:00.000Z', ...more });
const terminal = (id: string) => insert('command_terminal_history', { agent_session_id: id, agent_name: 'claude', cwd: '/home', first_prompt: 'Look around', started_at: NOW, touched_at: NOW, updated_at: NOW });
const task = (id: string, more: Record<string, Json> = {}) => insert('tasks', { id, display_id: 1, title: `Task ${id}`, description: 'Fix the café', swimlane_id: 'done', position: 0, created_at: NOW, updated_at: NOW, ...more });

const mapped: Step[] = [['vectors', 'p'], on('p', width(WIDTH)), on('p', board(6)), on('p', conversations(6, 2))];
const REFRESH = { ...P, modelTag: TAG, dimensions: WIDTH, summaryNamesOn: false };
const answerOf = (question: string, more: object = {}) => ({
  projects: [{ id: 'p', name: 'Port', refPrefix: null }], granularity: 'balanced', scopeDocKeys: null, question, anchorQuestions: [], pinnedKeys: [], queryVectors: null, code: false, primed: false, summaryNamesOn: false, ...more,
});
const vectorsOf = (question: string) => ({ modelTag: TAG, dimensions: WIDTH, noiseFloor: 0.5, vectors: [[question, several(WIDTH, (index) => (index === 0 ? 1 : 0))]] });

const both = [{ id: 'p', name: 'Port', refPrefix: 'P' }, { id: 'q', name: 'Quay', refPrefix: null }];
const maps: Step[][] = [
  // The map, asked for, built and read, and the answers made from it.
  [
    ...mapped, LABELS, call('graph.snapshot', { ...P, modelTag: TAG, summaryNamesOn: false, knownProjectionKey: null }), call('answer.prepare', answerOf('terminal scroll')), call('graph.refresh', REFRESH), ['settle'],
    call('graph.snapshot', { ...P, modelTag: TAG, summaryNamesOn: false, knownProjectionKey: null }), LABELS,
    call('answer.prepare', answerOf('terminal scroll repaint')), LABELS, on('p', summaries(4)), call('answer.prepare', answerOf('schema migration', { anchorQuestions: ['terminal lag'], pinnedKeys: ['t2'], queryVectors: vectorsOf('schema migration'), code: true })),
    call('answer.prepare', answerOf('terminal', { scopeDocKeys: ['conversation::doc-001', 'doc-002'] })), call('answer.prepare', answerOf('terminal', { scopeDocKeys: [] })), call('answer.prepare', answerOf('terminal', { scopeDocKeys: [], primed: true })), LABELS,
    call('answer.prepare', answerOf('terminal schema', { projects: both })), on('q', board(3)), call('answer.prepare', answerOf('terminal schema', { projects: both })), call('answer.prepare', answerOf('terminal schema', { projects: [...both, { id: 'gone', name: 'Gone', refPrefix: null }] })),
    call('answer.prepare', answerOf('x', { projects: [] })), call('answer.prepare', answerOf('x', { projects: [{ id: 'q', name: 'Quay', refPrefix: null }] })), call('answer.prepare', answerOf('x', { projects: [{ id: 'gone', name: 'Gone', refPrefix: null }] })),
    call('graph.requestRegionNames', { ...P, urgent: true, summaryNamesOn: true }), ['settle'], call('graph.snapshot', { ...GONE, modelTag: TAG, summaryNamesOn: false, knownProjectionKey: null }), call('graph.refresh', { ...REFRESH, ...GONE }), ['settle'],
    call('project.close'), call('answer.prepare', answerOf('terminal')), call('graph.snapshot', { ...P, modelTag: TAG, summaryNamesOn: false, knownProjectionKey: null }), call('project.close', GONE), call('project.close'),
  ],
  // Named after the summaries, whoever asks first.
  ...[
    call('graph.snapshot', { ...P, modelTag: TAG, summaryNamesOn: true, knownProjectionKey: 'other' }), call('graph.refresh', { ...REFRESH, summaryNamesOn: true }), call('answer.prepare', answerOf('terminal', { summaryNamesOn: true })),
  ].map((asked): Step[] => [...mapped, on('p', summaries(4)), call('graph.refresh', REFRESH), ['settle'], asked, ['settle'], query("SELECT value FROM memory_meta WHERE key = 'graph_region_names'")]),
  // Closed while it is built.
  [...mapped, call('graph.refresh', REFRESH), call('project.close'), ['settle']],
];

const EMBED = { ...P, dimensions: WIDTH, modelTag: TAG, limit: 3 };
const vector = (chunkId: number, contentHash: string) => ({ chunkId, contentHash, vector: several(WIDTH, (index) => index / 4) });
const records: Step[][] = [
  // Vectors.
  [
    call('embed.nextBatch', EMBED), ['vectors', 'p'], on('p', width(WIDTH)), on('p', conversations(3, 2, 0)), call('embed.nextBatch', EMBED), call('embed.write', { ...P, modelTag: TAG, rows: [vector(1, '0-0'), vector(2, 'changed'), vector(99, 'x')] }), LABELS,
    query('SELECT rowid, hex(embedding) AS vector FROM memory_vec_conversation'), call('embed.nextBatch', { ...EMBED, limit: 99 }), call('embed.nextBatch', { ...EMBED, ...GONE }), call('embed.write', { ...GONE, modelTag: TAG, rows: [] }),
    ['at', 1, 'turn', ['ask', 'project.close', P]], call('embed.write', { ...P, modelTag: TAG, rows: [vector(1, '0-0')] }),
  ],
  // Summaries.
  [
    call('summary.fingerprint'), on('p', board(6)), on('p', conversations(6, 1, 0)), call('summary.fingerprint'), call('summary.candidates', { ...P, skip: [] }), call('summary.candidates', { ...P, skip: ['t3'] }), LABELS,
    call('summary.save', { ...P, rows: [{ taskId: 't0', summary: 'Fixed it.', inputHash: 'h', agent: 'claude', model: 'opus', effort: null, createdAt: NOW }, { taskId: 't3', summary: 'And that.', inputHash: 'h', agent: 'claude', model: null, effort: 'high', createdAt: NOW }, { taskId: 'nobody', summary: 'x', inputHash: 'h', agent: 'claude', model: null, effort: null, createdAt: NOW }] }), LABELS,
    query('SELECT * FROM memory_task_summaries ORDER BY task_id'), call('summary.forTask', { ...P, taskId: 't0' }), call('summary.forTask', { ...P, taskId: 't1' }), call('summary.candidates', { ...P, skip: [] }), query('SELECT task_id FROM memory_task_summaries ORDER BY task_id'), call('summary.fingerprint'),
    ...['summary.fingerprint', 'summary.candidates', 'summary.save', 'summary.forTask'].map((method) => call(method, { ...GONE, skip: [], rows: [], taskId: 't0' })),
    // A rebuild, and what it would do.
    call('index.rebuildPlan', { projectIds: ['p', 'gone', 'q'], choice: { agent: 'claude', model: 'opus', effort: null } }), call('index.rebuildPlan', { projectIds: ['p'], choice: { agent: 'codex', model: null, effort: null } }),
    call('index.rebuild', { projectIds: ['gone', 'p', 'q'], choice: { agent: 'claude', model: 'opus', effort: null } }), query('SELECT doc_id, seq, text FROM memory_chunks ORDER BY id'), query('SELECT task_id, input_hash FROM memory_task_summaries ORDER BY task_id'), query('SELECT corpus, status, source_mtime_ms, source_size FROM memory_index_state'),
    call('index.rebuild', { projectIds: ['p'], choice: null }), call('index.rebuild', { projectIds: [], choice: null }),
  ],
];

const history = (id: string, more: Record<string, Json> = {}) => insert('usage_history', { id, session_record_id: id, recorded_at: '2026-12-02T10:00:00.000Z', session_started_at: '2026-12-02T09:00:00.000Z', session_type: 'claude_agent', total_cost_usd: 1.5, total_input_tokens: 100, total_output_tokens: 20, total_duration_ms: 60_000, tool_call_count: 3, model_id: 'opus', model_display_name: 'Opus', agent: 'claude', effort: 'high', ...more });
const turn = (id: string, more: Record<string, Json> = {}) => insert('conversation_turn_usage', { turn_uuid: id, agent_session_id: 'c1', session_id: 's1', task_id: 't0', model: 'opus', ts: Date.UTC(2026, 11, 2, 9, 30), input_tokens: 10, output_tokens: 5, cache_creation_input_tokens: 2, cache_read_input_tokens: 30, recorded_at: NOW, ...more });
const DAY = 86_400_000;
const [SINCE, UNTIL] = ['2026-12-01T00:00:00.000Z', '2026-12-03T00:00:00.000Z'];
const [SINCE_MS, UNTIL_MS] = [Date.parse(SINCE), Date.parse(UNTIL)];
const usageReads: [string, Json[], Json[]][] = [
  ['getUsageTotals', [null, null], [SINCE, UNTIL]],
  ['listUsageRollup', [null, null, null, null], [SINCE, UNTIL, SINCE_MS, UNTIL_MS]],
  ['listUsageCostGroups', [null, null, DAY], [SINCE, UNTIL, 3_600_000]],
  ['listTurnGroups', [null, DAY, null, null, null], [SINCE_MS, 3_600_000, UNTIL_MS, SINCE, UNTIL]],
  ['countSessionsRepresented', [null, null, ['s1', 'x']], [SINCE, UNTIL, []]],
  ['sumSessionsRepresented', [null, null, ['s1', 'x']], [SINCE, UNTIL, ['late']]],
  ['listSubagentTotals', [null, null], [SINCE_MS, UNTIL_MS]],
  ['getEarliestTurnMs', [], []],
  ['getActivityTotals', [null, null], [SINCE_MS, UNTIL_MS]],
  ['listBackgroundCallGroups', [null, null, DAY], [SINCE, UNTIL, 3_600_000]],
  ['listDesignAgentGroups', [null, null, null, null], [SINCE, UNTIL, SINCE_MS, UNTIL_MS]],
];
const usage: Step[][] = [
  [
    on('p', board(3)), sql(
      session('s1', 'c1', { total_cost_usd: 1.5, total_input_tokens: 100, total_output_tokens: 20, total_duration_ms: 60_000, model_display_name: 'Opus' }), history('s1'), history('late', { recorded_at: '2026-12-20T00:00:00.000Z', total_cost_usd: 0.25, model_id: null, model_display_name: null }),
      turn('u1'), turn('u2', { ts: Date.UTC(2026, 11, 20), session_id: 'late', model: 'haiku' }), turn('u3', { subagent_id: 'sub', agent_type: 'Explore', spawn_depth: 1, parent_tool_use_id: 'call-1' }),
      insert('background_calls', { id: 'b1', job: 'summary', agent: 'claude', model: 'haiku', input_tokens: 5, output_tokens: 1, cost_usd: 0.01, duration_ms: 900, outcome: 'ok', started_at: '2026-12-02T08:00:00.000Z' }),
    ),
    LABELS, ...usageReads.flatMap(([read, ...all]) => all.map((args) => call('usage.read', { ...P, read, args }))), LABELS, call('usage.read', { ...P, read: 'toString', args: [] }), call('usage.read', { ...P, read: 'dropAll', args: [1] }), call('usage.read', { ...GONE, read: 'dropAll', args: [] }), call('usage.read', { ...GONE, read: 'getEarliestTurnMs', args: [] }),
    ...['t0', 't1', 'nobody'].flatMap((taskId) => [call('usage.taskConversations', { ...P, taskId }), call('usage.taskSubagents', { ...P, taskId })]), call('usage.taskSubagents', { ...GONE, taskId: 't0' }), call('usage.taskConversations', { ...GONE, taskId: 't0' }),
    call('sessions.summaries'), call('sessions.summaries', GONE),
  ],
];

const commit = (letter: string, subject: string) => `${letter.repeat(40)}\x1f${Date.parse('2026-12-10T00:00:00.000Z') / 1000}\x1f${subject}\x1f\x1e`;
const main = (letter: string, ...log: string[]) => ({ head: { ref: 'main', sha: letter.repeat(40) }, log: log.join('\n'), files: [{ path: 'src/scroll.ts', blob: 'b1', size: 40, text: 'export function repaint() { return 1; }\n' }, { path: 'logo.png', blob: 'b2', size: 9, text: 'x' }] });
const NO_STEPS = { reconcileVec: false, conversations: false, commandTerminals: false, tasks: false };
const sweep = (steps: object, more: object = {}) => call('index.sweep', { ...NOBODY, jobId: 'job', ...NO_STEPS, ...steps, ...more });
const EVERYTHING = {
  reconcileVec: true, purge: 'state', conversations: true, commandTerminals: true, tasks: true, changes: { projectPath: '/w' }, commits: { projectPath: '/w', baseBranch: 'main', allowFullRead: true },
  code: { plan: 'index', projectPath: '/w', baseBranch: 'main', allowFullRead: true },
};
const DOCUMENTS = query('SELECT corpus, doc_id, status, entry_count, chunk_count FROM memory_index_state ORDER BY corpus, doc_id');
const edited = `${user(1, 'Fix the terminal scroll repaint')}\n${calls(1, [['Edit', { file_path: '/w/src/scroll.ts' }], ['Task', { prompt: 'look' }]])}\n${assistant(2)}\n`;
const seeded: Step[] = [
  sql('DELETE FROM swimlanes', insert('swimlanes', { id: 'done', name: 'Done', role: 'done', position: 0, created_at: NOW }), task('t0'), task('t1', { display_id: 2, position: 1 }), session('s0', 'c0'), session('s1', 'c1', { task_id: 't1' }), terminal('c2')),
  ['file', '/t/c0.jsonl', edited], ['file', '/t/c1.jsonl', turns(2, 10)], ['file', '/t/c2.jsonl', turns(1, 20)],
];
const projectsOf = (...ids: string[]) => ids.map((id) => ({ id, name: `Project ${id}` }));
const search = (text: string, more: object = {}) => call('search.conversations', { query: text, projects: projectsOf('p', 'gone', 'q'), queryVectors: null, ...more });
const related = (question: string, more: object = {}) => call('related.rank', { ...P, question, queryVectors: null, withExtras: false, ...more });
const indexing: Step[][] = [
  // One session, a run of no task, a Command Terminal.
  [
    ...seeded, ['file', '/t/c0.jsonl.subagents', JSON.stringify({ complete: true, turns: [] })], call('index.session', { ...NOBODY, sessionId: 's0', subagents: true, changes: { projectPath: '/w' } }), DOCUMENTS, call('index.session', { ...NOBODY, sessionId: 's1', subagents: false, changes: null }), DOCUMENTS,
    call('index.session', { ...NOBODY, sessionId: 'nobody', subagents: true, changes: { projectPath: null } }), call('index.session', { ...NOBODY, ...GONE, sessionId: 's0', subagents: true, changes: { projectPath: '/w' } }),
    call('index.offTaskAgentTurns', { ...NOBODY, sessionId: 'run', agentSessionId: 'c1', sessionType: 'claude_agent', cwd: '/w' }), call('index.offTaskAgentTurns', { ...NOBODY, sessionId: 'run', agentSessionId: 'c9', sessionType: 'aider', cwd: '/w', cliTarget: null, transcriptPath: null }),
    call('index.commandTerminalConversation', { ...NOBODY, agentSessionId: 'c2' }), call('index.commandTerminalConversation', { ...NOBODY, agentSessionId: 'nobody' }), DOCUMENTS,
  ],
  // All steps of a sweep, then what is made of them.
  [
    ...seeded, ['branch', main('a', commit('a', 'Fix the terminal scroll repaint (#1)'), commit('b', 'Unrelated work on labels'))], sweep(EVERYTHING), DOCUMENTS, sweep(EVERYTHING), sweep({}), sweep({ purge: 'chunks' }),
    LABELS, search('terminal repaint'), LABELS, search('terminal repaint', { k: 1, taskId: 't1' }), search('answer', { k: 2 }), search('answer', { queryVectors: vectorsOf('answer') }), search(''), call('search.commandTerminalConversations', { ...P, query: 'question' }), call('search.commandTerminalConversations', { ...GONE, query: 'question' }),
    call('search.commits', { projects: projectsOf('gone', 'p', 'q'), query: 'terminal scroll' }), call('search.commits', { projects: projectsOf('p'), query: 'work', taskId: 't0' }), call('search.commits', { projects: projectsOf('p'), query: 'terminal', taskId: 't0' }),
    call('task.knowledge', { ...P, taskIds: ['t0', 't1', 'nobody'] }), call('task.knowledge', { ...P, taskIds: ['t0'], limits: { commits: 0, files: 1 } }), call('task.knowledge', { ...P, taskIds: ['t0'], limits: { commits: null, files: null } }), call('task.knowledge', { ...GONE, taskIds: [] }), call('projects.summaries', { projectIds: ['p', 'gone', 'q'] }),
    related('terminal scroll repaint'), sql(insert('memory_task_summaries', { task_id: 't0', summary: 'Repainted.', input_hash: 'h', agent: 'claude', created_at: NOW })), related('terminal scroll repaint', { withExtras: true }), related('fix the café', { withExtras: true, rows: 1 }), related('fix the café', { excludeTaskId: 't0', keywordText: 'answer', withExtras: true }),
    related('answer', { queryVectors: vectorsOf('answer') }), related('answer', GONE), LABELS,
    // The status of all of it.
    ['vecError', 'no such module'], call('status.indexAll', { projectIds: ['p', 'q', 'gone'], modelTag: TAG, semantic: true, summaries: true }), LABELS,
    // Changes of the branch, and a branch that may not be read whole.
    ['branch', main('c', commit('c', 'One more thing'))], sweep({ commits: EVERYTHING.commits, code: EVERYTHING.code }), ['branch', null], sweep({ commits: EVERYTHING.commits, code: EVERYTHING.code }), sweep({ code: { ...EVERYTHING.code, plan: 'keep' } }), sweep({ code: { ...EVERYTHING.code, projectPath: null } }),
    sweep({ code: { ...EVERYTHING.code, plan: 'clear' } }), DOCUMENTS, sweep({ code: { ...EVERYTHING.code, plan: 'clear' } }), ['branch', main('d')], sweep({ commits: { ...EVERYTHING.commits, allowFullRead: false }, code: { ...EVERYTHING.code, allowFullRead: false } }),
    sweep(EVERYTHING, GONE),
  ],
  // Stopped on its way: cancelled, or closed, and a cancel of a job that does not run.
  ...['window', 'head', 'log', 'tree'].flatMap((asked) => [['ask', 'job.cancel', { jobId: 'job' }], ['ask', 'job.cancel', { jobId: 'other' }], ['ask', 'project.close', P]].map((step): Step[] => [
    ...seeded, call('job.cancel', { jobId: 'job' }), ['branch', main('a', commit('a', 'Fix the terminal scroll repaint'))], ['at', 1, asked, step as Step], sweep(EVERYTHING), ...(step[1] === 'project.close' ? [] : [DOCUMENTS, sweep({ tasks: true }), DOCUMENTS]),
  ])),
  [...seeded, sweep({ conversations: true, tasks: true }, { jobId: undefined }), DOCUMENTS],
  // More related tasks than get their extras.
  [on('p', board(20)), on('p', conversations(20, 1, 0)), related('chunk café', { withExtras: true })],
  // The archive.
  [
    ...seeded, call('archive.session', { ...NOBODY, sessionId: 's0' }), call('archive.session', { ...NOBODY, sessionId: 's0' }), call('archive.session', { ...NOBODY, sessionId: 'nobody' }), call('archive.session', { ...NOBODY, ...GONE, sessionId: 's0' }),
    call('archive.sweep', { ...NOBODY, jobId: 'a' }), query('SELECT agent_session_id, resume_offset FROM transcript_archive_state ORDER BY agent_session_id'), sql('DELETE FROM sessions'), call('archive.sweep', { ...NOBODY, jobId: 'a' }), call('archive.sweep', { ...NOBODY, ...GONE, jobId: 'a' }),
  ],
  [...seeded, ['at', 1, 'window', ['ask', 'job.cancel', { jobId: 'a' }]], call('archive.sweep', { ...NOBODY, jobId: 'a' }), call('archive.sweep', { ...NOBODY, jobId: 'a' })],
];

const legacy = (id: string, text: string) => insert('session_transcripts', { session_id: id, transcript: text, size_bytes: text.length, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-02T00:00:00.000Z' });
const PIECES = "SELECT session_id, seq, chars, bytes, created_at, substr(text, 1, 12) AS starts, substr(text, -3) AS ends FROM session_transcript_chunks ORDER BY session_id, seq";
const LEFT = 'SELECT session_id FROM session_transcripts ORDER BY session_id';
const PROGRESS = "SELECT key, value FROM memory_meta WHERE key LIKE 'transcript_legacy%'";
const CONVERT = { ...P, otherProjectIds: ['gone', 'q'], jobId: 'c' };
const after = (id = 'p'): Step[] => [query(PIECES, id), query(LEFT, id), query(PROGRESS, id)];
const PIECE = 64 * 1024;
const long = 'é'.repeat(PIECE + 5);
const older = (count: number, blocks = 2) => [
  'CREATE TABLE memory_chunks_vec (rowid INTEGER PRIMARY KEY, embedding BLOB)', 'CREATE TABLE memory_chunks_vec_vector_chunks00 (rowid INTEGER PRIMARY KEY, vectors BLOB)',
  ...several(count, (index) => [`INSERT INTO memory_chunks_vec VALUES (${index + 1}, x'0000803f')`, insert('memory_chunks', { id: index + 1, corpus: 'conversation', doc_id: 'd', seq: index, session_id: 's', task_id: 't', role: 'user', text: `n${index}`, content_hash: 'h', token_estimate: 1, embedded_model: TAG, created_at: NOW })]).flat(),
  ...several(blocks, (index) => `INSERT INTO memory_chunks_vec_vector_chunks00 VALUES (${index + 1}, x'00')`),
].join(';\n');
const VECTORS: Step[] = [query('SELECT COUNT(*) AS copied FROM memory_vec_conversation'), query("SELECT name FROM sqlite_master WHERE name LIKE 'memory_chunks_vec%' ORDER BY name"), query("SELECT * FROM memory_meta WHERE key LIKE 'vec%'")];
const MOVE = call('vec.migrateLayout', { ...P, jobId: 'v' });
const cancel = (jobId: string): Step => ['ask', 'job.cancel', { jobId }];
const upkeep: Step[][] = [
  // Old transcripts: in place, moved to the project they are of, and one nobody has a session for.
  [sql(session('a', 'x'), legacy('a', 'one'), legacy('b', `two ${'x'.repeat(PIECE)}`), legacy('n', 'nobody')), ['sql', 'q', session('b', 'y')], call('transcripts.convertLegacy', CONVERT), ...after(), ...after('q'), call('transcripts.convertLegacy', CONVERT), call('transcripts.convertLegacy', { ...CONVERT, ...GONE })],
  // Where a piece ends: just full, one more, an emoji across the end, and nothing at all.
  [sql(legacy('a', 'x'.repeat(PIECE)), legacy('b', 'x'.repeat(PIECE + 1)), legacy('c', `${'x'.repeat(PIECE - 1)}😀end`), legacy('d', long), legacy('e', '')), call('transcripts.convertLegacy', CONVERT), ...after()],
  // Rows that came since stay behind the old ones.
  [sql(legacy('a', long), insert('session_transcript_chunks', { session_id: 'a', seq: 0, chars: 3, bytes: 3, created_at: NOW, text: 'new' })), ['at', 1, 'turn', ['sql', 'p', insert('session_transcript_chunks', { session_id: 'a', seq: 1, chars: 5, bytes: 5, created_at: NOW, text: 'newer' })]], call('transcripts.convertLegacy', CONVERT), ...after()],
  // Stopped after a piece, and gone on with.
  ...[1, 2, 3].map((left): Step[] => [sql(legacy('a', 'x'.repeat(PIECE * 2 + 1)), legacy('b', 'short')), ['at', left, 'turn', cancel('c')], call('transcripts.convertLegacy', CONVERT), ...after(), call('transcripts.convertLegacy', CONVERT), ...after()]),
  // Two jobs of one name: a cancel stops both, and the first one's end lets go of the name.
  [sql(legacy('a', 'x'.repeat(PIECE * 2 + 1))), ['sql', 'q', legacy('b', 'x'.repeat(PIECE * 4 + 1))], ['at', 2, 'turn', cancel('c')], ['together', [['transcripts.convertLegacy', CONVERT], ['transcripts.convertLegacy', { ...CONVERT, projectId: 'q', otherProjectIds: ['p'] }]]], ...after(), ...after('q')],
  // The project it moves to closes, or its own.
  [sql(legacy('b', long)), ['sql', 'q', session('b', 'y')], ['at', 1, 'turn', ['ask', 'project.close', { projectId: 'q' }]], call('transcripts.convertLegacy', CONVERT), query(LEFT)],
  [sql(legacy('b', long)), ['at', 1, 'turn', ['ask', 'project.close', P]], call('transcripts.convertLegacy', CONVERT)],
  // A project without the tables does not get it, and progress nobody can read.
  [sql(legacy('b', 'two')), ['sql', 'q', `${session('b', 'y')}; DROP TABLE session_transcript_chunks`], call('transcripts.convertLegacy', CONVERT), ...after()],
  [sql(legacy('b', 'two'), insert('memory_meta', { key: 'transcript_legacy:p:b', value: 'no json' })), call('transcripts.convertLegacy', CONVERT), query(LEFT)],
  // Vectors in larger blocks.
  [MOVE, ['olderVectors', 'p', older(20)], MOVE, ...VECTORS, MOVE, call('vec.migrateLayout', { ...GONE, jobId: 'v' })],
  ...[1, 2, 3].map((left): Step[] => [['olderVectors', 'p', older(20)], ['at', left, 'turn', cancel('v')], MOVE, ...VECTORS, MOVE, ...VECTORS]),
  [['olderVectors', 'p', older(20)], ['at', 1, 'turn', ['ask', 'project.close', P]], MOVE],
  [['olderVectors', 'p', `${older(20)}; CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB); ${insert('memory_meta', { key: 'vec_conversation_copy_through', value: '16' })}`], MOVE, ...VECTORS],
  [['olderVectors', 'p', older(0)], MOVE, ...VECTORS],
  // Indexes, once nobody writes.
  [sql('DROP INDEX IF EXISTS idx_memory_chunks_task; DROP INDEX IF EXISTS idx_memory_chunks_pending'), LABELS, wait('index.buildWhenQuiet', { ...P, jobId: 'i' }), LABELS, wait('index.buildWhenQuiet', { ...P, jobId: 'i' }), query("SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE 'idx_memory_chunks%' ORDER BY name"), wait('index.buildWhenQuiet', { ...GONE, jobId: 'i' })],
];

/** The end of the first line. */
const FIRST = Buffer.byteLength(edited.split('\n')[0]);
const FACTS = { sessionType: 'claude_agent', agentSessionId: 'c0', cwd: '/w' };
const READ = { ...NOBODY, sessionId: 's0' };
const page = (request: object, more: object = {}) => call('transcript.page', { ...NOBODY, request: { conversationId: 's0', direction: 'around', position: 0, ...request }, ...more });
const RUN = { agentName: 'claude', transcriptPath: '/told', agentSessionId: 'used', cwd: '/w' };
const structured = (record: object = {}, more: object = {}) => ({ projectId: 'p', remoteTargets: [], request: { record: { id: 's0', sessionType: 'claude_agent', agentSessionId: 'c0', cwd: '/w', ...record }, view: 'full', charBudget: 4000, contextTurns: 2, ...more } });
const STRUCTURED = 'transcript.structured';
const SYNC = { ...READ, syncId: 'one', mode: 'diff' };
const pageOf = (requestKey: string) => ({ ...NOBODY, request: { conversationId: 'w', direction: 'around', position: 0, requestKey } });
/** Of an agent that runs on servers, of one that does not, and of one nobody has. */
const serversOf = (index: number) => {
  const target = (url: string, more: object = {}) => ({ url, auth: { kind: 'none' }, workingDirectory: null, ...more });
  return [{ adapter: 'aider', targets: [['/w', target('http://aider')]] }, { adapter: 'whole', targets: [['/w', target(`http://whole/${index}`)], ['/x', target('http://x', { auth: { kind: 'bearerEnv', envVarName: 'TOKEN' }, workingDirectory: '/srv' })]] }, { adapter: 'nobody', targets: [] }];
};
const reads: Step[][] = [
  // The viewer's whole conversation, then only what changed.
  [
    ...seeded, call('transcript.task', READ), call('transcript.task', { ...READ, knownRevision: 1 }), ['append', '/t/c0.jsonl', turns(1, 30)], call('transcript.task', { ...READ, knownRevision: 1 }), call('transcript.task', { ...READ, knownRevision: 7 }), call('transcript.task', { ...READ, taskId: 't0', knownRevision: 2 }),
    ['append', '/t/c0.jsonl', turns(9, 40)], call('transcript.task', { ...READ, knownRevision: 2 }), ['file', '/t/c0.jsonl', turns(1, 60)], call('transcript.task', { ...READ, knownRevision: 3 }), call('transcript.task', { ...READ, sessionId: 'nobody "x"' }), call('transcript.task', { ...READ, ...GONE }), call('transcript.task', { ...READ, sessionId: 'c2' }),
  ],
  // Exactly half of it is new, then it is cut to its start, and it is asked for by the task alone.
  [
    ...seeded, call('transcript.task', { ...READ, sessionId: 's1' }), ['append', '/t/c1.jsonl', turns(2, 30)], call('transcript.task', { ...READ, sessionId: 's1', knownRevision: 1 }), ['file', '/t/c1.jsonl', turns(1, 10)], call('transcript.task', { ...READ, sessionId: 's1', knownRevision: 2 }),
    ...['transcript.task', 'transcript.window'].flatMap((method) => ['t0', 't1', 'nobody'].map((taskId) => call(method, { ...READ, sessionId: 'nobody', taskId }))), ...['t0', 'nobody'].map((taskId) => call('transcript.mobileSync', { ...READ, sessionId: 'nobody', taskId, syncId: 'one', mode: 'seed' })),
  ],
  // A task with two sessions.
  [...seeded, sql(session('s2', 'c3', { started_at: '2026-12-02T00:00:00.000Z' })), ['file', '/t/c3.jsonl', turns(2, 50)], call('transcript.task', READ), call('transcript.task', { ...READ, sessionId: 's2' }), ['append', '/t/c0.jsonl', turns(1, 30)], call('transcript.task', { ...READ, sessionId: 's2', knownRevision: 1 })],
  // Reads of the history that overlap: of one view, of several, and more than may wait.
  [
    ...seeded, sql(session('w', 'w0', { session_type: 'whole_agent' })), ['file', '/t/w0.jsonl', turns(3, 5)],
    ['together', [['transcript.page', pageOf('view')], ['transcript.page', pageOf('view')], ['transcript.page', pageOf('other')], ['transcript.locate', { ...NOBODY, request: { sessionId: 'w', turnUuid: 'a6', turnTs: 6, requestKey: 'other' } }], ['transcript.timeline', { ...NOBODY, request: { conversationId: 'w', requestKey: 'view' } }]]],
    ['together', [...several(9, (index): Json => ['transcript.page', pageOf(`view ${index}`)]), ['transcript.locate', { ...NOBODY, request: { sessionId: 'w', turnUuid: 'a6', turnTs: 6 } }], ['transcript.timeline', { ...NOBODY, request: { conversationId: 'w' } }]]], call('transcript.page', pageOf('view')),
  ],
  // A phone that goes away while two of its reads run.
  [...seeded, ['together', [['transcript.mobileSync', SYNC], ['transcript.mobileSync', SYNC], ['transcript.mobileRelease', { syncId: 'one' }]]], call('transcript.mobileSync', SYNC), call('transcript.mobileSync', SYNC)],
  // The servers the app's agents know, with every method that can read from one. The last one names none.
  [
    ...seeded, sql(session('w', 'w0', { session_type: 'whole_agent' })), ['file', '/t/w0.jsonl', turns(1, 5)],
    ...([
      ['transcript.task', READ], ['transcript.page', pageOf('view')], ['transcript.locate', { ...NOBODY, request: { sessionId: 'w', turnUuid: 'a5' } }], ['transcript.timeline', { ...NOBODY, request: { conversationId: 'w' } }], ['transcript.window', READ], ['transcript.mobileSync', SYNC], [STRUCTURED, structured()],
      ['transcript.trailRead', { facts: FACTS, cursor: null }], ['transcript.finalReply', { facts: FACTS }], ['transcript.turnUserMessages', { facts: FACTS, since: null }], ['transcript.ownerReplies', { facts: FACTS, marker: 'Fix' }], ['transcript.latestTurnMessages', { facts: FACTS }],
      ['index.session', { ...NOBODY, sessionId: 'w', subagents: true, changes: null }], ['index.offTaskAgentTurns', { ...NOBODY, sessionId: 'run', agentSessionId: 'w0', sessionType: 'whole_agent', cwd: '/w' }], ['index.commandTerminalConversation', { ...NOBODY, agentSessionId: 'c2' }], ['index.sweep', { ...NOBODY, jobId: 'job', ...NO_STEPS }],
      ['archive.session', { ...NOBODY, sessionId: 'w' }], ['archive.sweep', { ...NOBODY, jobId: 'a' }],
    ] as [string, object][]).map(([method, params], index) => call(method, { ...params, remoteTargets: serversOf(index) })), call('transcript.task', READ), call('transcript.task', READ),
  ],
  // Gone from the disk: from the archive, else the index.
  [
    ...seeded, call('archive.session', { ...NOBODY, sessionId: 's0' }), call('index.session', { ...NOBODY, sessionId: 's1', subagents: false, changes: null }), ['file', '/t/c0.jsonl', null], ['file', '/t/c1.jsonl', null], call('transcript.task', READ), call('transcript.task', { ...READ, sessionId: 's1' }),
    ...['c0', 'c1', 'nobody'].flatMap((agentSessionId) => [call('transcript.recapTail', { ...P, agentSessionId, maxChars: 5000 }), call(STRUCTURED, structured({ agentSessionId }))]), call('transcript.recapTail', { ...P, agentSessionId: 'c0', maxChars: 30 }), call('transcript.recapTail', { ...GONE, agentSessionId: 'c0', maxChars: 50 }),
    call(STRUCTURED, { ...structured(), projectId: undefined }), call(STRUCTURED, { ...structured(), ...GONE }), call(STRUCTURED, { ...structured(), projectId: '' }),
    page({}), page({ position: undefined, direction: 'before', cursor: 'no cursor' }), page({ requestKey: 'view', sourceToken: 'archive:9' }), page({ conversationId: 'nobody' }), page({}, GONE), page({ conversationId: 's1' }),
    call('transcript.locate', { ...NOBODY, request: { sessionId: 's0', turnUuid: 'a2' } }), call('transcript.locate', { ...NOBODY, request: { sessionId: 's0', turnUuid: 'nobody', turnTs: null, chunkId: null, requestKey: 'view' } }), call('transcript.locate', { ...NOBODY, request: { sessionId: 's1', turnUuid: 'x', turnTs: 11, chunkId: 1 } }), call('transcript.locate', { ...NOBODY, ...GONE, request: { sessionId: 's0', turnUuid: 'a2' } }),
    call('transcript.timeline', { ...NOBODY, request: { conversationId: 's0' } }), call('transcript.timeline', { ...NOBODY, request: { conversationId: 'nobody', requestKey: 'view' } }), call('transcript.timeline', { ...NOBODY, ...GONE, request: { conversationId: 's0' } }),
  ],
  // Gone while a viewer has it open.
  [
    ...seeded, call('archive.session', { ...NOBODY, sessionId: 's0' }), call('transcript.task', READ), ['file', '/t/c0.jsonl', null],
    call('transcript.task', { ...READ, knownRevision: 1 }), call('transcript.task', READ), ['file', '/t/c0.jsonl', turns(2, 70)], call('transcript.task', { ...READ, knownRevision: 1 }),
  ],
  // An agent that reads its own pages.
  [
    ...seeded, sql(session('w', 'w0', { session_type: 'whole_agent' })), ['file', '/t/w0.jsonl', turns(3, 5)],
    page({ conversationId: 'w' }), page({ conversationId: 'w', direction: 'before', position: undefined, cursor: 'start', sourceToken: 'whole:1', untilPosition: 9 }), page({ conversationId: 'w0', sourceToken: 'whole:0' }), page({ conversationId: 'w', sourceToken: 'archive:1' }),
    call('transcript.timeline', { ...NOBODY, request: { conversationId: 'w' } }), call('transcript.timeline', { ...NOBODY, request: { conversationId: 'w' } }), call('transcript.locate', { ...NOBODY, request: { sessionId: 'w', turnUuid: 'a6', turnTs: 6 } }), call('transcript.locate', { ...NOBODY, request: { sessionId: 'w', turnUuid: 'nobody', turnTs: 6 } }),
    ['file', '/t/w0.jsonl', 'THROW\n'], page({ conversationId: 'w' }), ['file', '/t/w0.jsonl', null], page({ conversationId: 'w' }), call('transcript.timeline', { ...NOBODY, request: { conversationId: 'w' } }),
  ],
  // Phones.
  [
    ...seeded, call('transcript.window', READ), call('transcript.window', { ...READ, taskId: 't0', beforeIndex: 2, limit: 1 }), call('transcript.window', { ...READ, sessionId: 'nobody' }), call('transcript.window', { ...READ, ...GONE }),
    call('transcript.mobileSync', { ...READ, syncId: 'one', mode: 'seed' }), call('transcript.mobileSync', { ...READ, syncId: 'one', mode: 'diff' }), ['append', '/t/c0.jsonl', turns(1, 30)], call('transcript.mobileSync', { ...READ, syncId: 'one', mode: 'diff' }), call('transcript.mobileSync', { ...READ, syncId: 'two', mode: 'diff' }), call('transcript.mobileSync', { ...READ, syncId: 'two', mode: 'diff' }),
    call('transcript.mobileRelease', { syncId: 'one' }), call('transcript.mobileSync', { ...READ, syncId: 'one', mode: 'diff' }), call('transcript.mobileSync', { ...READ, sessionId: 'nobody', syncId: 'one', mode: 'diff' }), call('transcript.mobileSync', { ...READ, ...GONE, syncId: 'one', mode: 'diff' }), call('transcript.mobileRelease', { syncId: 'nobody' }),
    // It goes away while its conversation is read, so nothing is kept of it.
    ['append', '/t/c0.jsonl', turns(1, 31)], ['at', 1, 'parse', ['ask', 'transcript.mobileRelease', { syncId: 'one' }]], call('transcript.mobileSync', { ...READ, syncId: 'one', mode: 'diff' }), call('transcript.mobileSync', { ...READ, syncId: 'one', mode: 'diff' }),
  ],
  // The newest turns of a live session.
  [
    ...seeded, call('transcript.trailRead', { facts: FACTS, cursor: null, remoteTargets: [] }), call('transcript.trailRead', { facts: FACTS, cursor: FIRST, remoteTargets: [] }), call('transcript.trailRead', { facts: { ...FACTS, sessionType: 'unknown' }, cursor: 5, remoteTargets: [] }), call('transcript.trailRead', { facts: { ...FACTS, sessionType: 'unknown' }, cursor: null, remoteTargets: [] }),
    ['file', '/t/c0.jsonl.queued', JSON.stringify([{ text: 'And the footer', ts: 5 }])],
    ...['claude_agent', 'whole_agent', 'aider', 'unknown'].flatMap((sessionType) => {
      const facts = { ...FACTS, sessionType, cliTarget: null, transcriptPath: null };
      return [
        call('transcript.finalReply', { facts, remoteTargets: [] }), call('transcript.finalReply', { facts, since: { agentSessionId: 'c0', byteOffset: FIRST, opensConversation: false }, remoteTargets: [] }), call('transcript.turnUserMessages', { facts, since: null, remoteTargets: [] }), call('transcript.turnUserMessages', { facts, since: { agentSessionId: 'c0', byteOffset: 0 }, remoteTargets: [] }),
        call('transcript.ownerReplies', { facts, marker: 'Fix', remoteTargets: [] }), call('transcript.latestTurnMessages', { facts, remoteTargets: [] }),
      ];
    }),
    ['file', '/t/bad.jsonl', 'THROW\n'], ...['finalReply', 'turnUserMessages', 'latestTurnMessages'].map((method) => call(`transcript.${method}`, { facts: { ...FACTS, agentSessionId: 'bad' }, since: null, remoteTargets: [] })),
    call(STRUCTURED, structured()), call(STRUCTURED, structured({}, { view: 'result', tail: 1 })), call(STRUCTURED, structured({}, { search: 'terminal' })), call(STRUCTURED, structured({ sessionType: 'aider' })), call(STRUCTURED, structured({ sessionType: 'unknown' })), call(STRUCTURED, structured({ agentSessionId: 'bad' })), call(STRUCTURED, structured({ transcriptPath: '/t/c1.jsonl' }, { aroundUuid: 'u11', contextTurns: 0 })),
  ],
  // What one run used.
  [RUN, { ...RUN, agentSessionId: 'other', transcriptPath: null, cwd: null }, { ...RUN, cliTarget: { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '//wsl$/Ubuntu/home/dev', uncRoot: '//wsl$/Ubuntu' } }, { ...RUN, cliTarget: null, agentSessionId: null }, { ...RUN, agentName: 'aider' }, { ...RUN, agentName: 'nobody' }, { ...RUN, agentSessionId: 'broken' }].flatMap((run) => [
    call('transcript.usage', run), call('transcript.toolCounts', { ...run, sinceMs: 5, untilMs: null }), call('transcript.toolCounts', run), call('transcript.toolResultTokens', { ...run, sinceMs: null, untilMs: 9 }), call('transcript.toolResultsWritten', { ...run, toolUseId: 'call-1' }),
  ]),
  // What only the process around the methods knows.
  [
    ['copies', 'p', { busy: 0, log: 12, checkpointed: 12 }], ['copies', 'q', null], call('db.checkpoint', { projectIds: ['p', 'gone', 'q'] }), ['copies', 'p', { busy: 1, log: 3, checkpointed: 0 }], call('db.checkpoint', { projectIds: ['p'] }), call('db.checkpoint', { projectIds: [] }), call('appNap.selfCheck', {}), call('status.indexAll', { projectIds: ['p'], modelTag: TAG, semantic: false, summaries: false }),
  ],
];

export default {
  ...Object.fromEntries(Object.entries({ maps, records, usage, indexing, upkeep, reads }).map(([name, cases]) => [`methods-${name}`, { now: NOW, platform: 'win32', files: {}, call: asking, inputs: cases.map((steps) => [steps]) }])),
};
