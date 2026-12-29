/** Scenarios for the backlog, the dictation, the monitor and the Usage page. */
import type { Data, Part, Scenario, Step } from './stage';
import { opened } from './projects';
import { main } from './window';
import { useBacklogStore } from '../../../../../../src/renderer/stores/backlog-store';
import { useDictationStore } from '../../../../../../src/renderer/stores/dictation-store';
import { useMonitorStore } from '../../../../../../src/renderer/stores/monitor-store';
import { resolveCostKnown, useUsageDashboardStore } from '../../../../../../src/renderer/stores/usage-dashboard-store';
import { peekReasonStart, resetReasonStarts } from '../../../../../../src/renderer/utils/activity-reason-start';

export const pageStores: Record<string, Part> = {
  backlog: {
    store: useBacklogStore,
    rows: { items: 'id' },
  },
  dictation: { store: useDictationStore },
  monitor: {
    store: useMonitorStore,
    rows: { rows: 'sessionId' },
    actions: { reasonStart: peekReasonStart as never },
    reset: resetReasonStarts,
  },
  usageDashboard: {
    store: useUsageDashboardStore,
    ordered: ['cache'],
    actions: {
      costKnown: (() => {
        const { activeKey, cache, error } = useUsageDashboardStore.getState();
        return resolveCostKnown(activeKey, cache, error);
      }) as never,
    },
  },
};

const item = (id: string, more: Data = {}): Data => ({
  id, title: `Item ${id}`, description: '', priority: 0, labels: [], position: 0, assignee: null, due_date: null, item_type: null, external_id: null,
  external_source: null, external_url: null, sync_status: null, external_metadata: null, attachment_count: 0,
  created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z', ...more,
});
const items = ['a', 'b', 'c', 'd'].map((id, position) => item(id, { position }));
const backlogOf = (...given: unknown[]): Step => ({ answer: 'backlog.list', value: given });
const onBacklog = (action: string, ...given: unknown[]): Step => ({ do: `backlog.${action}`, with: given });
const filled: Step[] = [onBacklog('loadBacklog'), backlogOf(...items)];

