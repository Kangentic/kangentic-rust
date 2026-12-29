// The parts with no screen. The cases are those of the original's unit tests, and what those leave out.
import { createElement } from 'react';
import type { ReactElement } from 'react';
import {
  DEFAULT_GRANULARITY, availableGranularities, resolveClustering,
} from '../../../../../../../src/renderer/components/knowledge-graph/active-clustering';
import { answerFocusIndices } from '../../../../../../../src/renderer/components/knowledge-graph/answer-focus';
import { availableColorModes } from '../../../../../../../src/renderer/components/knowledge-graph/color-mode-availability';
import { composeIslands, placeIslands } from '../../../../../../../src/renderer/components/knowledge-graph/compose-islands';
import type { IslandSource } from '../../../../../../../src/renderer/components/knowledge-graph/compose-islands';
import {
  closeKnowledgeGraphConversationsForOtherProject, openKnowledgeGraphConversation,
} from '../../../../../../../src/renderer/components/knowledge-graph/open-knowledge-graph-conversation';
import { openKnowledgeGraphSettings } from '../../../../../../../src/renderer/components/knowledge-graph/open-knowledge-graph-settings';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { empty } from './fill';
import { leastBuildProgress, sumCoverage, useGraphView } from '../../../../../../../src/renderer/components/knowledge-graph/use-graph-view';
import type { GraphView } from '../../../../../../../src/renderer/components/knowledge-graph/use-graph-view';
import { useKnowledgeGraphStore } from '../../../../../../../src/renderer/stores/knowledge-graph-store';
import { knowledgeGraphWindowManager } from '../../../../../../../src/renderer/window-manager';
import type {
  KnowledgeGraphClustering, KnowledgeGraphCoverageBucket, KnowledgeGraphCoverageSummary, KnowledgeGraphGranularity,
  KnowledgeGraphNode, KnowledgeGraphProjectSummary, KnowledgeGraphProjection, KnowledgeGraphSnapshot,
} from '../../../../../../../src/shared/types';
import { bucket, clustering, coverage, node, progress, project, projection, snapshot } from './graph-data';

type Tone = KnowledgeGraphCoverageBucket['tone'];
const counts = (coarse: number, balanced: number, fine: number): KnowledgeGraphClustering[] =>
  [clustering('coarse', coarse), clustering('balanced', balanced), clustering('fine', fine)];

const corpus = (count: number, minority: number, given: Partial<KnowledgeGraphNode> = {}): KnowledgeGraphNode[] =>
  Array.from({ length: count }, (_, at) => node(`${at}`, { durationMs: 60_000, costUsd: 1, ...given, outcome: at < minority ? 'active' : 'done' }));

const source = (projectId: string, name: string, map: IslandSource['projection']): IslandSource => ({ projectId, name, projection: map });

export interface ViewParts {
  snapshot: KnowledgeGraphSnapshot | null;
  openProjectId: string | null;
  scope: string[] | null;
  scopeSnapshots: Record<string, KnowledgeGraphSnapshot | null>;
  projects: KnowledgeGraphProjectSummary[];
}

/** The order of the fields says nothing here, because neither leaves the page. A map or a snapshot that the original
 *  put together has another one than those that were sent. */
const orderedMap = (map: KnowledgeGraphProjection): KnowledgeGraphProjection => {
  const { nodes, clusterings, edges, nodeNeighbors, signature, modelTag, dimensions, storageBytes, builtAt } = map;
  return { nodes, clusterings, edges, nodeNeighbors, signature, modelTag, dimensions, storageBytes, builtAt };
};
const ordered = (shown: KnowledgeGraphSnapshot | null): KnowledgeGraphSnapshot | null => {
  if (!shown) return null;
  const { projectId, projection: map, coverage: covered, index, building, buildProgress, stale, semanticAvailable, ...rest } = shown;
  return { projectId, projection: map && orderedMap(map), coverage: covered, index, building, buildProgress, stale, semanticAvailable, ...rest };
};

