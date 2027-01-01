// The search over everything, and what the Knowledge Graph asks for.
import { trackFeatureUsed } from '../../../../../../src/main/analytics/usage';
import { watchAnswerSearches, type AnswerSearchEvent } from '../../../../../../src/main/agent/mcp-http/answer-search-trace';
import { withAnswerRunDirectory } from '../../../../../../src/main/agent/shared/answer-run-directory';
import { AnswerSessionError, type AnswerSessionFailure } from '../../../../../../src/main/agent/shared/answer-session/stdin-json-session';
import type { AnswerStreamEvent } from '../../../../../../src/main/agent/shared/cli-answer';
import { stopCliRunsForChat } from '../../../../../../src/main/agent/shared/cli-print';
import { registerSearchHandlers } from '../../../../../../src/main/ipc/handlers/search';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { resolveAnswerRun } from '../../../../../../src/main/retrieval/answer-run';
import { answerSessionPool, createAnswerSessionPool } from '../../../../../../src/main/retrieval/answer-session-pool';
import { isLocalEmbeddingSupported } from '../../../../../../src/main/retrieval/embedder/embedding-runtime-support';
import { graphService } from '../../../../../../src/main/retrieval/graph-facade';
import { retrievalClient, RetrievalUnavailableError } from '../../../../../../src/main/retrieval/retrieval-client';
import { retrievalService } from '../../../../../../src/main/retrieval/retrieval-service';
import { runSearchEverything, type SearchEverythingInput } from '../../../../../../src/main/search/search-core';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { Messages } from './messages';

/** An answer's `$throws` as the error it stands for: `down: ...` from a worker that is not there, or `ENOENT: ...`. */
function failure(error: unknown): unknown {
  const text = (error as Error).message;
  if (text.startsWith('down: ')) return new RetrievalUnavailableError(text.slice(6));
  const code = /^([A-Z][A-Z0-9_]+): /.exec(text)?.[1];
  return code ? Object.assign(new Error(text), { code }) : error;
}
const failing = async (answer: Promise<unknown>) => answer.catch((error: unknown) => { throw failure(error); });

/** What the agent does with a question. */
interface Said { events?: AnswerStreamEvent[]; raw?: string; fails?: { message: string; failure: AnswerSessionFailure; beforeText: boolean } }
/** How a question is answered. Without `reason`, by an agent. */
interface Resolved { reason?: string; setup?: string; key?: string; sessions?: boolean; search?: boolean; account?: boolean }
type Listener = (event: AnswerSearchEvent) => void;
type OnEvent = (event: AnswerStreamEvent) => void;