const backlog: Scenario[] = [
  {
    about: 'the list is read, and cannot be read',
    steps: [
      onBacklog('loadBacklog'), { fail: 'backlog.list' },
      onBacklog('loadBacklog'), backlogOf(...items),
      onBacklog('loadBacklog'), { fail: 'backlog.list', message: 'Error: database is locked' },
      onBacklog('loadBacklog'), backlogOf(),
    ],
  },
  {
    about: 'an item is added, changed and deleted',
    before: filled,
    steps: [
      onBacklog('createItem', { title: 'New', labels: ['bug'] }), { answer: 'backlog.create', value: item('new', { labels: ['bug'] }) },
      onBacklog('createItem', { title: '' }), { fail: 'backlog.create', message: 'Error: no title' },
      onBacklog('updateItem', { id: 'b', title: 'Bee' }), { answer: 'backlog.update', value: item('b', { title: 'Bee' }) },
      onBacklog('updateItem', { id: 'gone', title: 'x' }), { answer: 'backlog.update', value: item('gone') },
      onBacklog('updateItem', { id: 'b', title: '' }), { fail: 'backlog.update', message: 'Error: no title' },
      onBacklog('toggleSelected', 'a'), onBacklog('toggleSelected', 'b'),
      onBacklog('deleteItem', 'b'), { answer: 'backlog.delete' },
      onBacklog('deleteItem', 'c'), { answer: 'backlog.delete' },
      onBacklog('deleteItem', 'a'), { fail: 'backlog.delete', message: 'Error: busy' },
      onBacklog('bulkDelete', ['a', 'new', 'gone']), { fail: 'backlog.bulkDelete', message: 'Error: busy' },
      onBacklog('bulkDelete', ['a', 'new', 'gone']), { answer: 'backlog.bulkDelete' },
    ],
  },
  {
    about: 'items are put in order',
    before: filled,
    steps: [
      { wait: 1500 },
      onBacklog('reorderItems', ['c', 'a', 'b', 'd'], 'c'), { answer: 'backlog.reorder' },
      onBacklog('reorderItems', ['b', 'missing', 'a', 'b']), { fail: 'backlog.reorder', message: 'Error: busy' }, backlogOf(...items),
      onBacklog('reorderItems', ['d', 'c', 'b', 'a'], 'missing'), { answer: 'backlog.reorder' },
    ],
  },
  {
    about: 'items go to the board',
    before: filled,
    steps: [
      onBacklog('toggleSelected', 'a'),
      onBacklog('promoteItems', ['a', 'c', 'gone'], 'lane-1'), { answer: 'backlog.promote', value: [] },
      onBacklog('promoteItems', ['b'], 'lane-1'), onBacklog('createItem', { title: 'New' }), { answer: 'backlog.create', value: item('new') },
      { fail: 'backlog.promote', message: 'Error: the column is gone' },
      { wait: 10_000 },
    ],
  },
  {
    about: 'a task comes from the board',
    before: opened(),
    steps: [
      onBacklog('demoteTask', { taskId: 't1' }), { answer: 'backlog.demote', value: item('one') },
      onBacklog('demoteTask', { taskId: 't2', priority: 2, labels: ['bug'] }, 'beta'), { answer: 'backlog.demote', value: item('two') },
      onBacklog('demoteTask', { taskId: 't3' }, null), { fail: 'backlog.demote', message: 'Error: demote failed' },
    ],
  },
  { about: 'a task comes from the board of no project', before: opened([], null), steps: [onBacklog('demoteTask', { taskId: 't1' }), { answer: 'backlog.demote', value: item('one') }] },
  {
    about: 'labels change',
    before: filled,
    steps: [
      onBacklog('renameLabel', 'bug', 'defect'), { answer: 'backlog.renameLabel', value: 2 }, backlogOf(...items),
      onBacklog('renameLabel', 'bug', ''), { fail: 'backlog.renameLabel', message: 'Error: empty' },
      onBacklog('deleteLabel', 'defect'), { answer: 'backlog.deleteLabel', value: 2 }, backlogOf(),
      onBacklog('deleteLabel', 'defect'), { fail: 'backlog.deleteLabel', message: 'Error: gone' },
    ],
  },
  {
    about: 'items are picked and filtered',
    steps: [
      onBacklog('toggleSelected', 'a'), onBacklog('toggleSelected', 'b'), onBacklog('toggleSelected', 'a'),
      onBacklog('selectAll', ['c', 'b', 'c']), onBacklog('selectAll', ['c']), onBacklog('selectAll', []), onBacklog('selectAll', ['a']), onBacklog('clearSelection'),
      onBacklog('toggleBacklogPriorityFilter', 2), onBacklog('toggleBacklogPriorityFilter', 0), onBacklog('toggleBacklogPriorityFilter', 2),
      onBacklog('toggleBacklogLabelFilter', 'bug'), onBacklog('toggleBacklogLabelFilter', 'größe'), onBacklog('toggleBacklogLabelFilter', 'bug'),
      onBacklog('clearBacklogFilters'),
    ],
  },
  {
    about: 'items are put in order again before the first order is saved',
    before: filled,
    steps: [
      { wait: 1500 },
      onBacklog('reorderItems', ['c', 'a', 'b', 'd'], 'c'), { wait: 100 }, onBacklog('reorderItems', ['d', 'c', 'a', 'b'], 'd'), { answer: 'backlog.reorder' }, { answer: 'backlog.reorder' },
    ],
  },
];

