// The data of the panels' recordings and walks. Nothing here runs the original, because the port's page loads it too.
import type { KnowledgeGraphControlsProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import type {
  AgentDetectionInfo, KnowledgeGraphIndexCorpus, KnowledgeGraphIndexSummary, KnowledgeGraphRelatedTask, KnowledgeGraphSummaryCounts,
} from '../../../../../../../src/shared/types';
import type { Data } from './fill';
import { bucket, coverage, project } from './graph-data';

export const corpus = (name: KnowledgeGraphIndexCorpus, documents: number, chunks: number, embeddedChunks: number, embeds = true) =>
  ({ corpus: name, documents, chunks, embeddedChunks, embeds });
export const summaries = (given: Partial<KnowledgeGraphSummaryCounts> = {}): KnowledgeGraphSummaryCounts => ({
  written: 674, finishedTasks: 674, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null, ...given,
});
/** The index of the original's own test. */
export const fullIndex = (given: Partial<KnowledgeGraphIndexSummary> = {}): KnowledgeGraphIndexSummary => ({
  corpora: [
    corpus('conversation', 1005, 96840, 96840), corpus('task', 706, 2400, 2400), corpus('change', 900, 1100, 0, false),
    corpus('commit', 2419, 2419, 0, false), corpus('code', 1488, 12186, 12186),
  ],
  summaries: summaries(), storageBytes: 412 * 1024 * 1024, ...given,
});
export const full = coverage({ indexed: bucket(291, 1), sourceMissingButSearchable: bucket(714, 1), totalChunks: 96840, totalEmbeddedChunks: 96840, embeddedFraction: 1 });

export const agent = (name: string, given: Partial<AgentDetectionInfo> = {}): AgentDetectionInfo => ({
  name, displayName: `Agent ${name}`, found: true, path: `/bin/${name}`, version: '1.0.0', permissions: [], defaultPermission: 'default', supportsAnswerFromContext: true, ...given,
});
/** Everything is chosen, so that no line waits for anything. */
export const ready: Data = {
  config: { knowledgeGraph: { enabled: true, agent: 'claude', model: 'claude-opus-5-5', taskSummaries: true, sourceCode: true } }, agentList: [agent('claude')],
};

export const NOON = 1_699_963_200_000;
type Range = readonly number[];
export const regions = (count: number, group?: (at: number) => string | undefined): KnowledgeGraphControlsProps['regions'] =>
  Array.from({ length: count }, (_, id) => ({ id, label: `Region <${id}>`, count: 3 + id, ...(group?.(id) !== undefined && { group: group(id) }) }));
/** What crosses to the port: a list for a set, and whether the parts from outside are there. */
export type ControlsCase = Omit<Partial<KnowledgeGraphControlsProps>, 'facets' | 'projectsPicker' | 'onOpenSettings'>
  & { hidden?: Range; since?: string; outcome?: string; hasPicker?: boolean; hasSettings?: boolean };
export const controlsCase = (given: ControlsCase = {}): Required<ControlsCase> => ({
  colorMode: 'cluster', availableColorModes: ['cluster', 'recency', 'outcome', 'size'], showLabels: true, showTitles: true, showEdges: true,
  facetAvailability: { since: true, outcomes: ['done', 'active'], presentOutcomes: ['done', 'active'] }, regions: regions(4), granularity: 'balanced',
  availableGranularities: ['coarse', 'balanced', 'fine'], coverage: full, index: fullIndex(), semanticAvailable: true, edgeCount: 3438, hidden: [], since: 'any',
  outcome: 'any', hasPicker: false, hasSettings: true, ...given,
} as Required<ControlsCase>);

export const related = (key: string, given: Partial<KnowledgeGraphRelatedTask> = {}): KnowledgeGraphRelatedTask => ({
  key, taskId: key, displayId: 561, title: `Title of ${key}`, strength: 1, docKeys: [`doc-${key}`], passage: null, ...given,
});
export const many = (count: number): KnowledgeGraphRelatedTask[] => Array.from({ length: count }, (_, at) => related(`t${at}`, { displayId: at }));

export const projects = [
  project('p1', 'First', { conversations: 1200, taskRecords: 3400, lastActivityMs: NOON }), project('p2', 'Second <b>', { conversations: 0 }),
  project('p3', 'Third', { conversations: 1, taskRecords: 0 }),
];
