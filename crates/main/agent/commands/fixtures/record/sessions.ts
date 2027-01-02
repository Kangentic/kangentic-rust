// The sessions of a task, with their conversations, files and numbers.
import { makeUsageKpis, makeUsageStats } from '../../../../../../tests/unit/helpers/usage-stats-fixture';
import type { BackgroundCallTotals, BackgroundJobUsage, GitTaskChangesResult, SessionSummary, SubagentUsageTotals, TaskFanOut, TaskReport, TaskReportAgentUsage, TranscriptEntry, UsageDashboardStats, UsageKpis } from '../../../../../../src/shared/types';
import { automation, CODE_REVIEW, DONE, EXECUTING, NOW, PLANNING, type Step, type Values, type World, row, scenarios, session, task, TESTING } from './world';

const REMOTE = { hostId: 'host-1', path: '/home/dev/a' };
const SSH = JSON.stringify({ kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: '/mirror/host-1', roots: [{ local: '/a', host: '/home/dev/a' }] });
const WSL = JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '//wsl$/Ubuntu/home/dev', uncRoot: '//wsl$/Ubuntu', env: {} });
const design = (values: Values = {}) => JSON.stringify({ agentName: 'claude', agentSessionId: 'design-talk', sessionId: 'd1', cwd: '/a/design', cliTarget: null, accountId: null, lastTurnMs: 5, ...values });
const designRun = (sessionId: string, taskId: string, values: Values = {}) => row('design_agent_usage', {
  session_id: sessionId, task_id: taskId, agent: 'claude', session_started_at: `2026-01-02T00:00:0${sessionId.length}.000Z`, recorded_at: 'r', cumulative_cost_usd: 1.5, cumulative_duration_ms: 5000,
  context_input_tokens: 10, context_output_tokens: 5, tool_call_count: 2, compaction_count: 0, ...values,
});
const spent = (cost: number | null, input: number | null, output: number | null, values: Values = {}) => ({ total_cost_usd: cost, total_input_tokens: input, total_output_tokens: output, total_duration_ms: 61_500, tool_call_count: 7, model_display_name: 'Opus 5.6', ...values });

export const summary = (sessionId: string, values: Partial<SessionSummary> = {}): SessionSummary => ({
  sessionId, totalCostUsd: 0.12345, designAgentCostUsd: 0, totalInputTokens: 1_234_567, totalOutputTokens: 890, modelDisplayName: 'Opus', durationMs: 90_500, toolCallCount: 4, compactionCount: 1,
  linesAdded: 10, linesRemoved: 3, filesChanged: 2, taskCreatedAt: 't', startedAt: 's', exitedAt: null, exitCode: null, toolBreakdown: [], ...values,
});
const usedBy = (kind: TaskReportAgentUsage['kind'], costUsd: number | null): TaskReportAgentUsage => ({ kind, model: 'Opus', effort: null, conversationCount: 1, inputTokens: null, outputTokens: 5, cacheReadTokens: null, toolCallCount: 1, costUsd });
const report = (values: Partial<TaskReport> = {}): TaskReport => ({
  summary: null, startedAt: null, endedAt: null, route: [], activity: null, conversations: [], agents: [], agentTokenSource: 'sessions', backgroundCalls: [],
  totals: { runs: { runCount: 0, runtimeMs: null, activeMs: null, waitingMs: null, costUsd: null, toolCallCount: 0, compactionCount: 0 }, agents: { inputTokens: null, outputTokens: 5, cacheReadTokens: null, toolCallCount: 1, costUsd: 0.5 }, backgroundCalls: { durationMs: null, costUsd: null, tokens: null } },
  knowledge: null, summaryState: { kind: 'pending' }, ...values,
});
const subagents = (agentType: string | null, turnCount: number, nestedSubagentCount = 0): SubagentUsageTotals => ({ agentType, inputTokens: 1000 * turnCount, outputTokens: 50, cacheCreationTokens: 1, cacheReadTokens: 1_000_000, turnCount, subagentCount: 2, nestedTurnCount: nestedSubagentCount, nestedSubagentCount, maxSpawnDepth: nestedSubagentCount ? 2 : null });
const fanOut = (driverTurnUuid: string | null, driverTs: number | null, agentTypes: string[]): TaskFanOut => ({ driverTurnUuid, driverTs, inputTokens: 1500, outputTokens: 5, cacheCreationTokens: 0, cacheReadTokens: 22, turnCount: 3, subagentCount: 2, maxSpawnDepth: null, agentTypes });