const element = 'an element';
const dictating = (action: string, ...given: unknown[]): Step => ({ do: `dictation.${action}`, with: given });
const progress = { modelId: 'small', status: 'downloading', downloadedBytes: 10, totalBytes: 100 };
const dictation: Scenario[] = [
  {
    about: 'a dictation goes to a terminal',
    steps: [
      dictating('setModelProgress', progress),
      dictating('beginRecording', 'd1', { sessionId: 's1', kind: 'terminal', willSubmit: true, concealed: true }),
      dictating('setPartial', 'hello'), dictating('reveal'), dictating('reveal'), dictating('setFinalizing'), dictating('reset'), dictating('reset'),
    ],
  },
  {
    about: 'a dictation goes to a field, and another cannot start',
    steps: [
      dictating('beginRecording', 'd1', { sessionId: null, kind: 'input', element, refusal: 'password', concealed: true }),
      dictating('setPartial', 'grüße 🙂'), dictating('setError', 'No microphone is available.'),
      dictating('beginRecording', 'd2', { sessionId: null, kind: 'input', contentEditableElement: element, guestRect: { webview: element, rect: { left: 1.5, top: 2, width: 30, height: 4 } }, concealed: true }),
      dictating('setPartial', 'text'), dictating('setBusy', 's2'), dictating('setBusyInOtherWindow'),
      dictating('beginRecording', 'd3', { sessionId: null, kind: null }), dictating('setBusyInOtherWindow'), dictating('setError', ''), dictating('reset'),
    ],
  },
  {
    about: 'a hidden dictation ends, and one that would send cannot go on',
    steps: [
      dictating('beginRecording', 'd1', { sessionId: 's1', kind: 'terminal', concealed: true }), dictating('setFinalizing'),
      dictating('beginRecording', 'd2', { sessionId: null, kind: 'input', element, refusal: 'password', willSubmit: true }), dictating('setError', 'x'),
      dictating('beginRecording', 'd3', { sessionId: null, kind: 'input', element, refusal: 'password', willSubmit: true }), dictating('setBusy', 's2'),
      dictating('beginRecording', 'd4', { sessionId: null, kind: 'input', element, refusal: 'password', willSubmit: true }), dictating('setBusyInOtherWindow'),
    ],
  },
];

