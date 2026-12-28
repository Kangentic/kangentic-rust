// The data of the chat's and the whole graph's recordings and walks. Nothing here runs the original, because the port's
// page loads it too.
import type { KnowledgeGraphNode, KnowledgeGraphProjection, KnowledgeGraphRelatedTask } from '../../../../../../../src/shared/types';
import type { Data } from './fill';
import { clustering, node, projection, snapshot } from './graph-data';
import { fullIndex, projects, ready, related } from './panel-cases';

export interface Turn {
  id: string; question: string; status: 'finding' | 'answering' | 'done' | 'failed'; related: KnowledgeGraphRelatedTask[] | null; handedCount: number;
  searches: { query: string; docKeys: string[] }[]; text: string; rows: KnowledgeGraphRelatedTask[]; reason: string | null;
}
export const turn = (id: string, given: Partial<Turn> = {}): Turn => ({
  id, question: `What was <${id}>?`, status: 'done', related: null, handedCount: 0, searches: [], text: '', rows: [], reason: null, ...given,
});

/** A task of the map of `conversations`: its number and its conversation are the node's. */
export const taskOf = (at: number, given: Partial<KnowledgeGraphRelatedTask> = {}): KnowledgeGraphRelatedTask =>
  related(`task-${at}`, { displayId: 100 + at, title: `Conversation ${at}`, docKeys: [`doc-${at}`], projectId: 'p1', projectName: 'First', ref: `#${100 + at}`, ...given });

export const elsewhere = related('far', { displayId: 88, title: 'In another project', projectId: 'p2', projectName: 'Second <b>', ref: 'mobile#88' });

/** The map of the original's own spec: regions are places, only the first two are linked, and each has close ones. */
export const conversations = (count: number, given: Partial<KnowledgeGraphProjection> = {}, more: (at: number) => Partial<KnowledgeGraphNode> = () => ({})): KnowledgeGraphProjection =>
  projection('doc', count, 2, {
    nodes: Array.from({ length: count }, (_, at) => node(`doc-${at}`, {
      x: (at % 20) / 20, y: Math.floor(at / 20) / 20, z: (at % 7) / 7, chunkCount: 10 + at, title: `Conversation ${at}`, sessionId: `session-${at}`, taskId: `task-${at}`,
      displayId: 100 + at, agent: 'Claude Code', model: 'Opus 5', effort: 'high', lastActivityMs: 1_700_000_000_000 + at * 1000, costUsd: at % 5 === 0 ? null : at * 1.5,
      tokens: at % 5 === 0 ? null : at * 1000, durationMs: at % 7 === 0 ? null : (at + 1) * 90_000, outcome: at % 3 === 1 ? 'active' : 'done',
      clusters: { coarse: 0, balanced: at < count / 2 ? 0 : 1, fine: Math.min(2, Math.floor((at * 3) / count)) }, ...more(at),
    })),
    clusterings: [clustering('coarse', 1, 'everything'), clustering('balanced', 2, 'terminal / pty'), clustering('fine', 3, 'small')],
    nodeNeighbors: Array.from({ length: count }, (_, at) => Array.from({ length: Math.min(8, count - 1) }, (_, next) => ({ index: (at + next + 1) % count, similarity: 0.95 - next / 50 }))),
    ...given,
  });

/** An open graph, with everything chosen that a question needs. */
export const opened = (map: KnowledgeGraphProjection | null, graph: Data = {}, given: Data = {}): Data => ({
  ...ready, graph: { graphOpen: true, loaded: true, projectId: 'p1', projects, snapshot: snapshot('p1', map, { index: fullIndex() }), ...graph }, ...given,
});

export const ANSWER = [
  '**#100, #101** and #102 form the core, with mobile#88 (see #100).', '', '- `src/main/retrieval/memory-search.ts`', '- [docs](https://example.com/docs) and ~~old~~ text', '',
  '| Task | Cost |', '| :--- | ---: |', '| #100 | $4 |', '', '```ts', 'const issue = "#2";', '```', '', '1. one', '2. two', '', '> quoted #999', 'SELECTED: #100, #101',
].join('\n');

export const answered = turn('t1', { text: ANSWER, related: [taskOf(0), taskOf(1), taskOf(2, { strength: 0.4 }), elsewhere], rows: [taskOf(0), taskOf(1)], handedCount: 4 });
export const failed = turn('t2', { status: 'failed', reason: 'It <timed> out.' });
export const finding = turn('t3', { status: 'finding' });
export const reading = turn('t4', { status: 'answering', handedCount: 14, related: [taskOf(3), taskOf(4, { strength: 0.5 })] });
export const searching = turn('t5', { status: 'answering', handedCount: 1, related: [taskOf(3)], searches: [{ query: 'a "b"', docKeys: ['doc-5'] }, { query: 'relay', docKeys: ['doc-6', 'gone'] }] });
