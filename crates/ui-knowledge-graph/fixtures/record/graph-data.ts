// Made-up maps, coverage and projects for every recording.
import type {
  KnowledgeGraphBuildProgress, KnowledgeGraphClustering, KnowledgeGraphCoverageBucket, KnowledgeGraphCoverageSummary,
  KnowledgeGraphGranularity, KnowledgeGraphIndexSummary, KnowledgeGraphNode, KnowledgeGraphProjectSummary,
  KnowledgeGraphProjection, KnowledgeGraphSnapshot,
} from '../../../../src/shared/types';

type Tone = KnowledgeGraphCoverageBucket['tone'];

/** Digits that look random and are the same each time, 0 to 1. */
const digits = (seed: number): number => {
  const value = Math.sin(seed * 12.9898 + 4.1) * 43758.5453;
  return Math.round((value - Math.floor(value)) * 1000) / 1000;
};

export const node = (docKey: string, given: Partial<KnowledgeGraphNode> = {}): KnowledgeGraphNode => ({
  docKey, x: 0.5, y: 0.5, z: 0.5, chunkCount: 1, title: docKey, sessionId: `session-${docKey}`, taskId: null,
  displayId: null, agent: null, model: null, effort: null, durationMs: null, costUsd: null, tokens: null,
  lastActivityMs: null, outcome: null, clusters: { coarse: 0, balanced: 0, fine: 0 }, ...given,
});

export const clustering = (granularity: KnowledgeGraphGranularity, count: number, prefix = 'region'): KnowledgeGraphClustering => ({
  granularity,
  regions: Array.from({ length: count }, (_, id) => ({
    id, label: `${prefix} ${id}`, x: digits(id + 1), y: digits(id + 2), z: digits(id + 3), size: 10,
  })),
});

export const projection = (prefix: string, count: number, regions: number, given: Partial<KnowledgeGraphProjection> = {}): KnowledgeGraphProjection => ({
  nodes: Array.from({ length: count }, (_, index) => node(`${prefix}-${index}`, {
    x: digits(index * 3), y: digits(index * 3 + 1), z: digits(index * 3 + 2),
    clusters: { coarse: 0, balanced: index % regions, fine: index % regions },
  })),
  clusterings: [clustering('coarse', 1, `${prefix} all`), clustering('balanced', regions, prefix), clustering('fine', regions, prefix)],
  edges: count > 1 ? [{ source: 0, target: 1, similarity: 0.9 }] : [],
  nodeNeighbors: Array.from({ length: count }, (_, index) => (index + 1 < count ? [{ index: index + 1, similarity: 0.8 }] : [])),
  signature: `${prefix}-sig`,
  modelTag: `${prefix}-model`,
  dimensions: 768,
  storageBytes: 100 + count,
  builtAt: `2026-09-2${count % 10}T00:00:00.000Z`,
  ...given,
});

export const bucket = (documents: number, chunks: number, tone: Tone = 'ok'): KnowledgeGraphCoverageBucket => ({ documents, chunks, tone });

export const coverage = (given: Partial<KnowledgeGraphCoverageSummary> = {}): KnowledgeGraphCoverageSummary => ({
  indexed: bucket(0, 0), sourceMissingButSearchable: bucket(0, 0), empty: bucket(0, 0), failed: bucket(0, 0), notYetIndexed: bucket(0, 0),
  totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0, ...given,
});

export const index = (documents: number): KnowledgeGraphIndexSummary => ({
  corpora: [
    { corpus: 'conversation', documents, chunks: documents * 12, embeddedChunks: documents * 11, embeds: true },
    { corpus: 'task', documents: documents * 2, chunks: documents * 2, embeddedChunks: documents * 2, embeds: true },
    { corpus: 'commit', documents: documents * 5, chunks: documents * 5, embeddedChunks: 0, embeds: false },
  ],
  summaries: {
    written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null,
  },
  storageBytes: documents * 1000,
});

export const snapshot = (projectId: string, map: KnowledgeGraphProjection | null, given: Partial<KnowledgeGraphSnapshot> = {}): KnowledgeGraphSnapshot => ({
  projectId,
  projection: map,
  coverage: coverage({ indexed: bucket(map?.nodes.length ?? 0, 40), totalChunks: 40, totalEmbeddedChunks: 30, embeddedFraction: 0.75 }),
  index: index(map?.nodes.length ?? 3),
  building: false,
  buildProgress: null,
  stale: false,
  semanticAvailable: true,
  ...given,
});

export const progress = (pass: number, percent: number): KnowledgeGraphBuildProgress => ({ pass, stage: 'placing', percent });

export const project = (id: string, name: string, given: Partial<KnowledgeGraphProjectSummary> = {}): KnowledgeGraphProjectSummary => ({
  id, name, conversations: 12, taskRecords: 30, lastActivityMs: null, ...given,
});
