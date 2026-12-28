import {
  agentJobChoice,
  answerSetupGap,
  automationAgentChoice,
  automationAgentReady,
  codeIndexOn,
  codeSweepPlan,
  namingAgentReady,
  resolveAnswerAgent,
  taskSummariesOn,
} from '../../../../../src/shared/retrieval/answer-agent';
import type { NamingAgentCandidate } from '../../../../../src/shared/retrieval/answer-agent';
import { EMBEDDING_MODELS, embeddingModelFiles, resolveEmbeddingModel } from '../../../../../src/shared/retrieval/embedding-models';
import { EMBEDDING_RUNTIME_GAP_TARGETS, embeddingRuntimeGapName, isEmbeddingRuntimeSupported } from '../../../../../src/shared/retrieval/embedding-runtime';
import {
  NO_SOURCE,
  NO_SUMMARIES,
  NO_SUMMARY_ACTIVITY,
  isIndexedProject,
  sourceStatusOf,
  sumIndex,
  sumIndexCounts,
  sumSummaryCounts,
  summaryStatusOf,
  waitingCorporaOf,
} from '../../../../../src/shared/retrieval/index-summary';
import { KNOWLEDGE_GRAPH_TASK_FIELDS, TASK_OUTCOME_LABELS, constantFields } from '../../../../../src/shared/retrieval/knowledge-graph-task-fields';
import type { KnowledgeGraphTaskFacts } from '../../../../../src/shared/retrieval/knowledge-graph-task-fields';
import { SUMMARY_BATCH_SIZE } from '../../../../../src/shared/retrieval/task-summaries';
import { englishText } from '../../../../../src/shared/i18n/english';
import type {
  AppConfig,
  KnowledgeGraphIndexCorpusSummary,
  KnowledgeGraphIndexCounts,
  KnowledgeGraphIndexSummary,
  KnowledgeGraphSummaryCounts,
} from '../../../../../src/shared/types';
import { BACKGROUND_CALL_JOBS, BACKGROUND_CALL_JOB_LABELS, isBackgroundCallJob } from '../../../../../src/shared/usage-stats/background-call-jobs';
import { constant, each } from './shared';

type KnowledgeGraph = NonNullable<AppConfig['knowledgeGraph']>;
type Automation = NonNullable<AppConfig['automation']>;

const capabilities = (model: boolean) => ({ streaming: false, search: false, model, effort: false });
const agents: NamingAgentCandidate[] = [
  { name: 'claude', displayName: 'Claude Code', found: true, supportsAnswerFromContext: true, answerCapabilities: capabilities(true), supportsSummarize: true },
  { name: 'codex', displayName: 'Codex', found: true, supportsAnswerFromContext: true, answerCapabilities: capabilities(true) },
  { name: 'modelless', displayName: 'Modelless', found: true, supportsAnswerFromContext: true, answerCapabilities: capabilities(false), supportsSummarize: true },
  { name: 'plain', displayName: 'Plain', found: true, supportsAnswerFromContext: true },
  { name: 'aider', displayName: 'Aider', found: true, supportsSummarize: true },
  { name: 'droid', displayName: 'Droid', found: false, supportsAnswerFromContext: true, answerCapabilities: capabilities(true), supportsSummarize: true },
];
const on: KnowledgeGraph = { indexingEnabled: true, enabled: true, agent: 'claude' };
const automations: (Automation | null)[] = [
  null, {}, { agent: null, model: null, effort: null }, { agent: '' }, { agent: 'claude', model: 'haiku', effort: 'low' }, { agent: 'claude' },
  { agent: 'claude', model: '' }, { agent: 'codex', model: 'x' }, { agent: 'modelless' }, { agent: 'plain' }, { agent: 'aider', model: 'x' },
  { agent: 'droid', model: 'x' }, { agent: 'gone', model: 'x' },
];

const summaries = (overrides: Partial<KnowledgeGraphSummaryCounts> = {}): KnowledgeGraphSummaryCounts => ({ ...NO_SUMMARIES, ...overrides });
const claude = { agent: 'claude', model: 'claude-sonnet-5-5', effort: 'low' };
const busy = summaries({ written: 5, finishedTasks: 9, awaitingRewrite: 2, writtenWith: [{ ...claude, count: 4 }, { agent: 'codex', model: null, effort: null, count: 1 }], skipped: 1, state: 'writing' });
const waiting = summaries({ written: 1, finishedTasks: 1, state: 'retrying', retryInMs: 5000, writtenWith: [{ agent: 'codex', model: null, effort: null, count: 6 }, { agent: 'codex', model: '', effort: '', count: 1 }], choice: claude });
const soon = summaries({ state: 'retrying', retryInMs: 1200, choice: { agent: 'codex', model: null, effort: null } });
const unsure = summaries({ state: 'retrying', writtenWith: [{ ...claude, count: 7 }, { ...claude, effort: 'high', count: 7 }] });
const corpus = (name: KnowledgeGraphIndexCorpusSummary['corpus'], documents: number, chunks: number, embeddedChunks: number, embeds = true): KnowledgeGraphIndexCorpusSummary => ({
  corpus: name,
  documents,
  chunks,
  embeddedChunks,
  embeds,
});
const project = (corpora: KnowledgeGraphIndexCorpusSummary[], counts: KnowledgeGraphSummaryCounts, storageBytes: number): KnowledgeGraphIndexSummary => ({
  corpora,
  summaries: counts,
  storageBytes,
});
const first = project([corpus('conversation', 2, 10, 2), corpus('task', 1, 4, 4), corpus('commit', 3, 9, 0, false)], busy, 1024);
const second = project([corpus('task', 5, 3, 1), corpus('code', 7, 300, 299), corpus('conversation', 1, 1, 5), corpus('commit', 1, 1, 0)], waiting, 2048);

