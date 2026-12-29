// The sessions table.
import type Database from 'better-sqlite3';
import { resolveOwnSessionRecord } from '../../../../../../src/main/db/repositories/session-own-record';
import { SessionRepository, parseCarriedOwnerTurn, parseStoredTurnPosition, parseToolBreakdown } from '../../../../../../src/main/db/repositories/session-repository';
import { HELD_PAUSE_SOURCES } from '../../../../../../src/main/transition-engine/held-pause';
import { serializeOwedMessages } from '../../../../../../src/main/transition-engine/owed-messages';
import { type Call, EXECUTING, PLANNING, projectCalls, row, session, task } from './harness';

const sessions = (db: Database.Database) => {
  const repository = new SessionRepository(db);
  return new Proxy(repository, {
    get: (target, method: string) => (...values: unknown[]) => {
      if (method === 'markRunningAsOrphanedExcluding') return target.markRunningAsOrphanedExcluding(new Set(values[0] as string[]), new Set(values[1] as string[]));
      if (method === 'resolveOwnSessionRecord') return resolveOwnSessionRecord(target, values[0] as string | null, values[1] as string);
      return (target as unknown as Record<string, (...values: unknown[]) => unknown>)[method](...values);
    },
  });
};

const input = (id: string, values: object = {}) => ({
  id, task_id: 'a', session_type: 'claude_agent', isolated_swimlane_id: null, agent_session_id: null, command: 'claude --x "é🚀"', cwd: '/repo', permission_mode: null, prompt: null,
  status: 'running', exit_code: null, started_at: '2026-12-01T10:00:00.000Z', suspended_at: null, exited_at: null, suspended_by: null, ...values,
});
const position = (agentSessionId: string, byteOffset: number, values: object = {}) => ({ agentSessionId, byteOffset, startedAt: '2026-12-01T10:00:00.000Z', ...values });
const stat = (toolName: string, callCount: number, values: object = {}) => ({ toolName, callCount, totalDurationMs: 100, interruptedCount: 0, ...values });
const breakdown = (...rows: object[]) => JSON.stringify(rows);
const tasks: Call = ['sql', task('a'), task('b'), task('c')];
const metrics = (values: object = {}) => ({
  totalCostUsd: 1.25, totalInputTokens: 100, totalOutputTokens: 20, modelId: 'opus', modelDisplayName: 'Opus', totalDurationMs: 5000.5, toolCallCount: 3, toolBreakdown: breakdown(stat('Read', 3)), compactionCount: 1, usedPercentage: 12.5, ...values,
});
const nothing = { totalCostUsd: null, totalInputTokens: null, totalOutputTokens: null, modelId: null, modelDisplayName: null, totalDurationMs: null, toolCallCount: null, toolBreakdown: null, compactionCount: 0, usedPercentage: null };
const EVERY_LIST: Call[] = [['getResumable'], ['getOrphaned'], ['getRunningRemote'], ['getInterruptedExited'], ['getHeldPausedTaskIds'], ['listAllSessionIds'], ['listToolBreakdownRecordIds']];

const design = (sessionId: string, taskId: string, cost: number, values: object = {}) =>
  row('design_agent_usage', { session_id: sessionId, task_id: taskId, recorded_at: 't', session_started_at: '2026-12-01T08:00:00.000Z', cumulative_cost_usd: cost, context_input_tokens: 0, context_output_tokens: 0, tool_call_count: 0, compaction_count: 0, ...values });