const stats = (params: Values, changes?: World): Step => ['get_task_stats', params, changes];
const STATS: World = {
  rows: { a: [
    task('t1', 1, { title: 'Fix É login', description: 'the Door' }), task('t2', 2, { swimlane_id: EXECUTING }), task('t3', 3, { swimlane_id: DONE, archived_at: NOW, title: 'Old 😀' }), task('t4', 4), task('t5', 5, { design_agent_conversation: design() }),
    session('s1', 't1', { ...spent(0.5, 1200, 34), agent_session_id: 'x', compaction_count: 2, lines_added: 5, lines_removed: 1, files_changed: 3, exited_at: 't2', exit_code: 1 }),
    session('s2', 't1', { ...spent(0.75, 2200, 134), agent_session_id: 'x', started_at: 'u' }), session('s3', 't2', spent(3, 5, 5)), session('s4', 't3', spent(0.00005, 999_999, 1, { total_duration_ms: 499 })), designRun('d1', 't1'),
  ] },
  summaries: { t1: summary('s1'), t2: summary('s2', { totalCostUsd: 2, totalInputTokens: 5, durationMs: 1500, toolCallCount: 40, linesAdded: 1 }), t3: summary('s3', { totalCostUsd: 0.00005, durationMs: 499, linesRemoved: 900 }), gone: summary('s4') },
};
const manyTasks = Array.from({ length: 23 }, (_, index) => `m${index}`);

const kpis = (values: Partial<UsageKpis>) => makeUsageKpis(values);
const totals = (values: Partial<BackgroundCallTotals> = {}): BackgroundCallTotals => ({ calls: 0, failedCalls: 0, reportedCalls: 0, inputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null, durationMs: 0, ...values });
const job = (name: BackgroundJobUsage['job'], values: Partial<BackgroundCallTotals> = {}): BackgroundJobUsage => ({ job: name, ...totals(values), models: [] });
const byJob = [job('condition_check'), job('workflow_step', { calls: 2000, costUsd: 0.125 }), job('task_summary', { calls: 1 }), job('task_title', { calls: 3, costUsd: 0.2 }), job('terminal_name', { calls: 1 })];
const model = (modelId: string | null, modelDisplayName: string | null, costUsd = 1.005) => ({ modelId, modelDisplayName, inputTokens: 1000, outputTokens: 234, costUsd, sessionCount: 1 });
const effort = (name: string | null) => ({ effort: name, inputTokens: 10, outputTokens: 5, costUsd: 2.345, sessionCount: 1 });
const agent = (name: string | null) => ({ agent: name, inputTokens: 1, outputTokens: 1, costUsd: 1, sessionCount: 2 });
/** The helper puts a member it does not know last, and the app writes this one after `costSeries`. */
const inTypeOrder = ({ tokenModelSeries, ...stats }: UsageDashboardStats) => Object.fromEntries(Object.entries(stats).flatMap(([name, value]) => (name === 'costSeries' && tokenModelSeries ? [[name, value], ['tokenModelSeries', tokenModelSeries]] : [[name, value]]))) as unknown as UsageDashboardStats;
const usage = (values: Partial<UsageDashboardStats>, params: Values = {}): Step => ['get_usage_stats', { projectId: 'a', ...params }, { usage: inTypeOrder(makeUsageStats(values)) }];
const projectUsage = (projectId: string) => ({ projectId, projectName: projectId, inputTokens: 1, outputTokens: 2, costUsd: 3, sessionCount: 4, toolCallCount: 5, linesAdded: 6, linesRemoved: 7, filesChanged: 8, totalDurationMs: 9, activeMs: 10, waitingMs: 11, activeSessionsCovered: 1, lastActiveMs: null, topAgent: null });
const point = { bucketStartMs: 1000, costUsd: 0.5, inputTokens: 10, outputTokens: 5, sessionCount: 1, byModel: [] };
const designUse = (costUsd: number) => ({ costUsd, toolCallCount: 1234, inputTokens: 5000, outputTokens: 1, sessionCount: 1 });
const FULL = {
  scope: { kind: 'project', projectId: 'a' }, period: 'week',
  kpis: kpis({ totalCostUsd: 1234.56785, costKnown: false, turnInputTokens: 1_234_567, cacheReadTokens: 9_999_999, burnRateTokensPerHour: 1234.5, burnRateUsdPerHour: 3.14159, activeSessionsCovered: 3, activeMs: 10_000_000, waitingMs: 5_555_555, subagentTurnCount: 1500, subagentCount: 12, subagentNestedCount: 2, subagentInputTokens: 5000, subagentOutputTokens: 20, subagentCacheReadTokens: 7 }),
  tokenSeries: [{ bucketStartMs: 1000, inputTokens: 10, outputTokens: 5, cacheCreationTokens: 1, cacheReadTokens: 2, allocatedCostUsd: 0.5, turnCount: 1 }], costSeries: [point], tokenModelSeries: [point],
  byModel: [model('a', 'Alpha'), model('b', null), model(null, null), model('d', 'Hidden')], byAgent: [agent('claude'), agent(null)], byEffort: [effort('high'), effort(null)], bySubagentType: [subagents('Explore', 1500), subagents(null, 2), subagents('c', 1), subagents('hidden', 1)],
  subagentBlindAgents: ['Codex', 'Droid'], background: { totals: totals({ calls: 2005, reportedCalls: 2, inputTokens: 1234, outputTokens: 5, costUsd: 0.325 }), byJob, byDay: [{ dayStartMs: 1000, job: 'workflow_step', ...totals({ calls: 2 }), models: [] }] },
  designAgents: { totals: designUse(4.5), byModelEffort: [{ agent: 'claude', modelId: 'a', modelDisplayName: 'Alpha', effort: 'high', ...designUse(4) }, { agent: null, modelId: 'b', modelDisplayName: null, effort: null, ...designUse(0.5) }, { agent: null, modelId: null, modelDisplayName: null, effort: null, ...designUse(0) }] },
} as unknown as Partial<UsageDashboardStats>;

