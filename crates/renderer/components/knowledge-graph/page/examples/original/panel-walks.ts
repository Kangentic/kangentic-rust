/** What is clicked and typed on the panels beside the map, each by itself. */
import type { Step, Walk } from '../../../../../../../scripts/port-walk';
import { clustering, node, projection, snapshot } from '../../fixtures/record/graph-data';
import { NOON, controlsCase, corpus, fullIndex, projects, ready, regions, summaries } from '../../fixtures/record/panel-cases';
import type { ControlsCase } from '../../fixtures/record/panel-cases';

const TIP: Step = { wait: 500 };
const tip = (on: string): Step[] => [{ moveOn: on }, TIP];
const click = (...names: string[]): Step[] => names.map((name) => ({ click: `knowledge-graph-${name}` }));

const controls = (name: string, given: ControlsCase, steps: Step[], width = 700): Walk =>
  ({ name: `controls ${name}`, draw: 'controls', width, moves: true, props: { given: controlsCase(given) }, state: ready, steps });

const detail = (name: string, given: Record<string, unknown>, steps: Step[], more: Partial<Walk> = {}): Walk => ({
  name: `detail ${name}`, draw: 'detail', width: 320, props: { given: { node: node('a', { taskId: 't1' }), cluster: null, neighbors: [], ...given }, has: ['explore', 'back'] },
  state: { graph: { snapshot: snapshot('p1', projection('p', 3, 2)) } }, steps, ...more,
});
const close = [node('b', { title: 'Second <b>', lastActivityMs: NOON }), node('c', { title: null })].map((near, index) => ({ index: index + 1, node: near, similarity: 0.91234 - index / 10 }));

const picker = (name: string, props: Record<string, unknown>, steps: Step[]): Walk =>
  ({ name: `picker ${name}`, draw: 'picker', width: 240, moves: true, props: { projects, openProjectId: 'p1', selectedIds: ['p1'], pendingIds: [], ...props }, steps });

const writing = fullIndex({
  corpora: [corpus('conversation', 1005, 1000, 405), corpus('task', 706, 2400, 2400), corpus('code', 1488, 12186, 4874)],
  summaries: summaries({ written: 300, finishedTasks: 412, state: 'writing' }),
});

