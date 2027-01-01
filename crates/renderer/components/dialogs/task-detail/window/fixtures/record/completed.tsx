/** A finished task's window. Its reports are those of `tests/ui/completed-task-view.spec.ts`. */
import { playDrawn } from './draw';
import type { Step } from '../../../../../../hooks/fixtures/record/page';
import { task } from './small';
import { CompletedTaskView } from '../../../../../../../../src/renderer/components/dialogs/task-detail/completed/CompletedTaskView';
import { RouteTimeline } from '../../../../../../../../src/renderer/components/dialogs/task-detail/completed/RouteTimeline';
import { layoutRouteTimeline } from '../../../../../../../../src/renderer/components/dialogs/task-detail/completed/route-timeline-layout';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import type { GitTaskChangesResult, Task, TaskReport } from '../../../../../../../../src/shared/types';

/** The clock of the recorder. A date of this year is drawn without its year. */
const NOW = '2026-10-17T12:00:00.000Z';
const MINUTE = 60_000;
const at = (time: string) => `2026-10-13T${time}:00.000Z`;
const column = (swimlaneId: string, name: string, color: string, change: object = {}) => ({ swimlaneId, name, color, icon: null, role: null, ...change });
const PLANNING = column('lane-planning', 'Planning', '#8b5cf6');
const EXECUTING = column('lane-executing', 'Executing', '#3b82f6', { icon: 'wrench' });
const REVIEW = column('lane-review', 'Code Review', '#f59e0b', { role: 'done' });
const split = (activeMinutes: number, waitingMinutes: number) => ({ activeMs: activeMinutes * MINUTE, waitingMs: waitingMinutes * MINUTE });
const NO_SPLIT = { activeMs: null, waitingMs: null };
const stay = (time: string, minutes: number, given: object = NO_SPLIT) => ({ startedAt: at(time), durationMs: minutes * MINUTE, ...given });
const run = (recordId: string, time: string, costUsd: number | null, runtimeMs: number | null, toolCallCount: number, columns: object[], change: object = {}) => ({
  recordId, agent: 'claude', startedAt: at(time), exitCode: null, model: 'Opus 5.5', effort: 'xhigh', permissionMode: 'plan', costUsd, runtimeMs, toolCallCount, compactionCount: 0, toolBreakdown: [], columns, ...NO_SPLIT, ...change,
});
const tool = (toolName: string, callCount: number) => ({ toolName, callCount, totalDurationMs: 8900, interruptedCount: 0 });
const call = (callId: string | null, time: string, change: object) => ({
  callId, job: 'condition_check', column: EXECUTING, automationName: null, automationType: null, condition: null, outcome: null, reason: null, startedAt: at(time), model: 'Haiku 5.5', effort: 'low', durationMs: 5100, costUsd: 0.004, tokens: 14_800, ...change,
});
const summary = {
  sessionId: 'abc12345', totalCostUsd: 47.58, designAgentCostUsd: 4.8, totalInputTokens: 93_000_000, totalOutputTokens: 282_000, modelDisplayName: 'Opus 5.5', durationMs: 7_020_000, toolCallCount: 630, compactionCount: 1,
  linesAdded: 789, linesRemoved: 1, filesChanged: 13, taskCreatedAt: at('03:00'), startedAt: at('03:04'), exitedAt: at('05:03'), exitCode: 0, toolBreakdown: [tool('Read', 82)],
};
const totals = {
  runs: { runCount: 3, runtimeMs: 6_037_000, costUsd: 42.78, toolCallCount: 538, compactionCount: 1, ...NO_SPLIT },
  agents: { inputTokens: 1_187_524, outputTokens: 266_900, cacheReadTokens: 78_240_000, toolCallCount: 1550, costUsd: 47.58 },
  backgroundCalls: { durationMs: 37_500, costUsd: 0.007, tokens: 25_900 },
};
const conversations = [
  { conversationId: '096842a0-5555-6666-7777-888888888888', isolatedColumn: REVIEW, runs: [run('review-1', '04:14', 16.74, 1_415_000, 274, [REVIEW], { permissionMode: 'auto', exitCode: 1 })] },
  {
    conversationId: '0407afe2-1111-2222-3333-444444444444', isolatedColumn: null, runs: [
      run('leg-1', '03:04', 1.85, 722_000, 23, [PLANNING], { exitCode: 0, permissionMode: null }),
      run('leg-2', '03:18', 24.19, 3_900_000, 241, [PLANNING, EXECUTING], { compactionCount: 1, toolBreakdown: [tool('Edit', 61), tool('Grep', 38)], permissionMode: 'own-mode' }),
      run('leg-3', '03:30', null, null, 0, [EXECUTING, PLANNING, EXECUTING], { model: null, effort: '' }),
    ],
  },
];
const full = {
  summary, startedAt: at('03:04'), endedAt: at('05:03'), conversations, totals, activity: null, agentTokenSource: 'ledger',
  route: [
    { ...PLANNING, totalMs: 20 * MINUTE, visits: [stay('03:04', 20)], ...NO_SPLIT },
    { ...EXECUTING, totalMs: 60 * MINUTE, visits: [stay('03:24', 50), stay('04:30', 10), stay('04:45', 0.3)], ...NO_SPLIT },
    { ...REVIEW, totalMs: 0, visits: [stay('04:14', 24)], ...NO_SPLIT },
  ],
  agents: [
    { kind: 'main', model: 'Opus 5.5', effort: 'xhigh', conversationCount: 1, inputTokens: 984_498, outputTokens: 233_000, cacheReadTokens: 76_600_000, toolCallCount: 1264, costUsd: 26.04 },
    { kind: 'isolated', model: null, effort: 'xhigh', conversationCount: 1, inputTokens: 203_026, outputTokens: 33_900, cacheReadTokens: 1_640_000, toolCallCount: 274, costUsd: 16.74 },
    { kind: 'design', model: 'Opus 5.5', effort: 'high', conversationCount: 1, inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 12, costUsd: 4.8 },
  ],
  backgroundCalls: [
    call('call-title', '03:03', { job: 'task_title', column: null, durationMs: 2400, costUsd: 0.001, tokens: 2100 }),
    call('call-1', '04:10', { automationName: 'Apply findings', automationType: 'send_message', condition: 'The final message lists findings.', outcome: 'ran', reason: 'The reply lists two findings.' }),
    call('call-1', '04:10', { automationName: 'On to Code Review', automationType: 'move_to_column', condition: '', outcome: 'skipped', reason: 'It still lists findings.' }),
    call(null, '04:37', { column: REVIEW, automationName: 'On to Testing', automationType: 'gone_since', outcome: 'error', durationMs: null, costUsd: null, tokens: null }),
  ],
  knowledge: {
    commits: [{ sha: 'f9a8d40aabbccdd', subject: 'fix(terminal): drop the blank strip', committedAt: at('05:03') }, { sha: '0123456789', subject: 'docs: say so', committedAt: at('04:00') }],
    commitCount: 2, changedFiles: ['src/file-0.ts', 'src/file-1.ts'], changedFileCount: 12,
  },
  summaryState: { kind: 'written', text: 'Fixed the blank bottom strip.' },
};
type Report = typeof full;
const report = (change: object = {}): Report => ({ ...full, ...change });
const band = (kind: string, time: string, minutes: number, swimlaneId: string | null) => ({ kind, startedAt: at(time), durationMs: minutes * MINUTE, swimlaneId });
const active = report({
  activity: {
    ...split(78, 8), approvalMs: 4 * MINUTE,
    bands: [band('active', '03:04', 16, 'lane-planning'), band('approval', '03:20', 4, 'lane-planning'), band('active', '03:24', 46, 'lane-executing'), band('waiting', '04:10', 4, 'lane-executing'), band('active', '04:14', 16, 'lane-review')],
  },
  route: [
    { ...full.route[0], ...split(16, 4) },
    { ...full.route[1], ...split(46, 4), visits: [stay('03:24', 50, split(40, 10)), stay('04:30', 10, split(8, 2))] },
    { ...full.route[2], ...split(16, 0) },
  ],
  conversations: conversations.map((conversation, index) => ({ ...conversation, runs: conversation.runs.map((one) => (one.recordId === 'leg-1' || one.recordId === 'leg-3' ? one : { ...one, ...split(62 - index, 8) })) })),
  totals: { ...totals, runs: { ...totals.runs, ...split(78, 8) } },
});
// Three days, with a long wait and a long stretch without an agent.
const long = report({
  startedAt: '2026-10-13T12:00:00.000Z', endedAt: '2026-10-16T12:00:00.000Z', summaryState: { kind: 'off' }, knowledge: null,
  activity: { ...split(80, 320), approvalMs: 0, bands: [band('active', '12:00', 30, 'lane-planning'), band('waiting', '12:30', 300, 'lane-planning'), band('active', '17:30', 30, 'lane-executing'), band('waiting', '18:00', 20, 'gone'), band('active', '18:20', 30, null)] },
});
const bare = report({
  summary: null, startedAt: null, endedAt: null, route: [], conversations: [], agents: [], backgroundCalls: [], knowledge: null, summaryState: { kind: 'indexing-off' },
  totals: { runs: { ...totals.runs, runCount: 0 }, agents: totals.agents, backgroundCalls: totals.backgroundCalls },
});