const idsOf = (projects?: Array<{ id: string }>) => projects?.map(({ id }) => id);

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const said = async (asked: Promise<unknown>, onEvent: OnEvent) => {
    const { events, raw, fails } = await failing(asked) as Said;
    events?.forEach(onEvent);
    if (fails) throw new AnswerSessionError(fails.message, fails.failure, fails.beforeText);
    return raw ?? '';
  };
  let opened = 0;
  const openAnswerSession = (input: object) => {
    fake.ask('open', input);
    opened += 1;
    const number = String(opened);
    return {
      get alive() { return fake.quiet('alive', number) ?? true; },
      get busy() { return fake.quiet('busy', number) ?? false; },
      ready: Promise.resolve(),
      exited: new Promise(() => {}),
      ask: (prompt: string, onEvent: OnEvent) => said(fake.later('ask', number, prompt), onEvent),
      dispose: () => { log(['dispose', number]); },
    };
  };
  const answerFromContext = (prompt: string, cliPath: string, cwd: string, model: string, { onEvent, ...options }: { onEvent: OnEvent }) => said(fake.later('answer', prompt, { cliPath, cwd, model, ...options }), onEvent);
  const resolve = async (_context: unknown, homeProjectId: string, chatId: string) => {
    const { reason, setup, key, sessions, search, account } = await failing(fake.later('resolve', homeProjectId, chatId)) as Resolved;
    if (reason) return { ok: false, failure: { ok: false, reason, ...(setup ? { setup } : {}) } };
    return {
      ok: true,
      run: {
        adapter: { displayName: 'Claude Code', ...(sessions ? { openAnswerSession } : {}) },
        answerFromContext, cliPath: '/bin/claude', model: 'opus', effort: 'high', sessionKey: key ?? 'key', answerHome: '/answers',
        retrieval: search ? { url: 'http://127.0.0.1/mcp', token: 'token' } : undefined,
        account: account ? { id: 'a', env: { AGENT_HOME: '/accounts/a' } } : null,
      },
    };
  };
  const embedder = {
    modelTag: 'model', dimensions: 2, noiseFloor: 0.25,
    embed: async (texts: string[], options: object) => { await fake.later('embed', texts, options); return texts.map((_, index) => [0.5, index]); },
  };
  const context = contextOf(fake, {}, { configManager: { load: () => ({ knowledgeGraph: fake.quiet('knowledge-graph') ?? undefined }) } });
  Object.assign(context.projectRepo, {
    list: () => {
      if (fake.quiet('projects-broken')) throw failure(new Error('SQLITE_IOERR: disk I/O error'));
      return (world.projects ?? []).map((project) => ({ name: 'Project', ...project }));
    },
  });
  const service: Record<string, unknown> = {
    getStatus: () => fake.later('status'),
    prewarmEmbedWorker: () => { fake.ask('prewarm'); },
    rebuildPlan: () => failing(fake.later('rebuild-plan')),
    rebuildEverything: () => failing(fake.later('rebuild')),
    taskSummary: (_context: unknown, projectId: string, taskId: string) => fake.later('summary', projectId, taskId),
    getEmbedder: () => (fake.quiet('embedder') ? embedder : null),
    refreshRecords: (_context: unknown, projectId: string) => { fake.ask('refresh', projectId); },
  };
  Object.assign(retrievalService, service);
  Object.assign(retrievalClient, {
    call: async (method: string, params: unknown, options: { timeoutMs?: number } = {}) => {
      const answer = await failing(fake.later('index', method, params, options.timeoutMs ?? null));
      if (method !== 'answer.prepare') return answer;
      const { related, summaries, ...prepared } = answer as { related: { passages: object }; summaries: object };
      return { ...prepared, related: { ...related, passages: new Map(Object.entries(related.passages)) }, summaries: new Map(Object.entries(summaries)) };
    },
  });
  let watching: Listener | null = null;
  const restore = replace({
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
    resolveAnswerRun: resolve,
    withAnswerRunDirectory: (work: (directory: string) => Promise<string>) => work('/run'),
    stopCliRunsForChat: (chatId: string) => { fake.ask('stop-runs', chatId); },
    isLocalEmbeddingSupported: () => fake.quiet('supported') ?? true,
    trackFeatureUsed: (feature: string) => { fake.ask('used', feature); },
    watchAnswerSearches: (callerId: string, listener: Listener, projectIds: string[]) => {
      fake.ask('watch', callerId, projectIds);
      watching = listener;
      return () => { fake.ask('unwatch'); };
    },
    answerSessionPool: createAnswerSessionPool({ makeDirectory: () => '/run', removeDirectory: () => {}, sweepStaleDirectories: async () => {} }),
    runSearchEverything: async ({ query, projects, includeProjectHits, projectsForProjectHits, conversationSearch }: SearchEverythingInput) => {
      const { enabled, embedder: found, search, embedWaitMs, taskId } = conversationSearch!;
      fake.ask('everything', query, idsOf(projects), includeProjectHits, idsOf(projectsForProjectHits), enabled, embedWaitMs ?? null, taskId ?? null);
      if (enabled) log(['found', await search({ query, projects, k: 20, embedWaitMs: 400, embedder: found ?? null, taskId })]);
      return failing(fake.later('hits'));
    },
  }, () => ({ broadcast, resolveAnswerRun, withAnswerRunDirectory, stopCliRunsForChat, isLocalEmbeddingSupported, trackFeatureUsed, watchAnswerSearches, answerSessionPool, runSearchEverything }));
  const messages = new Messages(() => registerSearchHandlers(context));
  return {
    end: () => {
      restore();
      for (const name of Object.keys(service)) Reflect.deleteProperty(retrievalService, name);
      Reflect.deleteProperty(retrievalClient, 'call');
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    send: (channel: string, ...values: unknown[]) => messages.send({ id: 1 }, `knowledgeGraph:${channel}`, ...values),
    search: (request: object) => messages.send({ id: 1 }, 'search:everything', request),
    changed: (projectId: string) => { graphService.notifyChanged(projectId); },
    progress: (projectId: string, progress: object) => { retrievalClient.emit('event', 'graph-progress', projectId, progress as never); },
    searched: (event: AnswerSearchEvent) => { watching!(event); },
  };
}

