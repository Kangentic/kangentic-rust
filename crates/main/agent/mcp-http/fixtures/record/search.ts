// `kangentic_search`, over real rows and an index that answers from a list. `tests/recordings/search.rs` plays the same.
import { watchAnswerSearches } from '../../../../../../src/main/agent/mcp-http/answer-search-trace';
import * as searchTools from '../../../../../../src/main/agent/mcp-http/search-tools';
import { RetrievalUnavailableError, retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import type { CommitHit } from '../../../../../../src/main/retrieval/commit/commit-search';
import type { BoardTaskFacts } from '../../../../../../src/main/retrieval/answer-tasks';
import type { RelatedWorkTask } from '../../../../../../src/main/retrieval/related-work';
import type { RankedRelatedWork } from '../../../../../../src/main/retrieval/worker/methods';
import type { SearchHit } from '../../../../../../src/shared/types';
import { callTool, collect, open, OTHER, OWN, plain, type World } from './world';

const { factsInline, formatRankedTasksForAgents, formatRelatedTasks, registerSearchTools, searchArgumentRefusal } = searchTools;
/** The recorder exports what a module keeps to itself, too. */
const { formatHits } = searchTools as unknown as { formatHits: (query: string, hits: SearchHit[], commits: unknown[], notes: string[], scope: 'current' | 'all') => string };

type Commit = CommitHit & { projectName: string };
/** `RankedRelatedWork` as JSON. */
interface Ranked {
  related: { ranked: RelatedWorkTask[]; handed: RelatedWorkTask[]; passages: Record<string, string>; code: never[]; semantic: boolean; elapsedMs: number };
  sessionIdByDocKey: Record<string, string>;
  factsByTaskId: Record<string, BoardTaskFacts>;
  summaryByTaskId: Record<string, string>;
}
interface Failure { fails: { message: string; name?: string; code?: string } }
/** What the index answers to each method. `null` when it is not there. */
type Index = Partial<Record<'search.conversations' | 'search.commits', unknown[] | Failure | null>> & { 'related.rank'?: Ranked | Failure | null };
interface Scene {
  world?: World;
  index?: Index;
  /** Without it there is no model. */
  embeds?: 'answers' | 'fails' | 'nothing';
  caller?: string;
  /** The answer chat is being watched, and may search these projects. */
  watched?: { projects?: string[] };
}
type Args = Record<string, unknown>;

function toMaps(ranked: Ranked): RankedRelatedWork {
  const passages = new Map(Object.entries(ranked.related.passages).map(([id, passage]) => [Number(id), passage]));
  return {
    related: { ...ranked.related, passages }, sessionIdByDocKey: new Map(Object.entries(ranked.sessionIdByDocKey)),
    factsByTaskId: new Map(Object.entries(ranked.factsByTaskId)), summaryByTaskId: new Map(Object.entries(ranked.summaryByTaskId)),
  } as unknown as RankedRelatedWork;
}

async function search(scene: Scene, calls: Args[]): Promise<unknown> {
  const { resolver, log } = open(scene.world ?? {});
  Object.assign(retrievalClient, {
    call: async (method: keyof Index, params: { queryVectors?: { vectors: [string, Float32Array][] } | null }) => {
      const vectors = params.queryVectors && { ...params.queryVectors, vectors: params.queryVectors.vectors.map(([text, vector]) => [text, [...vector]]) };
      log.push({ ask: method, params: plain({ ...params, ...(params.queryVectors ? { queryVectors: vectors } : {}) }) });
      const answer = scene.index?.[method];
      if (answer === null) throw new RetrievalUnavailableError('The retrieval worker is unavailable');
      if (answer && 'fails' in answer) throw Object.assign(new Error(answer.fails.message), answer.fails);
      if (method === 'related.rank') return toMaps(answer as Ranked ?? ranking([]));
      return answer ?? [];
    },
  });
  resolver.getMemoryEmbedder = () => {
    log.push({ read: 'embedder' });
    if (!scene.embeds) return null;
    return {
      dimensions: 2, modelTag: 'small@q8', noiseFloor: 0.25,
      embed: async (texts, options) => {
        log.push({ embed: texts, wait: options?.timeoutMs, isQuery: options?.isQuery });
        if (scene.embeds === 'fails') throw new Error('no model');
        return scene.embeds === 'nothing' ? null : texts.map((text) => Float32Array.of(text.length + 0.5, 0.25));
      },
    };
  };
  const stop = scene.watched && watchAnswerSearches(scene.caller!, (event) => { log.push({ heard: { ...event, taskIds: event.taskIds ?? [] } }); }, scene.watched.projects);
  const tools = collect((server) => registerSearchTools(server, resolver, scene.caller));
  const results: unknown[] = [];
  for (const args of calls) results.push(await callTool(tools, 'kangentic_search', args));
  stop?.();
  return { results, log };
}

// The rows, and what the index finds.

const at = (day: number): number => Date.UTC(2026, 7, day, 12);
const task = (id: string, number: number, title: string, about = '', archived = false): string =>
  `INSERT INTO tasks (id, display_id, title, description, archived_at, swimlane_id, position, created_at, updated_at) VALUES ('${id}', ${number}, '${title}', '${about}', ${archived ? "'2026-02-01'" : 'NULL'}, 'lane', 0, '', '')`;
const item = (id: string, title: string, about = ''): string =>
  `INSERT INTO backlog_tasks (id, title, description, priority, labels, position, created_at, updated_at) VALUES ('${id}', '${title}', '${about}', 0, '[]', 0, '', '')`;
const FREE = 'PRAGMA foreign_keys = OFF';
const ROWS: World = {
  sql: {
    [OWN]: [FREE, task('t-relay', 4, 'Fix the relay', 'It drops after a sleep'), task('t-old', 40, 'Relay URL parser', '', true), task('t-long', 7, 'Long story', 'x'.repeat(1_500)), task('t-other', 9, 'Something else', 'mentions the relay in passing'), item('b-1', 'Relay metrics', 'count them'), item('b-2', 'Docs', 'write of the relay')],
    [OTHER]: [FREE, task('w-1', 4, 'Relay page', 'on the site')],
  },
};
const conversation = (over: object = {}): object => ({
  chunkId: 11, projectId: OWN, projectName: 'Kangentic', sessionId: 's-1', taskId: 't-relay', taskTitle: 'Fix the relay', agentName: 'Claude Code', role: 'assistant',
  turnUuid: 'u-1', turnTs: at(1), snippet: 'the relay broke', matchStart: 4, matchEnd: 9, score: 0.51249, matchKind: 'hybrid', matchCount: 2, ...over,
});
const commit = (over: Partial<Commit> = {}): Commit => ({
  sha: 'a'.repeat(40), subject: 'fix(relay): reconnect after a sleep', committedMs: at(2), taskId: 't-relay', displayId: 4, taskTitle: 'Fix the relay', projectName: 'Kangentic', ...over,
});
const facts = (over: Partial<BoardTaskFacts> = {}): BoardTaskFacts => ({
  taskId: 'task-0', displayId: 100, title: 'Task 0', outcome: 'done', sessions: 4, costUsd: 4.12, durationMs: 7_800_000, tokens: 3_100_000, lastActivityMs: at(2),
  agent: 'claude', model: null, filesChanged: 12, linesAdded: 340, linesRemoved: 80, prNumber: 417, prState: 'merged', ...over,
} as BoardTaskFacts);
const related = (index: number, over: Partial<RelatedWorkTask> = {}): RelatedWorkTask => ({
  key: `task::task-${index}`, taskId: `task-${index}`, displayId: 100 + index, title: `Task ${index}`, score: 1 - index / 100, relevance: 0.5, strength: 1 - index / 100, matches: 2,
  firstMs: at(1), lastMs: at(2), docKeys: [`conversation::${index}`, `conversation::${index}b`], bestChunkId: index, sessionId: `session-${index}`, turnUuid: `turn-${index}`, ...over,
});
const many = (count: number): RelatedWorkTask[] => Array.from({ length: count }, (_, index) => related(index));
function ranking(handed: RelatedWorkTask[], over: Partial<Ranked['related']> = {}, more: Partial<Ranked> = {}): Ranked {
  const passages = Object.fromEntries(handed.flatMap((entry) => (entry.bestChunkId === null ? [] : [[entry.bestChunkId, `passage ${entry.bestChunkId}`]])));
  return {
    related: { ranked: handed, handed, passages, code: [], semantic: true, elapsedMs: 3, ...over },
    sessionIdByDocKey: { 'conversation::0': 'session-0', 'conversation::0b': 'session-0b', 'conversation::1': 'session-0', 'conversation::1b': '', 'conversation::12': 'session-12' }, factsByTaskId: {}, summaryByTaskId: {}, ...more,
  };
}
const ORPHAN = related(1, { taskId: null, displayId: null, title: 'Untitled', bestChunkId: null, sessionId: null, turnUuid: null, firstMs: null, lastMs: null, matches: 1, strength: 0.565 });
const KNOWN: Partial<Ranked> = {
  factsByTaskId: { 'task-0': facts(), 'task-12': facts({ sessions: 1, costUsd: 2, durationMs: 300_000, tokens: 12_000, outcome: 'active', filesChanged: null, linesAdded: null, linesRemoved: null, prNumber: null, prState: null }) },
  summaryByTaskId: { 'task-0': 'Made the relay reconnect.', 'task-1': '', 'task-12': 'A summary the short row leaves out.' },
};

const OFF: World = { ...ROWS, config: { knowledgeGraph: { indexingEnabled: false } } };
const FOUND: Index = { 'search.conversations': [conversation(), conversation({ sessionId: 's-2', turnUuid: null, score: 1 / 3 })], 'search.commits': [commit(), commit({ sha: 'b'.repeat(40), taskId: null, displayId: null, taskTitle: null })] };
const DOWN: Index = { 'search.conversations': null, 'search.commits': null, 'related.rank': null };
const BROKEN: Failure = { fails: { message: 'database is locked', name: 'SqliteError', code: 'SQLITE_BUSY' } };
const ANSWER: Scene = { caller: 'answer-1', watched: {} };
const twice = (projects?: string[]): Scene => ({ world: ROWS, caller: 'answer-1', watched: { projects } });
const relay = { query: 'relay' };
const CALLS: [Scene, Args[]][] = [
  // By kind.
  [{ world: ROWS }, [relay, { query: 'RELAY', scope: 'all' }, { query: 'nothing at all' }, { query: ' #4 ' }, { query: '#4', scope: 'all' }, { query: '4' }, { query: '#4 relay' }]],
  [{ world: ROWS, index: FOUND, embeds: 'answers' }, [relay, { ...relay, scope: 'all' }, { ...relay, mode: 'keyword' }, { ...relay, mode: 'hybrid', taskId: 't-relay' }, { ...relay, taskId: '' }, { query: 'zebra' }, { query: '#4' }, { query: ' relay ' }]],
  [{ world: ROWS, embeds: 'fails' }, [relay]], [{ world: ROWS, embeds: 'nothing' }, [relay]],
  [{ world: ROWS, index: DOWN, embeds: 'answers' }, [relay, { query: 'zebra' }]], [{ world: ROWS, index: { 'search.commits': null } }, [relay]], [{ world: ROWS, index: { 'search.conversations': null } }, [relay]],
  [{ world: ROWS, index: { 'search.conversations': BROKEN, 'search.commits': BROKEN }, embeds: 'answers' }, [relay]],
  [{ world: OFF, index: FOUND, embeds: 'answers' }, [relay, { query: 'zebra' }]], [{ world: { ...ROWS, config: null } }, [relay]],
  // Where it looks.
  [{ world: ROWS }, [{ ...relay, project: 'website' }, { ...relay, project: 'website', scope: 'all' }, { ...relay, project: 'Kangentic', scope: 'all' }, { ...relay, project: 'nope' }, { ...relay, project: '' }, { query: 'kang', scope: 'all' }]],
  [{ world: { projects: [] } }, [relay]], [{ world: { projects: [], projectsFail: 'boom' } }, [relay]], [{ world: { projectsFail: 'boom' } }, [relay]],
  // A project that is named has to be looked up, which fails with the list.
  [{ world: { projectsFail: 'boom' } }, [{ ...relay, project: 'website' }]],
  [{ world: { projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: '/srv/r' } }] } }, [{ query: 'remote', scope: 'all' }]],
  // What cannot go together.
  [{ world: ROWS, ...ANSWER }, [{}, { groupBy: 'task' }, { relatedToTask: '4', taskId: 'x' }, { ...relay, groupBy: 'task', scope: 'all' }, { ...relay, groupBy: 'task', project: 'nope' }]],
  // Tasks a question is about.
  [{ world: ROWS, index: { 'related.rank': ranking(many(14), {}, KNOWN) }, embeds: 'answers' }, [{ ...relay, groupBy: 'task' }, { ...relay, groupBy: 'task', project: 'website' }, { ...relay, groupBy: 'task', mode: 'keyword' }, { ...relay, groupBy: 'task', project: 'kangentic', scope: 'all' }]],
  [{ world: ROWS, index: { 'related.rank': ranking([ORPHAN], { semantic: false, ranked: many(3) }) } }, [{ query: 'How does the relay reconnect? It drops.', groupBy: 'task' }]],
  [{ world: ROWS }, [{ ...relay, groupBy: 'task' }]], [{ world: OFF }, [{ ...relay, groupBy: 'task' }]], [{ world: ROWS, index: DOWN }, [{ ...relay, groupBy: 'task' }]], [{ world: ROWS, index: { 'related.rank': BROKEN } }, [{ ...relay, groupBy: 'task' }]],
  [{ world: ROWS, index: { 'related.rank': { fails: { message: 'odd' } } } }, [{ ...relay, groupBy: 'task' }]],
  // `scope: "all"` with the caller's own project named, which is not the first one.
  [{ world: { ...ROWS, projects: [{ id: OTHER, name: 'Website', path: '/repos/website' }, { id: OWN, name: 'Kangentic', path: '/repos/kangentic' }] } }, [{ ...relay, groupBy: 'task', project: 'kangentic', scope: 'all' }, { relatedToTask: '4', project: 'kangentic', scope: 'all' }]],
  // Work like one task.
  [{ world: ROWS, index: { 'related.rank': ranking(many(14), {}, KNOWN) }, embeds: 'answers' }, [{ relatedToTask: '#4' }, { relatedToTask: ' 4 ' }, { relatedToTask: 't-relay', query: ' sleep ' }, { relatedToTask: '#7', groupBy: 'task' }, { relatedToTask: '4', project: 'website' }, { relatedToTask: '4', mode: 'keyword', query: '' + 'relay' }, { relatedToTask: '#99' }, { relatedToTask: '##4' }]],
  [{ world: ROWS }, [{ relatedToTask: '4' }]], [{ world: OFF }, [{ relatedToTask: '4' }, { relatedToTask: '99' }]], [{ world: ROWS, index: DOWN, embeds: 'fails' }, [{ relatedToTask: '4' }]], [{ world: ROWS, index: { 'related.rank': BROKEN } }, [{ relatedToTask: '4' }]],
  [{ world: { ...ROWS, gone: [OTHER] } }, [{ relatedToTask: '4', project: 'website' }]],
  // An answer chat.
  [{ world: ROWS, index: { ...FOUND, 'related.rank': ranking(many(14), {}, KNOWN) }, embeds: 'answers', ...ANSWER }, [relay, { ...relay, groupBy: 'task' }, { relatedToTask: '99' }, { relatedToTask: '4' }, { query: 'zebra' }, relay, { relatedToTask: '4' }, { ...relay, groupBy: 'task' }]],
  [{ world: ROWS, index: { 'search.commits': [commit({ taskId: '' }), commit(), commit()] }, ...ANSWER }, [{ query: 'zebra' }, { relatedToTask: '4' }, { ...relay, groupBy: 'task' }]],
  [{ world: ROWS, index: { 'related.rank': ranking([ORPHAN], { semantic: false }) }, ...ANSWER }, [{ ...relay, groupBy: 'task' }]],
  [{ world: OFF, ...ANSWER }, [...Array.from({ length: 5 }, () => ({ relatedToTask: '4' })), relay]],
  [{ world: ROWS, index: { 'search.conversations': [conversation(), conversation({ turnUuid: 'u-2' })] }, embeds: 'answers', ...ANSWER }, [relay]],
  [twice([OTHER]), [relay, { ...relay, project: 'website' }, { ...relay, scope: 'all' }]], [twice([OWN, OTHER]), [{ ...relay, scope: 'all' }, { ...relay, project: 'website' }]], [twice([]), [relay]], [twice(), [{ ...relay, scope: 'all' }]],
  [{ world: ROWS, caller: 'answer-2' }, [relay, { ...relay, scope: 'all' }, { ...relay, project: 'website' }, relay, relay, relay]],
  [{ world: ROWS, caller: 'session-1' }, [relay, relay, relay, relay, relay]],
];