const storedTexts = [
  null, '', 'not json', '[]', 'null', '1', '{}',
  JSON.stringify(position('talk', 0)), JSON.stringify(position('talk', 12)), JSON.stringify(position('talk', 0, { opensConversation: true })), JSON.stringify(position('talk', 5, { opensConversation: true })),
  JSON.stringify(position('talk', 5, { opensConversation: 'yes' })), JSON.stringify(position('', 0)), JSON.stringify(position('talk', -1)), JSON.stringify(position('talk', 1.5)), JSON.stringify(position('talk', 0, { startedAt: 'later' })),
  JSON.stringify(position('talk', 0, { startedAt: 5 })), '{"agentSessionId":"talk","byteOffset":3.0,"startedAt":"2026-12-01T10:00:00.000Z","more":1}', '{"agentSessionId":"talk","byteOffset":"3","startedAt":"2026-12-01T10:00:00.000Z"}',
  ...[['s-1'], ['s-1', 's-2'], [], ['s-1', ''], ['s-1', 2], 'x'].map((recordIds) => JSON.stringify(position('talk', 4, { recordIds }))),
  JSON.stringify(position('talk', 4.5, { recordIds: ['s-1'] })), JSON.stringify(position('cut \ud83d', 0, { recordIds: ['s-1'] })),
];
const storedBreakdowns = [
  null, '', 'not json', '{}', '[]', breakdown(stat('Read', 2), stat('Bash', 1, { waitedCount: 1, costUsd: 0.5, inputTokens: 1, outputTokens: 2, resultTokens: 3 })),
  breakdown(stat('Read', 2), { toolName: 'Bash' }, { ...stat('Edit', 1), toolName: 5 }), '[null, 1, "x", [], {"toolName":"Read","callCount":1,"totalDurationMs":1,"interruptedCount":"0"}]',
  breakdown(stat('cut \ud83d', 1)),
  ...['waitedCount', 'costUsd', 'inputTokens', 'outputTokens', 'resultTokens'].flatMap((name) => [breakdown(stat('Read', 1, { [name]: null })), breakdown(stat('Read', 1, { [name]: '1' }))]),
];