const file = (path: string, status: string, change: object = {}) => ({ path, status, insertions: 12, deletions: 3, binary: false, newestCommitSha: '0123456789', ...change });
const changes = (change: object = {}) => ({
  range: null, truncated: false, emptyReason: null, branchName: 'fix-strip', baseBranch: 'main', projectPath: '/mock/project', webProviderName: null,
  totals: { filesChanged: 6, insertions: 1200, deletions: 0 },
  commits: [{ hash: '0123456789', shortHash: '0123456', subject: 'docs: say so', authorName: 'Dev', authorTimestamp: at('04:00'), parents: [] }],
  files: [file('src/new.ts', 'A'), file('src/changed.ts', 'M'), file('old.png', 'D', { binary: true }), file('b.ts', 'R', { oldPath: 'a.ts' }), file('c.ts', 'C', { newestCommitSha: undefined }), file('d.ts', 'U')],
  ...change,
}) as unknown as GitTaskChangesResult;
const range = { base: 'aaaa', head: 'bbbb', partial: false };

interface Shows { task: Task; description?: string; isFocused?: boolean }
const view = playDrawn({
  view: ({ task: of, description, isFocused }: Shows) => <CompletedTaskView task={of} projectId="p1" description={description ? <p>{description}</p> : null} isFocused={isFocused} />,
  steps: ({ note }) => ({
    config: (config: { knowledgeGraph?: object; agentList?: object[] }) => useConfigStore.setState((state) => ({ config: { ...state.config, knowledgeGraph: config.knowledgeGraph }, agentList: config.agentList ?? [] }) as never),
    request: (request: object) => useSessionStore.setState({ completedViewRequest: request } as never),
    // What the store keeps of the clicks.
    picked: () => {
      const { completedViewRequest, changesSelectedCommit, changesSelectedFile } = useSessionStore.getState() as unknown as Record<string, unknown>;
      note('picked', { request: completedViewRequest, commit: changesSelectedCommit, file: changesSelectedFile });
    },
  }),
});
const [REPORT, CHANGES, MESSAGE, LIST] = ['sessions.getTaskReport', 'git.taskChanges', 'sessions.getTaskLastMessage', 'transcripts.listSessions'];
const issue = (id: string) => ({ url: `https://github.com/acme/repo/issues/${id}`, tracker: 'github', issue_id: id, display_id: `#${id}`, repository: 'acme/repo', title: 'Link a task' });
const pr = (change: object) => task({ pr_number: 12, pr_url: 'https://example.com/pull/12', pr_state: 'merged', ...change } as Partial<Task>);
const tab = (name: string): Step => ['click', `completed-task-tabs-${name}`];
const opened = (shown: Report, read: GitTaskChangesResult = changes(), of: Task = task()): Step[] => [['show', { task: of }], ['answer', REPORT, shown], ['answer', CHANGES, read]];
const agent = (name: string, change: object = {}) => ({ name, displayName: name, found: true, path: null, version: null, permissions: [{ mode: 'plan', label: 'Plan (Read-Only)' }, { mode: 'auto', label: 'Auto' }], defaultPermission: 'plan', supportsAnswerFromContext: true, ...change });
const session = (sessionId: string, startedAt: string) => ({ sessionId, agentName: 'Claude Code', startedAt, exitedAt: startedAt, isolatedSwimlaneId: null, status: 'exited' });
const sorts = (table: string, ...keys: string[]): Step[] => keys.flatMap((key): Step[] => [['click', `completed-${table}-sort-${key}`], ['click', `completed-${table}-sort-${key}`]]);
const many = Array.from({ length: 12 }, (_, index) => call(`call-${index}`, '04:00', { job: ['terminal_name', 'git_draft', 'workflow_step', 'task_summary'][index % 4], costUsd: index / 100, startedAt: at(`04:${10 + index}`) }));

