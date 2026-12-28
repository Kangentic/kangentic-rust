import type { EmbeddingTier } from '../../../../../src/shared/retrieval/embedding-models';
import type { AnswerSetupGap, KnowledgeGraphAcceleration, KnowledgeGraphAnswerContext, KnowledgeGraphAnswerHistoryTurn, KnowledgeGraphAnswerPrewarm, KnowledgeGraphAnswerResult, KnowledgeGraphAnswerStreamEvent, KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress, KnowledgeGraphCluster, KnowledgeGraphClustering, KnowledgeGraphCodeStatus, KnowledgeGraphCoverageBucket, KnowledgeGraphCoverageSummary, KnowledgeGraphEdge, KnowledgeGraphGranularity, KnowledgeGraphIndexCorpus, KnowledgeGraphIndexCorpusSummary, KnowledgeGraphIndexCounts, KnowledgeGraphIndexSummary, KnowledgeGraphModelState, KnowledgeGraphModelStatus, KnowledgeGraphNode, KnowledgeGraphProjectSummary, KnowledgeGraphProjection, KnowledgeGraphRebuildPlan, KnowledgeGraphRelatedTask, KnowledgeGraphSemanticState, KnowledgeGraphSnapshot, KnowledgeGraphSnapshotWire, KnowledgeGraphSourceStatus, KnowledgeGraphSourcesStatus, KnowledgeGraphStatus, KnowledgeGraphSummaryCounts, KnowledgeGraphSummaryStatus, SummaryChoice, SummaryChoiceCount } from '../../../../../src/shared/types';