const labelled = (id: string, number: number, labels: string[], values: Values = {}) => task(id, number, { labels: JSON.stringify(labels), ...values });
const backlogItem = (id: string, labels: string[]) => row('backlog_tasks', { id, title: id, description: '', priority: 0, labels: JSON.stringify(labels), position: 0, created_at: 't', updated_at: 't' });
const summaryOfBoard = (changes?: World): Step => ['board_summary', {}, changes];

const list = (params: Values): Step => ['list_sessions', params];
const SESSIONS = { a: [
  task('t1', 1), task('t2', 2), task('t3', 3),
  session('s1', 't1', { ...spent(0.5, 1200, 34), agent_session_id: 'talk', started_at: '1', status: 'exited', exited_at: '2', exit_code: 0, permission_mode: 'plan', cwd: '/a/.kangentic/worktrees/1' }),
  session('s2', 't1', { ...spent(0.75, 2_000_000, 34), agent_session_id: 'talk', started_at: '3', status: 'suspended', suspended_at: '4', suspended_by: 'user', total_duration_ms: 90_000 }),
  session('s3', 't1', { started_at: '5', total_input_tokens: 5 }), session('s4', 't1', { started_at: '6', cwd: '/elsewhere', cli_target: SSH, ...spent(0.1, 1, 1, { total_duration_ms: null }), agent_session_id: 'talk' }), session('s5', 't2'),
] };
const sessionSteps: Step[] = [{}, { taskId: '' }, { taskId: 'nope' }, { taskId: 't1' }, { taskId: '#2' }, { taskId: 't3' }].map(list);

const history = (params: Values, changes?: World): Step => ['get_session_history', params, changes];
const HISTORY: World = {
  rows: { a: [
    task('t1', 1), task('t2', 2), task('t3', 3), task('t4', 4), task('t5', 5),
    session('s0', 't1', { agent_session_id: 'older', started_at: '1' }), session('s1', 't1', { agent_session_id: '0123456789😀', started_at: '2', transcript_path: '/told.jsonl' }), session('s2', 't1', { started_at: '3' }),
    session('s3', 't2'), session('s4', 't3', { agent_session_id: 'x', session_type: 'odd_agent' }), session('s5', 't4', { agent_session_id: 'remote', cli_target: SSH, session_type: 'codex_agent' }), session('s6', 't5', { agent_session_id: 'wsl', cli_target: WSL }),
  ] },
  disk: { '/files/one.jsonl': 'line one\nline é 😀\n', '/files/long.jsonl': { text: 'x', times: 200_100, end: '\nlast line\n' }, '/files/empty.jsonl': '', '/mirror/host-1/.codex/r.jsonl': 'from the host' },
};
const historySteps: Step[] = [
  history({}), history({ taskId: '' }), history({ taskId: 'nope' }), history({ taskId: 't2' }), history({ taskId: 't3' }), history({ taskId: 't1' }), history({ taskId: '#1' }, { located: { '0123456789😀': '/files/one.jsonl', remote: '/mirror/host-1/.codex/r.jsonl', wsl: '/files/empty.jsonl' } }),
  history({ taskId: 't4' }), history({ taskId: 't5' }), history({ taskId: 't1' }, { located: { '0123456789😀': '/files/long.jsonl', remote: '/mirror/host-1/gone' } }), history({ taskId: 't1' }, { located: { '0123456789😀': { error: 'No folder.' } } }), history({ taskId: 't1' }, { located: { '0123456789😀': '/files/none.jsonl', remote: '/mirror/host-1/none' } }), history({ taskId: 't4' }),
];

const detail = (column?: unknown): Step => ['get_column_detail', column === undefined ? {} : { column }];
const update = (id: string, sets: string) => `UPDATE swimlanes SET ${sets} WHERE id = '${id}'`;
const COLUMN: World = { rows: { a: [
  update(PLANNING, `permission_mode = 'plan', plan_exit_target_id = '${EXECUTING}', plan_approval = 'automatic', icon = 'map', description = 'Think É'`),
  update(EXECUTING, `agent_override = 'codex', model_override = 'big', effort_override = 'high', max_agents = 2, handoff_context = 1, first_message = 'Go {{title}}', first_message_filter = '{"priorities":[1,3],"labels":{"with":["ui"],"without":["x"]}}', first_message_condition = 'It is ready.'`),
  update(CODE_REVIEW, `session_target = 'isolated', session_spawn_strategy = 'always_spawn_new', auto_spawn = 0, first_message_enabled = 0, plan_exit_target_id = 'gone'`), update(TESTING, 'is_archived = 1, is_ghost = 1'),
  automation('a1', EXECUTING, { max_runs: 1, condition: 'It is done.' }), automation('a2', EXECUTING, { position: 1, enabled: 0, final_line: '["Ready*","!Blocked"]', max_runs: 2 }), automation('a3', EXECUTING, { trigger: 'enter', type: 'send_message', config_json: '{"message":"/code-review"}' }),
  automation('a4', EXECUTING, { position: 2, final_line: 'ship it', text_match_source: 'user', condition: 'x' }), automation('a5', EXECUTING, { trigger: 'exit', type: 'notify', config_json: '{"title":"Left","body":"Gone"}', final_line: 'ignored' }),
  task('t1', 1, { swimlane_id: EXECUTING, position: 1 }), task('t2', 2, { swimlane_id: EXECUTING, position: 0 }), task('t3', 3, { swimlane_id: DONE, archived_at: NOW }), task('t4', 4, { swimlane_id: TESTING }),
  ...Array.from({ length: 52 }, (_, index) => task(`p${index}`, index + 10, { swimlane_id: PLANNING, position: index })),
] }, groups: { t1: 'holding', t2: 'parked' } };

