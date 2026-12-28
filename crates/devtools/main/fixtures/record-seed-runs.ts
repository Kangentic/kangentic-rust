// Whole seeds: what each writes to a project's database, asks of the search index and tells git. The original
// opens its databases from a file, so each run gets one in memory first.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import Database from 'better-sqlite3';
import type { DevSeedKnowledgeGraphOptions } from '../../../../src/shared/types';

const files = { '/config/index.db': '' };
const sha1 = (data: string | Uint8Array) => crypto.createHash('sha1').update(data).digest('hex');

async function openProjects(ids: string[]): Promise<Database.Database[]> {
  // @ts-expect-error The recorder exports this too.
  const { projectDbs } = await import('../../../../src/main/db/database');
  const { runProjectMigrations } = await import('../../../../src/main/db/migrations');
  return ids.map((id) => {
    const database = new Database(':memory:');
    runProjectMigrations(database);
    projectDbs.set(id, database);
    return database;
  });
}

/** Every call to the worker of the search index, which answers with the same counts each time. */
async function askedOfIndex(): Promise<[string, any][]> {
  const { retrievalClient } = await import('../../../../src/main/retrieval/retrieval-client');
  const calls: [string, any][] = [];
  Object.assign(retrievalClient, {
    call: async (method: string, params: unknown) => {
      calls.push([method, params]);
      return { chunks: 90, pendingChunks: 7 };
    },
  });
  return calls;
}

/** Goes through the numbers from 0 up to 1 as `Steps` does in tests/recordings/seeds.rs. */
async function withSteps<T>(run: () => Promise<T>): Promise<T> {
  const real = Math.random;
  let step = 0;
  Math.random = () => (Math.imul(step++, 2_654_435_769) >>> 0) / 2 ** 32;
  try {
    return await run();
  } finally {
    Math.random = real;
  }
}

const USAGE = `SELECT session_record_id, session_started_at, session_type, conversation_id, cumulative_cost_usd,
  cumulative_duration_ms, total_cost_usd, total_input_tokens, total_output_tokens, total_duration_ms,
  tool_call_count, model_id, model_display_name, compaction_count, agent, effort, lines_added, lines_removed,
  files_changed FROM usage_history ORDER BY rowid`;

async function usage(days: number, ids: string[], query: string) {
  const databases = await openProjects(ids);
  const calls = await askedOfIndex();
  const { seedUsageData } = await import('../../../../src/devtools/main/seed-usage-data');
  const context = { projectRepo: { list: () => ids.map((id) => ({ id })) } };
  const seeded = await withSteps(() => seedUsageData(context as never, days));
  const turns = calls.map(([method, { projectId, sessions }]) => [method, projectId, sessions.map((session: any) => [
    session.sessionId, session.indexedAt,
    session.turns.map(({ turnUuid, ts, model, usage: tokens }: any) => [
      turnUuid.replace(session.sessionId, ''), ts, model, tokens.inputTokens, tokens.outputTokens,
      tokens.cacheCreationInputTokens, tokens.cacheReadInputTokens,
    ]),
  ])]);
  return [seeded, databases.map((database) => database.prepare(query).raw().all()), turns];
}

const TASKS = `SELECT t.display_id, t.title, t.description, t.labels, t.position, w.role
  FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id ORDER BY t.display_id`;
const SESSIONS = `SELECT t.display_id, s.session_type, s.command, s.cwd, s.permission_mode, s.prompt, s.status,
  s.exit_code, s.started_at, s.suspended_at, s.exited_at, s.suspended_by
  FROM sessions s JOIN tasks t ON t.id = s.task_id ORDER BY s.rowid`;

/** Ids are random in the port, so a document says which task and session it belongs to by their place. */
async function graph(options: DevSeedKnowledgeGraphOptions, tasks: string, sessions: string) {
  const [database] = await openProjects(['project-1']);
  const calls = await askedOfIndex();
  const { seedKnowledgeGraph } = await import('../../../../src/devtools/main/seed-knowledge-graph');
  const context = {
    currentProjectId: 'project-1', currentProjectPath: '/project', configManager: { load: () => ({}) },
  };
  const seeded = await seedKnowledgeGraph(context as never, options);
  const list = (query: string) => database.prepare(query).pluck().all();
  const taskIds = list('SELECT id FROM tasks ORDER BY display_id');
  const sessionIds = list('SELECT id FROM sessions ORDER BY rowid');
  const agentIds = list('SELECT agent_session_id FROM sessions ORDER BY rowid');
  const [[method, { projectId, dimensions, modelTag, documents }]] = calls;
  return [
    seeded, database.prepare(tasks).raw().all(), sha1(JSON.stringify(database.prepare(sessions).raw().all())),
    [calls.length, method, projectId, dimensions, modelTag],
    documents.map(({ ref, chunks, vectors }: any) => [
      ref.corpus, taskIds.indexOf(ref.taskId), sessionIds.indexOf(ref.sessionId), agentIds.indexOf(ref.agentSessionId),
      ref.metaJson,
      sha1(chunks.map((chunk: any) => [chunk.seq, chunk.role, chunk.tokenEstimate, chunk.contentHash, chunk.text].join('|')).join('\n')),
      vectors.map((vector: Float32Array | null) => (vector ? 'x' : '-')).join(''),
      sha1(Buffer.concat(vectors.filter(Boolean).map((vector: Float32Array) => Buffer.from(vector.buffer, vector.byteOffset, vector.byteLength)))),
    ]),
  ];
}