export const samples = {
  KnowledgeGraphModelStatus: [
    { id: 'text 1', displayName: 'text 2', tier: 'light', approxSizeMb: 1.5, dimensions: 1.5, state: 'error', progress: 1.5 },
    { id: 'text 3', displayName: 'text 4', tier: 'best', approxSizeMb: 0, dimensions: 0, state: 'absent' },
  ] satisfies KnowledgeGraphModelStatus[],
  KnowledgeGraphNode: [
    { docKey: 'text 5', x: 1.5, y: 1.5, z: 1.5, chunkCount: 1.5, title: 'text 6', sessionId: 'text 7', taskId: 'text 8', displayId: 1.5, agent: 'text 9', model: 'text 0', effort: 'text 1', durationMs: 1.5, costUsd: 1.5, tokens: 1.5, lastActivityMs: 1.5, outcome: 'active', clusters: { coarse: 1.5, balanced: 1.5, fine: 1.5 } },
    { docKey: 'text 2', x: 0, y: 0, z: 0, chunkCount: 0, title: null, sessionId: null, taskId: null, displayId: null, agent: null, model: null, effort: null, durationMs: null, costUsd: null, tokens: null, lastActivityMs: null, outcome: null, clusters: { coarse: 0, balanced: 0, fine: 0 } },
  ] satisfies KnowledgeGraphNode[],
  KnowledgeGraphClustering: [
    { granularity: 'fine', regions: [{ id: 1.5, label: 'text 3', x: 1.5, y: 1.5, z: 1.5, size: 1.5 }] },
    { granularity: 'coarse', regions: [] },
  ] satisfies KnowledgeGraphClustering[],
  KnowledgeGraphCluster: [
    { id: 1.5, label: 'text 4', x: 1.5, y: 1.5, z: 1.5, size: 1.5 },
    { id: 0, label: 'text 5', x: 0, y: 0, z: 0, size: 0 },
  ] satisfies KnowledgeGraphCluster[],
  KnowledgeGraphEdge: [
    { source: 1.5, target: 1.5, similarity: 1.5 },
    { source: 0, target: 0, similarity: 0 },
  ] satisfies KnowledgeGraphEdge[],
  KnowledgeGraphCoverageBucket: [
    { documents: 1.5, chunks: 1.5, tone: 'problem' },
    { documents: 0, chunks: 0, tone: 'ok' },
  ] satisfies KnowledgeGraphCoverageBucket[],
  KnowledgeGraphCoverageSummary: [
    { indexed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, sourceMissingButSearchable: { documents: 1.5, chunks: 1.5, tone: 'problem' }, empty: { documents: 1.5, chunks: 1.5, tone: 'problem' }, failed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, notYetIndexed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, totalDocumentsWithChunks: 1.5, totalChunks: 1.5, totalEmbeddedChunks: 1.5, embeddedFraction: 1.5, knownDocumentIdsMatched: 1.5 },
    { indexed: { documents: 0, chunks: 0, tone: 'ok' }, sourceMissingButSearchable: { documents: 0, chunks: 0, tone: 'ok' }, empty: { documents: 0, chunks: 0, tone: 'ok' }, failed: { documents: 0, chunks: 0, tone: 'ok' }, notYetIndexed: { documents: 0, chunks: 0, tone: 'ok' }, totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0 },
  ] satisfies KnowledgeGraphCoverageSummary[],
  KnowledgeGraphProjectionNodeNeighborItem: [
    { index: 1.5, similarity: 1.5 },
    { index: 0, similarity: 0 },
  ] satisfies NonNullable<KnowledgeGraphProjection['nodeNeighbors']>[number][number][],
  KnowledgeGraphProjection: [
    { nodes: [{ docKey: 'text 6', x: 1.5, y: 1.5, z: 1.5, chunkCount: 1.5, title: 'text 7', sessionId: 'text 8', taskId: 'text 9', displayId: 1.5, agent: 'text 0', model: 'text 1', effort: 'text 2', durationMs: 1.5, costUsd: 1.5, tokens: 1.5, lastActivityMs: 1.5, outcome: 'active', clusters: { coarse: 1.5, balanced: 1.5, fine: 1.5 } }], clusterings: [{ granularity: 'fine', regions: [{ id: 1.5, label: 'text 3', x: 1.5, y: 1.5, z: 1.5, size: 1.5 }] }], edges: [{ source: 1.5, target: 1.5, similarity: 1.5 }], nodeNeighbors: [[{ index: 1.5, similarity: 1.5 }]], signature: 'text 4', modelTag: 'text 5', dimensions: 1.5, storageBytes: 1.5, builtAt: 'text 6' },
    { nodes: [], clusterings: [], edges: [], nodeNeighbors: [], signature: 'text 7', modelTag: 'text 8', dimensions: 0, storageBytes: 0, builtAt: 'text 9' },
  ] satisfies KnowledgeGraphProjection[],
  KnowledgeGraphIndexCorpusSummary: [
    { corpus: 'command_terminal', documents: 1.5, chunks: 1.5, embeddedChunks: 1.5, embeds: true },
    { corpus: 'conversation', documents: 0, chunks: 0, embeddedChunks: 0, embeds: false },
  ] satisfies KnowledgeGraphIndexCorpusSummary[],
  KnowledgeGraphIndexCounts: [
    { corpora: [{ corpus: 'command_terminal', documents: 1.5, chunks: 1.5, embeddedChunks: 1.5, embeds: true }], summaries: { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 0', model: 'text 1', effort: 'text 2', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 3', model: 'text 4', effort: 'text 5' } } },
    { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null } },
  ] satisfies KnowledgeGraphIndexCounts[],
  KnowledgeGraphIndexSummary: [
    { corpora: [{ corpus: 'command_terminal', documents: 1.5, chunks: 1.5, embeddedChunks: 1.5, embeds: true }], summaries: { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 6', model: 'text 7', effort: 'text 8', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 9', model: 'text 0', effort: 'text 1' } }, storageBytes: 1.5 },
    { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 0 },
  ] satisfies KnowledgeGraphIndexSummary[],
  KnowledgeGraphRelatedTaskPassage: [
    { sessionId: 'text 2', turnUuid: 'text 3' },
    { sessionId: 'text 4', turnUuid: null },
  ] satisfies NonNullable<KnowledgeGraphRelatedTask['passage']>[],
  KnowledgeGraphRelatedTask: [
    { key: 'text 5', taskId: 'text 6', displayId: 1.5, title: 'text 7', strength: 1.5, docKeys: ['text 8'], passage: { sessionId: 'text 9', turnUuid: 'text 0' }, projectId: 'text 1', projectName: 'text 2', ref: 'text 3' },
    { key: 'text 4', taskId: null, displayId: null, title: 'text 5', strength: 0, docKeys: [], passage: null },
  ] satisfies KnowledgeGraphRelatedTask[],
  KnowledgeGraphAnswerHistoryTurn: [
    { question: 'text 6', answer: 'text 7', taskKeys: ['text 8'] },
    { question: 'text 9', answer: 'text 0', taskKeys: [] },
  ] satisfies KnowledgeGraphAnswerHistoryTurn[],
  KnowledgeGraphAnswerContext: [
    { chatId: 'text 1', history: [{ question: 'text 2', answer: 'text 3', taskKeys: ['text 4'] }], scopeDocKeys: ['text 5'], projectIds: ['text 6'] },
    {  },
    { scopeDocKeys: null },
  ] satisfies KnowledgeGraphAnswerContext[],
  KnowledgeGraphAnswerPrewarm: [
    { chatId: 'text 7', projectId: 'text 8' },
    { chatId: 'text 9', projectId: null },
  ] satisfies KnowledgeGraphAnswerPrewarm[],
  KnowledgeGraphAnswerResult: [
    { ok: true, answer: 'text 0', rows: [{ key: 'text 1', taskId: 'text 2', displayId: 1.5, title: 'text 3', strength: 1.5, docKeys: ['text 4'], passage: { sessionId: 'text 5', turnUuid: 'text 6' }, projectId: 'text 7', projectName: 'text 8', ref: 'text 9' }], related: [{ key: 'text 0', taskId: 'text 1', displayId: 1.5, title: 'text 2', strength: 1.5, docKeys: ['text 3'], passage: { sessionId: 'text 4', turnUuid: 'text 5' }, projectId: 'text 6', projectName: 'text 7', ref: 'text 8' }], handedCount: 1.5, promptTokens: 1.5, agentName: 'text 9' },
    { ok: true, answer: 'text 0', rows: [], related: [], handedCount: 0, promptTokens: 0, agentName: 'text 1' },
    { ok: false, reason: 'text 2', setup: 'model' },
    { ok: false, reason: 'text 3' },
  ] satisfies KnowledgeGraphAnswerResult[],
  KnowledgeGraphAnswerStreamEvent: [
    { kind: 'set', related: [{ key: 'text 4', taskId: 'text 5', displayId: 1.5, title: 'text 6', strength: 1.5, docKeys: ['text 7'], passage: { sessionId: 'text 8', turnUuid: 'text 9' }, projectId: 'text 0', projectName: 'text 1', ref: 'text 2' }], handedCount: 1.5 },
    { kind: 'set', related: [], handedCount: 0 },
    { kind: 'search', query: 'text 3', docKeys: ['text 4'] },
    { kind: 'search', query: 'text 5', docKeys: [] },
    { kind: 'text', text: 'text 6' },
    { kind: 'text', text: 'text 7' },
    { kind: 'tool', name: 'text 8' },
    { kind: 'tool', name: 'text 9' },
    { kind: 'done' },
  ] satisfies KnowledgeGraphAnswerStreamEvent[],
  KnowledgeGraphAnswerStreamPush: [
    { kind: 'set', related: [{ key: 'text 0', taskId: 'text 1', displayId: 1.5, title: 'text 2', strength: 1.5, docKeys: ['text 3'], passage: { sessionId: 'text 4', turnUuid: 'text 5' }, projectId: 'text 6', projectName: 'text 7', ref: 'text 8' }], handedCount: 1.5, requestId: 'text 9' },
    { kind: 'set', related: [], handedCount: 0, requestId: 'text 0' },
    { kind: 'search', query: 'text 1', docKeys: ['text 2'], requestId: 'text 3' },
    { kind: 'search', query: 'text 4', docKeys: [], requestId: 'text 5' },
    { kind: 'text', text: 'text 6', requestId: 'text 7' },
    { kind: 'text', text: 'text 8', requestId: 'text 9' },
    { kind: 'tool', name: 'text 0', requestId: 'text 1' },
    { kind: 'tool', name: 'text 2', requestId: 'text 3' },
    { kind: 'done', requestId: 'text 4' },
    { kind: 'done', requestId: 'text 5' },
  ] satisfies KnowledgeGraphAnswerStreamPush[],
  KnowledgeGraphProjectSummary: [
    { id: 'text 6', name: 'text 7', conversations: 1.5, taskRecords: 1.5, lastActivityMs: 1.5 },
    { id: 'text 8', name: 'text 9', conversations: 0, taskRecords: 0, lastActivityMs: null },
  ] satisfies KnowledgeGraphProjectSummary[],
  KnowledgeGraphBuildProgress: [
    { pass: 1.5, stage: 'naming', percent: 1.5 },
    { pass: 0, stage: 'reading', percent: 0 },
  ] satisfies KnowledgeGraphBuildProgress[],
  KnowledgeGraphSnapshot: [
    { projectId: 'text 0', projection: { nodes: [{ docKey: 'text 1', x: 1.5, y: 1.5, z: 1.5, chunkCount: 1.5, title: 'text 2', sessionId: 'text 3', taskId: 'text 4', displayId: 1.5, agent: 'text 5', model: 'text 6', effort: 'text 7', durationMs: 1.5, costUsd: 1.5, tokens: 1.5, lastActivityMs: 1.5, outcome: 'active', clusters: { coarse: 1.5, balanced: 1.5, fine: 1.5 } }], clusterings: [{ granularity: 'fine', regions: [{ id: 1.5, label: 'text 8', x: 1.5, y: 1.5, z: 1.5, size: 1.5 }] }], edges: [{ source: 1.5, target: 1.5, similarity: 1.5 }], nodeNeighbors: [[{ index: 1.5, similarity: 1.5 }]], signature: 'text 9', modelTag: 'text 0', dimensions: 1.5, storageBytes: 1.5, builtAt: 'text 1' }, coverage: { indexed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, sourceMissingButSearchable: { documents: 1.5, chunks: 1.5, tone: 'problem' }, empty: { documents: 1.5, chunks: 1.5, tone: 'problem' }, failed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, notYetIndexed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, totalDocumentsWithChunks: 1.5, totalChunks: 1.5, totalEmbeddedChunks: 1.5, embeddedFraction: 1.5, knownDocumentIdsMatched: 1.5 }, index: { corpora: [{ corpus: 'command_terminal', documents: 1.5, chunks: 1.5, embeddedChunks: 1.5, embeds: true }], summaries: { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 2', model: 'text 3', effort: 'text 4', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 5', model: 'text 6', effort: 'text 7' } }, storageBytes: 1.5 }, building: true, buildProgress: { pass: 1.5, stage: 'naming', percent: 1.5 }, stale: true, semanticAvailable: true, projectionKey: 'text 8' },
    { projectId: 'text 9', projection: null, coverage: { indexed: { documents: 0, chunks: 0, tone: 'ok' }, sourceMissingButSearchable: { documents: 0, chunks: 0, tone: 'ok' }, empty: { documents: 0, chunks: 0, tone: 'ok' }, failed: { documents: 0, chunks: 0, tone: 'ok' }, notYetIndexed: { documents: 0, chunks: 0, tone: 'ok' }, totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0 }, index: { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 0 }, building: false, buildProgress: null, stale: false, semanticAvailable: false },
    { projectId: 'text 9', projection: null, coverage: { indexed: { documents: 0, chunks: 0, tone: 'ok' }, sourceMissingButSearchable: { documents: 0, chunks: 0, tone: 'ok' }, empty: { documents: 0, chunks: 0, tone: 'ok' }, failed: { documents: 0, chunks: 0, tone: 'ok' }, notYetIndexed: { documents: 0, chunks: 0, tone: 'ok' }, totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0 }, index: { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 0 }, building: false, buildProgress: null, stale: false, semanticAvailable: false, projectionKey: null },
  ] satisfies KnowledgeGraphSnapshot[],
  KnowledgeGraphSnapshotWire: [
    { projectId: 'text 0', coverage: { indexed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, sourceMissingButSearchable: { documents: 1.5, chunks: 1.5, tone: 'problem' }, empty: { documents: 1.5, chunks: 1.5, tone: 'problem' }, failed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, notYetIndexed: { documents: 1.5, chunks: 1.5, tone: 'problem' }, totalDocumentsWithChunks: 1.5, totalChunks: 1.5, totalEmbeddedChunks: 1.5, embeddedFraction: 1.5, knownDocumentIdsMatched: 1.5 }, index: { corpora: [{ corpus: 'command_terminal', documents: 1.5, chunks: 1.5, embeddedChunks: 1.5, embeds: true }], summaries: { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 1', model: 'text 2', effort: 'text 3', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 4', model: 'text 5', effort: 'text 6' } }, storageBytes: 1.5 }, building: true, buildProgress: { pass: 1.5, stage: 'naming', percent: 1.5 }, stale: true, semanticAvailable: true, projection: { nodes: [{ docKey: 'text 8', x: 1.5, y: 1.5, z: 1.5, chunkCount: 1.5, title: 'text 9', sessionId: 'text 0', taskId: 'text 1', displayId: 1.5, agent: 'text 2', model: 'text 3', effort: 'text 4', durationMs: 1.5, costUsd: 1.5, tokens: 1.5, lastActivityMs: 1.5, outcome: 'active', clusters: { coarse: 1.5, balanced: 1.5, fine: 1.5 } }], clusterings: [{ granularity: 'fine', regions: [{ id: 1.5, label: 'text 5', x: 1.5, y: 1.5, z: 1.5, size: 1.5 }] }], edges: [{ source: 1.5, target: 1.5, similarity: 1.5 }], nodeNeighbors: [[{ index: 1.5, similarity: 1.5 }]], signature: 'text 6', modelTag: 'text 7', dimensions: 1.5, storageBytes: 1.5, builtAt: 'text 8' }, projectionKey: 'text 7', projectionJson: 'text 9', projectionUnchanged: true },
    { projectId: 'text 0', coverage: { indexed: { documents: 0, chunks: 0, tone: 'ok' }, sourceMissingButSearchable: { documents: 0, chunks: 0, tone: 'ok' }, empty: { documents: 0, chunks: 0, tone: 'ok' }, failed: { documents: 0, chunks: 0, tone: 'ok' }, notYetIndexed: { documents: 0, chunks: 0, tone: 'ok' }, totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0 }, index: { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 0 }, building: false, buildProgress: null, stale: false, semanticAvailable: false },
    { projectId: 'text 0', coverage: { indexed: { documents: 0, chunks: 0, tone: 'ok' }, sourceMissingButSearchable: { documents: 0, chunks: 0, tone: 'ok' }, empty: { documents: 0, chunks: 0, tone: 'ok' }, failed: { documents: 0, chunks: 0, tone: 'ok' }, notYetIndexed: { documents: 0, chunks: 0, tone: 'ok' }, totalDocumentsWithChunks: 0, totalChunks: 0, totalEmbeddedChunks: 0, embeddedFraction: 0, knownDocumentIdsMatched: 0 }, index: { corpora: [], summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null }, storageBytes: 0 }, building: false, buildProgress: null, stale: false, semanticAvailable: false, projection: null, projectionKey: null },
  ] satisfies KnowledgeGraphSnapshotWire[],
  KnowledgeGraphStatus: [
    { indexingEnabled: true, semantic: 'error', activeBackend: 'text 1', modelProgress: 1.5, vecError: 'text 2', workerError: 'text 3', workerLoadFailed: true, model: { id: 'text 4', displayName: 'text 5', tier: 'light', approxSizeMb: 1.5, dimensions: 1.5, state: 'error', progress: 1.5 }, summaries: { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 6', model: 'text 7', effort: 'text 8', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 9', model: 'text 0', effort: 'text 1' }, minutesLeft: 1.5 }, code: { state: 'nothing-committed', files: 1.5, passages: 1.5, embedded: 1.5, minutesLeft: 1.5 }, sources: { conversations: { count: 1.5, percent: 1.5, minutesLeft: 1.5 }, tasks: { count: 1.5, percent: 1.5, minutesLeft: 1.5 }, commits: { count: 1.5, percent: 1.5, minutesLeft: 1.5 } } },
    { indexingEnabled: false, semantic: 'disabled' },
  ] satisfies KnowledgeGraphStatus[],
  KnowledgeGraphRebuildPlan: [
    { summariesToRewrite: 1.5 },
    { summariesToRewrite: 0 },
  ] satisfies KnowledgeGraphRebuildPlan[],
  KnowledgeGraphSourcesStatus: [
    { conversations: { count: 1.5, percent: 1.5, minutesLeft: 1.5 }, tasks: { count: 1.5, percent: 1.5, minutesLeft: 1.5 }, commits: { count: 1.5, percent: 1.5, minutesLeft: 1.5 } },
    { conversations: { count: 0, percent: null, minutesLeft: null }, tasks: { count: 0, percent: null, minutesLeft: null }, commits: { count: 0, percent: null, minutesLeft: null } },
  ] satisfies KnowledgeGraphSourcesStatus[],
  KnowledgeGraphSourceStatus: [
    { count: 1.5, percent: 1.5, minutesLeft: 1.5 },
    { count: 0, percent: null, minutesLeft: null },
  ] satisfies KnowledgeGraphSourceStatus[],
  KnowledgeGraphCodeStatus: [
    { state: 'nothing-committed', files: 1.5, passages: 1.5, embedded: 1.5, minutesLeft: 1.5 },
    { state: 'estimate', files: 0, passages: 0, embedded: 0, minutesLeft: null },
  ] satisfies KnowledgeGraphCodeStatus[],
  KnowledgeGraphSummaryCounts: [
    { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 2', model: 'text 3', effort: 'text 4', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 5', model: 'text 6', effort: 'text 7' } },
    { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null },
  ] satisfies KnowledgeGraphSummaryCounts[],
  KnowledgeGraphSummaryStatus: [
    { written: 1.5, finishedTasks: 1.5, awaitingRewrite: 1.5, writtenWith: [{ agent: 'text 8', model: 'text 9', effort: 'text 0', count: 1.5 }], skipped: 1.5, state: 'retrying', retryInMs: 1.5, choice: { agent: 'text 1', model: 'text 2', effort: 'text 3' }, minutesLeft: 1.5 },
    { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null, minutesLeft: null },
  ] satisfies KnowledgeGraphSummaryStatus[],
  SummaryChoice: [
    { agent: 'text 4', model: 'text 5', effort: 'text 6' },
    { agent: 'text 7', model: null, effort: null },
  ] satisfies SummaryChoice[],
  SummaryChoiceCount: [
    { agent: 'text 8', model: 'text 9', effort: 'text 0', count: 1.5 },
    { agent: 'text 1', model: null, effort: null, count: 0 },
  ] satisfies SummaryChoiceCount[],
};

