/**
 * The app's shapes that the sample install and its tests read, with the fields they use.
 * `tests/unit/port-demo-parts.test.ts` holds each one to the original.
 */

import type { ArtifactPickedElement } from './board-pick-script';
import type { PictureCrop } from './picture-crop';

export type AppLocale = 'en' | 'zh-CN' | 'zh-TW' | 'fr' | 'de' | 'it' | 'es' | 'ja' | 'ko' | 'ru' | 'pt-BR' | 'tr' | 'pl' | 'cs' | 'hu';

/** The models an agent's CLI offers, as its row of the agent list has them. */
export interface AgentModelFields {
  models?: string[];
  modelDisplayNames?: Record<string, string>;
  modelAliases?: Array<{ id: string; resolvesTo?: string }>;
}

/** One entry of an agent's recorded conversation. */
export type TranscriptEntry =
  | { kind: 'user'; uuid: string; ts: number; text: string }
  | { kind: 'assistant'; uuid: string; ts: number; blocks: Array<{ type: 'text' | 'thinking' | 'tool_use' }> }
  | { kind: 'tool_result' | 'system'; uuid: string; ts: number };

/** The two bridge methods of the Artifacts view that the demo answers itself. */
export interface LocalArtifactsBridge {
  pickElement: (webContentsId: number, frameUrl: string, x: number, y: number, width?: number, height?: number) => Promise<ArtifactPickedElement | null>;
  copyPicture: (taskId: string, artifactId: string, projectId: string, version: number | 'original', board: number, crop?: PictureCrop) => Promise<boolean>;
}

/** What a Send of the Artifacts view gave the bridge, as a recording keeps it. */
export interface ArtifactSendInput {
  notes: Array<{ text: string }>;
}

/** An element picked in the Browser pane, as Inspect describes it. */
export interface BrowserPickedElement {
  selector: string;
  tagName: string;
  id?: string;
  classes: string[];
  testId?: string;
  ariaLabel?: string;
  role?: string;
  accessibleName?: string;
  text?: string;
  rect: { x: number; y: number; width: number; height: number };
  computedStyles: Record<string, string>;
  outerHTML: string;
  ancestors: Array<{ tagName: string; id?: string; classes: string[]; testId?: string; role?: string }>;
}

export type BrowserAnnotationItem =
  | { id: string; kind: 'element'; element: BrowserPickedElement }
  | { id: string; kind: 'drawing'; strokes: Array<Array<{ x: number; y: number }>> };

export interface BrowserAnnotation {
  id: string;
  note: string;
  url: string;
  items: BrowserAnnotationItem[];
  captureId: string | null;
}

export interface BrowserAnnotationDraft {
  version: 1;
  annotations: BrowserAnnotation[];
  activeId: string | null;
}

export type KnowledgeGraphGranularity = 'coarse' | 'balanced' | 'fine';

export const KNOWLEDGE_GRAPH_GRANULARITIES: KnowledgeGraphGranularity[] = ['coarse', 'balanced', 'fine'];

export interface KnowledgeGraphClustering {
  granularity: KnowledgeGraphGranularity;
  regions: Array<{ id: number; label: string; x: number; y: number; z: number; size: number }>;
}

export interface KnowledgeGraphEdge {
  source: number;
  target: number;
  similarity: number;
}

interface KnowledgeGraphCoverageBucket {
  documents: number;
  chunks: number;
  tone: 'ok' | 'neutral' | 'problem';
}

export interface KnowledgeGraphCoverageSummary {
  indexed: KnowledgeGraphCoverageBucket;
  sourceMissingButSearchable: KnowledgeGraphCoverageBucket;
  empty: KnowledgeGraphCoverageBucket;
  failed: KnowledgeGraphCoverageBucket;
  notYetIndexed: KnowledgeGraphCoverageBucket;
  totalDocumentsWithChunks: number;
  totalChunks: number;
  totalEmbeddedChunks: number;
  embeddedFraction: number;
  knownDocumentIdsMatched: number;
}

export interface KnowledgeGraphIndexSummary {
  corpora: Array<{
    corpus: 'conversation' | 'task' | 'change' | 'commit' | 'code' | 'command_terminal';
    documents: number;
    chunks: number;
    embeddedChunks: number;
    embeds: boolean;
  }>;
  /** The sample install has no agent chosen to write summaries, so none is written by anything. */
  summaries: {
    written: number;
    finishedTasks: number;
    awaitingRewrite: number;
    writtenWith: never[];
    skipped: number;
    state: 'idle' | 'writing' | 'retrying';
    retryInMs: number | null;
    choice: null;
  };
  storageBytes: number;
}