const row = (sessionId: string, more: Data = {}): Data => ({
  sessionId, projectId: 'alpha', projectName: 'Alpha', taskId: `task-${sessionId}`, taskTitle: 'Fix', outputPeek: ['running'], description: null, displayId: 142, columnName: 'Tests',
  commandTerminalBranch: null, automationsDisabled: false, workflow: { id: 'w1', title: 'Harden', colorSlot: 3 }, track: { steps: [step()], ends: { todo: { swimlaneId: 'l0', name: 'To Do', color: null, icon: null }, done: null }, place: 'working' },
  modelReported: true, startBlockedReason: null, suspendedBy: null, browserRunning: false, priority: 0, labels: ['bug'], prUrl: null, prNumber: null, prState: null, prMergeReadiness: null,
  agentName: 'claude', modelDisplayName: null, effort: null, permissionMode: null, startedAt: '2026-01-01T00:00:00.000Z', exitedAt: null, status: 'running', activity: 'thinking',
  activityReason: null, lastEvent: { type: 'tool_start', detail: 'npm test' }, contextPercent: 42, isolated: false, isCommandTerminal: false, ...more,
});
const step = (more: Data = {}): Data => ({ swimlaneId: 'l1', name: 'Executing', color: null, icon: null, state: 'current', finishedAt: null, wait: null, ...more });
const track = (more: Data): Data => ({ track: { steps: [step(more)], ends: null, place: 'working' } });
const bash = { kind: 'tool', pendingCount: 1, currentTool: 'Bash' };
const read = { kind: 'tool', pendingCount: 1, currentTool: 'Read' };
const snapshot = (...rows: Data[]): Data => ({ rows, generatedAt: '2026-05-01T08:00:00.000Z' });
const onMonitor = (action: string, ...given: unknown[]): Step => ({ do: `monitor.${action}`, with: given });
const shows = (...rows: Data[]): Step => onMonitor('applySnapshot', snapshot(...rows));
/** Lets the view be saved, so that no timer is left for the next scenario. */
const saved: Step[] = [{ wait: 500 }, { answer: 'config.set', value: { persisted: true } }];
const monitor: Scenario[] = [
  {
    about: 'the monitor opens and closes',
    steps: [
      onMonitor('toggle'), { answer: 'monitor.subscribe', value: snapshot(row('a')) },
      onMonitor('toggle'), { fail: 'monitor.unsubscribe' },
      onMonitor('open'), { fail: 'monitor.subscribe' }, onMonitor('close'), { answer: 'monitor.unsubscribe' },
    ],
  },
  {
    about: 'a snapshot is read once for all who ask',
    steps: [
      onMonitor('loadSnapshot'), onMonitor('loadSnapshot'), { fail: 'monitor.getSnapshot' },
      onMonitor('loadSnapshot'), { answer: 'monitor.getSnapshot', value: snapshot() },
      onMonitor('loadSnapshot'), { fail: 'monitor.getSnapshot', message: 'Error: busy' },
    ],
  },
  {
    about: 'the newest read wins',
    steps: [
      onMonitor('attach'), onMonitor('loadSnapshot'), { answer: 'monitor.getSnapshot', value: snapshot(row('new')) }, { answer: 'monitor.subscribe', value: snapshot(row('old')) },
      onMonitor('loadSnapshot'), onMonitor('attach'), { answer: 'monitor.subscribe', value: snapshot(row('newer')) }, { answer: 'monitor.getSnapshot', value: snapshot(row('old')) },
    ],
  },
  {
    about: 'a row that did not change stays the same row',
    steps: [
      shows(), shows(), shows(row('a'), row('b')), shows(row('a'), row('b')), shows(row('b'), row('a')), shows(row('b'), row('a', { activity: 'idle' })), shows(row('a', { activity: 'idle' })),
      shows(row('a', { labels: ['bug', 'ui'] })), shows(row('a', track({}))), shows(row('a', track({}))), shows(row('a', track({ name: 'Review' }))),
      shows(row('a', track({ plan: null }))), shows(row('a', track({ plan: null }))),
      shows(row('a', track({ plan: { canApprove: true, agentName: 'Claude Code' } }))), shows(row('a', track({ plan: { canApprove: true, agentName: 'Claude Code' } }))),
      shows(row('a'), row('c')), shows(),
    ],
  },
  {
    about: 'activity and last lines come between the snapshots',
    steps: [
      shows(row('a', { activityReason: bash }), row('b')), { wait: 1000 },
      onMonitor('applyActivity', 'b', 'thinking', read), onMonitor('applyActivity', 'gone', 'thinking', read), onMonitor('applyActivity', 'b', 'idle', null),
      onMonitor('applyActivity', 'a', 'thinking', { ...bash, pendingCount: 3 }),
      onMonitor('reasonStart', 'a', bash), onMonitor('reasonStart', 'a', read), onMonitor('reasonStart', 'b', read), onMonitor('reasonStart', 'gone', read),
      onMonitor('applyPeeks', { a: ['one'], b: ['two', 'three'] }), onMonitor('applyPeeks', { a: ['one'], b: ['running'], gone: ['x'] }), onMonitor('applyPeeks', { a: ['one'] }), onMonitor('applyPeeks', { gone: [] }), onMonitor('applyPeeks', { a: [] }),
      shows(row('b')), onMonitor('reasonStart', 'a', bash),
    ],
  },
  {
    about: 'the view changes and is saved once',
    steps: [
      onMonitor('setView', { textFilter: 'a' }), { wait: 399 }, onMonitor('setView', { textFilter: 'ab', layout: 'list' }), { wait: 399 }, { wait: 1 }, { answer: 'config.set', value: { persisted: true } },
      onMonitor('setView', {}), { wait: 400 }, { fail: 'config.set' },
    ],
  },
  {
    about: 'a project with no session leaves the filter',
    steps: [
      onMonitor('hydrateView', { projectFilter: ['alpha', 'gone'] }), shows(), shows(row('a')), ...saved, shows(row('a')), shows(row('a'), row('b')),
      shows(row('a', { projectId: 'beta' })), ...saved,
    ],
  },
  {
    about: 'a saved view is taken in',
    steps: [
      onMonitor('hydrateView', { layout: 'table' }), onMonitor('hydrateView'), onMonitor('hydrateView', { layout: 'compact', sort: 'recently-started', groupBy: 'state', textFilter: 'fix' }),
      onMonitor('hydrateView', { liveOnly: false, layout: 'grid', groupBy: 'flat', sort: 'attention' }), onMonitor('hydrateView', { projectFilter: ['a', 'a', 'b', 42], stateFilter: ['finished'] }),
      onMonitor('hydrateView', { projectFilter: 'a', liveOnly: true }),
    ],
  },
  {
    about: 'the older of two first reads is answered first',
    steps: [onMonitor('attach'), onMonitor('loadSnapshot'), { answer: 'monitor.subscribe', value: snapshot(row('old')) }, { answer: 'monitor.getSnapshot', value: snapshot(row('new')) }],
  },
];