export const values = {
  KnowledgeGraphSemanticState: Object.keys({ disabled: true, downloading: true, lexical: true, hybrid: true, error: true } satisfies Record<KnowledgeGraphSemanticState, true>),
  KnowledgeGraphModelState: Object.keys({ absent: true, downloading: true, ready: true, error: true } satisfies Record<KnowledgeGraphModelState, true>),
  KnowledgeGraphAcceleration: Object.keys({ auto: true, gpu: true, cpu: true } satisfies Record<KnowledgeGraphAcceleration, true>),
  KnowledgeGraphNodeOutcome: Object.keys({ done: true, active: true } satisfies Record<NonNullable<KnowledgeGraphNode['outcome']>, true>),
  KnowledgeGraphGranularity: Object.keys({ coarse: true, balanced: true, fine: true } satisfies Record<KnowledgeGraphGranularity, true>),
  KnowledgeGraphCoverageBucketTone: Object.keys({ ok: true, neutral: true, problem: true } satisfies Record<NonNullable<KnowledgeGraphCoverageBucket['tone']>, true>),
  KnowledgeGraphIndexCorpus: Object.keys({ conversation: true, task: true, change: true, commit: true, code: true, command_terminal: true } satisfies Record<KnowledgeGraphIndexCorpus, true>),
  AnswerSetupGap: Object.keys({ agent: true, model: true } satisfies Record<AnswerSetupGap, true>),
  KnowledgeGraphBuildProgressStage: Object.keys({ reading: true, placing: true, naming: true } satisfies Record<NonNullable<KnowledgeGraphBuildProgress['stage']>, true>),
  KnowledgeGraphCodeStatusState: Object.keys({ estimate: true, reading: true, indexing: true, ready: true, 'nothing-committed': true } satisfies Record<NonNullable<KnowledgeGraphCodeStatus['state']>, true>),
  KnowledgeGraphSummaryCountsState: Object.keys({ idle: true, writing: true, retrying: true } satisfies Record<NonNullable<KnowledgeGraphSummaryCounts['state']>, true>),
  EmbeddingTier: Object.keys({ best: true, light: true } satisfies Record<EmbeddingTier, true>),
};