const send = (channel: string, ...values: unknown[]): Call => ['send', channel, ...values];
const now = (name: string, answer: unknown): Call => ['now', name, answer];
const fails = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value: unknown) => ({ $after: milliseconds, $value: value });
const PROJECTS = [{ id: 'p', name: 'Web app', path: '/p' }, { id: 'q', name: 'Web app', path: '/q' }, { id: 'r', name: '', path: '/r' }];
const at = (answers: Record<string, unknown> = {}, open: string | null = 'p'): World => ({ projects: PROJECTS, open: { id: open, path: open && `/${open}` }, answers });

const hit = (sessionId: string, changes: object = {}) => ({
  chunkId: 4, projectId: 'p', projectName: 'Web app', sessionId, taskId: 't1', taskTitle: 'One', agentName: 'Claude Code', role: 'user', turnUuid: 'u', turnTs: 5, snippet: 'the parser', matchStart: 4, matchEnd: 10, score: 0.5,
  matchKind: 'lexical', matchCount: 2, ...changes,
});
const HITS = [hit('s1'), hit('s2', { taskId: null, turnUuid: null, turnTs: null, matchKind: 'semantic' }), hit('s3', { matchKind: 'hybrid' })];
const FOUND_PROJECT = { kind: 'project', projectId: 'p', projectName: 'Web app', snippet: 'Web app', matchStart: 0, matchEnd: 3, projectPath: '/p', location: 'local' };
const search = (changes: object = {}): Call => ['search', { query: 'parser', scope: 'all', currentProjectId: 'p', ...changes }];
const NOTHING = { documents: 0, chunks: 0, tone: 'neutral' };
const MAP = {
  projectId: 'p', building: false, buildProgress: null, stale: false, semanticAvailable: false,
  coverage: { indexed: NOTHING, sourceMissingButSearchable: NOTHING, empty: NOTHING, failed: NOTHING, notYetIndexed: NOTHING, totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0 },
  index: { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 0 },
};
const PROGRESS = { pass: 1, stage: 'placing', percent: 40 };
const summary = (projectId: string, lastIndexedAt: string | null) => ({ projectId, conversations: 3, taskRecords: 2, lastIndexedAt });

const MESSAGES: Array<[World, Call[]]> = [
  [at({ index: HITS, hits: { $each: [[FOUND_PROJECT], []] }, embedder: true }), [
    search(), search({ mode: 'smart' }), search({ mode: 'keyword', scope: 'current', query: ' parser ' }), search({ scope: 'current', currentProjectId: 'gone' }), search({ query: '  ' }), search({ query: '' }),
    now('embedder', false), search({ mode: 'smart' }), now('knowledge-graph', { indexingEnabled: true }), search(), now('knowledge-graph', { indexingEnabled: false }), search(),
    now('knowledge-graph', {}), now('index', fails('down: The worker exited')), search(), now('hits', fails('SQLITE_IOERR: disk I/O error')), search(), now('projects-broken', true), search(),
  ]],
  [{ answers: { index: [] } }, [search(), send('graphProjects')]],
  [at({ status: { indexingEnabled: true, semantic: 'hybrid' }, 'rebuild-plan': { summariesToRewrite: 4 }, rebuild: { $each: [{ summariesToRewrite: 4 }, fails('down: The worker exited')] }, summary: { $each: ['It fixed the parser.', null] } }), [
    send('status'), send('rebuildPlan'), send('rebuildIndex'), send('rebuildIndex'), send('taskSummary', 'p', 't1'), send('taskSummary', 'q', 't1'), send('taskSummary', 'gone', 't1'),
    ['changed', 'p'], ['progress', 'p', PROGRESS], now('projects-broken', true), send('taskSummary', 'p', 't1'), send('graphSnapshot'), send('graphRefresh'), send('graphProjects'),
  ]],
  [{ ...at(), windowGone: true }, [['changed', 'p'], ['progress', 'p', PROGRESS]]],
  [at({ index: MAP }), [
    send('graphSnapshot'), send('graphSnapshot', 'q', 'key'), send('graphSnapshot', 'gone'), send('graphSnapshot', ''), send('graphSnapshot', null, null), now('knowledge-graph', { localModel: 'bge-small' }), send('graphSnapshot'),
    now('index', fails('down: The worker exited')), send('graphSnapshot'), send('graphRefresh'), now('index', PROGRESS), send('graphRefresh', 'q'), send('graphRefresh', 'gone'), now('index', null), send('graphRefresh'),
  ]],
  [at({}, null), [send('graphSnapshot'), send('graphRefresh'), send('graphRefresh', '')]],
  [at({ index: { $each: [
    [summary('p', '2026-12-01T10:00:00.000Z'), null, summary('r', null)], [summary('p', 'soon'), summary('q', '')], fails('down: The worker exited'), fails('SQLITE_CORRUPT: database disk image is malformed'),
  ] } }), [send('graphProjects'), send('graphProjects'), send('graphProjects'), send('graphProjects')]],
];