const about = (params: Values, changes?: World): Step => ['get_task_report', params, changes];
const stay = (index: number) => ({ startedAt: `v${index}`, durationMs: index, activeMs: 1, waitingMs: null });
const lane = (visits: number) => ({ swimlaneId: EXECUTING, name: 'Executing', color: '#fff', icon: null, role: null, totalMs: 5, activeMs: 1, waitingMs: null, visits: Array.from({ length: visits }, (_, index) => stay(index)) });
const commit = (index: number) => ({ sha: `c${index}`, subject: `Commit ${index}`, committedAt: 'x' });
const file = (index: number, values: Values = {}) => ({ path: `f${index}`, status: 'M', insertions: index, deletions: 0, binary: false, ...values });
const changed = (values: Values = {}) => ({ range: null, commits: [], truncated: false, files: [], totals: null, emptyReason: 'no-commits', branchName: null, baseBranch: 'main', projectPath: '/a', webProviderName: null, ...values }) as unknown as GitTaskChangesResult;
const RANGE = { base: 'x', head: 'y', baseSha: 'x', headSha: 'y', fromSha: 'x', toSha: 'y', kind: 'range' };

const user = (uuid: string, text: string, ts = 1_800_000_000_000): TranscriptEntry => ({ kind: 'user', uuid, ts, text });
const said = (uuid: string, text: string, tool = false): TranscriptEntry => ({ kind: 'assistant', uuid, ts: 1_800_000_060_000, model: 'claude-opus-5-6', blocks: [{ type: 'thinking', text: 'Hm.' }, { type: 'text', text }, ...(tool ? [{ type: 'tool_use' as const, id: `${uuid}-t`, name: 'Bash', input: { command: 'ls -la' } }] : [])] });
const result = (uuid: string, content: string): TranscriptEntry => ({ kind: 'tool_result', uuid, ts: 0, toolUseId: `${uuid}-t`, content });
const TALK: TranscriptEntry[] = [user('u1', 'Fix the É bug 😀'), said('a1', 'Looking.', true), result('r1', 'file.ts'), user('u2', 'And the other?'), said('a2', 'Done with **both**.'), { kind: 'system', uuid: 'y1', ts: 0, subtype: 'compaction', text: 'Compacted.' }];
const read = (params: Values, changes?: World): Step => ['get_transcript', params, changes];
const raw = (sessionId: string, transcript: string) => row('session_transcripts', { session_id: sessionId, transcript, size_bytes: Buffer.byteLength(transcript), created_at: 'c', updated_at: 'u' });
const piece = (sessionId: string, seq: number, text: string) => row('session_transcript_chunks', { session_id: sessionId, seq, chars: text.length, bytes: Buffer.byteLength(text), created_at: `c${seq}`, text });
const flow = (flowId: string, title: string, values: Values = {}) => row('workflows', { id: flowId, title, state: 'draft', created_at: 'w', ...values });
const TRANSCRIPTS: World = {
  rows: { a: [
    task('t1', 1), task('t2', 2), task('t3', 3, { design_agent_conversation: design() }), task('t4', 4, { design_agent_conversation: design({ agentSessionId: 'other-talk', sessionId: 'd2', agentName: 'nobody' }) }),
    session('session-one-long', 't1', { agent_session_id: 'talk-1', started_at: '1' }), session('session-two-long', 't1', { agent_session_id: 'talk-2', started_at: '2', cli_target: SSH, transcript_path: '/home/dev/x.jsonl' }), session('session-three', 't1', { started_at: '3' }),
    session('oz', 't2', { session_type: 'warp_agent', agent_session_id: 'oz-talk', started_at: '1' }), session('odd', 't2', { session_type: 'odd_agent', agent_session_id: 'odd-talk', started_at: '2' }), designRun('dd3', 't3', { conversation_id: 'first-design' }), designRun('d1', 't3'),
    raw('session-one-long', 'old 😀 text\r\n'), piece('session-one-long', 1, 'more é'), piece('session-one-long', 2, 'y'.repeat(1500)), raw('orphan', 'left behind'), raw('oz', 'plain'), raw('session-three', ''),
    flow('f1', 'Plan the Thing', { agent_name: 'claude', agent_session_id: 'flow-talk', agent_cwd: '/a/flow' }), flow('f2', 'Twin'), flow('f3', 'twin'), flow('f4', 'Quiet'), flow('f5', 'Lost', { agent_name: 'nobody', agent_session_id: 'x', agent_cwd: '/a' }),
  ] },
  conversation: { entries: TALK, path: '/files/talk.jsonl' },
};
const transcriptSteps: Step[] = [
  read({}), read({ taskId: '' }), read({ taskId: 5 }), read({ taskId: 'nope' }), read({ taskId: 't1', format: 'x' }), read({ taskId: 't1', view: 'x' }), read({ taskId: 't1', format: 5 }), read({ taskId: 't1', format: null, view: null }), read({ taskId: 't1', sessionIndex: 1 }), read({ taskId: '#1', sessionIndex: 2.7 }), read({ taskId: 't1', sessionIndex: 3 }), read({ taskId: 't1', sessionIndex: -1 }),
  ...(['full', 'responses', 'result'].flatMap((view) => [{ view }, { view, tail: 1 }, { view, search: 'both' }, { view, aroundUuid: 'a1', context: 1 }]) as Values[]).map((more) => read({ sessionId: 'session-one-long', ...more })),
  ...([{ tail: 0 }, { tail: 2.9 }, { tail: 1e9 }, { maxChars: 1 }, { maxChars: 1e9 }, { maxChars: 1500.5 }, { search: ' ' }, { search: 'nowhere' }, { search: 'É' }, { aroundUuid: 'none' }, { aroundUuid: ' ' }, { aroundUuid: 'u2', context: 0 }, { aroundUuid: 'u2', context: 99 }, { aroundUuid: 'u2', context: -1 }] as Values[]).map((more) => read({ sessionId: 'talk-1', ...more })),
  read({ sessionId: 'talk-1' }, { conversation: { entries: Array.from({ length: 12 }, (_, index) => user(`l${index}`, `Entry ${index} ${'word '.repeat(60)}`)) } }), read({ sessionId: 'talk-1', maxChars: 1000 }), read({ sessionId: 'talk-1', maxChars: 1000, tail: 6 }), read({ sessionId: 'talk-1', view: 'result' }), read({ sessionId: 'talk-1', view: 'responses' }),
  read({ sessionId: 'talk-1' }, { conversation: { entries: [] } }), read({ sessionId: 'talk-1' }, { conversation: { entries: [], path: '/files/talk.jsonl' } }), read({ sessionId: 'session-two-long' }, { conversation: { entries: [], path: '/mirror/host-1/.claude/talk.jsonl' } }), read({ sessionId: 'session-two-long' }, { conversation: { entries: TALK, path: '/mirror/host-1/.claude/talk.jsonl' } }), read({ sessionId: 'session-two-long' }, { conversation: { entries: TALK, path: '/not/there.jsonl' } }),
  ...(['archive', 'index'] as const).map((source) => read({ sessionId: 'talk-1' }, { conversation: { entries: [], saved: { entries: TALK, source } } })), read({ sessionId: 'talk-1' }, { conversation: { entries: [], error: 'It is broken.' } }), read({ sessionId: 'talk-1' }, { noWorker: 'The index is restarting.' }),
  read({ taskId: 't2' }, { noWorker: '', conversation: { entries: TALK } }), read({ taskId: 't2', sessionIndex: 1 }), read({ taskId: 't2', format: 'raw' }), read({ taskId: 't2', sessionIndex: 1, format: 'raw' }),
  ...([{ sessionId: 'session-one-long' }, { sessionId: 'talk-1', maxChars: 1000 }, { sessionId: 'talk-1', maxChars: 1510 }, { sessionId: 'orphan' }, { sessionId: 'nope' }, { taskId: 't1' }, { sessionId: 'd1' }] as Values[]).map((more) => read({ format: 'raw', ...more })), read({ sessionId: 'nope' }),
  read({ taskId: 't3' }), read({ taskId: 't3', agent: 'design' }), read({ taskId: 't3', agent: 'design', sessionIndex: 1 }), read({ taskId: 't3', agent: 'design', sessionIndex: 2 }), read({ taskId: 't2', agent: 'design' }), read({ taskId: 't4', agent: 'design' }), read({ sessionId: 'design-talk' }), read({ sessionId: 'dd3' }), read({ sessionId: 'other-talk' }), read({ agent: 'design' }), read({ agent: 'design' }, { caller: { callerTaskId: 't3' } }), read({ agent: 'design', sessionId: 'talk-1' }),
  ...['f1', ' plan the thing ', 'twin', 'none', 'f4', 'f5', ' '].map((workflow) => read({ workflow })), read({ workflow: 'f1', format: 'raw' }), read({ workflow: 'f1', taskId: 't1' }),
];