const kpis = (costKnown: boolean): Data => ({
  totalCostUsd: 1.5, costKnown, ...Object.fromEntries([
    'totalInputTokens', 'totalOutputTokens', 'totalTokens', 'sessionCount', 'toolCallCount', 'linesAdded', 'linesRemoved', 'filesChanged', 'compactionCount', 'totalDurationMs', 'activeMs', 'waitingMs',
    'activeSessionsCovered', 'turnInputTokens', 'turnOutputTokens', 'cacheCreationTokens', 'cacheReadTokens', 'subagentInputTokens', 'subagentOutputTokens', 'subagentCacheCreationTokens',
    'subagentCacheReadTokens', 'subagentTurnCount', 'subagentCount', 'subagentNestedCount',
  ].map((key) => [key, 0])), burnRateTokensPerHour: null, burnRateUsdPerHour: null,
});
const stats = (generatedAtMs: number, costKnown = true, more: Data = {}): Data => ({
  scope: { kind: 'all' }, period: 'live', rangeStartMs: 0, rangeEndMs: 1, bucketSizeMs: 1, costBucketSizeMs: 1, generatedAtMs, kpis: kpis(costKnown), previousKpis: null,
  tokenSeries: [], costSeries: [], byModel: [], byAgent: [], byEffort: [], bySubagentType: [], subagentBlindAgents: [], liveLedgerBaseline: { costUsd: 0 }, earliestTurnMs: null, ...more,
});
const onUsage = (action: string, ...given: unknown[]): Step => ({ do: `usageDashboard.${action}`, with: given });
const load = (options?: Data): Step => ({ do: 'usageDashboard.loadDashboardStats', with: options ? [options] : [] });
const figures = (value: unknown, nth?: number): Step => ({ answer: 'usage.getDashboardStats', value, nth });
const noFigures = (message?: string): Step => ({ fail: 'usage.getDashboardStats', message });
const restarting = stats(0, true, { indexRestarting: true });
const costKnown = onUsage('costKnown');
const week = onUsage('setPeriod', 'week');
const live = onUsage('setPeriod', 'live');
const close = onUsage('close');