export default {
  'stored-turn-position': { call: parseStoredTurnPosition, inputs: storedTexts.map((text) => [text]) },
  'carried-owner-turn': { call: parseCarriedOwnerTurn, inputs: storedTexts.map((text) => [text]) },
  'parse-tool-breakdown': { call: parseToolBreakdown, inputs: storedBreakdowns.map((text) => [text]) },
  'held-pause-sources': { call: () => HELD_PAUSE_SOURCES, inputs: [[]] },
  'serialize-owed-messages': {
    call: serializeOwedMessages,
    inputs: [['lane', []], ['lane', [{ message: 'Hello "é🚀"\n\u007f\u2028', mode: 'immediate' }, { message: 'Later', mode: 'deferred', runId: 'run-1' }]]],
  },

  sessions: projectCalls(sessions, [
    // New rows, and the reads that find them.
    [
      tasks, ['listAll'], ['getLatestForTask', 'a'], ['findByAnyId', 's-1'], ['getLatestAgentSessionForTask', 'a'], ['resolveOwnSessionRecord', null, 'a'],
      ['insert', input('s-1')],
      ['insert', input('s-2', { agent_session_id: 'talk', status: 'queued', prompt: 'Do it', permission_mode: 'plan', started_at: '2026-12-01T11:00:00.000Z', cli_target: '{"kind":"ssh"}', start_head_sha: 'abc', transcript_path: '/t.jsonl', account_id: 'account-1' })],
      ['insert', input('s-3', { agent_session_id: 'talk', isolated_swimlane_id: PLANNING, started_at: '2026-12-01T12:00:00.000Z', status: 'exited', exit_code: 1, exited_at: 'x', suspended_at: 'y', suspended_by: 'low_memory' })],
      ['insert', input('s-4', { agent_session_id: 'talk', task_id: 'b', transcript_path: '/own.jsonl', started_at: '2026-12-01T13:00:00.000Z' })],
      ['insert', input('s-5', { agent_session_id: 'talk', task_id: 'b' })], ['insert', input('s-6', { agent_session_id: '' , task_id: 'b' })],
      ['insert', input('s-1')], ['insert', input('s-7', { task_id: 'gone' })],
      ['getLatestForTask', 'a'], ['listForTaskNewestFirst', 'a'], ['listIdsForTask', 'a'], ['listTaskReportRecords', 'a'],
      ['findByAnyId', 's-1'], ['findByAnyId', 'talk'], ['getLatestAgentSessionForTask', 'a'], ['getLatestAgentSessionForTask', 'c'],
      ['resolveOwnSessionRecord', 's-1', 'a'], ['resolveOwnSessionRecord', 'gone', 'a'], ['resolveOwnSessionRecord', '', 'b'], ['resolveOwnSessionRecord', null, 'c'],
      ['hasEarlierRecordOfConversation', 's-3', 'talk'], ['hasEarlierRecordOfConversation', 's-2', 'talk'], ['hasEarlierRecordOfConversation', 'gone', 'talk'],
      ['listIsolatedSince', 'a', '2026-12-01T12:00:00.000Z'], ['listIsolatedSince', 'a', '2026-12-01T12:00:00.001Z'],
      ['listCliTargetsOfTasks', []], ['listCliTargetsOfTasks', ['b', 'gone', 'a']], ['listCliTargetsOfTasks', [...Array.from({ length: 500 }, (_, index) => `t-${index}`), 'a']],
      ...EVERY_LIST,
      ['deleteByTaskId', 'a'], ['deleteByTaskId', 'a'], ['listAllSessionIds'],
    ],
    // The status, which only one of two callers changes.
    [
      tasks, ['sql', session('s-1', 'a', { agent_session_id: 'talk' }), session('s-2', 'b', { status: 'queued' }), session('s-3', 'c', { status: 'suspended' })],
      ['compareAndUpdateStatus', 's-1', 'running', 'suspended', { suspended_at: 'x', suspended_by: 'user' }], ['compareAndUpdateStatus', 's-1', 'running', 'suspended'],
      ['compareAndUpdateStatus', 's-1', ['running', 'suspended'], 'exited', { exit_code: 3, exited_at: 'y', suspended_by: null, agent_session_id: null }],
      ['compareAndUpdateStatus', 's-2', [], 'exited'], ['compareAndUpdateStatus', 'gone', 'running', 'exited'], ['compareAndUpdateStatus', 's-2', ['queued'], 'running', {}],
      ['updateAgentSessionId', 's-2', 'new'], ['updateCwd', 's-2', 'C:\\repo'], ['updateCwd', 'gone', 'x'],
      ['setTranscriptPath', 's-2', '/a'], ['setTranscriptPath', 'gone', '/a'], ['fillTranscriptPath', 's-2', '/b'], ['fillTranscriptPath', 's-3', '/b'],
      ['updateAppliedSettings', 's-2', {}], ['updateAppliedSettings', 's-2', { model: 'opus' }], ['updateAppliedSettings', 's-2', { model: null, effort: 'high' }], ['updateAppliedSettings', 's-2', { effort: null }],
      ['updatePtyGrid', 's-2', { cols: 120, rows: 40 }], ['markLaunchFailed', 's-2'], ['markConversationMissing', 's-2'], ['setStartBlockedReason', 's-2', 'worktree-missing'], ['markResultTokensRead', 's-2'],
      ['listAll'],
    ],
    // What a start of the app marks.
    [tasks, ['sql', session('s-1', 'a'), session('s-2', 'b', { status: 'queued' }), session('s-3', 'c', { status: 'exited' })], ['markAllRunningAsOrphaned'], ['markAllRunningAsOrphaned'], ...EVERY_LIST],
    [tasks, ['sql', session('s-1', 'a'), session('s-2', 'b'), session('s-3', 'c')], ['markRunningAsOrphanedExcluding', ['a'], ['s-2']]],
    [tasks, ['sql', session('s-1', 'a'), session('s-2', 'b')], ['markRunningAsOrphanedExcluding', [], ['s-2', 'gone']], ['markRunningAsOrphanedExcluding', ['b'], []], ['markRunningAsOrphanedExcluding', [], []]],
    // Which sessions each list takes.
    [
      tasks, ['sql',
        session('r-1', 'a', { cli_target: '{"kind":"ssh","hostId":"h"}' }), session('r-2', 'a', { cli_target: '{"kind":"wsl"}' }), session('r-3', 'a', { session_type: 'run_script', cli_target: '{"kind":"ssh"}' }),
        session('o-1', 'a', { status: 'orphaned' }), session('o-2', 'a', { status: 'orphaned', session_type: 'run_script' }),
        session('p-1', 'b', { status: 'suspended', suspended_by: 'user', started_at: '2' }), session('p-2', 'b', { status: 'suspended', suspended_by: 'user', started_at: '1' }), session('p-3', 'c', { status: 'suspended', suspended_by: 'system', started_at: '9' }),
        session('p-4', 'c', { status: 'suspended', suspended_by: 'low_memory', started_at: '9' }), session('p-5', 'c', { status: 'suspended', suspended_by: 'auto', started_at: '9', session_type: 'run_script' })],
      ...EVERY_LIST,
    ],
    [
      tasks, ['sql',
        session('x-1', 'a', { status: 'exited', exit_code: 1, agent_session_id: 't', started_at: '1' }), session('x-2', 'a', { status: 'exited', exit_code: 2, agent_session_id: 't', started_at: '2', tool_breakdown: '[]' }),
        session('x-3', 'a', { status: 'exited', exit_code: 1, agent_session_id: 't', started_at: '1', isolated_swimlane_id: PLANNING, tool_breakdown: '[]' }), session('x-4', 'a', { status: 'exited', exit_code: 1, agent_session_id: 't', started_at: '1', session_type: 'codex_agent' }),
        session('x-5', 'b', { status: 'exited', exit_code: 0, agent_session_id: 't' }), session('x-6', 'c', { status: 'exited', exit_code: 1 }), session('x-7', 'c', { status: 'exited', agent_session_id: 't', started_at: '9' }), session('x-8', 'b', { tool_breakdown: '[]' }),
        // A script that failed is no run that was cut off, whatever id it holds.
        session('x-9', 'c', { status: 'exited', exit_code: 1, agent_session_id: 't', started_at: '10', session_type: 'run_script' })],
      ...EVERY_LIST,
      ['getLatestForTaskByTypeAndIsolation', 'a', 'claude_agent', null], ['getLatestForTaskByTypeAndIsolation', 'a', 'claude_agent', PLANNING], ['getLatestForTaskByTypeAndIsolation', 'a', 'codex_agent', EXECUTING],
      ['getLatestForTaskByTypeAndIsolation', 'c', 'claude_agent', null], ['sql', "UPDATE sessions SET agent_never_ran_at = 'x', agent_session_id = NULL WHERE id = 'x-7'"], ['getLatestForTaskByTypeAndIsolation', 'c', 'claude_agent', null],
      ['sql', "UPDATE sessions SET owed_messages = 'x' WHERE id = 'x-6'"], ['getLatestForTaskByTypeAndIsolation', 'c', 'claude_agent', null],
    ],
    // What a waiting session is owed.
    [
      tasks, ['insert', input('s-1', { status: 'queued', prompt: 'Do it' })], ['insert', input('s-2', { status: 'queued', prompt: ' \n' })], ['insert', input('s-3', { status: 'queued', prompt: '  ' })], ['insert', input('s-4', { prompt: 'Do it' })],
      ...['s-1', 's-2', 's-3', 's-4', 'gone'].map((id): Call => ['markPromptOwed', id, PLANNING]),
      ['markMessagesOwed', 's-1', PLANNING, [{ message: 'One', mode: 'immediate' }, { message: 'Two', mode: 'deferred', runId: 'r' }]], ['markMessagesOwed', 's-4', PLANNING, []],
      ['clearQueuedMarks', 's-1'], ['clearQueuedMarks', 'gone'],
    ],
    [
      tasks, ['sql', session('s-1', 'a', { agent_session_id: 'talk' }), session('s-2', 'a', { agent_session_id: 'both' }), session('s-3', 'a', { agent_session_id: 'both' }), session('s-4', 'b', { agent_session_id: 'talk' }), session('s-5', 'b')],
      ...['s-1', 's-1', 's-2', 's-4', 's-5', 'gone'].map((id): Call => ['markAgentNeverRan', id]), ['clearAgentNeverRan', 's-1'], ['clearAgentNeverRan', 'gone'],
    ],
    // The owner's turn, from session to session.
    [
      tasks, ['sql', ...['s-1', 's-2', 's-3', 's-4'].map((id) => session(id, 'a'))],
      ['carryOpenTurn', 'gone', 's-2'], ['carryOpenTurn', 's-1', 's-2'], ['takeCarriedOwnerTurn', 's-1'], ['takeCarriedOwnerTurn', 'gone'],
      ['setOpenTurn', 's-1', position('talk', 0, { opensConversation: true })], ['setOpenTurn', 's-1', position('talk', 0, { opensConversation: true })], ['carryOpenTurn', 's-1', 'gone'], ['carryOpenTurn', 's-1', 's-2'],
      ['setOpenTurn', 's-2', position('talk', 90)], ['carryOpenTurn', 's-2', 's-3'], ['setOpenTurn', 's-3', position('other', 7)], ['carryOpenTurn', 's-3', 's-4'],
      ['takeCarriedOwnerTurn', 's-4'], ['takeCarriedOwnerTurn', 's-4'], ['setOpenTurn', 's-4', position('talk', 1)], ['setOpenTurn', 's-4', null], ['setOpenTurn', 's-4', null],
      ['sql', "UPDATE sessions SET carried_owner_turn = 'broken', open_turn = 'broken' WHERE id = 's-1'", "UPDATE sessions SET carried_owner_turn = '' WHERE id = 's-2'"], ['takeCarriedOwnerTurn', 's-2'], ['carryOpenTurn', 's-1', 's-2'],
      ['sql', "UPDATE sessions SET carried_owner_turn = 'broken' WHERE id = 's-1'"], ['takeCarriedOwnerTurn', 's-1'],
    ],
    // A second restart before the owner's turn is taken up.
    [
      tasks, ['sql', ...['s-1', 's-2', 's-3'].map((id) => session(id, 'a'))], ['setOpenTurn', 's-1', position('talk', 0)], ['carryOpenTurn', 's-1', 's-2'], ['carryOpenTurn', 's-2', 's-3'], ['takeCarriedOwnerTurn', 's-3'],
    ],
    // Numbers.
    [
      tasks, ['sql', session('s-1', 'a'), session('s-2', 'a'), session('s-3', 'a')], ['updateMetrics', 's-1', metrics()], ['updateMetrics', 's-1', nothing], ['updateMetrics', 'gone', metrics()],
      ['updateTranscriptTokens', 's-1', { totalInputTokens: 7, totalOutputTokens: 8 }],
      ['updateGitStats', 's-1', { linesAdded: 1, linesRemoved: 2, filesChanged: 3 }], ['setTaskGitStats', ['s-1', 's-2', 's-3'], 's-2', { linesAdded: 4, linesRemoved: 5, filesChanged: 6 }],
      ['setTaskGitStats', ['s-1', 's-2'], 'gone', { linesAdded: 9, linesRemoved: 9, filesChanged: 9 }], ['setTaskGitStats', ['s-3'], 's-3', { linesAdded: 1, linesRemoved: 0, filesChanged: 1 }],
    ],
    // Tool breakdowns.
    [
      tasks, ['sql', session('s-1', 'a'), session('s-2', 'a', { tool_call_count: 0, tool_breakdown: 'broken' }), session('s-3', 'a', { tool_call_count: 4, tool_breakdown: '[{"more":{"b":1,"a":2},"toolName":"Read","callCount":4,"resultTokens":5,"totalDurationMs":0.1,"interruptedCount":1,"waitedCount":2}]' }), session('s-4', 'a', { tool_call_count: 1, tool_breakdown: '[]' })],
      ['updateTranscriptToolCounts', 's-1', { toolCallCount: 2, toolBreakdown: [stat('Read', 1, { resultTokens: 9 }), stat('Bash', 1)] }], ['updateTranscriptToolCounts', 's-2', { toolCallCount: 0, toolBreakdown: [] }],
      ['updateTranscriptToolCounts', 's-1', { toolCallCount: 5, toolBreakdown: [stat('Bash', 5, { resultTokens: 11 }), stat('Read', 1)] }],
      ['mergeTranscriptResultTokens', 's-3', {}], ['mergeTranscriptResultTokens', 's-3', { Read: 5 }], ['mergeTranscriptResultTokens', 's-3', { Read: 6, Bash: 1 }], ['mergeTranscriptResultTokens', 's-2', { Read: 1 }], ['mergeTranscriptResultTokens', 's-4', { Read: 1 }], ['mergeTranscriptResultTokens', 'gone', { Read: 1 }],
      ['patchToolBreakdownDurations', 's-3', [stat('Read', 4, { interruptedCount: 1, totalDurationMs: 0.1, waitedCount: 2 })]], ['patchToolBreakdownDurations', 's-3', [stat('Read', 5, { interruptedCount: 1 })]], ['patchToolBreakdownDurations', 's-3', [stat('Read', 4)]],
      ['patchToolBreakdownDurations', 's-3', [stat('Read', 9), stat('Read', 4, { interruptedCount: 1, totalDurationMs: 250 })]], ['patchToolBreakdownDurations', 's-3', [stat('Read', 4, { interruptedCount: 1, totalDurationMs: 250, waitedCount: 1 })]], ['patchToolBreakdownDurations', 's-3', []],
      ['patchToolBreakdownDurations', 'gone', []],
      // One row that is not well formed keeps the whole list as it is.
      ['sql', session('s-5', 'a', { tool_call_count: 1, tool_breakdown: breakdown(stat('Read', 1), { toolName: 'Bash' }) })], ['mergeTranscriptResultTokens', 's-5', { Read: 9 }], ['patchToolBreakdownDurations', 's-5', [stat('Read', 1, { totalDurationMs: 250 })]],
    ],
    // The sessions before the one that is shown.
    [
      tasks, ['getEarlierRunToolTotals', 'a', null, 'x'],
      ['sql', session('s-1', 'a', { started_at: '2', tool_call_count: 3, tool_breakdown: breakdown(stat('Read', 2, { waitedCount: 1 }), stat('Bash', 1)) }), session('s-2', 'a', { started_at: '1', tool_call_count: 2, tool_breakdown: breakdown(stat('Bash', 1, { costUsd: 0.5 }), stat('Read', 1, { waitedCount: 2 })) }),
        session('s-3', 'a', { started_at: '3' }), session('s-4', 'a', { started_at: '4', tool_call_count: 50 }), session('s-5', 'a', { isolated_swimlane_id: PLANNING, tool_call_count: 7 })],
      ['listEarlierRunRecords', 'a', null, 's-4'], ['listEarlierRunRecords', 'a', PLANNING, 's-4'], ['listEarlierRunRecords', 'a', PLANNING, 's-5'], ['getEarlierRunToolTotals', 'a', null, 's-4'],
    ],
    // Summaries: a resumed conversation, a session of its own, one with no cost, and Design agents.
    [
      tasks, ['getSummaryForTask', 'a'], ['listAllSummaries'],
      ['sql',
        session('s-1', 'a', { agent_session_id: 'talk', started_at: '2026-12-01T10:00:00.000Z', exited_at: '2026-12-01T11:00:00.000Z', total_cost_usd: 2, total_duration_ms: 100, total_input_tokens: 10, total_output_tokens: 1, tool_call_count: 2, compaction_count: 1, lines_added: 5, lines_removed: 1, files_changed: 2, model_display_name: 'Opus', exit_code: 1, tool_breakdown: breakdown(stat('Read', 2)) }),
        session('s-2', 'a', { agent_session_id: 'talk', started_at: '2026-12-02T10:00:00.000Z', suspended_at: '2026-12-02T11:00:00.000Z', total_cost_usd: 3.5, total_duration_ms: 90, tool_call_count: 1, files_changed: 7, tool_breakdown: breakdown(stat('Bash', 1), stat('Read', 1)) }),
        session('s-3', 'a', { started_at: '2026-12-01T09:00:00.000Z', total_cost_usd: 1, total_input_tokens: 4, lines_added: 3 }), session('s-4', 'a', { started_at: '2026-12-03T10:00:00.000Z', lines_added: 100, files_changed: 50, tool_breakdown: breakdown(stat('Edit', 9)) }),
        session('s-5', 'b', { total_cost_usd: 0, tool_breakdown: 'broken' }), design('d-1', 'a', 0.5, { conversation_id: 'draw' }), design('d-2', 'a', 0.75, { conversation_id: 'draw' }), design('d-3', 'c', 2)],
      ['getSummaryForTask', 'a'], ['getSummaryForTask', 'b'], ['getSummaryForTask', 'c'], ['getSummaryForTask', 'gone'], ['listAllSummaries'],
      ['sql', 'DROP TABLE design_agent_usage'], ['getSummaryForTask', 'a'], ['getSummaryForTask', 'c'], ['listAllSummaries'],
    ],
  ]),
};