const view = (drawn: (element: ReactElement) => string) => (given: ViewParts): GraphView => {
  useKnowledgeGraphStore.setState({
    snapshot: given.snapshot, projectId: given.openProjectId, scopeProjectIds: given.scope, scopeSnapshots: given.scopeSnapshots, projects: given.projects,
  });
  let seen: GraphView | undefined;
  const Reader = () => { seen = useGraphView(); return null; };
  drawn(createElement(Reader));
  if (!seen) throw new Error('nothing was drawn');
  return { ...seen, snapshot: ordered(seen.snapshot) };
};

const PROJECTS = [project('p1', 'First'), project('p2', 'Second'), project('p3', 'Third')];
const OPEN = snapshot('p1', projection('a', 4, 2), { projectionKey: 'a-key' });
const parts = (given: Partial<ViewParts>): [ViewParts] =>
  [{ snapshot: OPEN, openProjectId: 'p1', scope: null, scopeSnapshots: {}, projects: PROJECTS, ...given }];
const building = (projectId: string, pass: number | null): KnowledgeGraphSnapshot =>
  snapshot(projectId, null, { building: true, buildProgress: pass === null ? null : progress(pass, 10 * pass) });

type WindowStep =
  | { do: 'open'; sessionId: string; projectId: string | null; turnUuid?: string | null; conversationProjectId?: string | null }
  | { do: 'close'; projectId: string | null };

const BUCKETS = ['indexed', 'sourceMissingButSearchable', 'empty', 'failed', 'notYetIndexed'] as const;
const inEvery = (tone: Tone): KnowledgeGraphCoverageSummary => coverage(Object.fromEntries(BUCKETS.map((name) => [name, bucket(1, 1, tone)])));
const TONES: Tone[] = ['ok', 'neutral', 'problem'];

