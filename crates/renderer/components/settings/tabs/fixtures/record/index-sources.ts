// Each function of index-sources.ts, with the cases of tests/unit/index-sources.test.ts and a few at the edges.
import {
  CODE_INFO, SUMMARIES_INFO, alwaysOnLine, codeLine, notYetIndexed, sourceRequirements, summariesLine, timeLeft,
} from '../../../../../../../src/renderer/components/settings/tabs/index-sources';
import { translateText } from '../../../../../../../src/renderer/i18n/translate';

const FUNCTIONS: Record<string, (...given: never[]) => unknown> = {
  timeLeft,
  notYetIndexed,
  sourceRequirements: (input: never) => {
    const { summaries, code } = sourceRequirements(input);
    return [summaries ?? null, code ?? null];
  },
  alwaysOnLine: (source: never, label: string) => alwaysOnLine(source ?? undefined, label),
  summariesLine: (on: boolean, summaries: never, requirement: string | null) => summariesLine(on, summaries ?? undefined, requirement ?? undefined),
  codeLine: (code: never, requirement: string | null) => codeLine(code ?? undefined, requirement ?? undefined),
  infos: () => [translateText(SUMMARIES_INFO), translateText(CODE_INFO)],
};

const sonnet = { agent: 'claude', model: 'claude-sonnet-5-5', effort: 'low' };
const opus = { agent: 'claude', model: 'claude-opus-5-5', effort: 'low' };
const SUMMARIES = {
  written: 0, finishedTasks: 674, skipped: 0, state: 'idle', retryInMs: null as number | null, minutesLeft: null as number | null,
  writtenWith: [] as object[], choice: sonnet as object | null, awaitingRewrite: 0,
};
const CODE = { state: 'estimate', files: 1488, passages: 12186, embedded: 0, minutesLeft: 28 as number | null };
const READY = { knowledgeGraphSupported: true, semanticEnabled: true, answerCapableAgents: 2, agentSetup: null as string | null, agentChosen: true };
const REWRITING = { ...SUMMARIES, state: 'writing', written: 674, choice: opus, awaitingRewrite: 554, minutesLeft: 3, writtenWith: [{ ...sonnet, count: 554 }, { ...opus, count: 120 }] };

const summaries = (on: boolean, more: object, requirement: string | null = null) => ['summariesLine', on, { ...SUMMARIES, ...more }, requirement];
const code = (more: object, requirement: string | null = null) => ['codeLine', { ...CODE, ...more }, requirement];

/** The original writes the fields of a line in more than one order, which nothing reads. */
const FIELDS = ['value', 'tone', 'problem', 'percent', 'progressLabel', 'requirement'];
const inOneOrder = (answer: unknown) => (answer && typeof answer === 'object' && !Array.isArray(answer)
  ? Object.fromEntries(FIELDS.filter((field) => field in answer).map((field) => [field, (answer as Record<string, unknown>)[field]])) : answer);

export const indexSources = {
  call: (name: string, ...given: never[]) => inOneOrder(FUNCTIONS[name](...given)),
  inputs: [
    ...[0, 0.4, 1.49, 1.5, 2.5, 3.2, 89, 89.9, 90, 104, 105, 150, 60_000].map((minutes) => ['timeLeft', minutes]),
    ...[
      {}, { knowledgeGraphSupported: false }, { semanticEnabled: false }, { answerCapableAgents: 0 }, { agentSetup: 'agent', agentChosen: false }, { agentSetup: 'agent' },
      { agentSetup: 'model' }, { agentChosen: false }, { semanticEnabled: false, answerCapableAgents: 0, agentSetup: 'agent', agentChosen: false },
      { knowledgeGraphSupported: false, semanticEnabled: false, answerCapableAgents: 0, agentSetup: 'agent', agentChosen: false }, { answerCapableAgents: 0, agentSetup: 'model', agentChosen: false },
    ].map((more) => ['sourceRequirements', { ...READY, ...more }]),
    ['notYetIndexed'], ['infos'],
    ...[
      null, { count: 1002, percent: null, minutesLeft: null }, { count: 1002, percent: 40, minutesLeft: 5 }, { count: 1002, percent: 40, minutesLeft: null },
      { count: 0, percent: null, minutesLeft: null }, { count: 0, percent: 0, minutesLeft: 0 },
    ].map((source) => ['alwaysOnLine', source, 'Tasks embedded']),
    ['summariesLine', true, null, null], ['summariesLine', false, null, 'Needs an agent'], summaries(true, {}, 'Needs an agent'), summaries(true, {}, ''),
    ...[{}, { finishedTasks: 1 }, { finishedTasks: 0 }, { written: 674 }, { written: 700 }].flatMap((more) => [summaries(false, more), summaries(true, more)]),
    summaries(true, { written: 148, state: 'writing', minutesLeft: 3 }), summaries(true, { written: 148, state: 'writing' }),
    summaries(true, { written: 674, writtenWith: [{ ...sonnet, count: 674 }] }), summaries(true, { written: 674, choice: opus, writtenWith: [{ ...sonnet, count: 674 }] }),
    summaries(true, { written: 674, choice: { ...sonnet, effort: null }, writtenWith: [{ ...sonnet, count: 674 }] }), summaries(true, { written: 674, choice: null, writtenWith: [{ ...sonnet, count: 674 }] }),
    summaries(true, { written: 674, writtenWith: [{ agent: 'codex', model: null, effort: null, count: 674 }] }), summaries(true, { finishedTasks: 0, state: 'retrying', retryInMs: 60_000 }),
    summaries(true, { ...REWRITING, awaitingRewrite: 700 }),
    summaries(true, REWRITING), summaries(true, { ...REWRITING, state: 'idle' }), summaries(true, { ...REWRITING, choice: null }), summaries(true, { ...REWRITING, writtenWith: [] }),
    ...[5 * 60_000, 60_000, 1, null, 90_000].map((retryInMs) => summaries(true, { written: 200, state: 'retrying', retryInMs })),
    summaries(true, { finishedTasks: 673, written: 670, skipped: 3 }), summaries(true, { finishedTasks: 412, written: 300 }), summaries(true, { finishedTasks: 1094, written: 997, skipped: 1008 }),
    ['codeLine', null, null], code({}, 'Needs an agent'), code({}), code({ files: 1 }), code({ state: 'reading', files: 0, passages: 0, minutesLeft: null }),
    code({ state: 'indexing', embedded: 4210, minutesLeft: 150 }), code({ state: 'indexing', passages: 0 }), code({ state: 'ready', embedded: 12186, minutesLeft: null }),
    code({ state: 'nothing-committed', files: 0, passages: 0, minutesLeft: null }),
  ] as [string, ...never[]][],
};