const row = (number: number, changes: object = {}) => ({
  displayId: number, sessions: 1, costUsd: number, durationMs: 60_000, tokens: 1000, outcome: 'done', lastActivityMs: 1_796_000_000_000, region: 'parser', agent: 'claude', model: 'opus', filesChanged: 2, linesAdded: 10, linesRemoved: 3,
  prNumber: null, prState: null, taskId: `t${number}`, title: `Task ${number}`, key: `t${number}`, docKeys: [`conversation::d${number}`], ...changes,
});
const LOOSE = { displayId: null, taskId: null, title: 'Untitled', key: 'conversation:conversation::c', docKeys: ['conversation::c'] };
const related = (number: number, strength: number, changes: object = {}) => ({
  key: `t${number}`, taskId: `t${number}`, displayId: number, title: `Task ${number}`, score: strength, relevance: strength, strength, matches: 2, firstMs: 1_795_000_000_000, lastMs: null, docKeys: [`conversation::d${number}`],
  bestChunkId: number, sessionId: `s${number}`, turnUuid: 'u', projectId: 'p', ...changes,
});
interface Parts { passages?: Record<string, string>; code?: object[]; summaries?: Record<string, string>; nodes?: object[]; status?: string }
const prepared = (rows: object[], handed: object[], { passages = {}, code = [], summaries = {}, nodes = [], status = 'ready' }: Parts = {}) => ({
  status, nodesInScope: nodes, summaries, related: { ranked: [], handed, passages, code, semantic: true, elapsedMs: 0.5 },
  table: { rows, droppedTasks: 0, conversationCount: rows.length, scoped: false, earliestMs: 1_795_000_000_000, latestMs: 1_796_000_000_000 },
});
const ask = (question: string, context?: object, { project, granularity, request = 'req-1' }: { project?: string; granularity?: string; request?: string } = {}): Call => send('graphAnswer', question, project ?? null, granularity, request, context);
const text = (words: string): AnswerStreamEvent => ({ kind: 'text', text: words });
const TWO = prepared([row(1), row(2), row(3, LOOSE)], [related(1, 1), related(2, 0.5, { bestChunkId: null, sessionId: null, turnUuid: null })], { passages: { 'p:1': 'The parser broke.' }, summaries: { 'p:t2': 'It fixed the parser.' } });
const PLAIN = { sessions: false };