type Refusal = Parameters<typeof searchArgumentRefusal>[0];
const REFUSALS = [undefined, '', 'q'].flatMap((query) => [undefined, 'current', 'all'].flatMap((scope) => [undefined, '', 'website'].flatMap((project) => [undefined, '', 't1'].flatMap((taskId) => [undefined, 'kind', 'task'].flatMap((groupBy) => [undefined, '', '4'].map((relatedToTask) => [plain({ query, scope, project, taskId, groupBy, relatedToTask })]))))));

const HITS: SearchHit[] = [
  ...[{ score: 0.0005 }, { turnUuid: null, score: 12 }].map((over) => ({ kind: 'conversation', ...conversation({ turnKind: 'assistant', sessionActive: false, ...over }) })),
  { kind: 'session_event', projectId: OWN, projectName: 'Kangentic', taskId: 't-relay', taskTitle: 'Fix the relay', sessionId: 's-1', agentName: 'Codex', eventType: 'tool_start', eventTs: 1, eventKey: 'k-1', snippet: 'npm test', matchStart: 0, matchEnd: 3 },
  { kind: 'project', projectId: OTHER, projectName: 'Website', projectPath: '/repos/website', location: 'local', snippet: 'Website', matchStart: 0, matchEnd: 3 }, { kind: 'project', projectId: OWN, projectName: 'Far', projectPath: '/srv/r', location: 'host', snippet: 'Far', matchStart: 0, matchEnd: 3 },
  { kind: 'backlog', projectId: OWN, projectName: 'Kangentic', backlogId: 'b-1', backlogTitle: 'Metrics', snippetField: 'description', snippet: 'count', matchStart: 0, matchEnd: 3 },
  { kind: 'task', projectId: OWN, projectName: 'Kangentic', taskId: 't-1', displayId: 4, taskTitle: 'Fix', archived: true, snippetField: 'title', snippet: 'Fix', matchStart: 0, matchEnd: 3 },
] as unknown as SearchHit[];
const COMMITS = [commit(), commit({ taskTitle: '' }), commit({ taskId: null }), commit({ displayId: null }), commit({ displayId: 0 })];