const usage: Scenario[] = [
  {
    about: 'the page opens on the open project, and then on all',
    before: opened(),
    steps: [
      load(), costKnown, onUsage('toggle'), onUsage('open'), costKnown, figures(stats(1, false)), costKnown, onUsage('setScopeKind', 'project'), onUsage('setScopeKind', 'all'), costKnown, figures(stats(2)), costKnown,
      onUsage('setViewedProject', 'beta'), figures(stats(3, false)), onUsage('setViewedProject', 'alpha'), onUsage('setViewedProject', null), onUsage('setMetric', 'tokens'), onUsage('toggle'), load(),
    ],
  },
  {
    about: 'fresh numbers are not read again',
    steps: [
      onUsage('open'), figures(stats(1)), load(), { wait: 14_999 }, load(), { wait: 1 }, load(), load({ force: true }), figures(stats(2)), load({ force: true }), noFigures(), costKnown, load({ force: true }), figures(stats(3)), close,
    ],
  },
  {
    about: 'a day, a window and another project',
    before: opened(),
    steps: [
      onUsage('open'), figures(stats(1)), live, onUsage('setDrill', { dayStartMs: 1750000000000 }), figures(stats(2)), onUsage('setDrill', null), onUsage('setDrill', { dayStartMs: 0 }), live, figures(stats(3)),
      onUsage('setCustomWindow', { sinceMs: 100, untilMs: 200 }), figures(stats(4)), live, onUsage('setCustomWindow', null), onUsage('setViewedProject', 'beta'), figures(stats(5)),
      onUsage('onProjectSwitched'), figures(stats(6)), close, onUsage('onProjectSwitched'),
    ],
  },
  {
    about: 'the page is read ahead',
    steps: [onUsage('prefetch'), figures(stats(1)), onUsage('prefetch'), { wait: 5000 }, onUsage('prefetch'), { wait: 10_000 }, onUsage('prefetch'), figures(stats(2))],
  },
  {
    about: 'the index starts again',
    steps: [
      onUsage('open'), figures(restarting), costKnown, load({ force: true }), figures(restarting), week, figures(stats(1)), live, figures(restarting), week, live, figures(stats(2)), load({ force: true }), figures(restarting),
      load({ force: true }), noFigures('Error: the index is busy'), close,
    ],
  },
  {
    about: 'an answer comes after the person went on',
    steps: [
      onUsage('open'), week, figures(restarting), figures(stats(1)), live, load({ force: true }), week, figures(stats(2)),
      onUsage('setPeriod', 'month'), week, noFigures('Error: late'), onUsage('setPeriod', 'month'), onUsage('setPeriod', 'today'), figures(restarting, 1), noFigures('Error: late'),
      onUsage('setPeriod', 'month'), close, figures(stats(4)),
    ],
  },
  {
    about: 'the page follows the settings until somebody chooses',
    settings: { usageStatsPeriod: 'live' },
    steps: [
      { do: 'config.loadConfig' }, { settings: { usageStatsPeriod: 'week' } }, onUsage('open'), figures(stats(1)), { do: 'config.loadConfig' }, { settings: { usageStatsPeriod: 'week', usageStatsScope: 'all' } },
      { do: 'config.loadConfig' }, { settings: { usageStatsPeriod: 'month', usageStatsScope: 'all' } }, figures(stats(2)), onUsage('setPeriod', 'all'), figures(stats(3)), { do: 'config.loadConfig' }, { settings: { usageStatsPeriod: 'today' } }, close,
    ],
  },
  {
    about: 'the settings hold a period of a newer version',
    settings: { usageStatsPeriod: 'live' },
    steps: [{ do: 'config.loadConfig' }, { settings: { usageStatsPeriod: 'decade' } }, onUsage('open'), figures(stats(1)), costKnown, week, figures(stats(2)), close],
  },
  {
    about: 'twenty numbers are kept',
    steps: [
      onUsage('open'), figures(stats(0)),
      ...Array.from({ length: 21 }, (_, index) => [onUsage('setDrill', { dayStartMs: index + 1 }), figures(stats(index + 1)), ...(index === 5 ? [onUsage('setDrill', { dayStartMs: 1 }), load({ force: true }), figures(stats(99))] : [])]).flat(),
      onUsage('setDrill', null), figures(stats(100)), close,
    ],
  },
  { about: 'whether the cost is known when nothing was ever read', steps: [costKnown, onUsage('open'), costKnown, noFigures('Error: busy'), costKnown, close] },
  {
    about: 'whether the cost is known goes by the numbers read last',
    steps: [
      onUsage('open'), figures(stats(1, false)), week, figures(stats(2)), costKnown, live, costKnown, load({ force: true }), figures(stats(3, false)),
      onUsage('setPeriod', 'month'), costKnown, figures(stats(4)), costKnown, close,
    ],
  },
];

export const pageScenarios = { backlog, dictation, monitor, 'usage-dashboard': usage };