const ANSWERS: Array<[World, Call[]]> = [
  // What the agent names comes first, then what else it selected, and a ticket nobody knows is left out.
  [at({ resolve: PLAIN, index: TWO, answer: { $each: [
    { events: [text('It was '), { kind: 'tool', name: 'search' }, text('#2.')], raw: 'It was #2 and #99.\nSELECTED: #1, C3, #2' }, { raw: 'Nothing fits.\nSELECTED: C3, #1' }, { raw: 'It was #1.' }, { raw: '' }, {},
  ] } }), [ask(' Which task broke the parser? '), ask('Which?', {}, { request: '' }), ask('Which?', {}, { granularity: 'fine', request: 'not a segment' }), ask('Which?'), ask('Which?', { chatId: 'no/segment' })]],
  // A task without a ticket is shown, and not in the prompt. One without a row has no facts.
  [at({ resolve: { ...PLAIN, account: true }, index: prepared([row(1), row(4)], [related(9, 1), related(8, 0.75, { ...LOOSE, taskId: '', sessionId: '' }), related(1, 0.5)]), answer: { raw: 'See #4 and #1.\nSELECTED: #4' } }), [ask('What about it?')]],
  // Only so many come with their passage.
  [at({ resolve: PLAIN, index: prepared(Array.from({ length: 13 }, (_, index) => row(index + 1)), Array.from({ length: 13 }, (_, index) => related(index + 1, 1)), { passages: Object.fromEntries(Array.from({ length: 13 }, (_, index) => [`p:${index + 1}`, `Passage ${index + 1}`])) }), answer: { raw: '#13' } }), [ask('Which?')]],
  // No answer.
  [at({ resolve: { $each: [{ reason: 'choose an agent in Settings > Knowledge Graph', setup: 'agent' }, { reason: 'choose a model in Settings > Knowledge Graph', setup: 'model' }, { reason: 'Claude Code CLI not found' }, fails('It broke'), fails('SQLITE_IOERR: disk I/O error')] } }), [
    ask(''), ask('  '), ask('Which?', {}, { project: 'gone' }), ask('Which?', {}, { project: '' }), ask('Which?', { projectIds: ['gone'] }), ask('Which?'), ask('Which?'), ask('Which?'), ask('Which?'), ask('Which?'), now('projects-broken', true), ask('Which?'),
  ]],
  [at({}, null), [ask('Which?')]],
  [at({ resolve: PLAIN, index: { $each: [
    fails('down: The worker exited'), fails('It broke'), fails('SQLITE_CORRUPT: database disk image is malformed'), prepared([], [], { status: 'map-building' }), prepared([], [], { status: 'no-rows' }), TWO,
  ] }, answer: { $each: [fails('Not signed in'), fails('ENOENT: no such file or directory')] } }), Array.from({ length: 7 }, () => ask('Which?'))],
  [{ ...at({ resolve: PLAIN, index: TWO, answer: { events: [text('It')], raw: '#1' } }), windowGone: true }, [ask('Which?')]],
];

