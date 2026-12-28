/** Scenarios for the Knowledge Graph. */
import type { Data, Part, Scenario, Step } from './stage';
import { useKnowledgeGraphStore } from '../../../../../../src/renderer/stores/knowledge-graph-store';

export const graphStores: Record<string, Part> = { knowledgeGraph: { store: useKnowledgeGraphStore, ordered: ['scopeSnapshots'], rows: { thread: 'id' } } };

const bucket = { documents: 1, chunks: 2, tone: 'ok' };
const map = (signature: string): Data => ({
  nodes: [], clusterings: [{ granularity: 'coarse', regions: [{ id: 0, label: 'Tests', x: 0.5, y: 0.5, z: 0.5, size: 2 }] }], edges: [{ source: 0, target: 1, similarity: 0.5 }], nodeNeighbors: [[{ index: 1, similarity: 0.5 }]],
  signature, modelTag: 'small', dimensions: 384, storageBytes: 10, builtAt: '2026-01-01T00:00:00.000Z',
});
/** What a project shows, with no `projection` at all. */
const bare = (projectId: string, more: Data = {}): Data => ({
  projectId,
  coverage: {
    indexed: bucket, sourceMissingButSearchable: bucket, empty: bucket, failed: bucket, notYetIndexed: bucket, totalDocumentsWithChunks: 1, totalChunks: 2, totalEmbeddedChunks: 2, embeddedFraction: 1, knownDocumentIdsMatched: 1,
  },
  index: { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 10 },
  building: false, buildProgress: null, stale: false, semanticAvailable: true, ...more,
});
const drawn = (projectId: string, more: Data = {}): Data => bare(projectId, { projection: map(projectId), ...more });
/** A project whose first map is not there. */
const blank = (projectId: string, more: Data = {}): Data => bare(projectId, { projection: null, ...more });
const at = (percent: number, stage = 'reading', pass = 1): Data => ({ pass, stage, percent });
const building = (projectId: string, buildProgress: Data): Data => blank(projectId, { building: true, buildProgress });

const act = (action: string, ...given: unknown[]): Step => ({ do: `knowledgeGraph.${action}`, with: given });
const answer = (method: string, value?: unknown, nth?: number): Step => ({ answer: `knowledgeGraph.${method}`, value, nth });
const fail = (method: string, message?: string, nth?: number): Step => ({ fail: `knowledgeGraph.${method}`, message, nth });
const push = (name: string, ...event: unknown[]): Step => ({ push: name, with: event });
const read = (value: unknown, nth?: number): Step => answer('graphSnapshot', value, nth);
const notRead = (message?: string, nth?: number): Step => fail('graphSnapshot', message, nth);
const built = (projectId: string): Step => push('knowledgeGraph.onGraphChanged', projectId);
const reaches = (projectId: string, progress: Data): Step => push('knowledgeGraph.onGraphBuildProgress', projectId, progress);
const settingsChange = push('config.onChanged', {});
const close = act('close');

/** The module remembers a chat, so every scenario but the first starts one of its own. */
const fresh = [close, act('endChat')];
const replies = { 'knowledgeGraph.graphProjects': [] };
const opened = (projectId: string | null, snapshot: unknown): Step[] => [...fresh, act('open', projectId), read(snapshot)];

const task = (key: string): Data => ({ key, taskId: key, displayId: 1, title: `Task ${key}`, strength: 0.5, docKeys: [`conversation::${key}`], passage: { sessionId: 's1', turnUuid: null }, projectId: 'alpha', projectName: 'Alpha' });
const answered = (text: string): Data => ({ ok: true, answer: text, rows: [task('t1'), task('t2')], related: [task('t2')], handedCount: 14, promptTokens: 100, agentName: 'Claude Code' });
const streams = (requestId: string, kind: string, more: Data = {}): Step => push('knowledgeGraph.onAnswerStream', { kind, requestId, ...more });
const ask = (question: string, options?: Data): Step => act('askQuestion', ...(options ? [question, options] : [question]));

