// What a session used, written down when it ends, and what its transcript says of that later.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { projectDbs } from '../../../../../../src/main/db/database';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { UsageHistoryRepository } from '../../../../../../src/main/db/repositories/usage-history-repository';
import * as metrics from '../../../../../../src/main/ipc/handlers/session-metrics';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import { forgetWorkflowAgentEffort, recordWorkflowAgentEffort } from '../../../../../../src/main/workflows/workflow-agent-effort';
import type { Session } from '../../../../../../src/shared/types';
import { session } from '../../../task-lifecycle/fixtures/record/small';
import { contextOf, Fake, openDatabases, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { row, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';

interface Reads { agent: string; sessionType: string; usage?: boolean; toolCounts?: boolean; toolResultTokens?: boolean; scopesByTime?: boolean; resumeKeepsSessionModel?: boolean }

const adapterOf = (reads: Reads | undefined) => reads && {
  name: reads.agent,
  sessionType: reads.sessionType,
  transcriptUsage: reads.usage ? () => null : undefined,
  transcriptToolCounts: reads.toolCounts ? () => null : undefined,
  transcriptToolResultTokens: reads.toolResultTokens ? () => null : undefined,
  scopesTranscriptReadsByTime: reads.scopesByTime,
  resumeKeepsSessionModel: reads.resumeKeepsSessionModel,
};

/** `sessionManager`, for what a session has used. */
export const meteredSessions = (fake: Fake) => ({
  getSession: (id: string) => ((fake.quiet('sessions') ?? []) as Session[]).find((known) => known.id === id),
  getSessionAgentName: (id: string) => fake.quiet('agent-name', id) ?? undefined,
  getUsageCache: () => new Proxy({}, { get: (_, id) => fake.quiet('usage', id) ?? undefined }),
  getToolCallCount: (id: string) => fake.quiet('tool-calls', id) ?? 0,
  getToolBreakdown: (id: string) => fake.quiet('tools', id) ?? [],
  getCompactionCount: (id: string) => fake.quiet('compactions', id) ?? 0,
  remoteTranscriptSettled: (id: string) => (fake.quiet('is-remote', id) ? fake.later('last-copy', id).then(() => {}) : null),
});

/** The agents and the search worker, in the place of the original's. */
export function standInReads(fake: Fake): () => void {
  Object.assign(agentRegistry, {
    get: (name: string) => adapterOf(fake.quiet('agents', name) as Reads | undefined),
    getBySessionType: (type: string) => adapterOf(fake.quiet('agent-types', type) as Reads | undefined),
  });
  Object.assign(retrievalClient, {
    call: (method: string, params: unknown, options?: { timeoutMs?: number | null }) => fake.later('index', method, params, options?.timeoutMs === null ? 'never' : 'default'),
  });
  metrics.resetResultTokenFillsForTests();
  return () => {
    for (const name of ['get', 'getBySessionType']) Reflect.deleteProperty(agentRegistry, name);
    Reflect.deleteProperty(retrievalClient, 'call');
  };
}

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  contextOf(fake);
  const live = meteredSessions(fake) as unknown as SessionManager;
  const db = projectDbs.get('p')!;
  const [sessions, history] = [new SessionRepository(db), new UsageHistoryRepository(db)];
  const restore = standInReads(fake);
  return {
    end: () => { restore(); forgetWorkflowAgentEffort('w'); },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    sql: (statement: string) => { db.exec(statement); },
    rows: (query: string) => db.prepare(query).all(),
    // Its project is deleted. The recorder's database has other words for that than the app's.
    close: () => { db.prepare = () => { throw new TypeError('The database connection is not open'); }; },
    effort: (id: string, effort: string | null) => { recordWorkflowAgentEffort(id, effort); },
    capture: (id: string, recordId: string, startedAt: string, type: string | null) => { metrics.captureSessionMetrics(live, sessions, history, id, recordId, startedAt, type); },
    workflow: (of: Session) => { metrics.captureWorkflowAgentUsage(live, history, of); },
    tokens: (id: string, recordId: string) => { metrics.refineTranscriptTokens(live, sessions, id, recordId); },
    counts: (id: string, recordId: string) => { metrics.refineTranscriptToolCounts(live, sessions, id, recordId); },
    results: (id: string, isKnown = true) => metrics.readTranscriptToolResultTokens(live, isKnown ? sessions : null, id),
    fill: (id: string, queued: boolean) => metrics.fillEarlierRunResultTokens(live, sessions, id, { queued }),
  };
}

export const usage = (changes: { window?: object; cost?: object; model?: object; transcriptPath?: string } = {}) => ({
  contextWindow: { usedPercentage: 12.5, usedTokens: 25_000, cacheTokens: 20_000, totalInputTokens: 24_000, totalOutputTokens: 1000, contextWindowSize: 200_000, ...changes.window },
  cost: { totalCostUsd: 1.25, totalDurationMs: 90_000, ...changes.cost },
  model: { id: 'claude-opus-5-5', displayName: 'Opus 5.5', ...changes.model },
  ...(changes.transcriptPath === undefined ? {} : { transcriptPath: changes.transcriptPath }),
});
const tool = (toolName: string, callCount: number, more: object = {}) => ({ toolName, callCount, totalDurationMs: callCount * 10, interruptedCount: 0, ...more });
const tools = (...list: object[]) => JSON.stringify(list);
export const CLAUDE: Reads = { agent: 'claude', sessionType: 'claude_agent', usage: true, toolCounts: true, toolResultTokens: true, scopesByTime: true };
const GROK: Reads = { agent: 'grok', sessionType: 'grok_agent', usage: true, toolCounts: true };
const PLAIN: Reads = { agent: 'plain', sessionType: 'plain_agent' };
const AGENTS = { agents: { $by: { claude: CLAUDE, grok: GROK, plain: PLAIN } }, 'agent-types': { $by: { claude_agent: CLAUDE, grok_agent: GROK, plain_agent: PLAIN } } };

const RECORDS: Call = ['rows', 'SELECT id, total_cost_usd, total_input_tokens, total_output_tokens, model_id, model_display_name, total_duration_ms, tool_call_count, tool_breakdown, compaction_count, used_percentage, result_tokens_read_at FROM sessions ORDER BY started_at, id'];
const HISTORY: Call = ['rows', 'SELECT * FROM usage_history ORDER BY session_record_id'];
const [T1, T2, T3, T4] = [1, 2, 3, 4].map((day) => `2026-12-0${day}T00:00:00.000Z`);
const WSL = '{"kind":"wsl","distro":"Ubuntu"}';

const CAPTURES: Array<[World, Call[]]> = [
  // Nothing was heard, then something, then a conversation that goes on in a second run.
  [{ sql: { p: [taskRow('t'), sessionRow('s', 't', { agent_session_id: 'c', applied_effort: 'high', started_at: T1 }), sessionRow('s2', 't', { agent_session_id: 'c', started_at: T2 })] }, answers: { 'tool-calls': 2, compactions: 1 } }, [
    ['capture', 's', 's', T1, 'claude_agent'], RECORDS, HISTORY,
    ['now', 'usage', usage()], ['now', 'tools', [tool('Read', 2, { resultTokens: 7 }), tool('Bash', 1)]], ['now', 'agent-name', 'claude'],
    ['capture', 's', 's', T1, 'claude_agent'], RECORDS, HISTORY,
    ['now', 'usage', usage({ cost: { totalCostUsd: 3, totalDurationMs: 100_000 }, window: { totalInputTokens: 30_000 } })], ['capture', 's2', 's2', T2, null], RECORDS, HISTORY,
    // The record is found by its conversation too, and none is no failure.
    ['capture', 's', 'c', T1, 'claude_agent'], ['capture', 's', 'nobody', T3, null], HISTORY,
  ]],
  // The conversation of a column.
  [{ sql: { p: [taskRow('t'), sessionRow('s', 't', { agent_session_id: 'c', isolated_swimlane_id: 'lane' })] }, answers: { usage: usage(), 'agent-name': 'claude' } }, [['capture', 's', 's', T1, 'claude_agent'], RECORDS, HISTORY]],
  // What the agent says of its context window.
  ...[{ contextWindowSize: 0 }, { usedPercentage: 0 }, { usedTokens: 0, usedPercentage: 0 }, { usedTokens: 0 }, { contextWindowSize: 0, usedTokens: 0, usedPercentage: 0 }].map((window): [World, Call[]] => [
    { sql: { p: [taskRow('t'), sessionRow('s', 't')] }, answers: { usage: usage({ window }) } }, [['capture', 's', 's', T1, null], ['rows', 'SELECT used_percentage FROM sessions']],
  ]),
  [{ sql: { p: [taskRow('t'), sessionRow('s', 't'), 'DROP TABLE usage_history'] }, answers: { usage: usage() } }, [['capture', 's', 's', T1, null], RECORDS]],
];

const agentOf = (changes: object) => session('w', { startedAt: T1, agentSessionId: 'c', ...changes });
const WORKFLOWS: Array<[World, Call[]]> = [
  [{ sql: { p: [] }, answers: { ...AGENTS, 'tool-calls': 4, compactions: 2, 'agent-name': 'claude' } }, [
    ['workflow', agentOf({})], HISTORY, ['now', 'usage', usage()], ['workflow', agentOf({ agentSessionId: null })], ['workflow', agentOf({ agentSessionId: '' })], HISTORY,
    ['workflow', agentOf({})], HISTORY, ['effort', 'w', 'high'], ['workflow', agentOf({})], HISTORY,
    ['now', 'usage', usage({ model: { effort: 'low' }, cost: { totalCostUsd: 2 } })], ['workflow', agentOf({})], HISTORY,
    ['workflow', session('w2', { startedAt: T2, agentSessionId: 'c' })], HISTORY,
  ]],
  [{ sql: { p: [] }, answers: { ...AGENTS, usage: usage() } }, [
    ['workflow', agentOf({})], HISTORY, ['now', 'agent-name', 'gone'], ['workflow', agentOf({})], HISTORY, ['sql', 'DROP TABLE usage_history'], ['workflow', agentOf({})],
  ]],
];

const running = (changes: object = {}) => [session('s', { taskId: 't', startedAt: T3, cwd: '/live', ...changes })];
const ONE = { p: [taskRow('t'), sessionRow('s', 't', { agent_session_id: 'c', cwd: '/work', started_at: T3, cli_target: WSL })] };
const READ = { usage: { inputTokens: 500, outputTokens: 60 }, counts: { toolCallCount: 3, toolBreakdown: [tool('Read', 2, { resultTokens: 9 }), tool('Bash', 1)] } };
const both: Call[] = [['tokens', 's', 's'], ['counts', 's', 's']];
const KNOWN = { ...AGENTS, 'agent-name': 'claude' };
const byMethod = (read: unknown, counts: unknown, results: unknown = null) => ({ $by: { 'transcript.usage': read, 'transcript.toolCounts': counts, 'transcript.toolResultTokens': results } });
const after = (milliseconds: number, value: unknown = null) => ({ $after: milliseconds, $value: value });

const REFINES: Array<[World, Call[]]> = [
  // One after the other, though both are asked for at once.
  [{ sql: ONE, answers: { ...KNOWN, sessions: running(), index: byMethod(after(10, READ.usage), after(5, READ.counts)) } }, [
    ...both, ['tick', 9], RECORDS, ['tick', 1], RECORDS, ['tick', 5], RECORDS,
  ]],
  // The path that the agent said, no path, and no session that runs.
  [{ sql: ONE, answers: { ...KNOWN, usage: usage({ transcriptPath: '/logs/c.jsonl' }), index: byMethod(READ.usage, READ.counts) } }, [...both, RECORDS, ['tokens', 's', 'nobody'], ['counts', 's', 'nobody']]],
  [{ sql: { p: [taskRow('t'), sessionRow('s', 't'), sessionRow('s1', 't', { agent_session_id: '' }), sessionRow('s2', 't', { agent_session_id: 'c', cwd: '' })] }, answers: { ...KNOWN, usage: usage({ transcriptPath: '' }) } }, [
    ...both, ['tokens', 's', 's1'], ['tokens', 's', 's2'], ['tokens', 's', 'nobody'],
  ]],
  // Agents that cannot say it, or have no name.
  [{ sql: ONE, answers: AGENTS }, [...both, ['now', 'agent-name', ''], ...both, ['now', 'agent-name', 'plain'], ...both, ['now', 'agent-name', 'gone'], ...both]],
  // Nothing is known of the transcript, or the worker fails, or the record has a count of its own.
  [{ sql: ONE, answers: { ...KNOWN, index: byMethod(null, null) } }, [
    ...both, RECORDS, ['now', 'index', { $throws: 'The worker is gone' }], ...both, RECORDS,
    ['sql', `UPDATE sessions SET tool_call_count = 8, tool_breakdown = '${tools(tool('Read', 7), tool('Edit', 1))}'`], ['now', 'index', byMethod(READ.usage, READ.counts)], ...both, RECORDS,
    ['now', 'index', byMethod(READ.usage, { toolCallCount: 0, toolBreakdown: [] })], ['sql', 'UPDATE sessions SET tool_call_count = 0'], ...both, RECORDS,
  ]],
  // The transcript is on another computer, and its last copy is under way.
  [{ sql: ONE, answers: { ...KNOWN, 'is-remote': true, 'last-copy': after(100), index: byMethod(READ.usage, READ.counts) } }, [...both, ['tick', 99], ['tick', 1], RECORDS]],
  // The project is deleted while the transcript is read, and a write that fails.
  [{ sql: ONE, answers: { ...KNOWN, index: byMethod(after(10, READ.usage), after(10, READ.counts)) } }, [...both, ['close'], ['tick', 10], ['tick', 10]]],
  // The next read may begin before the last one is written, so each is alone.
  [{ sql: ONE, answers: { ...KNOWN, index: byMethod(after(10, READ.usage), after(10, READ.counts)) } }, [['tokens', 's', 's'], ['sql', 'DROP TABLE sessions'], ['tick', 10], ['tokens', 's', 's']]],
  [{ sql: ONE, answers: { ...KNOWN, index: byMethod(after(10, READ.usage), after(10, READ.counts)) } }, [['counts', 's', 's'], ['sql', 'DROP TABLE sessions'], ['tick', 10], ['counts', 's', 's']]],
  // An agent that reads only whole conversations: the first run is counted, and the second is not.
  [{ sql: { p: [taskRow('t'), sessionRow('s', 't', { agent_session_id: 'c', started_at: T1 }), sessionRow('s2', 't', { agent_session_id: 'c', started_at: T2 }), sessionRow('s3', 't', { started_at: T3 })] }, answers: { ...AGENTS, 'agent-name': 'grok', usage: usage({ transcriptPath: '/logs/c.jsonl' }), index: byMethod(READ.usage, READ.counts) } }, [
    ['counts', 's', 's'], ['counts', 's2', 's2'], ['counts', 's3', 's3'], ['counts', 's4', 's4'], ['now', 'agent-name', 'claude'], ['counts', 's2', 's2'], RECORDS,
  ]],
  // A start that is no date.
  [{ sql: ONE, answers: { ...KNOWN, sessions: running({ startedAt: 'soon' }), index: byMethod(null, READ.counts) } }, [['counts', 's', 's']]],
];

const LACKS = tools(tool('Read', 2), tool('Bash', 1));
const ran = (id: string, startedAt: string, changes: object = {}) => sessionRow(id, 't', { agent_session_id: 'c', cwd: `/${id}`, started_at: startedAt, tool_breakdown: LACKS, ...changes });
const TRACK = { p: [taskRow('t'), ran('a', T1), ran('b', T2), sessionRow('s', 't', { agent_session_id: 'c', cwd: '/work', started_at: T3 })] };
const LIVE = { ...KNOWN, sessions: running() };
const results = (answer: unknown) => ({ index: byMethod(null, null, answer) });

const RESULTS: Array<[World, Call[]]> = [
  // The earlier runs are read first, once. The one that runs is read each time.
  [{ sql: TRACK, answers: { ...LIVE, ...results({ Read: 5, Edit: 1 }) } }, [['results', 's'], RECORDS, ['results', 's'], ['fill', 's', true], ['fill', 's', false]]],
  // No transcript in any folder is not read again, and an answer that fits nothing is written down.
  [{ sql: TRACK, answers: { ...LIVE, ...results(null) } }, [['results', 's'], ['results', 's'], RECORDS]],
  [{ sql: TRACK, answers: { ...LIVE, ...results({ Edit: 1 }) } }, [['fill', 's', false], RECORDS, ['results', 's']]],
  [{ sql: TRACK, answers: { ...LIVE, ...results({}) } }, [['fill', 's', true], RECORDS]],
  // A session that is gone from the app, one that nobody knows, and one with no records.
  [{ sql: TRACK, answers: { ...KNOWN, ...results({ Read: 5 }) } }, [['results', 's'], ['results', 'nobody'], ['fill', 'nobody', true], ['results', 's', false], RECORDS]],
  [{ sql: TRACK, answers: { ...LIVE, usage: usage({ transcriptPath: '/logs/c.jsonl' }), ...results({ Read: 5 }) } }, [['results', 's', false], ['now', 'agent-name', 'plain'], ['results', 's'], ['results', 's', false]]],
  // The first folder of one that is gone has nothing.
  [{ sql: TRACK, answers: { ...KNOWN, ...results({ $each: [null, { Read: 5 }] }) } }, [['results', 's'], RECORDS]],
  // The runs that lack nothing, or that nobody can read, and a conversation of a column.
  [{ sql: { p: [
    taskRow('t'), ran('a', T1, { result_tokens_read_at: T2 }), ran('b', T1, { tool_breakdown: tools(tool('Read', 1, { resultTokens: 3 }), tool('Bash', 1)) }), ran('c1', T1, { tool_breakdown: null }), ran('d', T1, { tool_breakdown: 'not a list' }),
    ran('e', T1, { session_type: 'grok_agent' }), ran('f', T1, { session_type: 'gone' }), ran('g', T1, { agent_session_id: null }), ran('h', T1, { cwd: '' }), ran('i', 'soon'), ran('j', T2, { isolated_swimlane_id: 'lane' }), ran('k', T2, { result_tokens_read_at: '', cli_target: WSL, agent_session_id: 'other' }),
  ] }, answers: { ...LIVE, ...results({ Read: 5, Bash: 2.5 }) } }, [
    ['results', 's'], RECORDS, ['now', 'sessions', running({ isolatedSwimlaneId: 'lane' })], ['results', 's'], ['now', 'sessions', running({ startedAt: 'soon', isolatedSwimlaneId: 'lane' })], ['results', 's'],
  ]],
  // Where a run is looked for.
  [{ sql: { p: [taskRow('t'), ran('a', T1), ran('b', T1, { agent_session_id: 'other', started_at: T2 }), ran('d', T2, { cwd: '/a' }), ran('e', T3, { result_tokens_read_at: T3 }), ran('f', T3, { cwd: '', started_at: T4 })] }, answers: { ...LIVE, sessions: running({ startedAt: '2026-12-05T00:00:00.000Z' }), ...results(null) } }, [['fill', 's', false]]],
  // The second folder has it.
  [{ sql: TRACK, answers: { ...LIVE, index: { $each: [null, { Read: 1 }, null, { Read: 2 }] } } }, [['fill', 's', false], RECORDS]],
  // One that waits is overtaken by one that a user waits for, and one that reads is shared.
  [{ sql: TRACK, answers: { ...LIVE, index: byMethod(after(100), null, after(10, { Read: 5 })) } }, [
    ['tokens', 's', 's'], ['fill', 's', true], ['fill', 's', true], ['fill', 's', false], ['fill', 's', false], ['tick', 10], RECORDS, ['tick', 90], ['tick', 10], ['fill', 's', true],
  ]],
  [{ sql: TRACK, answers: { ...LIVE, ...results(after(10, { Read: 5 })) } }, [['fill', 's', true], ['fill', 's', false], ['tick', 10], ['tick', 10], RECORDS]],
  // A read that fails is tried again ten seconds later.
  [{ sql: { p: [TRACK.p[0], TRACK.p[3]] }, answers: { ...LIVE, ...results({ $throws: 'The worker is gone' }) } }, [['results', 's']]],
  // The figures a user waits for do not stand in line behind a read in the background.
  [{ sql: TRACK, answers: { ...LIVE, index: byMethod(after(100), null, after(10, { Read: 5 })) } }, [['tokens', 's', 's'], ['results', 's'], ['tick', 10], ['tick', 10], RECORDS, ['tick', 80], ['tick', 10]]],
  [{ sql: { p: [TRACK.p[0], TRACK.p[1], TRACK.p[3]] }, answers: { ...LIVE, ...results({ $throws: 'The worker is gone' }) } }, [
    ['fill', 's', false], ['fill', 's', false], ['now', 'index', byMethod(null, null, { Read: 5 })], ['tick', 9999], ['fill', 's', true], ['tick', 1], ['fill', 's', true], RECORDS,
  ]],
  // So is one whose write fails.
  [{ sql: { p: [TRACK.p[0], TRACK.p[1], TRACK.p[3]] }, answers: { ...LIVE, ...results({ Read: 5 }) } }, [
    ['sql', "CREATE TRIGGER stop BEFORE UPDATE ON sessions BEGIN SELECT RAISE(ABORT, 'No'); END"], ['fill', 's', false], ['sql', 'DROP TRIGGER stop'], ['tick', 9999], ['fill', 's', false], RECORDS, ['tick', 1], ['fill', 's', false], RECORDS,
  ]],
  // The project is deleted while a run is read, and tables that are gone.
  [{ sql: TRACK, answers: { ...LIVE, ...results(after(10, { Read: 5 })) } }, [['results', 's'], ['close'], ['tick', 10]]],
  [{ sql: TRACK, answers: { ...LIVE, ...results(after(10, { Read: 5 })) } }, [['results', 's'], ['sql', 'DROP TABLE sessions'], ['tick', 10], ['results', 's'], ['fill', 's', true], ['now', 'sessions', []], ['fill', 's', true], ['results', 's']]],
  [{ sql: { p: [...TRACK.p, row('sessions', { id: 'x', task_id: 't', session_type: 'claude_agent', command: 'claude', cwd: '/x', started_at: T4 })] }, answers: { ...LIVE, 'agent-name': '', ...results({ Read: 5 }) } }, [['results', 's']]],
];

export default {
  'session-usage': scenarios(app, CAPTURES),
  'workflow-agent-usage': scenarios(app, WORKFLOWS),
  'transcript-reads': scenarios(app, REFINES),
  'tool-result-tokens': scenarios(app, RESULTS),
};
