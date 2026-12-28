// What the monitor is drawn with. Its list measures the page first, so a first drawing has no cards in it: those are drawn one by one.
import { DEFAULT_CONFIG } from '../../../../../../../src/shared/types';
import type { MonitorSessionRow, MonitorView } from '../../../../../../../src/shared/types';
import { PROJECT, ago, reasons, session } from '../../../../board/fixtures/record/scenarios';
import type { Scenario } from './draw';
import { finished, many, row } from './monitor';
import { base } from './scenarios';

type Changes = Omit<Partial<Scenario>, 'component'>;
type Row = Partial<MonitorSessionRow>;
const flags = [false, true];
const MINUTE = 60_000;
const VIEW: MonitorView = DEFAULT_CONFIG.monitor;

const card = (changes: Row = {}, { props, ...more }: Changes = {}): Scenario => base({
  component: 'MonitorCard', props: { row: row(changes), labelColors: { bug: '#ef4444' }, ...props }, ...more,
});
/** The card and the row of the list. */
const both = (changes: Row = {}, more: Changes = {}) => flags.map((dense) => card(changes, { ...more, props: { dense, ...more.props } }));
const settings = (config: object, changes: Row = {}) => both(changes, { config: { config } });

const step = (id: string, state: string, more: object = {}) => ({ swimlaneId: `lane-${id}`, name: id, color: '#3b82f6', icon: null, state, finishedAt: null, wait: null, ...more });
const end = (id: string, icon: string | null = null) => ({ swimlaneId: `lane-${id}`, name: id, color: '#6b7280', icon });
const steps = [step('Planning', 'done'), step('Tests', 'skipped'), step('Executing', 'current', { icon: 'code' }), step('Merge', 'ahead', { color: null })];
const track = (place: string, more: object = {}) => ({ steps, ends: { todo: end('To Do'), done: end('Done') }, place, ...more }) as never;
const workflow = { id: 'workflow-1', title: 'Ship the monitor', colorSlot: 2 } as never;
const WORDS = 'A **task** with a `list`:\n- one\n- two';
const trail = [
  { uuid: 'a', ts: ago(5 * MINUTE), text: 'I read the panel.' },
  { uuid: 'b', ts: ago(4 * MINUTE), text: 'The width is **stale** for one `frame`.\nI will measure it first.' },
  { uuid: 'c', ts: ago(MINUTE), text: 'Done <b>now</b> & tested.' },
];
const trailOf = (sessionMessageTrails: object = { 'session-1': trail }) => ({ session: { sessionMessageTrails } });
const PULL = { prUrl: 'https://github.com/sample/sample/pull/12', prNumber: 12, prState: 'open', prMergeReadiness: 'ready' } as Row;