const turn = (question: string, answer: string, ...taskKeys: string[]) => ({ question, answer, taskKeys });
const [WARM, CHAT] = [{ sessions: true }, { chatId: 'chat-1' }];
const prewarm = (chatId: string, projectId: string | null = null): Call => send('prewarm', { chatId, projectId });
const later = (...turns: object[]) => ({ ...CHAT, history: turns });
const FIRST = turn('Which task broke the parser?', 'It was #2.', 't2', 'gone');
const NEW = prepared([row(5), row(1)], [related(5, 1), related(1, 0.5)]);
const lost = (failure: AnswerSessionFailure, beforeText: boolean) => ({ fails: { message: `The agent ${failure}`, failure, beforeText } });
const CHATS: Array<[World, Call[]]> = [
  // The session keeps its table, until the filters or the project change, or a task is new to it.
  [at({ resolve: WARM, index: { $each: [TWO, TWO, TWO, TWO, NEW, NEW] }, ask: { events: [text('It')], raw: 'It was #1.' } }), [
    ask('Which task broke the parser?', CHAT), ask('And who fixed it?', later(FIRST)), ask('And here?', { ...later(FIRST), scopeDocKeys: ['conversation::d2', 'conversation::d1'] }),
    ask('And here?', { ...later(FIRST), scopeDocKeys: ['conversation::d1', 'conversation::d2'] }), ask('And now?', { ...later(FIRST), scopeDocKeys: ['conversation::d1', 'conversation::d2'] }),
    ask('And now?', { ...later(FIRST), scopeDocKeys: ['conversation::d1', 'conversation::d2'] }), ask('And finely?', later(FIRST), { granularity: 'fine' }), ask('And there?', later(FIRST), { project: 'q' }),
  ]],
  // Its rows count while the index has none.
  [at({ resolve: WARM, index: { $each: [TWO, prepared([], [], { status: 'no-rows' })] }, ask: { raw: 'It was #1.\nSELECTED: #1' } }), [ask('Which?', CHAT), ask('Which?', CHAT)]],
  // A session that ended before it wrote a word is replaced by a run, and any other failure is one.
  [at({ resolve: WARM, index: TWO, ask: { $each: [lost('exited', true), { raw: '#1' }, lost('exited', true), lost('exited', false), lost('agent', true), lost('timeout', false)] }, answer: { raw: 'It was #2.' } }), [
    ask('Which?', CHAT), ask('Which?', CHAT), ask('And who?', later(FIRST)), ask('Which?', CHAT), ask('Which?', CHAT), ask('Which?', CHAT),
  ]],
  [at({ resolve: WARM, index: TWO, ask: lost('exited', true), answer: fails('Not signed in') }), [ask('Which?', CHAT)]],
  // One that is busy, dead or for other settings is replaced.
  [at({ resolve: { $each: [WARM, WARM, WARM, { ...WARM, key: 'other', search: true, account: true }] }, index: TWO, ask: { raw: '#1' }, alive: { $by: { 1: false } }, busy: { $by: { 2: true } } }), [ask('Which?', CHAT), ask('Which?', CHAT), ask('Which?', CHAT), ask('Which?', CHAT), ask('Which?', { chatId: 'chat-2' })]],
  [at({ resolve: WARM, index: TWO, open: fails('spawn failed'), answer: { raw: '#1' } }), [ask('Which?', CHAT)]],
  [at({ resolve: PLAIN, index: TWO, answer: { raw: '#1' } }), [ask('Which?', CHAT), ask('Which?', CHAT)]],
  // The chat ends while its agent is looked for, while the index is read, and while the agent answers.
  [at({ resolve: { $each: [after(10, WARM), WARM] }, index: { $each: [TWO, after(10, TWO), TWO] }, ask: after(10, lost('exited', true)) }), [
    ask('Which?', CHAT), send('graphEndChat', 'chat-1'), ['tick', 10], ask('Which?', CHAT), send('graphEndChat', 'chat-1'), ['tick', 10], ask('Which?', CHAT), send('graphEndChat', 'chat-1'), ['tick', 10], send('graphEndChat', 'no/segment'), send('graphEndChat', ''),
  ]],
  // An agent without sessions leaves the older session of the chat alone.
  [at({ resolve: { $each: [WARM, PLAIN, WARM] }, index: TWO, ask: { raw: '#1' }, answer: { raw: '#2' } }), [ask('Which?', CHAT), ask('Which?', CHAT), ask('Which?', CHAT), send('graphEndChat', 'chat-1')]],
  // Its run ends with the chat.
  [at({ resolve: PLAIN, index: TWO, answer: after(10, { raw: '#1' }) }), [ask('Which?', CHAT), send('graphEndChat', 'chat-1'), ['tick', 10]]],
  // A second question comes before the first is answered.
  [at({ resolve: WARM, index: TWO, ask: after(10, { raw: '#1' }) }), [ask('Which?', CHAT), now('busy', true), ask('And who?', later(FIRST)), ['tick', 10], now('busy', false), ask('Which?', CHAT), ['tick', 10]]],
  // The session of the new project does not open, and the next question tries again.
  [at({ resolve: WARM, index: TWO, open: { $each: [null, fails('spawn failed'), null] }, ask: { raw: '#1' }, answer: { raw: '#2' } }), [ask('Which?', CHAT), ask('Which?', CHAT, { project: 'q' }), ask('Which?', CHAT, { project: 'q' })]],
  // The Knowledge Graph opens before a question.
  [at({ resolve: { $each: [WARM, WARM, { reason: 'Claude Code CLI not found' }, fails('It broke'), after(10, WARM), PLAIN] }, index: TWO, ask: { raw: '#1' } }), [
    send('prewarm'), prewarm('no/segment'), prewarm('chat-1', 'gone'), prewarm('chat-1', ''), prewarm('chat-1'), ask('Which?', CHAT),
    prewarm('chat-2', 'q'), prewarm('chat-2'), prewarm('chat-3'), send('graphEndChat', 'chat-3'), ['tick', 10], send('graphEndChat', 'chat-1'), prewarm('x'.repeat(64)), prewarm('x'.repeat(65)),
    now('projects-broken', true), prewarm('chat-1'),
  ]],
  [at({}, null), [prewarm('chat-1')]],
];