const ROOT = '/data/preview-projects';

/** The files below a folder. A picture is packed another way by every library, so only its name is here. */
function filesIn(folder: string): Record<string, string> {
  const below = (above: string): string[] => fs.readdirSync(path.join(folder, above)).flatMap((name) => {
    const file = above + name;
    return fs.statSync(path.join(folder, file)).isFile() ? [file] : below(`${file}/`);
  });
  const found = below('').sort();
  return Object.fromEntries(found.map((name) => [name, name.endsWith('.png') ? 'picture' : sha1(fs.readFileSync(path.join(folder, name)))]));
}

/** What git is told, with the files as they are at that moment. `failing` is a folder where it fails. */
async function gitRun(targets: string[], failing: string | null) {
  process.env.KANGENTIC_DATA_DIR = '/data';
  delete process.env.GIT_CEILING_DIRECTORIES;
  const { setOffMainExecutor } = await import('../../../../src/main/utility-process/off-main-exec');
  const { seedGitChanges } = await import('../../../../src/devtools/main/seed-git-changes');
  const told: unknown[] = [];
  const folders = new Set<string>();
  setOffMainExecutor(async (request) => {
    if (request.kind !== 'execFile') throw new Error('a line of the shell');
    const [option, folder, ...args] = request.args;
    const env = request.options.env ?? {};
    folders.add(folder);
    told.push([
      request.file, option, folder.replace(ROOT, ''), args, env.GIT_AUTHOR_DATE, env.GIT_COMMITTER_DATE,
      env.GIT_CEILING_DIRECTORIES?.replace(ROOT, '<root>'), sha1(JSON.stringify(filesIn(folder))),
    ]);
    if (folder.endsWith(failing ?? '/none')) {
      return { ok: false, error: { message: 'git failed', exitCode: 128, killed: false, signal: null, stdout: '', stderr: '' } } as never;
    }
    return { ok: true, stdout: '', stderr: '' };
  });
  try {
    const seeded = await seedGitChanges(targets.map((target) => ROOT + target));
    return [seeded, told, [...folders].map((folder) => [folder.replace(ROOT, ''), filesIn(folder)])];
  } finally {
    setOffMainExecutor(null);
  }
}

export default {
  'seed-usage-run': {
    call: usage,
    files,
    platform: 'linux',
    now: '2026-01-01T00:00:00.000Z',
    timeZone: 'America/New_York',
    inputs: [
      [12, ['aaaaaaaa-1', 'bbbbbbbb-2', 'cccccccc-3', 'dddddddd-4'], USAGE],
      [1, ['aaaaaaaa-1'], USAGE],
      [0, ['aaaaaaaa-1'], USAGE],
    ],
  },
  'seed-graph-run': {
    call: graph,
    files,
    platform: 'linux',
    now: '2026-01-01T00:00:00.000Z',
    inputs: [
      {}, { documentCount: 7, chunksPerDocument: 4, embeddingBacklog: 6 }, { documentCount: 0 },
      { documentCount: 20, chunksPerDocument: 2, embeddingBacklog: 0 },
    ].map((options) => [options, TASKS, SESSIONS]),
  },
  'seed-git-run': {
    call: gitRun,
    files: { '/data/preview-projects/project-1/readme.md': '' },
    platform: 'linux',
    now: '2026-01-01T00:00:00.000Z',
    inputs: [
      [['/project-1'], null],
      [['-other/project-1', '/x/../../outside', '/x/../project-1/../project-2'], null],
      [[''], null],
      [['/project-1', '/broken', '/project-2/'], '/broken'],
      [['/broken'], '/broken'],
      [['-other/project-1'], null],
    ],
  },
};