const scenes: Step[][] = [
  // The strip and the Summary tab, while they are read and after.
  [['show', { task: task() }], ['answer', REPORT, full], ['answer', CHANGES, changes()], ['gone']],
  [['show', { task: task() }], ['answer', CHANGES, changes({ range })], ['answer', REPORT, active]],
  [...opened(long, changes({ files: [], totals: null, commits: [] }), pr({ pr_url: null }) as Task), ['answer', MESSAGE, { text: 'All tests pass.', writtenAt: null }], ['click', 'completed-summary-open-settings']],
  [...opened(bare, changes({ files: [] })), ['answer', MESSAGE, null], ['click', 'completed-summary-open-settings'], tab('usage')],
  [['show', { task: task() }], ['fail', REPORT, 'database is locked'], tab('usage'), ['fail', CHANGES, 'no such branch'], tab('changes'), ['click', 'completed-changes-retry'], ['answer', CHANGES, changes()], tab('summary')],
  // What a summary waits for.
  ...[
    {}, { knowledgeGraph: { enabled: true }, agentList: [agent('claude'), agent('codex', { found: false }), agent('aider', { supportsAnswerFromContext: false })] },
    { knowledgeGraph: { enabled: true, summaryAgent: 'claude', agent: 'claude', model: 'haiku', summaryModel: 'haiku' }, agentList: [agent('claude')] },
  ].map((config): Step[] => [['config', config], ...opened(report({ summaryState: { kind: 'pending' } })), ['fail', MESSAGE, 'gone']]),
  // Pull requests, issues, artifacts, exits and what was changed.
  [...opened(full, changes({ range }), pr({ issue_links: [issue('1089')], artifacts: ['a', 'b'].map((name) => ({ url: `https://example.com/${name}`, name, source: 'user', added_at: at('03:10') })) })), ['click', 'completed-issues'], ['click', 'completed-issues', { ctrlKey: true }]],
  ...[pr({ pr_state: 'open' }), pr({ pr_state: null }), pr({ pr_state: null, pr_url: null }), task({ issue_links: [issue('1'), issue('2')] } as Partial<Task>)].map((of) => opened(report({ summary: { ...summary, exitCode: 3, filesChanged: 0, linesAdded: 1 } }), changes({ range: null }), of)),
  opened(report({ summary: { ...summary, totalCostUsd: 0, durationMs: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 1, exitCode: null }, endedAt: at('03:00') })),
  opened(report({ agents: [full.agents[0], { ...full.agents[1], costUsd: 0 }], startedAt: '', knowledge: { ...full.knowledge, commitCount: 20 } })),
  // What changed, with one of the numbers and with none.
  opened(report({ summary: { ...summary, filesChanged: 0, linesAdded: 0, linesRemoved: 0 } }), changes({ range: null, totals: null })), opened(full, changes({ range: null })), opened(full, changes({ range, totals: null })),
  // An agent worked in it, and nobody knows since when. And longer than the task took.
  opened(report({ ...active, startedAt: null })), [...opened(report({ ...active, activity: { ...active.activity as unknown as object, ...split(200, 60) } })), tab('usage')],
  // A last message that is cut in a browser. Nothing has a size here.
  [...opened(report({ summaryState: { kind: 'pending' } })), ['answer', MESSAGE, { text: Array.from({ length: 30 }, (_, index) => `Line ${index + 1} of what the agent said.`).join('\n\n'), writtenAt: null }]],
  // Where the clicks of the Summary tab lead.
  [...opened(active), ['click', 'route-column-pill', { at: 1 }], ['answer', LIST, [session('older', at('03:04')), session('newest', at('04:14')), session('twin', at('04:14'))]], tab('summary'), ['click', 'route-visit', { at: 1 }], ['answer', LIST, [session('one', at('03:04'))]]],
  [...opened(full), ['click', 'completed-commit-row', { at: 1 }], ['picked'], tab('summary'), ['click', 'completed-changed-file', { at: 1 }], ['picked'], tab('summary'), ['click', 'completed-changed-file', { at: 4 }], ['picked']],
  [...opened(full, changes({ range })), ['click', 'completed-changed-file'], ['picked']],
  // The other tabs.
  ...['no-commits', 'indexing-off', 'not-in-clone'].map((emptyReason): Step[] => [...opened(full, changes({ emptyReason, files: [] })), tab('changes')]),
  [['show', { task: task(), isFocused: true }], tab('changes'), ['answer', CHANGES, changes()], ['popOuts', ['changes:p1:task-1']], ['popOuts', []], tab('description')],
  [['show', { task: task(), description: 'What to do.' }], tab('description'), tab('conversation'), ['answer', LIST, []]],
  [['show', { task: task() }], tab('conversation'), ['fail', LIST, 'gone'], tab('usage')],
  // Asked for from outside, before and after it is drawn.
  [['request', { taskId: 'task-1', tab: 'conversation', conversationTab: { swimlaneId: 'lane-review' } }], ['show', { task: task() }], ['picked'], ['answer', LIST, [session('one', at('03:04'))]], ['request', { taskId: 'task-1', tab: 'conversation', conversationTab: { swimlaneId: null } }], ['request', { taskId: 'task-2', tab: 'usage' }], ['picked'], ['request', { taskId: 'task-1', tab: 'usage' }], ['picked']],
  // The same tab twice.
  [['show', { task: task() }], ...['lane-review', 'lane-review'].map((swimlaneId): Step => ['request', { taskId: 'task-1', tab: 'conversation', conversationTab: { swimlaneId } }]), ['answer', LIST, [session('one', at('03:04'))]], ['picked']],
  // Its changes in a window of their own, when there is nothing to show.
  [...opened(full, changes({ emptyReason: 'no-commits', files: [] })), tab('changes'), ['popOuts', ['changes:p1:task-1']], ['popOuts', []]],
  // Copied again before the first is over: the first one's time ends both.
  [['config', { agentList: [agent('claude')] }], ...opened(full), tab('usage'), ['click', 'completed-copy-conversation-id'], ['wait', 1000], ['click', 'completed-copy-conversation-id'], ['wait', 500], ['wait', 1000]],
  // The tables.
  [['config', { agentList: [agent('claude')] }], ...opened(full), tab('usage'), ['click', 'completed-copy-conversation-id'], ['wait', 1499], ['wait', 1], ['click', 'completed-run-tool-calls'], ['click', 'ToolBreakdownPopover'], ['click', 'completed-total-tool-calls']],
  [...opened(active), tab('usage'), ...sorts('runs', 'column', 'session', 'started', 'model', 'effort', 'permissions', 'compactions', 'active', 'waiting', 'cost', 'toolCalls'), ['click', 'completed-runs-sort-toolCalls'], ['click', 'completed-runs-sort-model'], ['click', 'completed-runs-sort-cost', { shiftKey: true }], ['click', 'completed-runs-sort-cost', { shiftKey: true }], ['click', 'completed-runs-sort-cost', { shiftKey: true }]],
  [...opened(report({ conversations: conversations.map((conversation) => ({ ...conversation, isolatedColumn: null, runs: conversation.runs.map((one) => ({ ...one, columns: [], compactionCount: 0 })) })), agentTokenSource: 'sessions', agents: full.agents.slice(0, 1), backgroundCalls: many, totals: { ...totals, runs: { ...totals.runs, costUsd: null, runtimeMs: null } } })), tab('usage'), ...sorts('runs', 'runtime'), ['click', 'completed-background-calls-sort-cost'], ['click', 'completed-background-calls-toggle'], ['click', 'completed-background-calls-toggle']],
  [...opened(full), tab('usage'), ...sorts('agents', 'agent', 'model', 'effort', 'input', 'output', 'cacheRead', 'toolCalls', 'cost')],
  [...opened(full), tab('usage'), ...sorts('background-calls', 'column', 'call', 'started', 'model', 'effort', 'outcome', 'runtime', 'cost', 'tokens')],
  // Two visits of a column that start at once.
  [...opened(report({ ...active, route: [{ ...active.route[0], visits: [stay('03:04', 20), stay('03:04', 10)] }] })), ['show', { task: task({ title: 'Another one' }) }]],
  // A job of a newer version.
  [...opened(report({ backgroundCalls: [call('call-new', '04:00', { job: 'something_new' })] })), tab('usage')],
];