const NO_FACTS: KnowledgeGraphTaskFacts = {
  displayId: null, sessions: 0, costUsd: null, durationMs: null, tokens: null, outcome: null, lastActivityMs: null, region: null,
  agent: null, model: null, filesChanged: null, linesAdded: null, linesRemoved: null, prNumber: null, prState: null,
};
const facts = (overrides: Partial<KnowledgeGraphTaskFacts>): KnowledgeGraphTaskFacts => ({ ...NO_FACTS, ...overrides });
const whole = facts({
  displayId: 529, sessions: 3, costUsd: 136.745, durationMs: 280_740_000, tokens: 3_140_000, outcome: 'active', lastActivityMs: Date.UTC(2026, 7, 1, 23, 59),
  region: 'terminal / pty', agent: 'Claude Code', model: 'claude-opus-5-6', filesChanged: 42, linesAdded: 3100, linesRemoved: 870, prNumber: 417, prState: 'open',
});
const written: KnowledgeGraphTaskFacts[] = [
  {} as KnowledgeGraphTaskFacts,
  NO_FACTS,
  whole,
  facts({ outcome: 'done', region: '', agent: '', model: '', prNumber: 1417 }),
  ...['draft', 'merged', 'closed', 'queued', ''].map((prState) => facts({ prNumber: 417, prState })),
  facts({ prState: 'open' }),
  ...[0, 0.005, 0.125, 0.375, 2.5, 1.005, 0.615, 10.235, 12_345.678, -0.125, -0.001, 1e21, 999.995, 0.994999].map((costUsd) => facts({ costUsd })),
  ...[0, 29_999, 30_000, 59 * 60_000, 3_570_000, 3_600_000, 7_800_000, 86_400_000, 90_000_000.5].map((durationMs) => facts({ durationMs })),
  ...[0, 999, 1000, 1499, 1500, 999_499, 999_999, 1_000_000, 1_049_999, 1_050_000, 25_000_000, 999_999_999, 1_000_000_000, 1_250_000_000, 0.5].map((tokens) => facts({ tokens })),
  ...[0, -1, 951_782_400_000, 1_767_225_599_999, 1_767_225_600_000.9, 8.64e15 + 1, 253_402_207_200_000].map((lastActivityMs) => facts({ lastActivityMs })),
];