export default {
  'search-calls': { call: search, inputs: CALLS },
  'search-refusals': { call: (input: Refusal) => searchArgumentRefusal(input), inputs: REFUSALS as [Refusal][] },
  'search-hits': {
    call: formatHits,
    inputs: [['fix', HITS, COMMITS, ['One note.'], 'all'], ['fix', HITS.slice(2, 3), [], [], 'current'], ['fix', [], [], ['A note.'], 'current'], ['fix', [], COMMITS, [], 'current']] as Parameters<typeof formatHits>[],
  },
  'ranked-tasks': {
    call: (header: string, ranked: Ranked) => { const maps = toMaps(ranked); return formatRankedTasksForAgents(header, maps.related.handed, maps.related, maps); },
    inputs: [
      ranking([]), ranking([related(0)], {}, KNOWN), ranking([ORPHAN]), ranking([related(0), related(1)], { semantic: false, passages: { 1: '' } }), ranking(many(15), {}, KNOWN),
      ranking(many(15), { passages: Object.fromEntries(many(12).map((_, index) => [index, 'é😀'.repeat(1_333)])) }), ranking(many(400)),
    ].map((ranked) => ['3 tasks.', ranked]) as [string, Ranked][],
  },
  'related-tasks': {
    call: (query: string, ranked: Ranked) => formatRelatedTasks(query, toMaps(ranked).related),
    inputs: [ranking([]), ranking([related(0), ORPHAN]), ranking([related(3)], { semantic: false, passages: { 3: '' } })].map((ranked) => ['relay', ranked]) as [string, Ranked][],
  },
  'task-facts': {
    call: factsInline,
    inputs: [
      {}, { sessions: 1, filesChanged: 1 }, { sessions: 0, filesChanged: 0, linesAdded: 0, linesRemoved: 0, costUsd: 0, durationMs: 0, tokens: 0 }, { linesRemoved: null }, { linesAdded: null }, { prState: null }, { prNumber: null }, { sessions: 1_000, filesChanged: 12_345 },
      { sessions: 2, costUsd: null, durationMs: null, tokens: null, outcome: 'active', filesChanged: null, linesAdded: null, linesRemoved: null, prNumber: null, prState: null },
    ].map((over) => [facts(over as Partial<BoardTaskFacts>)]) as [BoardTaskFacts][],
  },
};
