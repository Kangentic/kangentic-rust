/**
 * Works out the JSON files of this folder with the app's own TypeScript code: the settings a new
 * install starts with, and what the app answers for the sample install. Nothing of the build runs
 * this. `tests/unit/port-demo-parts.test.ts` runs `computedAnswers` and compares it with the files.
 *
 * After a change of the sample install, from the top folder of the repo:
 *
 *   npx esbuild demo/from-app/record.mts --bundle --platform=node --format=cjs --external:electron --external:better-sqlite3 --external:node-pty --outfile=dist/record-from-app.cjs
 *   node dist/record-from-app.cjs --write
 *
 * The completed task's report names its model from `sample-answers.json`, so when a model's name
 * changed, do both twice.
 */
import fs from 'node:fs';
import path from 'node:path';
import { buildModelCapabilityFields, humanizeClaudeModelId } from '../../src/main/agent/adapters/claude/model-display-name';
import { assembleTaskReport } from '../../src/main/ipc/helpers/task-report-assemble';
import { buildDictationInfo } from '../../src/main/transcription/dictation-info';
import { selectEngine } from '../../src/main/transcription/engines/engine-selection';
import { resolveEmbeddingModel } from '../../src/shared/retrieval/embedding-models';
import { NO_SOURCE, sourceStatusOf, sumIndexCounts, summaryStatusOf } from '../../src/shared/retrieval/index-summary';
import { DEFAULT_CONFIG, type DictationInfo, type KnowledgeGraphStatus } from '../../src/shared/types';
import { CLAUDE_ALIASES, CLAUDE_MODELS, DEMO_ARCHIVED_RUNS, DEMO_DICTATION_HARDWARE, DEMO_KNOWLEDGE_GRAPH } from '../../tests/captures/helpers/demo-dataset';
import { demoCompletedTaskReportInput } from '../../tests/captures/helpers/demo-task-report';

/** The name a card shows for each model an archived run was made on. */
function archivedModelNames(): Record<string, string> {
  const names: Record<string, string> = {};
  for (const run of Object.values(DEMO_ARCHIVED_RUNS)) {
    const name = humanizeClaudeModelId(run.model);
    if (name) names[run.model] = name;
  }
  return names;
}

/** What the Dictation tab reads, on the sample install's computer with both chosen models there. */
function dictationInfo(): Omit<DictationInfo, 'workerUnavailable' | 'workerError'> {
  const config = DEFAULT_CONFIG.dictation ?? {};
  const selection = selectEngine(DEMO_DICTATION_HARDWARE, config);
  const installed = [selection.liveModelId, selection.finalModelId].filter((modelId): modelId is string => modelId !== null);
  return buildDictationInfo(DEMO_DICTATION_HARDWARE, config, installed);
}

/** What Settings, Knowledge Graph reads, summed over the maps of the sample install's projects. */
function knowledgeGraphStatus(): KnowledgeGraphStatus {
  const summed = sumIndexCounts(Object.values(DEMO_KNOWLEDGE_GRAPH.projects).map((project) => project.index));
  const model = resolveEmbeddingModel(DEFAULT_CONFIG.knowledgeGraph?.localModel);
  return {
    indexingEnabled: true,
    semantic: 'hybrid',
    model: {
      id: model.id,
      displayName: model.displayName,
      tier: model.tier,
      approxSizeMb: model.approxSizeMb,
      dimensions: model.dimensions,
      state: 'ready',
    },
    summaries: summaryStatusOf(summed.summaries, null),
    sources: {
      conversations: sourceStatusOf(summed, 'conversation', true, null) ?? NO_SOURCE,
      tasks: sourceStatusOf(summed, 'task', true, null) ?? NO_SOURCE,
      commits: sourceStatusOf(summed, 'commit', true, null) ?? NO_SOURCE,
    },
  };
}

/** Each JSON file of this folder that this script writes, with what belongs in it. */
export function computedAnswers(): Record<string, unknown> {
  return {
    'default-config.json': DEFAULT_CONFIG,
    'sample-answers.json': {
      claudeModelFields: buildModelCapabilityFields(CLAUDE_MODELS, CLAUDE_ALIASES),
      archivedModelNames: archivedModelNames(),
      dictationInfo: dictationInfo(),
      knowledgeGraphStatus: knowledgeGraphStatus(),
    },
    'completed-task-report.json': assembleTaskReport(demoCompletedTaskReportInput()),
  };
}

if (process.argv[2] === '--write') {
  for (const [name, value] of Object.entries(computedAnswers())) {
    fs.writeFileSync(path.join(process.cwd(), 'demo', 'from-app', name), `${JSON.stringify(value, null, 2)}\n`);
    console.log(`wrote demo/from-app/${name}`);
  }
}