export const logic = (drawn: (element: ReactElement) => string) => ({
  'available-granularities': {
    call: (clusterings: KnowledgeGraphClustering[]) => availableGranularities({ clusterings }),
    inputs: [
      [counts(22, 34, 40)], [counts(3, 3, 4)], [counts(5, 5, 8)], [counts(3, 4, 4)], [counts(3, 4, 3)], [counts(3, 3, 3)], [[]],
      [[clustering('coarse', 2), clustering('fine', 5)]], [[clustering('coarse', 2), clustering('fine', 2)]],
    ],
  },
  'resolve-clustering': {
    call: (clusterings: KnowledgeGraphClustering[], granularity: KnowledgeGraphGranularity, clusters: Partial<KnowledgeGraphNode['clusters']>) => {
      const { regionOf, granularity: resolved, regions } = resolveClustering({ clusterings }, granularity);
      return { defaultGranularity: DEFAULT_GRANULARITY, granularity: resolved, regions, region: regionOf(node('a', { clusters: clusters as KnowledgeGraphNode['clusters'] })) };
    },
    inputs: [
      [counts(2, 3, 4), 'fine', { coarse: 1, balanced: 2, fine: 3 }], [counts(2, 3, 4), 'coarse', { balanced: 2, fine: 3 }],
      [[clustering('coarse', 1), clustering('balanced', 2)], 'fine', { coarse: 1, balanced: 2, fine: 3 }],
      [[clustering('coarse', 1)], 'fine', { coarse: 1, balanced: 2, fine: 3 }], [[], 'fine', { coarse: 1, balanced: 2, fine: 3 }],
    ],
  },
  'answer-focus': {
    call: (rows: string[][], known: string[], scope: number[] | null) =>
      answerFocusIndices(rows.map((docKeys) => ({ docKeys })), new Map(known.map((docKey, at) => [docKey, at])), scope && new Set(scope)),
    inputs: [
      [[['c', 'a'], ['a', 'd']], ['a', 'b', 'c', 'd'], null], [[['a', 'b']], ['a', 'b', 'c', 'd'], [1]], [[], ['a'], null],
      [[[], ['z']], ['a', 'b'], null], [[['a']], ['a', 'b', 'c', 'd'], [3]], [[['b', 'a'], ['c']], ['a', 'b', 'c'], [0, 2]],
    ],
  },
  'available-color-modes': {
    call: availableColorModes,
    inputs: [
      [corpus(10, 5)], [corpus(10, 5, { durationMs: null, costUsd: null })],
      [[...corpus(9, 5, { durationMs: null, costUsd: null }), node('x', { costUsd: 4 })]], [[...corpus(3, 1, { durationMs: null, costUsd: null }), node('x', { durationMs: 0 })]],
      [corpus(120, 5)], [corpus(120, 6)], [corpus(20, 1)], [corpus(50, 0)], [[]], [[node('a'), node('b', { outcome: 'done' })]],
    ],
  },
  'place-islands': {
    call: placeIslands,
    inputs: [[[]], [[500]], [[900, 100, 1]], [[0, 0]], [[7, 7, 7, 7]], [[100, 90, 80, 70, 60]], [Array.from({ length: 19 }, (_, at) => 100 - at)]],
  },
  'compose-islands': {
    call: (sources: IslandSource[]) => {
      const composed = composeIslands(sources);
      return { ...composed, projection: orderedMap(composed.projection) };
    },
    inputs: [
      [[]], [[source('p1', 'first', projection('a', 4, 2))]],
      [[source('p1', 'first', projection('a', 4, 2)), source('p2', 'second', projection('b', 3, 3))]],
      // One from before a granularity was there, one with no division, and one with fewer lists of neighbors than nodes.
      [[
        source('p1', 'first', projection('a', 3, 2, { clusterings: [clustering('coarse', 2, 'a')], nodeNeighbors: [[{ index: 2, similarity: 0.5 }]] })),
        source('p2', 'second', projection('b', 2, 2, { clusterings: [] })), source('p3', 'third', projection('c', 5, 2)),
      ]],
      [[
        source('p1', 'first', projection('a', 2, 2, { nodes: [node('a-0', { clusters: { balanced: 1 } as KnowledgeGraphNode['clusters'] }), node('a-1')], clusterings: [clustering('balanced', 2, 'a')] })),
        source('p2', 'second', projection('b', 2, 2)),
      ]],
    ],
  },
  'sum-coverage': {
    call: (...summaries: KnowledgeGraphCoverageSummary[]) => sumCoverage(summaries),
    inputs: [
      [
        coverage({ indexed: bucket(10, 100), sourceMissingButSearchable: bucket(20, 200), empty: bucket(3, 0), failed: bucket(1, 0), notYetIndexed: bucket(4, 40), totalDocumentsWithChunks: 30, totalChunks: 300, totalEmbeddedChunks: 150, knownDocumentIdsMatched: 28 }),
        coverage({ indexed: bucket(5, 50), sourceMissingButSearchable: bucket(6, 60), empty: bucket(7, 0), failed: bucket(2, 0), notYetIndexed: bucket(8, 80), totalDocumentsWithChunks: 11, totalChunks: 110, totalEmbeddedChunks: 10, knownDocumentIdsMatched: 9 }),
      ],
      [coverage({ totalChunks: 100, totalEmbeddedChunks: 100, embeddedFraction: 1 }), coverage({ totalChunks: 900 })],
      [coverage({ embeddedFraction: 0.4 }), coverage()], [coverage({ indexed: bucket(9, 90, 'neutral'), totalChunks: 90, totalEmbeddedChunks: 45, embeddedFraction: 0.9 })],
      ...TONES.flatMap((first) => TONES.map((second): KnowledgeGraphCoverageSummary[] => [inEvery(first), inEvery(second)])),
      [inEvery('ok'), inEvery('problem'), inEvery('neutral')],
    ],
  },
  'least-build-progress': {
    call: (...snapshots: KnowledgeGraphSnapshot[]) => leastBuildProgress(snapshots),
    inputs: [
      [], [building('p1', 3), building('p2', 2), building('p3', 5)], [building('p1', 2), building('p2', null)], [building('p1', 3), building('p2', 3)], [building('p1', 2), snapshot('p2', null)],
      [snapshot('p1', projection('a', 1, 1), { building: true, buildProgress: progress(1, 1) }), building('p2', 4)],
      [snapshot('p1', null, { building: true, buildProgress: progress(7, 20) }), building('p2', 2)],
    ],
  },
  'graph-view': {
    call: view(drawn),
    inputs: [
      parts({}), parts({ snapshot: null, openProjectId: null }),
      // Chosen, and nothing read yet.
      parts({ scope: ['p2', 'p3'] }), parts({ snapshot: null, scope: ['p2'], scopeSnapshots: { p2: null } }), parts({ scope: [] }),
      // One map, with and without another one on its way.
      parts({ scope: ['p2'], scopeSnapshots: { p2: snapshot('p2', projection('b', 3, 3), { projectionKey: 'b-key' }) } }),
      parts({ openProjectId: null, scope: ['p2', 'p1'], scopeSnapshots: { p1: OPEN, p2: building('p2', 4) } }),
      parts({ scope: ['p1', 'p2', 'p3'], scopeSnapshots: { p1: building('p1', 4), p2: building('p2', 3), p3: snapshot('p3', null, { stale: true, semanticAvailable: false }) } }),
      // The open project first, then the larger ones, and two as large in the order they were chosen.
      parts({ scope: ['p2', 'p3', 'gone', 'p1'], scopeSnapshots: { p1: OPEN, p2: snapshot('p2', projection('b', 5, 3), { stale: true }), p3: snapshot('p3', projection('c', 9, 2), { building: true }), gone: snapshot('gone', projection('d', 5, 1), { semanticAvailable: false }) } }),
      parts({ openProjectId: null, scope: ['p2', 'p1', 'p3'], scopeSnapshots: { p1: OPEN, p2: snapshot('p2', projection('b', 4, 3)), p3: null } }),
      // Taken out of the scope while its map was built. The map that came all the same is no island.
      parts({ scope: ['p1', 'p2'], scopeSnapshots: { p1: OPEN, p2: snapshot('p2', projection('b', 5, 3)), p3: snapshot('p3', projection('c', 9, 2)) } }),
    ],
  },
  'open-settings': {
    call: () => {
      empty();
      openKnowledgeGraphSettings();
      const { settingsOpen, lastSettingsTab } = useConfigStore.getState();
      return { settingsOpen, lastSettingsTab };
    },
    inputs: [[]],
  },
  'conversation-windows': {
    call: (steps: WindowStep[]) => steps.map((step) => {
      if (step.do === 'open') openKnowledgeGraphConversation(step.sessionId, step.projectId, step.turnUuid, step.conversationProjectId);
      else closeKnowledgeGraphConversationsForOtherProject(step.projectId);
      return Object.values(knowledgeGraphWindowManager.store.getState().windows).map((shown) => ({
        kind: shown.kind, anchor: shown.anchor, sessionId: shown.sessionId, title: shown.title,
        scrollToTurnUuid: shown.scrollToTurnUuid ?? null, projectId: shown.projectId ?? null,
      }));
    }),
    inputs: [[[
      { do: 'close', projectId: 'p1' }, { do: 'open', sessionId: 's1', projectId: null }, { do: 'close', projectId: 'p1' },
      { do: 'open', sessionId: 's1', projectId: 'p1', turnUuid: 't1' }, { do: 'open', sessionId: 's2', projectId: 'p1', turnUuid: '', conversationProjectId: 'p1' },
      { do: 'open', sessionId: 's3', projectId: 'p1', conversationProjectId: 'p2' }, { do: 'open', sessionId: 's1', projectId: 'p1' },
      { do: 'close', projectId: null }, { do: 'close', projectId: 'p1' }, { do: 'close', projectId: 'p2' }, { do: 'open', sessionId: 's4', projectId: 'p2' },
      { do: 'close', projectId: 'p2' }, { do: 'close', projectId: 'p1' },
    ]]] as [WindowStep[]][],
  },
});