const query = (sql?: unknown): Step => ['query_db', sql === undefined ? {} : { sql }];
const querySteps: Step[] = [
  query(), query(' '), query('SELECT id, title, labels, archived_at FROM tasks ORDER BY id'), query(' SELECT 1 AS one, 2.5 AS half, NULL AS none, \'a|b\\c\nd\' AS text ; '), query('SELECT id FROM tasks WHERE 0'), query('SELECT description FROM tasks WHERE id = \'t1\''), query('SELECT id, description FROM tasks ORDER BY id'),
  query('WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 150) SELECT i FROM n'), query('WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100) SELECT i FROM n'), query('PRAGMA user_version'), query('SELECT 1 AS a, 2 AS a'), query('SELECT name FROM pragma_table_info(\'task_moves\') ORDER BY cid'), query('EXPLAIN QUERY PLAN SELECT 1'), query('SELECT 1e21 AS big, 1.0 AS whole, -0.5 AS less, 1e-7 AS small, 9007199254740991 AS most'),
  query('SELECT \'é😀\' AS "ключ", 1 AS "2", 3 AS "1"'), query('WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 101) SELECT i FROM n'), query('SELECT 9e999 AS most, -9e999 AS least'),
  // No row past the first 101 is read: one of them cannot be.
  query('WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000) SELECT abs(CASE WHEN i > 5000 THEN -9223372036854775807 - 1 ELSE i END) AS size FROM n'),
  query("SELECT x'68c3a921' AS bytes, x'' AS empty"),
];

