// The panels beside the map: what their lines say, and what each draws first.
import { createElement } from 'react';
import type { ComponentProps, ReactElement } from 'react';
import { Brain } from 'lucide-react';
import { pieces } from '../../../../dialogs/forms/fixtures/record/pieces';
import { buildProgressRow, indexMapLines, indexSourceLines } from '../../../../../../../src/renderer/components/knowledge-graph/index-panel-lines';
import type { IndexSourceLinesInput } from '../../../../../../../src/renderer/components/knowledge-graph/index-panel-lines';
import { KnowledgeGraphControls } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import type { KnowledgeGraphControlsProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import { KnowledgeGraphNoMap } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNoMap';
import type { KnowledgeGraphNoMapProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNoMap';
import { KnowledgeGraphNodeDetail } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNodeDetail';
import type { KnowledgeGraphNodeDetailProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNodeDetail';
import { KnowledgeGraphProjectsPicker } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphProjectsPicker';
import { CenteredNotice, KnowledgeGraphReadingNotice } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphReadingNotice';
import { KnowledgeGraphSourceRows } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphSourceRows';
import { SPINNER_WAIT_MS, beginSpinnerWait, endSpinnerWait } from '../../../../../../../src/renderer/utils/spinner-wait';
import { useIndexSourceLines } from '../../../../../../../src/renderer/components/knowledge-graph/use-index-source-lines';
import type { CardSourceLineProps } from '../../../../../../../src/renderer/components/settings/settings-card';
import type { KnowledgeGraphProjectSummary, KnowledgeGraphRelatedTask, KnowledgeGraphSummaryCounts } from '../../../../../../../src/shared/types';
import { bucket, clustering, coverage, node } from './graph-data';
import { NOON, agent, controlsCase, corpus, full, fullIndex, many, projects, ready, regions, related, summaries } from './panel-cases';
import type { ControlsCase } from './panel-cases';
import { empty, fill, type Data } from './fill';

/** Every field of a line, with what the list takes for one that is not there. */
const plain = ({ label, info, value, tone, problem, percent, progressLabel, requirement, testId }: CardSourceLineProps): object => ({
  label, info: info ?? null, value: value ?? null, tone: tone ?? 'neutral', problem: problem ?? null, percent: percent ?? null, progressLabel: progressLabel ?? null,
  requirement: requirement ?? null, testId: testId ?? null,
});

const lines = (given: Partial<IndexSourceLinesInput> = {}): [IndexSourceLinesInput] =>
  [{ index: fullIndex(), semanticAvailable: true, summariesOn: true, codeOn: true, requirements: { summaries: undefined, code: undefined }, ...given }];
const corpora = (...given: ReturnType<typeof corpus>[]): [IndexSourceLinesInput] => lines({ index: fullIndex({ corpora: given }) });
const written = (given: Partial<KnowledgeGraphSummaryCounts>, summariesOn = true): [IndexSourceLinesInput] => lines({ index: fullIndex({ summaries: summaries(given) }), summariesOn });

const nothing = () => {};
function controls({ hidden, since, outcome, hasPicker, hasSettings, ...plain }: Required<ControlsCase>): ReactElement {
  return createElement(KnowledgeGraphControls, {
    ...plain, facets: { hiddenRegions: new Set(hidden), since, outcome } as KnowledgeGraphControlsProps['facets'], onFacetsChange: nothing, onColorModeChange: nothing,
    onShowLabelsChange: nothing, onShowTitlesChange: nothing, onShowEdgesChange: nothing, onGranularityChange: nothing,
    ...(hasPicker && { projectsPicker: createElement('p', null, 'picker') }), ...(hasSettings && { onOpenSettings: nothing }),
  } as KnowledgeGraphControlsProps);
}

type NoMapCase = Omit<KnowledgeGraphNoMapProps, 'projectsPicker' | 'onOpenSettings'> & { hasPicker: boolean; hasSettings: boolean };
const noMap = (given: Partial<NoMapCase>): NoMapCase => ({ mode: 'pending', building: true, buildProgress: null, index: fullIndex(), hasPicker: false, hasSettings: true, ...given });

export const panels = (markup: (element: ReactElement) => string) => {
  const drawn = (element: ReactElement): string[] => pieces(markup(element));
  const drawnWith = (data: Data, element: ReactElement): string[] => { empty(); fill(data); return drawn(element); };
  return {
    'index-source-lines': {
      call: (input: IndexSourceLinesInput) => indexSourceLines(input).map(plain),
      inputs: [
        lines(), corpora(corpus('conversation', 1005, 1000, 405), corpus('code', 1488, 12186, 4874)), corpora(corpus('conversation', 10, 1000, 999)),
        lines({ index: fullIndex({ corpora: [corpus('conversation', 1005, 1000, 405)] }), semanticAvailable: false }),
        corpora(corpus('conversation', 0, 0, 0), corpus('task', 0, 0, 0), corpus('commit', 0, 0, 0, false), corpus('code', 0, 0, 0)), corpora(),
        lines({ index: fullIndex({ corpora: [corpus('code', 0, 0, 0)] }), codeOn: false }), lines({ codeOn: false }),
        lines({ requirements: { summaries: 'Needs a supported agent', code: 'Needs an agent' } }), lines({ requirements: { summaries: '', code: '' } }),
        written({ written: 300, finishedTasks: 412, state: 'writing' }), written({ written: 300, finishedTasks: 412 }), written({ written: 410, finishedTasks: 412, skipped: 2 }),
        written({ written: 300, finishedTasks: 412, state: 'retrying', retryInMs: 4 * 60_000 }), written({}, false), written({ written: 0, finishedTasks: 0 }), written({ written: 0, finishedTasks: 40 }, false),
        written({ choice: { agent: 'claude', model: 'claude-opus-5-5', effort: 'low' }, writtenWith: [{ agent: 'claude', model: 'claude-sonnet-5-5', effort: 'low', count: 674 }] }),
      ],
    },
    'index-map-lines': {
      call: (input: Parameters<typeof indexMapLines>[0]) => indexMapLines(input).map(plain),
      inputs: [
        [{ edgeCount: 3438, coverage: full, storageBytes: 412 * 1024 * 1024 }], [{ edgeCount: 1, coverage: coverage(), storageBytes: 0 }],
        [{ edgeCount: 0, coverage: coverage({ notYetIndexed: bucket(1200, 1), failed: bucket(3, 0, 'problem') }), storageBytes: 1 }],
      ],
    },
    'build-progress-row': {
      call: buildProgressRow,
      inputs: [
        [null], [{ pass: 1, stage: 'reading', percent: 41 }], [{ pass: 1, stage: 'placing', percent: 96.5 }], [{ pass: 1, stage: 'naming', percent: 140 }], [{ pass: 1, stage: 'naming', percent: -2 }],
      ],
    },
    // Read through the component's own hook, from what is chosen in Settings.
    'use-index-source-lines': {
      call: (data: Data, semanticAvailable: boolean) => {
        let seen: CardSourceLineProps[] = [];
        const Reader = () => { seen = useIndexSourceLines(fullIndex({ corpora: [corpus('conversation', 1005, 1000, 405)] }), semanticAvailable); return null; };
        drawnWith(data, createElement(Reader));
        return seen.map(plain);
      },
      inputs: [
        [{}, true], [ready, true], [ready, false], [{ ...ready, computer: { platform: 'darwin', arch: 'x64' } }, true], [{ ...ready, computer: { platform: 'darwin', arch: 'arm64' } }, true],
        ...[
          { enabled: false }, { agent: null, model: null }, { agent: '' }, { agent: 'codex' }, { model: null }, { taskSummaries: false, sourceCode: false }, { sourceCode: false },
        ].map((knowledgeGraph) => [{ ...ready, config: { knowledgeGraph: { ...(ready.config as { knowledgeGraph: object }).knowledgeGraph, ...knowledgeGraph } } }, true]),
        [{ ...ready, agentList: [] }, true], [{ ...ready, agentList: [agent('claude', { found: false })] }, true], [{ ...ready, agentList: [agent('claude', { supportsAnswerFromContext: false }), agent('codex')] }, true],
      ] as [Data, boolean][],
    },
    controls: {
      call: (given: Required<ControlsCase>) => drawnWith(ready, controls(given)),
      inputs: ([
        {}, { hasPicker: true, hasSettings: false, colorMode: 'recency', showLabels: false, showTitles: false, showEdges: false }, { colorMode: 'cost', availableColorModes: ['cluster'] },
        { colorMode: 'duration', availableColorModes: ['cost', 'duration', 'cluster'], since: '30d', outcome: 'done', hidden: [1, 3] }, { hidden: [0, 1, 2, 3], since: '90d', outcome: 'active', granularity: 'fine' },
        { facetAvailability: { since: false, outcomes: [], presentOutcomes: [] } }, { facetAvailability: { since: false, outcomes: [], presentOutcomes: ['done'] } },
        { facetAvailability: { since: true, outcomes: [], presentOutcomes: ['active'] } }, { facetAvailability: { since: true, outcomes: ['done'], presentOutcomes: ['done'] } },
        { regions: regions(1), availableGranularities: ['coarse', 'fine'], granularity: 'coarse' }, { regions: regions(1), availableGranularities: ['balanced'] }, { regions: [] }, { availableGranularities: [] },
        { regions: regions(11) }, { regions: regions(12), hidden: [4, 90] }, { regions: regions(6, (at) => (at < 3 ? 'Alpha' : 'Beta')) }, { regions: regions(3, () => 'Alpha') },
        { regions: regions(5, (at) => ['Alpha', undefined, 'Alpha', '', 'Alpha'][at]) },
      ] as ControlsCase[]).map((given): [Required<ControlsCase>] => [controlsCase(given)]),
    },
    'node-detail': {
      call: (given: Pick<KnowledgeGraphNodeDetailProps, 'node' | 'cluster' | 'neighbors' | 'backTarget'>, has: string[]) => drawnWith({}, createElement(KnowledgeGraphNodeDetail, {
        ...given, onSelectNeighbor: nothing, ...(has.includes('explore') && { onExploreFrom: nothing }), ...(has.includes('back') && { onBack: nothing }),
      })),
      inputs: ([
        [{ node: node('plain') }, []], [{ node: node('none', { title: null, sessionId: null as never }), backTarget: { kind: 'chat' } }, ['explore', 'back']],
        [{
          node: node('all', { title: '', agent: 'claude', model: 'claude-opus-4-6', effort: 'high', chunkCount: 1200, lastActivityMs: NOON }), cluster: clustering('balanced', 1).regions[0],
          neighbors: [node('a'), node('b', { title: null, lastActivityMs: NOON }), node('a', { title: 'Again <i>' })].map((close, index) => ({ index, node: close, similarity: [0.99996, 0.5, 1][index] })),
          backTarget: { kind: 'conversation', title: 'Fix {the} <login>' },
        }, ['explore', 'back']],
        [{ node: node('odd', { agent: '', model: 'o9', effort: '', lastActivityMs: 0, chunkCount: 1 }), backTarget: { kind: 'previous-conversation' } }, ['back']], [{ node: node('nowhere') }, ['back']],
      ] as [Partial<KnowledgeGraphNodeDetailProps>, string[]][]).map(([given, has]) => [{ cluster: null, neighbors: [], ...given }, has]) as [KnowledgeGraphNodeDetailProps, string[]][],
    },
    'projects-picker': {
      call: (given: KnowledgeGraphProjectSummary[], openProjectId: string | null, selectedIds: string[], pendingIds: string[]) =>
        drawn(createElement(KnowledgeGraphProjectsPicker, { projects: given, openProjectId, selectedIds, pendingIds, onChange: nothing })),
      inputs: [[projects, 'p1', ['p1'], []], [projects, 'p1', ['p1', 'p3'], ['p3']], [projects, null, [], []], [projects, 'p3', ['p3'], ['p3']], [[], null, [], []]] as [KnowledgeGraphProjectSummary[], string | null, string[], string[]][],
    },
    'source-rows': {
      call: (rows: KnowledgeGraphRelatedTask[], collapsed: boolean, closed: string[]) => drawn(createElement(KnowledgeGraphSourceRows, {
        rows, collapsed, onOpenTask: nothing, canOpenTask: (task) => !closed.includes(task.key), onReveal: nothing,
      } as ComponentProps<typeof KnowledgeGraphSourceRows>)),
      inputs: [
        [[], false, []], [[], true, []], [many(1), true, []], [many(7), true, []], [many(5), false, ['t2']], [many(6), false, []],
        [[related('conversation:x', { displayId: null, title: '' }), related('far', { projectName: 'Mobile <app>', displayId: 0 }), related('near', { projectName: '' })], false, []],
      ] as [KnowledgeGraphRelatedTask[], boolean, string[]][],
    },
    'no-map': {
      call: ({ hasPicker, hasSettings, ...plain }: NoMapCase, data: Data) => drawnWith(data, createElement(KnowledgeGraphNoMap, {
        ...plain, ...(hasPicker && { projectsPicker: createElement('p', null, 'picker') }), ...(hasSettings && { onOpenSettings: nothing }),
      })),
      inputs: ([
        [{}, ready], [{ hasPicker: true, hasSettings: false, buildProgress: { pass: 1, stage: 'placing', percent: 63 } }, ready], [{ building: false }, ready], [{ building: false, hasPicker: true }, ready], [{}, {}],
        [{ mode: 'off' }, {}], [{ mode: 'off', hasPicker: true, hasSettings: false }, {}], [{ mode: 'unsupported' }, { computer: { platform: 'darwin', arch: 'x64' } }], [{ mode: 'unsupported', hasPicker: true }, { computer: { platform: 'freebsd', arch: 'x64' } }],
      ] as [Partial<NoMapCase>, Data][]).map(([given, data]): [NoMapCase, Data] => [noMap(given), data]),
    },
    notices: {
      call: (name: string) => {
        if (name === 'centered') return drawn(createElement(CenteredNotice, { icon: createElement(Brain, { size: 22 }), title: 'A <title>', body: 'Its text.' }));
        // Another spinner of the same wait began this long ago.
        if (name === 'reading after a wait') beginSpinnerWait(performance.now() - SPINNER_WAIT_MS);
        const notice = drawn(createElement(KnowledgeGraphReadingNotice));
        if (name === 'reading after a wait') endSpinnerWait(0);
        return notice;
      },
      inputs: [['reading'], ['centered'], ['reading after a wait']],
    },
  };
};