export const cards: Scenario[] = [
  ...both(),
  ...(['running', 'suspended', 'queued', 'exited'] as const).flatMap((status) => (
    ['thinking', 'idle', 'permission', null].flatMap((activity) => both({ status, activity } as Row))
  )),
  ...Object.values(reasons).flatMap((activityReason) => both({
    activity: ['idle', 'permission'].includes(activityReason.kind) ? activityReason.kind : 'thinking', activityReason,
  } as Row)),
  ...both({ activity: 'idle', activityReason: reasons.idle, isCommandTerminal: true } as Row),
  ...both(finished(3 * MINUTE)),
  // The strips.
  ...both({ automationsDisabled: true }), ...both({ workflow }), ...both({ workflow, automationsDisabled: true, track: track('working') }),
  ...['planned', 'todo', 'working', 'done'].flatMap((place) => both({ workflow, track: track(place) })),
  ...both({ track: track('working') }), ...both({ workflow, track: track('working', { ends: null }) }), ...both({ workflow, track: track('working', { ends: null, steps: [] }) }),
  ...both({ isCommandTerminal: true, commandTerminalBranch: 'main' }), ...both({ isCommandTerminal: true, commandTerminalBranch: '' }),
  ...both({ isCommandTerminal: true }), ...both({}, { props: { hideProject: true } }),
  // The title row.
  ...both({ displayId: null }), ...settings({ showTaskNumbers: false }), ...both({ taskTitle: 'Keep <the> "title" & cut it short, even when it goes on and on' }),
  ...[1, 2, 3, 4, 9].map((priority) => card({ priority })), ...settings({ showTaskPriority: false }, { priority: 3 }),
  ...both({ browserRunning: true }), card({ browserRunning: true, isCommandTerminal: true }),
  ...['crashed', 'out-of-memory'].map((kind) => card({ browserRunning: true }, { session: { browserCrashedTasks: { 'task-1': kind } } })),
  card({ browserRunning: true, isCommandTerminal: true }, {
    session: { sessions: [session({ transient: true, commandTerminalSlot: 'slot-1' } as never)], browserCrashedTasks: { [`command-terminal:${PROJECT}:slot-1`]: 'crashed', 'task-1': 'crashed' } },
  }),
  card({ browserRunning: true, isCommandTerminal: true }, { session: { sessions: [session({ transient: true })], browserCrashedTasks: { 'task-1': 'crashed' } } }),
  // The pull request.
  card(PULL), card({ ...PULL, prNumber: null }), card({ ...PULL, prState: 'merged', prMergeReadiness: null } as Row), card({ ...PULL, prUrl: '' }),
  ...settings({ showTaskPullRequests: false }, PULL), ...settings({ cardDensity: 'compact' }, PULL),
  // The lines under the title.
  ...[[], ['one'], Array.from({ length: 12 }, (_, index) => `line ${index}`), ['  spaced   out', '']].map((outputPeek) => card({ outputPeek })),
  ...(['running', 'suspended', 'queued', 'exited'] as const).map((status) => card({ status, description: WORDS })),
  ...['description', 'agent-messages', 'agent-latest-message', 'something-new'].flatMap((cardPreview) => (['running', 'suspended'] as const).map((status) => (
    card({ status, description: WORDS }, { ...trailOf(), config: { config: { cardPreview } } })
  ))),
  card({}, trailOf({ 'session-1': [] })), card({}, trailOf({ 'session-2': trail })),
  ...['compact', 'default', 'comfortable'].flatMap((cardDensity) => [
    card({}, { config: { config: { cardDensity } } }), card({}, { ...trailOf(), config: { config: { cardDensity } } }),
    card({ description: WORDS, status: 'suspended', activity: 'idle' }, { config: { config: { cardDensity } } }),
  ]),
  // The labels.
  card({ labels: ['bug', 'docs'] }), card({ labels: ['bug', 'docs'] }, trailOf()), ...settings({ showTaskLabels: false }, { labels: ['bug'] }),
  card({ labels: ['bug', 'one', 'two', 'three', 'four', 'five'] }),
  // The footer.
  card({ modelReported: false }), card({ modelReported: false, agentName: null }), card({ modelReported: false, agentName: 'aider' }),
  card({ modelDisplayName: null }), ...[0, 0.4, 49.6, 71, 93, 140].map((contextPercent) => card({ contextPercent })),
  ...['user', 'system', 'auto', 'low_memory'].map((suspendedBy) => card({ status: 'suspended', activity: 'idle', suspendedBy } as Row)),
  ...['folder-missing', 'worktree-taken', 'spawn-failed'].map((startBlockedReason) => card({ status: 'suspended', activity: 'idle', startBlockedReason } as Row)),
  card({ status: 'queued', activity: null }, {
    session: { queueSnapshot: { global: [{ sessionId: 'session-1', taskId: 'task-1', projectId: PROJECT, projectName: 'sample', title: 'Fix the resize race', displayId: 41 }], columns: [] } } as never,
  }),
];

const view = (changes: Partial<MonitorView> = {}) => ({ ...VIEW, ...changes });
const three = [row(), row({ sessionId: 'session-2', activity: 'idle', workflow, automationsDisabled: true }), finished(MINUTE, { sessionId: 'session-3', track: track('done') })];

const table = (rows: MonitorSessionRow[], more: Changes = {}): Scenario => base({ component: 'MonitorTable', ...more, props: { rows, ...more.props } });
const toolbar = (changes: Partial<MonitorView> = {}, rows = many, visibleCount = rows.length): Scenario => base({
  component: 'MonitorToolbar', props: { view: view(changes), rows, visibleCount }, monitor: { rows, view: view(changes), loaded: true },
});
const body = (monitor: object = {}, more: Changes = {}): Scenario => base({
  component: 'MonitorBody', ...more, monitor: { rows: many, view: VIEW, loaded: true, loading: false, ...monitor },
});

export const monitors: Scenario[] = [
  ...[[], many, three, [row()], [finished(MINUTE)]].map((rows) => base({ component: 'MonitorSummaryCards', props: { rows } })),
  ...[[], many, three].flatMap((rows) => [table(rows), table(rows, { props: { hideProjectColumn: true } })]),
  table(three, { config: { config: { showTaskNumbers: false } } }),
  toolbar(), toolbar({}, []), toolbar({ layout: 'list' }), toolbar({ layout: 'table' }), toolbar({ groupBy: 'project' }), toolbar({ sort: 'recently-started' }),
  toolbar({ liveOnly: true }, many, 6), toolbar({ projectFilter: ['project-2'] }, many, 2), toolbar({ projectFilter: ['project-9'] }, many, 0),
  toolbar({ stateFilter: ['needs-you', 'idle'] }, many, 4), toolbar({ textFilter: 'copy' }, many, 1), toolbar({}, [row()], 0),
  body({ loading: true, loaded: false, rows: [] }), body({ rows: [] }), body({ view: view({ textFilter: 'nothing has this' }) }), body(),
  body({ view: view({ projectFilter: ['project-9'] }) }),
  ...(['cards', 'list', 'table'] as const).flatMap((layout) => (['state', 'project'] as const).map((groupBy) => body({ view: view({ layout, groupBy }) }))),
  body({ view: view({ layout: 'table', textFilter: 'nothing has this' }) }),
];