const files = (params: Values, changes?: World): Step => ['get_session_files', params, changes];
const events = (params: Values, changes?: World): Step => ['get_session_events', params, changes];
const FILES: World = {
  rows: { a: [
    task('t1', 1), task('t2', 2, { title: 'Two', design_agent_conversation: design({ cliTarget: SSH }) }), task('t3', 3), session('s1', 't1', { agent_session_id: 'talk', started_at: '1', status: 'exited', exited_at: '2', cwd: '/a/.kangentic/worktrees/1' }),
    session('s2', 't1', { started_at: '3', suspended_at: '4', status: 'suspended', cwd: '/elsewhere' }), session('s3', 't1', { agent_session_id: 'odd', session_type: 'odd_agent', started_at: '2' }), session('s4', 't1', { agent_session_id: 'far', started_at: '0', cli_target: SSH, transcript_path: '/home/dev/f.jsonl' }), designRun('dd3', 't2'),
  ] },
  disk: { '/a/.kangentic/sessions/s1/events.jsonl': 'x', '/a/.kangentic/sessions/s1/responses/1.json': '{}', '/a/.kangentic/sessions/s2/status.json': '{}', '/files/talk.jsonl': 'x' },
  located: { talk: '/files/talk.jsonl', far: '/mirror/host-1/.claude/far.jsonl', 'design-talk': '/files/none.jsonl' },
};
const picked: Values[] = [
  {}, { taskId: '' }, { taskId: 'nope' }, { taskId: 't3' }, { taskId: 't2' }, { taskId: 't1' }, { taskId: '#1', sessionIndex: 1 }, { taskId: 't1', sessionIndex: 2 }, { taskId: 't1', sessionIndex: 3 }, { taskId: 't1', sessionIndex: 9 }, { taskId: 't1', sessionIndex: -1 }, { taskId: 't1', sessionIndex: 0.5 }, { taskId: 't1', sessionIndex: '1' },
  { sessionId: 's1' }, { sessionId: 'talk' }, { sessionId: 'nope' }, { sessionId: '', taskId: 't1' }, { sessionId: 'd1' }, { sessionId: 'design-talk' }, { taskId: 't2', agent: 'design' }, { taskId: 't2', agent: 'design', sessionIndex: 1 }, { taskId: 't1', agent: 'design' }, { agent: 'design' },
];
const lines = [
  '{"type":"prompt","ts":1000}', '{"hook_event_name":"Stop","type":"prompt","timestamp":"2000"}', ' {"event":"idle","time":"1970-01-01T00:00:03.000Z"} \r', '', 'not json', '{"type":"prompt","ts":null,"time":4000}', '{"type":5,"ts":5000}', '{"type":"tool","ts":"never"}', '{"type":"epoch","ts":"1970-01-01T00:00:00Z"}', '[1,2]', '"text"', '5', '0', 'null', 'true', 'false', '""',
  '\ufeff{"type":"marked","ts":9000}', '\u00a0', '{"type":"é😀","ts":"","b":1,"a":2}', '{"type":"prompt","ts":7000.5}', '{"2":1,"1":2,"type":"last"}', '{"type":"","ts":8000}',
];
const EVENTS: World = { rows: FILES.rows, disk: { '/a/.kangentic/sessions/s1/events.jsonl': lines.join('\n'), '/a/.kangentic/sessions/s2/events.jsonl': '', '/a/.kangentic/sessions/s3/events.jsonl': { text: `{"type":"many","pad":"${'x'.repeat(480)}"}\n`, times: 2100, end: '{"type":"end","ts":1}\n' }, '/a/.kangentic/sessions/dd3/events.jsonl': '{"type":"drew"}\n' } };
const eventSteps: Step[] = [
  events({ sessionId: 's1' }), events({ sessionId: 's2' }), events({ sessionId: 's3', tail: 2 }), events({ sessionId: 's3', eventTypes: ['end'] }), events({ sessionId: 's4' }), events({ taskId: 't1' }), events({ taskId: 'nope' }), events({ sessionId: 'dd3' }), events({ taskId: 't2', agent: 'design' }),
  ...([{ tail: 2 }, { tail: 0 }, { tail: -5 }, { tail: 1.9 }, { tail: 1e9 }, { tail: '2' }, { since: 2000 }, { since: 0 }, { since: -1 }, { since: '5' }, { eventTypes: ['prompt'] }, { eventTypes: ['Stop', 'idle', 5] }, { eventTypes: [] }, { eventTypes: [5] }, { eventTypes: 'prompt' }, { eventTypes: ['prompt'], since: 1500, tail: 1 }, { eventTypes: ['none'] }, { eventTypes: [''] }, { eventTypes: ['', 'last'] }] as Values[]).map((more) => events({ sessionId: 's1', ...more })),
];