export const panelWalks: Walk[] = [
  controls('filter', { hasPicker: true }, [
    ...tip('knowledge-graph-filter-since-30d'), ...click('filter-since-30d', 'filter-outcome-done', 'filter-outcome-active', 'filter-since-90d', 'filter-since-any', 'filter-outcome-any'),
    { focus: 'knowledge-graph-filter-since-any' }, { key: 'ArrowRight' }, { key: 'ArrowLeft' }, ...click('filter-toggle', 'filter-toggle'),
  ]),
  controls('filter that cannot narrow', { facetAvailability: { since: false, outcomes: [], presentOutcomes: ['done'] } }, [
    ...tip('knowledge-graph-filter-since-30d'), ...tip('knowledge-graph-filter-outcome-done'), ...tip('knowledge-graph-filter-outcome-active'), ...click('filter-since-30d', 'filter-outcome-active'),
  ]),
  controls('regions', { hidden: [2] }, [
    ...tip('knowledge-graph-region-row'), { click: 'knowledge-graph-region-row' }, ...tip('knowledge-graph-region-row@1'), { click: 'knowledge-graph-region-row@2' }, ...click('regions-none', 'regions-all'),
    { click: 'text:Fine' }, ...tip('text:Coarse'), { click: 'text:Coarse' }, ...click('regions-toggle', 'regions-toggle'),
  ]),
  controls('many regions', { regions: regions(30, (at) => (at < 13 ? 'Alpha' : 'Beta')) }, [
    { scroll: ['knowledge-graph-region-list', 200] }, { focus: 'knowledge-graph-region-filter' }, { type: 'ION <2' }, { click: 'knowledge-graph-region-row@1' }, ...click('regions-none', 'region-filter-clear'),
    { focus: 'knowledge-graph-region-filter' }, { type: ' nowhere ' }, ...click('regions-all', 'regions-toggle', 'regions-toggle'),
  ]),
  controls('display', { availableColorModes: ['cluster', 'recency', 'outcome', 'size', 'duration', 'cost'] }, [
    { choose: ['knowledge-graph-color-mode', 'cost'] }, { choose: ['knowledge-graph-color-mode', 'outcome'] }, ...['labels', 'titles', 'edges'].map((name): Step => ({ click: `css:[data-testid="knowledge-graph-toggle-${name}"] button:last-child` })),
    ...click('controls-toggle', 'controls-toggle'),
  ]),
  controls('index', { index: writing }, [
    ...tip('knowledge-graph-index-toggle'), ...click('index-toggle'), { scroll: ['knowledge-graph-index-panel', 60] }, { key: 'Escape' }, ...click('index-toggle'), { press: 'page' }, ...click('index-toggle'),
    { press: 'knowledge-graph-controls-toggle' }, ...click('index-toggle', 'index-settings', 'index-toggle'), { set: { config: { knowledgeGraph: { taskSummaries: false, sourceCode: false } } } },
    { set: { agentList: [] } }, { set: { config: { knowledgeGraph: { taskSummaries: true, sourceCode: true } } } },
  ]),
  controls('index with no settings', { hasSettings: false, semanticAvailable: false }, click('index-toggle', 'index-toggle')),
  detail('moves', { neighbors: close, cluster: clustering('balanced', 1).regions[0], backTarget: { kind: 'conversation', title: 'Before' } }, [
    ...tip('knowledge-graph-neighbor'), { click: 'knowledge-graph-neighbor@1' }, ...tip('knowledge-graph-explore-from'), ...click('explore-from', 'detail-back'),
  ]),
  detail('summary', { neighbors: close }, [
    { wait: 100 }, { answers: { 'knowledgeGraph.taskSummary': { ok: 'What the second did.', after: 200 } } }, { set: { given: { node: node('b', { taskId: 't2' }), cluster: null, neighbors: [] } } }, { wait: 60 },
    { wait: 300 }, { answers: { 'knowledgeGraph.taskSummary': { error: 'no summary' } } }, { set: { given: { node: node('c', { taskId: 't3' }), cluster: null, neighbors: [] } } }, { wait: 60 },
    { set: { given: { node: node('d'), cluster: null, neighbors: [] } } }, { set: { given: { node: node('e', { taskId: 't4' }), cluster: null, neighbors: [], nodeProjectId: 'p9' } } },
  ], { answers: { 'knowledgeGraph.taskSummary': { ok: 'What the task set out to do, and did.' } } }),
  detail('late summary', {}, [
    { set: { given: { node: node('b', { taskId: 't2' }), cluster: null, neighbors: [] } } }, { wait: 400 },
  ], { answers: { 'knowledgeGraph.taskSummary': { ok: 'Of whichever asked.', after: 200 } } }),
  detail('cannot open', { node: node('a', { sessionId: '' }) }, [...tip('knowledge-graph-open-conversation'), ...click('open-conversation'), ...tip('knowledge-graph-explore-from')]),
  detail('open', {}, [...tip('knowledge-graph-open-conversation'), ...click('open-conversation')]),
  picker('picks', { pendingIds: ['p3'] }, [
    { click: 'knowledge-graph-projects' }, { click: 'knowledge-graph-projects-row@1' }, ...tip('knowledge-graph-projects-row-unselectable'), { click: 'knowledge-graph-projects-row' }, { click: 'knowledge-graph-projects-none' },
    { click: 'knowledge-graph-projects-all' }, { key: 'Escape' }, { click: 'knowledge-graph-projects' }, { press: 'page' },
  ]),
  picker('finds', { selectedIds: ['p1', 'p3'] }, [
    { click: 'knowledge-graph-projects' }, { focus: 'knowledge-graph-projects-search' }, { type: 'THI' }, { click: 'knowledge-graph-projects-row' }, { focus: 'knowledge-graph-projects-search' }, { type: 'x' }, { key: 'Escape' },
  ]),
];