const graph: Scenario[] = [
  {
    about: 'the graph opens with no chat yet, and closes',
    steps: [
      push('knowledgeGraph.onGraphChanged', 'alpha'), settingsChange, reaches('alpha', at(1)), close, act('toggle', null), act('open', 'alpha'), answer('graphProjects', [{ id: 'alpha', name: 'Alpha', conversations: 1, taskRecords: 2, lastActivityMs: null }]), read(drawn('alpha')),
      act('loadProjects'), fail('graphProjects'), settingsChange, read(drawn('alpha')), act('toggle', null), settingsChange, act('attach'), settingsChange, act('detach'),
      act('open', 'alpha'), read(drawn('alpha')), settingsChange, read(drawn('alpha')), built('beta'), built('alpha'), read(drawn('alpha')),
    ],
  },
  {
    about: 'an unchanged map is not sent again',
    before: fresh,
    replies,
    steps: [
      act('open', 'alpha'), read(bare('alpha', { projectionJson: JSON.stringify(map('one')), projectionKey: 'k1' })), act('loadSnapshot'), read(bare('alpha', { projectionUnchanged: true, projectionKey: 'k1', building: true })),
      act('loadSnapshot'), read(bare('alpha', { projectionUnchanged: true, projectionKey: 'k2' })), read(bare('alpha', { projectionJson: JSON.stringify(map('two')), projectionKey: 'k2' })),
      act('loadSnapshot'), read(bare('alpha', { projectionUnchanged: true })), read(bare('alpha', { projectionUnchanged: true, projectionKey: 'k9' })),
      act('loadSnapshot'), read(bare('alpha', { projection: map('three'), projectionJson: JSON.stringify(map('four')), projectionKey: 'k4' })), act('loadSnapshot'), read(bare('alpha', { projectionJson: '{"nodes":', projectionKey: 'k5' })),
      act('loadSnapshot'), read(bare('alpha', { semanticAvailable: false, projectionKey: null })), act('loadSnapshot'), read(null),
    ],
  },
  {
    about: 'a first map is built',
    before: fresh,
    replies,
    steps: [
      act('open', 'alpha'), read(blank('alpha')), answer('refreshGraph', at(5)), reaches('alpha', at(10)), reaches('alpha', at(10)), reaches('alpha', at(9, 'naming')), reaches('alpha', at(10, 'placing')), reaches('alpha', at(10)),
      reaches('alpha', at(2, 'reading', 2)), reaches('alpha', at(50)), reaches('beta', at(50)), act('loadSnapshot'), reaches('alpha', at(20, 'reading', 2)), read(building('alpha', at(15, 'reading', 2))), act('loadSnapshot'), read(building('alpha', at(30, 'naming', 2))), act('loadSnapshot'), read(blank('alpha', { building: true })),
      built('alpha'), read(blank('alpha')), reaches('alpha', at(40, 'reading', 3)), answer('refreshGraph', at(35, 'reading', 3)), built('alpha'), read(drawn('alpha')), reaches('alpha', at(90)), built('alpha'), read(blank('alpha')),
    ],
  },
  {
    about: 'a first map cannot be built',
    before: fresh,
    replies,
    steps: [
      act('open', 'alpha'), read(blank('alpha')), fail('refreshGraph'), act('loadSnapshot'), read(blank('alpha')), answer('refreshGraph', null), act('loadSnapshot'), read(blank('alpha', { semanticAvailable: false })), act('loadSnapshot'), notRead(),
      act('loadSnapshot'), notRead('Error: database is locked'),
    ],
  },
  {
    about: 'a push builds a map only where one was asked for',
    before: opened('alpha', blank('alpha', { building: true })),
    replies,
    steps: [built('alpha'), read(blank('alpha')), close, act('open', null), read(drawn('alpha')), built('beta'), read(blank('beta')), answer('refreshGraph', at(1)), built('beta'), read(blank('beta')), answer('refreshGraph', at(2))],
  },
  {
    about: 'a map that is out of date is built again',
    before: fresh,
    replies,
    steps: [
      act('open', 'alpha'), read(drawn('alpha', { stale: true })), built('alpha'), read(drawn('alpha', { stale: true })), built('alpha'), read(drawn('alpha')), built('alpha'), read(drawn('alpha', { stale: true })), act('loadSnapshot'), read(drawn('alpha', { stale: true, building: true })),
    ],
  },
  {
    about: 'reads that are asked for while one is under way become one',
    before: opened(null, drawn('alpha')),
    replies,
    steps: [
      act('loadSnapshot', 'alpha'), act('loadSnapshot', 'beta'), act('loadSnapshot', 'gamma'), read(drawn('alpha')), read(drawn('gamma')),
      act('loadSnapshot', 'alpha'), act('loadSnapshot', 'beta'), built('alpha'), read(drawn('alpha')), read(drawn('beta', { stale: true })),
      act('loadSnapshot', 'alpha'), built('alpha'), built('beta'), act('loadSnapshot', 'beta'), notRead('Error: busy'), read(drawn('beta')), act('loadSnapshot', 'beta'), built('beta'), read(drawn('beta')), read(drawn('beta')),
    ],
  },
  {
    about: 'the graph closes while a read is under way',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [
      act('loadSnapshot'), close, read(drawn('alpha', { stale: true })), act('open', 'alpha'), close, read(blank('alpha')), act('open', 'alpha'), close, act('open', 'beta'), read(drawn('alpha')), read(drawn('beta')),
      act('loadSnapshot', 'beta'), close, act('open', 'alpha'), notRead('Error: late'), read(drawn('alpha')),
    ],
  },
  {
    about: 'the project changes while its first map is asked for',
    before: fresh,
    replies,
    steps: [act('open', 'alpha'), read(blank('alpha')), close, act('open', 'beta'), answer('refreshGraph', at(1)), read(drawn('beta'))],
  },
  {
    about: 'questions are answered',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [
      act('setDraftQuestion', 'What'), ask('  \ufeff '), ask(' What broke? '), ask('And why?'), act('retryTurn', 'id-2'), streams('other', 'text', { text: 'x' }), streams('id-2', 'set', { related: [task('t1')], handedCount: 3 }),
      streams('id-2', 'search', { query: 'tests', docKeys: ['conversation::t1'] }), streams('id-2', 'tool', { name: 'search' }), streams('id-2', 'text', { text: 'The ' }), streams('id-2', 'text', { text: 'tests.' }), streams('id-2', 'done'),
      answer('answerFromGraph', answered('The tests.')), streams('id-2', 'text', { text: 'late' }),
      act('setFollowUpDraft', 'And'), ask('And why?', { granularity: 'fine', scopeDocKeys: ['conversation::t1'] }), answer('answerFromGraph', { ok: false, reason: 'No agent is set.', setup: 'agent' }),
      act('focusTurn', 'id-2'), ask('Who?', { scopeDocKeys: null }), fail('answerFromGraph', 'Error: busy'), act('retryTurn', 'gone'), act('retryTurn', 'id-3', { granularity: 'coarse' }), answer('answerFromGraph', answered('Because.')),
      act('retryTurn', 'id-4'), answer('answerFromGraph', answered('You.')), act('focusTurn', null), act('endChat'),
    ],
  },
  {
    about: 'a chat ends while its answer is written',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [
      ask('One?'), act('endChat'), streams('id-2', 'text', { text: 'x' }), answer('answerFromGraph', answered('Late.')), ask('Two?'), act('endChat'), ask('Three?'), fail('answerFromGraph', 'Error: late'), streams('id-6', 'text', { text: 'x' }),
      close, act('open', 'alpha'), read(drawn('alpha')), answer('answerFromGraph', answered('Three.')), ask('Four?'), close, answer('answerFromGraph', answered('Four.')), close,
    ],
  },
  {
    about: 'the chat belongs to a project',
    before: fresh,
    replies,
    steps: [
      act('open', null), ask('Early?'), read(drawn('alpha')), answer('answerFromGraph', answered('Yes.')), act('loadSnapshot', 'beta'), read(drawn('beta')), ask('Beta?'), answer('answerFromGraph', answered('Yes.')), close, act('open', null), read(drawn('beta')), close,
      act('open', 'beta'), read(drawn('beta')), close, act('askInGraph', '  ', 'alpha'), act('askInGraph', ' Alpha? ', 'alpha'), act('takeQueuedQuestion'), act('takeQueuedQuestion'), ask('Alpha?'), read(drawn('alpha')), answer('answerFromGraph', answered('Yes.')), act('askInGraph', 'Again?', 'beta'),
    ],
  },
  {
    about: 'several projects show together',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [
      act('setScope', ['alpha']), act('setScope', ['alpha', 'alpha']), act('setScope', ['alpha', 'beta', 'beta']), read(drawn('beta', { projectionKey: 'k1' })), ask('Both?'), answer('answerFromGraph', answered('Both.')),
      act('setScope', ['beta', 'gamma', 'alpha']), notRead('Error: gone'), act('setScope', ['alpha', 'gamma']), act('setScope', ['alpha', 'gamma', 'beta']), notRead(),
      built('beta'), built('beta'), built('beta'), read(drawn('beta')), read(drawn('beta', { stale: true })), settingsChange, read(drawn('alpha', { stale: true })), read(drawn('beta')), read(null),
      act('setScope', ['beta']), act('loadSnapshot'), read(drawn('alpha')), act('setScope', ['beta', 'alpha']), act('loadSnapshot', 'beta'), read(drawn('beta')), act('setScope', []), act('setScope', null), act('setScope', null), close,
    ],
  },
  {
    about: 'a project of the scope gets its first map',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [
      act('setScope', ['alpha', 'beta']), read(blank('beta')), reaches('beta', at(20)), answer('refreshGraph', at(5)), reaches('beta', at(20)), reaches('beta', at(30)), reaches('alpha', at(30)), built('beta'), reaches('beta', at(50)), read(building('beta', at(40))),
      built('beta'), read(blank('beta')), reaches('beta', at(60)), answer('refreshGraph', at(55)), built('beta'), read(drawn('beta')), built('beta'), read(blank('beta')), act('loadScopeSnapshot', 'beta'), read(blank('beta')), fail('refreshGraph'),
      act('loadScopeSnapshot', 'beta'), act('setScope', null), read(blank('beta')), act('setScope', ['beta']), read(blank('beta')), act('setScope', null), answer('refreshGraph', at(1)), act('setScope', ['gamma']), act('setScope', null), notRead('Error: late'),
    ],
  },
  {
    about: 'the open project has its first map built, and is in the scope',
    before: opened('alpha', blank('alpha', { building: true })),
    replies,
    steps: [act('setScope', ['alpha', 'beta']), read(drawn('beta')), reaches('alpha', at(10)), act('loadSnapshot'), reaches('alpha', at(20)), read(building('alpha', at(15))), act('loadScopeSnapshot', 'alpha'), read(building('alpha', at(12))), built('alpha'), read(drawn('alpha'))],
  },
  {
    about: 'the first map of a project that was only looked at is asked for when the graph closes',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [act('loadSnapshot', 'gamma'), read(blank('gamma')), close, act('open', 'beta'), answer('refreshGraph', at(1)), read(drawn('beta'))],
  },
  {
    about: 'a map gets on after the graph closed',
    before: opened('alpha', blank('alpha')),
    replies,
    steps: [answer('refreshGraph', null), close, reaches('alpha', at(10))],
  },
  {
    about: 'an answer is written after the graph closed',
    before: opened('alpha', drawn('alpha')),
    replies,
    steps: [ask('Q?'), close, streams('id-2', 'text', { text: 'The ' }), answer('answerFromGraph', answered('The tests.'))],
  },
];

export const graphScenarios = { 'knowledge-graph': graph };