const SEARCHES = { ...PLAIN, search: true };
const CODE = { enabled: true, agent: 'claude' };
const node = (docKey: string, sessionId: string | null, taskId: string | null) => ({ docKey, sessionId, taskId });
const passage = (projectId: string, path: string) => ({ path, text: 'fn parse() {}', relevance: 0.5, projectId });
const ACROSS = prepared(
  [row(1, { projectId: 'p', refPrefix: 'web-app' }), row(1, { projectId: 'q', refPrefix: 'web-app-2', key: 'q1', taskId: 'q1', title: 'Other' }), row(7, { projectId: 'r', key: 'r7' }), row(3, { ...LOOSE, projectId: 'p' })],
  [related(1, 0.5), related(1, 1, { projectId: 'q', key: 'q1', taskId: 'q1', title: 'Other' })],
  {
    passages: { 'p:1': 'The parser broke.', 'q:1': 'Another parser.' }, code: [passage('q', 'src/parse.rs'), passage('r', 'main.rs')], summaries: { 'q:q1': 'It wrote a parser.' },
    nodes: [node('conversation::d1', 's1', 't1'), node('conversation::d2', 's1', null), node('conversation::d3', 's3', 't1'), node('record::x', null, ''), node('conversation::d4', '', 't4')],
  },
);
const EVERYWHERE = { projectIds: ['q', 'gone', 'p', 'r'] };
const SCOPES: Array<[World, Call[]]> = [
  // Across projects each ticket names its own, and a bare one is of the open project.
  [at({ resolve: SEARCHES, 'knowledge-graph': CODE, embedder: true, index: ACROSS, answer: after(10, { raw: 'It was #1 and web-app-2#1, or #7.\nSELECTED: #7, C4, web-app#1' }) }), [
    ask('Which task broke the parser?', EVERYWHERE), ['searched', { query: 'parser', sessionIds: ['s1', 's9'], taskIds: ['t1', 't4'] }], ['searched', { query: 'lexer', sessionIds: [], taskIds: [] }], ['tick', 10],
    ask('Which?', EVERYWHERE, { project: 'r' }), ['tick', 10], ask('Which?', EVERYWHERE, { project: 'gone' }), ['tick', 10],
  ]],
  [at({ resolve: { ...WARM, search: true }, 'knowledge-graph': CODE, index: ACROSS, ask: { raw: '#1' } }), [ask('Which?', { ...EVERYWHERE, ...CHAT }), ask('And who?', { ...EVERYWHERE, ...later(FIRST) }), ask('And there?', { projectIds: ['p'], ...later(FIRST) })]],
  // The last three questions go along.
  [at({ resolve: SEARCHES, embedder: true, index: TWO, answer: { raw: '#1' }, embed: { $each: [null, fails('The model is gone')] } }), [
    ask('And who?', { projectIds: [], history: [turn('One?', 'A', 't1'), turn('Two?', 'B', 't1'), turn('Three?', 'C', 'gone'), turn('Four?', 'D', 't2', 't1')] }), ask('Which?', { scopeDocKeys: null }),
  ]],
  // The code only where a model runs and it is on.
  [at({ resolve: PLAIN, supported: false, 'knowledge-graph': { ...CODE, taskSummaries: false }, index: ACROSS, answer: { raw: '#1' } }), [ask('Which?'), now('supported', true), ask('Which?'), now('knowledge-graph', { ...CODE, sourceCode: false }), ask('Which?')]],
];

export default {
  'search-messages': scenarios(app, MESSAGES),
  'graph-answers': scenarios(app, ANSWERS),
  'graph-chats': scenarios(app, CHATS),
  'graph-scopes': scenarios(app, SCOPES),
};