export const sessions = {
  'task-stats': scenarios([[STATS, [
    stats({ taskId: 'nope' }), stats({ taskId: 't4' }), stats({ taskId: 't1' }), stats({ taskId: 't5' }), stats({ taskId: '#2' }, { report: report({ agents: [usedBy('main', 1), usedBy('isolated', null), usedBy('design', 0)] }) }),
    stats({ taskId: 't1' }, { report: report({ agents: [usedBy('main', 1.25), usedBy('isolated', 0.00005), usedBy('design', 1.5)] }), subagents: { bySubagentType: [subagents('Explore', 1200, 1), subagents(null, 1)], fanOuts: [] } }),
    stats({ taskId: 't3' }, { report: 'No report.', subagents: { bySubagentType: [subagents('a', 0)], fanOuts: [fanOut('x', 5, [])] } }),
    stats({ taskId: 't3' }, { subagents: { bySubagentType: [subagents('a', 3)], fanOuts: [fanOut(null, null, []), fanOut('x', null, ['a', 'b']), fanOut('x', Date.parse(NOW), ['a']), fanOut('x', 0, ['a']), fanOut('x', 60_000, ['a'])] } }),
    stats({ taskId: 't3' }, { subagents: { bySubagentType: [subagents('a', 3)], fanOuts: Array.from({ length: 7 }, (_, index) => fanOut('x', index * 3_600_000, ['a'])) } }), stats({ taskId: 't3' }, { noWorker: 'The index is restarting.' }),
    stats({}), stats({}, { noWorker: '' }), ...['tokens', 'cost', 'duration', 'toolCalls', 'linesChanged', 'other', ''].map((sortBy) => stats({ sortBy })), ...['LOGIN', 'é', 'door', 'nothing', '', '😀'].map((words) => stats({ query: words, sortBy: 'cost' })), stats({ taskId: '', query: null, sortBy: null }), stats({}, { summaries: {} }),
  ]], [{ rows: { a: manyTasks.map((id, index) => task(id, index + 1)) }, summaries: Object.fromEntries(manyTasks.map((id, index) => [id, summary(id, { totalInputTokens: index % 5, totalCostUsd: 0.1 * index })])) }, [stats({}), stats({ query: 'm2', sortBy: 'cost' })]]]),
  'usage-stats': scenarios([[{}, [
    ['get_usage_stats', {}], ['get_usage_stats', { period: 'year' }], ['get_usage_stats', { period: 5 }], ['get_usage_stats', { projectId: 5 }], ['get_usage_stats', { projectId: 'a' }], ['get_usage_stats', { allProjects: true }, { usage: 'No database.' }],
    usage({}), usage({}, { allProjects: true, projectId: null, period: 'live' }), usage({}, { allProjects: 'yes', period: 'today' }), usage(FULL), usage(FULL, { includeSeries: true, period: 'month' }), usage(FULL, { includeSeries: 'yes' }), usage({ indexRestarting: true } as Partial<UsageDashboardStats>),
    usage({ kpis: kpis({ burnRateTokensPerHour: 0.5, activeSessionsCovered: 1, activeMs: 30_000, waitingMs: 29_999, subagentTurnCount: 1 }), subagentBlindAgents: ['Codex'], perProject: [] }), usage({ perProject: [projectUsage('a'), projectUsage('b')], skippedProjects: [{ projectId: 'c', projectName: 'C' }] }),
    usage({ background: { totals: totals(), byJob: [], byDay: [] } } as never), usage({ background: { totals: totals({ calls: 1 }), byJob: [job('terminal_name', { calls: 1 })], byDay: [] }, designAgents: { totals: designUse(0), byModelEffort: [] } } as never),
    // Each period's words, and a period with no background calls.
    ...(['live', 'today', 'month', 'all'] as const).map((period) => usage({ period } as never)), usage({ background: undefined }),
  ]]]),
  'board-summary': scenarios([
    [{}, [summaryOfBoard(), summaryOfBoard({ slots: { running: 3, queued: 1, cap: null } }), summaryOfBoard({ noWorker: 'The index is restarting.' })]],
    [{ rows: { a: [
      labelled('t1', 1, ['ui', 'É'], { session_id: null }), labelled('t2', 2, ['ui', 'ui'], { swimlane_id: EXECUTING }), labelled('t3', 3, [], { swimlane_id: DONE, archived_at: NOW }), labelled('t4', 4, ['bug'], { swimlane_id: DONE, archived_at: NOW }), labelled('t5', 5, ['ui'], { swimlane_id: EXECUTING }), task('t6', 6, { swimlane_id: TESTING }),
      session('s1', 't2'), session('s2', 't5'), session('s3', 't6'), "UPDATE tasks SET session_id = 's1' WHERE id = 't2'", "UPDATE tasks SET session_id = 's2' WHERE id = 't5'", "UPDATE tasks SET session_id = 's3' WHERE id = 't6'", backlogItem('b1', ['bug', 'later']), backlogItem('b2', []),
      update(CODE_REVIEW, 'is_archived = 1'), update(PLANNING, 'is_ghost = 1'),
    ] }, labelColors: { ui: '#ff0000', other: '#00ff00' }, priorities: [{ label: 'Nothing', color: '#000' }, { label: 'High é', color: '#f00' }], summaries: STATS.summaries, slots: { running: 8, queued: 12, cap: 8 } }, [summaryOfBoard(), summaryOfBoard({ summaries: { t1: summary('s1') } })]],
    [{ rows: { a: [labelled('t1', 1, Array.from({ length: 34 }, (_, index) => `label ${'😀'.repeat(index % 4)} ${index}`)), labelled('t2', 2, ['label  0', 'x'.repeat(120)])] } }, [summaryOfBoard()]],
  ]),
  'sessions-list': scenarios([[{ rows: SESSIONS }, sessionSteps], [{ rows: SESSIONS, remote: REMOTE }, sessionSteps]]),
  'session-history': scenarios([[HISTORY, historySteps], [{ ...HISTORY, remote: REMOTE }, historySteps]]),
  'column-detail': scenarios([[COLUMN, [detail(), detail(''), detail('nope'), ...['to do', 'PLANNING', 'Executing', 'Code Review', 'Testing', 'Merge', 'Done'].map(detail)]], [{ rows: { a: COLUMN.rows?.a }, priorities: [{ label: 'None', color: '#000' }, { label: 'Soon', color: '#f00' }] }, [detail('Executing')]]]),
  'task-report': scenarios([[{ rows: { a: [task('t1', 7)] } }, [
    about({}), about({ taskId: '' }), about({ taskId: null }), about({ taskId: 'nope' }), about({ taskId: 9 }), about({ taskId: 't1' }), about({ taskId: 7 }, { report: report(), taskChanges: changed() }), about({ taskId: '#7' }, { taskChanges: 'Git did not answer.' }),
    about({ taskId: 't1' }, { report: report({ startedAt: 's', endedAt: 'e', route: [lane(2), lane(51)] as never, activity: { activeMs: 1, waitingMs: 2, approvalMs: 3, bands: [] }, agents: [usedBy('main', 1), usedBy('design', null)], agentTokenSource: 'ledger', knowledge: { commits: Array.from({ length: 101 }, (_, index) => commit(index)), commitCount: 140, changedFiles: ['x'], changedFileCount: 1 }, summaryState: { kind: 'written', text: 'It é.' } }), taskChanges: changed({ emptyReason: null, files: Array.from({ length: 201 }, (_, index) => file(index, index === 1 ? { oldPath: 'was', status: 'R', newestCommitSha: 'c' } : {})), totals: { insertions: 1, deletions: 2, filesChanged: 3 } }) }),
    ...(['off', 'indexing-off'] as const).map((kind) => about({ taskId: 't1' }, { report: report({ summaryState: { kind }, knowledge: { commits: [], commitCount: 0, changedFiles: [], changedFileCount: 0 } }), taskChanges: changed({ range: RANGE, totals: { insertions: 1, deletions: 2, filesChanged: 3 } }) })), about({ taskId: 't1' }, { taskChanges: changed({ range: RANGE }) }), about({ taskId: 't1' }, { report: 'No report.' }),
  ]]]),
  transcripts: scenarios([[TRANSCRIPTS, transcriptSteps],
    // One entry that is larger than the answer may be.
    [TRANSCRIPTS, ['result', 'full'].map((view) => read({ sessionId: 'talk-1', view, maxChars: 1000 }, { conversation: { entries: [said('big', 'word '.repeat(600))] } }))]]),
  'query-db': scenarios([[{ rows: { a: [task('t1', 1, { description: 'é😀|'.repeat(6000), labels: '["a"]' }), task('t2', 2, { description: `${'z'.repeat(996)}😀end` }), task('t3', 3, { description: 'q'.repeat(1000) })] } }, querySteps]]),
  'session-files': scenarios([
    [FILES, [...picked.map((params) => files(params)), files({ agent: 'design' }, { caller: { callerTaskId: 't2' } }), files({ sessionId: 's1' }, { located: { talk: { error: 'No folder.' } } })]],
    [{ ...FILES, remote: REMOTE, host: null }, [...[{ sessionId: 's1' }, { sessionId: 's2' }, { sessionId: 's4' }, { sessionId: 'dd3' }].flatMap((params) => [files(params, { host: null }), files(params, { host: { listening: [], presence: ['present', 'absent', 'present', 'absent', 'absent', 'present', 'present'] } })]), files({ sessionId: 's1' }, { host: { listening: [], presence: 'The link is down.' } })]],
  ]),
  'session-events': scenarios([[EVENTS, eventSteps], [{ ...EVENTS, remote: REMOTE }, eventSteps.slice(0, 5)],
    // A time that is neither a number nor a text.
    [{ rows: FILES.rows, disk: { '/a/.kangentic/sessions/s1/events.jsonl': '{"type":"odd","ts":true}\n{"type":"object","timestamp":{}}' } }, [events({ sessionId: 's1', since: 1 })]]]),
};