const completedTaskView = async (steps: Step[]): Promise<unknown[]> => {
  // The panel of the changes is loaded once in the life of a page. The port has it from the start.
  await view([['show', { task: task() }], ['answer', CHANGES, changes()], tab('changes'), ['wait', 1000], ['gone']]);
  return view(steps);
};

/** What the lane says of each of its segments, when the pointer is in the middle of it. */
const lane = playDrawn({
  view: ({ activity, route, startedAt, endedAt }: TaskReport) => (activity ? <RouteTimeline activity={activity} route={route} startedAt={startedAt} endedAt={endedAt} ariaLabel="Route" /> : null),
});
const tips = async (shown: TaskReport): Promise<string[]> => {
  const { segments } = layoutRouteTimeline(shown.activity?.bands ?? [], shown.route, shown.startedAt, shown.endedAt) ?? { segments: [] };
  const answers = await lane([['show', shown], ...segments.map(({ leftPercent, widthPercent }): Step => ['point', 'route-timeline-lane', leftPercent + widthPercent / 2]), ['gone']]);
  return answers.slice(1, -1).map((answer) => {
    const drawn = (answer as [string, number, number, string[]][]).flatMap(([, , , lines]) => lines);
    const [, tip] = / \| aria-description=(.*?) \| /.exec(drawn.find((line) => line.includes('data-testid=route-timeline-hover')) ?? '') ?? [];
    if (tip === undefined) throw new Error('the lane says nothing of a segment');
    return tip;
  });
};
const KINDS = ['active', 'waiting', 'approval'];
const told = (bands: object[], change: object = {}) => report({ activity: { ...split(80, 320), approvalMs: 0, bands }, ...change }) as unknown as TaskReport;
const tipReports: TaskReport[] = [
  // Every kind in a column, in none, and in one without a name.
  ...['lane-planning', null, 'gone'].map((swimlaneId) => told(KINDS.map((kind, index) => band(kind, `03:${10 + index * 10}`, 10, swimlaneId)))),
  told(KINDS.map((kind, index) => band(kind, `03:${10 + index * 10}`, 10, 'lane-planning')), { route: [{ ...full.route[0], name: '' }] }),
  // Of two columns with one id, the last.
  told([band('active', '03:10', 10, 'lane-planning')], { route: [full.route[0], { ...full.route[0], name: 'Again' }] }),
  // Folded, and short gaps that a band took.
  long as unknown as TaskReport, active as unknown as TaskReport,
  told([band('active', '03:04', 10, 'lane-planning'), band('active', '03:15', 5, 'lane-planning'), band('waiting', '03:20', 0.5, 'lane-planning')]),
];

export default {
  'completed-task-view': { call: completedTaskView, inputs: scenes.map((steps): [Step[]] => [steps]), now: NOW },
  'timeline-tips': { call: tips, inputs: tipReports.map((shown): [TaskReport] => [shown]), now: NOW },
};