export const retrieval = {
  'knowledge-graph-settings': {
    call: (stored: KnowledgeGraph | null) => {
      const config = stored ?? undefined;
      return [agentJobChoice(config, 'answer'), agentJobChoice(config, 'summary'), taskSummariesOn(config), codeIndexOn(config), codeSweepPlan(() => config)];
    },
    inputs: each<KnowledgeGraph | null>([
      null, {}, on, { agent: 'claude', model: 'sonnet', effort: 'max', taskSummaries: true }, { ...on, sourceCode: true }, { ...on, agent: null },
      { ...on, agent: '' }, { ...on, enabled: false }, { ...on, indexingEnabled: false }, { ...on, sourceCode: false, taskSummaries: false },
      { enabled: true, agent: 'claude' }, { sourceCode: false },
    ]),
  },
  'code-sweep-plan-unreadable': constant(
    codeSweepPlan(() => {
      throw new Error('unreadable');
    }),
  ),
  'answer-setup': {
    call: (candidates: NamingAgentCandidate[], stored: Automation | null, requireFound: boolean) => {
      const config = stored ?? undefined;
      const choice = automationAgentChoice(config);
      const asked = { agents: candidates, configured: choice.agent, requireFound };
      return [
        choice,
        resolveAnswerAgent(asked)?.name ?? null,
        answerSetupGap({ ...asked, configuredModel: choice.model }),
        automationAgentReady(candidates, config, requireFound),
        namingAgentReady(candidates, config, requireFound),
      ];
    },
    inputs: automations.flatMap((config) => [true, false].map((requireFound) => [agents, config, requireFound])),
  },
  'embedding-models': constant(
    EMBEDDING_MODELS.map((model) => ({ ...model, tierLabel: [model.tierLabel.id, model.tierLabel.message], files: embeddingModelFiles(model) })),
  ),
  'resolve-embedding-model': { call: (id: string | null) => resolveEmbeddingModel(id).id, inputs: each([null, '', 'granite-r2', 'bge-small', 'gone']) },
  'embedding-runtime-gaps': constant(EMBEDDING_RUNTIME_GAP_TARGETS),
  'embedding-runtime': {
    call: (platform: string, arch: string) => [isEmbeddingRuntimeSupported(platform, arch), englishText(embeddingRuntimeGapName(platform, arch))],
    inputs: [['darwin', 'x64'], ['darwin', 'arm64'], ['win32', 'x64'], ['', '']],
  },
  'summary-batch-size': constant(SUMMARY_BATCH_SIZE),
  'empty-index': constant([NO_SUMMARY_ACTIVITY, NO_SUMMARIES, NO_SOURCE, [0, 1].map(isIndexedProject)]),
  'sum-summary-counts': {
    call: sumSummaryCounts,
    inputs: each([[], [busy], [waiting, soon], [soon, unsure, waiting], [unsure], [busy, waiting, unsure], [NO_SUMMARIES, soon],
      // A wait only counts while it retries, and a count is per agent, model and effort.
      [summaries({ state: 'retrying', retryInMs: 5000 }), summaries({ retryInMs: 100 })],
      [summaries({ writtenWith: [{ ...claude, count: 1 }, { ...claude, model: 'claude-opus-5-6', count: 1 }, { agent: 'codex', model: null, effort: null, count: 1 }, { agent: 'gemini', model: null, effort: null, count: 1 }] })],
    ]),
  },
  'sum-index': {
    call: (list: KnowledgeGraphIndexSummary[]) => {
      const sum = sumIndex(list);
      return [sum, sumIndexCounts(list), waitingCorporaOf(sum.corpora)];
    },
    inputs: each([[], [first], [first, second], [second, first, second]]),
  },
  'summary-status': {
    call: summaryStatusOf,
    inputs: [[busy, null], [busy, 0], [busy, 2.5], [busy, -1], [waiting, 3], [NO_SUMMARIES, 3], [summaries({ written: 9, finishedTasks: 3, awaitingRewrite: 1 }), 2]],
  },
  'source-status': {
    call: (index: KnowledgeGraphIndexCounts, name: KnowledgeGraphIndexCorpusSummary['corpus'], semantic: boolean, rate: number | null) =>
      sourceStatusOf(index, name, semantic, rate) ?? null,
    inputs: [
      [first, 'conversation', true, null], [first, 'conversation', true, 4], [first, 'conversation', true, 0], [first, 'conversation', false, 4],
      [first, 'task', true, 4], [first, 'commit', true, 4], [first, 'code', true, 4], [second, 'code', true, 0.5], [second, 'conversation', true, 1],
      [second, 'task', true, 3],
    ],
  },
  'task-fields': constant([
    KNOWLEDGE_GRAPH_TASK_FIELDS.map(({ key, kind, selectable, describe }) => ({ key, kind, selectable, describe })),
    [TASK_OUTCOME_LABELS.done.id, TASK_OUTCOME_LABELS.active.id],
  ]),
  'task-facts': {
    call: (row: KnowledgeGraphTaskFacts) =>
      KNOWLEDGE_GRAPH_TASK_FIELDS.map((field) => {
        const display = field.display(row);
        return [field.cell(row), display === null ? null : englishText(display), field.sortValue(row)];
      }),
    timeZone: 'UTC',
    inputs: each(written),
  },
  // The reader's clock dates what a person reads, and UTC what an agent does.
  'last-activity-in-new-york': {
    call: (lastActivityMs: number) => {
      const field = KNOWLEDGE_GRAPH_TASK_FIELDS.find(({ key }) => key === 'last_active');
      const display = field?.display(facts({ lastActivityMs }));
      return [field?.cell(facts({ lastActivityMs })), display && englishText(display)];
    },
    timeZone: 'America/New_York',
    inputs: each([0, Date.UTC(2026, 0, 1, 4, 59), Date.UTC(2026, 0, 1, 5), Date.UTC(2026, 6, 1, 3, 59), Date.UTC(2026, 6, 1, 4)]),
  },
  'constant-task-fields': {
    call: (rows: KnowledgeGraphTaskFacts[]) => constantFields(rows).map((field) => field.key),
    inputs: each([[], [whole], [whole, whole], [whole, { ...whole, costUsd: 136.7451, tokens: 3_100_001, agent: 'Codex' }], [NO_FACTS, whole], [NO_FACTS, facts({ displayId: 4 }), NO_FACTS]]),
  },
  'background-call-jobs': constant(BACKGROUND_CALL_JOBS.map((job) => [job, BACKGROUND_CALL_JOB_LABELS[job].id, BACKGROUND_CALL_JOB_LABELS[job].message])),
  'is-background-call-job': { call: isBackgroundCallJob, inputs: each(['task_title', 'Task_title', '', 'git_draft ']) },
};
