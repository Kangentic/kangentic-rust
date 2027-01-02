// What sessions leave behind: transcripts, messages, moves, Command Terminal conversations and costs.
import type Database from 'better-sqlite3';
import { type CommandTerminalHistoryRow, CommandTerminalHistoryRepository } from '../../../../../../src/main/db/repositories/command-terminal-history-repository';
import { resetGlobalDb } from '../../../../../../src/main/db/database';
import { SentSessionMessageRepository } from '../../../../../../src/main/db/repositories/sent-session-message-repository';
import { TaskMoveRepository } from '../../../../../../src/main/db/repositories/task-move-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { TranscriptRepository } from '../../../../../../src/main/db/repositories/transcript-repository';
import { UsageHistoryRepository } from '../../../../../../src/main/db/repositories/usage-history-repository';
import { type Call, CODE_REVIEW, DONE, EXECUTING, PLANNING, TO_DO, id, projectCalls, row, session, task, withMethods } from './harness';

const oldTranscript = (sessionId: string, transcript: string, size: number) =>
  row('session_transcripts', { session_id: sessionId, transcript, size_bytes: size, created_at: 'c', updated_at: 'u' });
const piece = (sessionId: string, seq: number, text: string, at: string) =>
  row('session_transcript_chunks', { session_id: sessionId, seq, chars: text.length, bytes: Buffer.byteLength(text), created_at: at, text });
const everyTail = (sessionId: string, sizes: number[]) => sizes.map((size): Call => ['getTranscriptTail', sessionId, size]);

/** 1 for a name the user gave is `true` in the port. */
const named = (found: CommandTerminalHistoryRow | null) => found && { ...found, named_by_user: found.named_by_user === 1 };
const history = (db: Database.Database) => {
  const repository = new CommandTerminalHistoryRepository(db);
  return new Proxy(repository, {
    get: (target, method: string) => (...values: unknown[]) => {
      if (method === 'deleteUnusedExcept') return target.deleteUnusedExcept(new Set(values[0] as string[]));
      if (method === 'get') return named(target.get(values[0] as string));
      if (method === 'listUsed' || method === 'listOpenUsed') return target[method]().map(named);
      return (target as unknown as Record<string, (...values: unknown[]) => unknown>)[method](...values);
    },
  });
};
const opened = (agentSessionId: string, values: object = {}) => ({ agentSessionId, agentName: 'claude', cwd: '/repo', label: null, touched: false, ...values });
const everyValue = { label: 'Fix it', touched: true, cliTarget: 'wsl', slot: 'slot-1', taskTag: 'tag', grid: { cols: 120, rows: 40 }, model: 'opus', effort: 'high' };

const agent = { caller_session_id: 'caller-s', caller_task_id: 'caller-t', caller_project_id: 'caller-p' };
const nobody = { caller_session_id: null, caller_task_id: null, caller_project_id: null };
const sent = (sessionId: string, status: string, values: object = {}) => ({ session_id: sessionId, ...agent, message: 'Hello é🚀', status, error: null, ...values });
const toDesign = (taskId: string, status: string, values: object = {}) => ({ taskId, ...agent, message: 'Draw it', status, ...values });

const move = (moveId: string, taskId: string, to: string, at: string, values: object = {}) =>
  row('task_moves', { id: moveId, task_id: taskId, from_swimlane_id: null, to_swimlane_id: to, origin: 'user', reason: null, at, ...values });

const usage = (sessionRecordId: string, startedAt: string, values: object = {}) => ({
  sessionRecordId, sessionStartedAt: startedAt, sessionType: 'claude_agent', conversationId: 'talk', cumulativeCostUsd: 1.5, totalInputTokens: 100, totalOutputTokens: 50,
  cumulativeDurationMs: 1000, toolCallCount: 4, modelId: 'opus', modelDisplayName: 'Opus', compactionCount: 1, agent: 'claude', effort: 'high', ...values,
});
const [DAY_1, DAY_2, DAY_3] = ['2026-12-01T10:00:00.000Z', '2026-12-02T10:00:00.000Z', '2026-12-03T10:59:59.999Z'];
const turn = (turnId: string, sessionId: string | null, ts: number | null, values: object = {}) =>
  row('conversation_turn_usage', { turn_uuid: turnId, session_id: sessionId, ts, input_tokens: 10, output_tokens: 3, recorded_at: 't', ...values });
const ledger = (db: Database.Database) => withMethods(new UsageHistoryRepository(db), {
  // The task's dev server port goes too, in a global database of its own.
  deleteTask: (_, taskId) => {
    resetGlobalDb();
    new TaskRepository(db).delete(taskId as string);
  },
});
const SOME_USAGE: Call[] = [
  ['recordSessionUsage', usage('s-1', DAY_1)],
  ['recordSessionUsage', usage('s-2', DAY_2, { cumulativeCostUsd: 4, cumulativeDurationMs: 2500.5 })],
  ['recordSessionUsage', usage('s-3', DAY_2, { conversationId: null, cumulativeCostUsd: 0, cumulativeDurationMs: null, modelId: null, modelDisplayName: null, agent: null, effort: null, sessionType: null })],
  ['recordSessionUsage', usage('s-4', DAY_3, { conversationId: 'other', modelId: 'gpt', modelDisplayName: 'GPT', agent: 'codex', effort: 'low', cumulativeCostUsd: 0.1 })],
];

export default {
  transcripts: projectCalls((db) => new TranscriptRepository(db), [
    [
      ['getTranscriptText', 's-1'], ['getTranscriptTail', 's-1', 10], ['getSizeBytes', 's-1'],
      ['appendChunk', 's-1', 'first é\n'], ['at', '2026-12-23T10:00:00.000Z'], ['appendChunk', 's-1', 'second 🚀'], ['appendChunk', 's-1', ''], ['appendChunk', 's-2', 'other'],
      ['getTranscriptText', 's-1'], ['getSizeBytes', 's-1'], ...everyTail('s-1', [0, 2, 3, 9, 10, 17, 100]),
    ],
    // One text in the older table, alone and then with pieces after it.
    [
      ['sql', oldTranscript('s-1', 'old é🚀 text', 15), oldTranscript('empty', '', 0)],
      ['getTranscriptText', 's-1'], ['getSizeBytes', 's-1'], ...everyTail('s-1', [0, 4, 6, 7, 100]),
      ['getTranscriptText', 'empty'], ['getTranscriptTail', 'empty', 5],
      ['appendChunk', 's-1', 'new'], ['getTranscriptText', 's-1'], ['getSizeBytes', 's-1'], ...everyTail('s-1', [0, 3, 5, 100]),
    ],
    // The search worker is cutting the older text into pieces, and later it is gone.
    [
      ['sql', oldTranscript('s-1', 'abcdef', 6), piece('s-1', -2, 'abc', 'c'), piece('s-1', -1, 'def', 'u'), piece('s-1', -3, 'mine', 'x'), piece('s-1', 0, 'new', 'z')],
      ['getTranscriptText', 's-1'], ['getSizeBytes', 's-1'], ...everyTail('s-1', [2, 5, 100]), ['appendChunk', 's-1', '!'],
      ['sql', "DELETE FROM session_transcripts"],
      ['getTranscriptText', 's-1'], ['getSizeBytes', 's-1'], ...everyTail('s-1', [5, 100]),
    ],
    [['sql', piece('s-1', -4, 'old', 'x')], ['appendChunk', 's-1', 'new'], ['getTranscriptText', 's-1']],
  ]),

  'command-terminal-history': projectCalls(history, [
    [
      ['get', 'talk'], ['listUsed'], ['listOpenUsed'],
      ['recordConversation', opened('talk')], ['get', 'talk'], ['listUsed'],
      ['at', '2026-12-23T10:00:00.000Z'], ['recordConversation', opened('talk', everyValue)], ['get', 'talk'],
      ['at', '2026-12-23T11:00:00.000Z'], ['recordConversation', opened('talk', { agentName: 'codex', cwd: '/other', label: 'Later', touched: true, slot: null, grid: null })], ['get', 'talk'],
      ['setGrid', 'talk', { cols: 80, rows: 24 }], ['setRuntimeSettings', 'talk', { model: 'sonnet', effort: null }], ['setRuntimeSettings', 'talk', { model: null, effort: 'low' }],
      ['markTouched', 'talk'], ['setLabel', 'talk', 'Automatic'], ['setLabel', 'talk', 'Mine', true], ['setLabel', 'talk', null, false],
      ['setFirstPrompt', 'talk', 'Do it'], ['setFirstPrompt', 'talk', 'Do more'], ['get', 'talk'],
    ],
    [
      ['recordConversation', opened('unused')], ['recordConversation', opened('used', { touched: true })], ['recordConversation', opened('later')], ['at', '2026-12-23T10:00:00.000Z'],
      ['markTouched', 'later'], ['listUsed'], ['listOpenUsed'],
      ['markEnded', 'unused'], ['markEnded', 'used'], ['markEnded', 'later', '2026-12-23T09:30:00.000Z'], ['markEnded', 'gone'], ['listUsed'], ['listOpenUsed'],
      ['recordConversation', opened('used')], ['listOpenUsed'], ['delete', 'used'], ['delete', 'used'],
      ['recordConversation', opened('live')], ['recordConversation', opened('left')], ['deleteUnusedExcept', ['live', 'x']], ['deleteUnusedExcept', []], ['listUsed'],
    ],
    [
      ['sql', task('t'), session('s', 't', { agent_session_id: 'of-task' }), row('workflows', { id: 'w', title: 'W', created_at: 't', agent_session_id: 'of-workflow' })],
      ['isOwnedElsewhere', 'of-task'], ['isOwnedElsewhere', 'of-workflow'], ['isOwnedElsewhere', 'mine'],
    ],
  ]),

  'sent-session-messages': projectCalls((db) => new SentSessionMessageRepository(db), [
    [
      ['sql', task('t-1'), task('t-2'), session('s-1', 't-1'), session('s-2', 't-1'), session('s-3', 't-2')],
      ['listForSession', 's-1'], ['listForTask', 't-1'], ['newestLandedAt', { agent: 'task', sessionId: 's-1' }, null],
      ['insert', sent('gone', 'delivered')], ['insert', sent('s-1', 'delivered')],
      ['at', '2026-12-23T10:00:00.123Z'], ['insert', sent('s-1', 'queued', { ...nobody })], ['insert', sent('s-1', 'refused', { error: 'It is busy' })],
      ['at', '2026-12-22T10:00:00.000Z'], ['insert', sent('s-2', 'failed', { error: '' })],
      ['insertForDesignAgent', toDesign('t-1', 'delivered')], ['insertForDesignAgent', toDesign('t-1', 'failed', { error: 'No agent', ...nobody })], ['insertForDesignAgent', toDesign('gone', 'delivered')],
      ['listForSession', 's-1'], ['listForTask', 't-1'], ['listForTask', 't-2'],
      ['newestLandedAt', { agent: 'task', sessionId: 's-1' }, null], ['newestLandedAt', { agent: 'task', sessionId: 's-1' }, 'caller-s'], ['newestLandedAt', { agent: 'task', sessionId: 's-1' }, ''],
      ['newestLandedAt', { agent: 'task', sessionId: 's-1' }, 'other'], ['newestLandedAt', { agent: 'task', sessionId: 's-2' }, null],
      ['newestLandedAt', { agent: 'design', taskId: 't-1' }, null], ['newestLandedAt', { agent: 'design', taskId: 't-1' }, 'caller-s'], ['newestLandedAt', { agent: 'design', taskId: 't-2' }, null],
      ['sql', "UPDATE session_messages_sent SET created_at = 'zzz' WHERE status = 'queued'"], ['newestLandedAt', { agent: 'task', sessionId: 's-1' }, null],
    ],
    [
      ['sql', task('t-1'), task('t-2'), session('s-1', 't-1')],
      ['insertHeld', { taskId: 't-1', message: 'One', ...agent }], ['insertHeld', { taskId: 't-1', message: 'Two {{title}}', template: true, ...nobody }],
      ['insertHeld', { taskId: 't-1', message: 'Three', template: false, ...agent }], ['insertHeld', { taskId: 't-2', message: 'Other', ...agent }], ['insertHeld', { taskId: 'gone', message: 'x', ...agent }],
      ['listHeldForTask', 't-1'], ['listHeldForTask', 'gone'],
      ['markDeliveredFromHold', [], 's-1'], ['markDeliveredFromHold', [id(8), 'gone'], 's-1'], ['markDeliveredFromHold', [id(8)], 's-1'], ['markDeliveredFromHold', [id(9)], 'gone'],
      ['markHeldFailed', [id(8), id(9)], 'The app closed'], ['markHeldFailed', [], 'x'],
      ['markClearedForTask', 't-1'], ['markClearedForTask', 't-1'], ['listHeldForTask', 't-1'], ['listForTask', 't-1'],
    ],
  ]),

  'task-moves': projectCalls((db) => new TaskMoveRepository(db), [
    [
      ['listCappedColumnTasks'], ['visitStartedAt', 'a', PLANNING], ['currentVisit', 'a', PLANNING], ['hasEnteredOtherLane', 'a', PLANNING], ['columnAt', 'a', 'z'], ['listForTask', 'a'], ['recentFinishedColumnVisits', DONE, 5],
      ['sql', `UPDATE swimlanes SET max_agents = 2 WHERE id = '${PLANNING}'`, `UPDATE swimlanes SET max_agents = 0 WHERE id = '${TO_DO}'`,
        task('a', { swimlane_id: PLANNING, position: 1 }), task('b', { swimlane_id: PLANNING, archived_at: 't' }), task('c', { swimlane_id: PLANNING }), task('d'), task('e', { swimlane_id: EXECUTING }),
        move('m-1', 'a', TO_DO, '1'), move('m-2', 'a', PLANNING, '2', { from_swimlane_id: TO_DO, origin: 'agent', reason: 'Ready' }), move('m-3', 'a', EXECUTING, '3', { from_swimlane_id: PLANNING }),
        move('m-4', 'a', PLANNING, '4', { origin: 'from_a_newer_version' }), move('m-5', 'a', PLANNING, '4', { from_swimlane_id: EXECUTING }), move('m-6', 'a', DONE, '5'),
        move('m-7', 'c', PLANNING, '1'), move('m-8', 'c', DONE, '9'), move('m-9', 'e', CODE_REVIEW, '1'), move('m-10', 'e', DONE, '7'), move('m-11', 'd', PLANNING, '1')],
      ['listCappedColumnTasks'], ['visitStartedAt', 'a', PLANNING], ['currentVisit', 'a', PLANNING], ['currentVisit', 'a', TO_DO], ['currentVisit', 'a', CODE_REVIEW],
      ['hasEnteredOtherLane', 'a', PLANNING], ['hasEnteredOtherLane', 'd', PLANNING], ['columnAt', 'a', '0'], ['columnAt', 'a', '3'], ['columnAt', 'a', '4.5'], ['listForTask', 'a'],
      ['recentFinishedColumnVisits', DONE, 0], ['recentFinishedColumnVisits', DONE, 1], ['recentFinishedColumnVisits', DONE, 2], ['recentFinishedColumnVisits', DONE, 100],
    ],
    // Two moves at one moment: the later row counts.
    [['sql', task('a'), move('m-1', 'a', EXECUTING, '1'), move('m-2', 'a', PLANNING, '1')], ['columnAt', 'a', '1']],
    // Ids, rows and times that each have an order of their own. By time, and two at one moment as they were written.
    [
      ['sql', task('a'), task('b'), move('m-z', 'a', DONE, '3'), move('m-b', 'a', EXECUTING, '1', { origin: 'unarchive' }), move('m-a', 'a', PLANNING, '1'), move('m-other', 'b', EXECUTING, '2')],
      ['listForTask', 'a'], ['currentVisit', 'a', PLANNING],
    ],
  ]),

  'usage-history': { files: {}, ...projectCalls(ledger, [
    [
      ['getUsageTotals', null], ['listUsageRollup', null], ['listUsageCostGroups', null, null, 3_600_000], ['listDesignAgentGroups', null, null, null, null],
      ...SOME_USAGE,
      // An earlier session, a later number, and a cost that fell.
      ['at', '2026-12-23T10:00:00.000Z'], ['recordSessionUsage', usage('s-0', DAY_1, { cumulativeCostUsd: 1 })], ['recordSessionUsage', usage('s-1', DAY_1, { cumulativeCostUsd: 3.25, agent: null, effort: null, modelId: null })],
      ['recordSessionUsage', usage('s-2', DAY_2, { cumulativeCostUsd: 2, cumulativeDurationMs: 10 })], ['recordSessionUsage', usage('s-2', DAY_2, { conversationId: null, cumulativeCostUsd: 5 })],
      ['recordSessionUsage', usage('s-3', DAY_2, { conversationId: 'talk', cumulativeCostUsd: 6 })],
      ['updateGitStats', 's-1', { linesAdded: 10, linesRemoved: 4, filesChanged: 2 }], ['updateGitStats', 'gone', { linesAdded: 1, linesRemoved: 1, filesChanged: 1 }],
      ['setTaskGitStats', ['s-1', 's-2'], 's-2', { linesAdded: 12, linesRemoved: 5, filesChanged: 3 }], ['setTaskGitStats', ['s-1', 's-2'], 'gone', { linesAdded: 9, linesRemoved: 9, filesChanged: 9 }],
      ['setTaskGitStats', ['s-4'], 's-4', { linesAdded: 1, linesRemoved: 0, filesChanged: 1 }],
      ['getUsageTotals', null],
    ],
    [
      ...SOME_USAGE,
      ['sql', turn('u-1', 's-1', 1000), turn('u-2', 's-1', 2000), turn('u-3', 's-1', 3000, { subagent_id: 'sub' }), turn('u-4', 's-2', null), turn('u-5', 's-2', 2000, { input_tokens: 7 }), turn('u-6', 's-4', 2999), turn('u-7', null, 2000),
        ...['s-2', 's-4'].map((sessionId) => row('design_agent_usage', { session_id: sessionId, task_id: 't', recorded_at: 't', session_started_at: 't', cumulative_cost_usd: 0, context_input_tokens: 0, context_output_tokens: 0, tool_call_count: 0, compaction_count: 0 }))],
      ['getUsageTotals', null], ['getUsageTotals', DAY_2], ['getUsageTotals', null, DAY_2], ['getUsageTotals', DAY_2, DAY_3], ['getUsageTotals', '2027'],
      ['listUsageRollup', null], ['listUsageRollup', DAY_2, DAY_3], ['listUsageRollup', null, null, 2000, null], ['listUsageRollup', null, DAY_3, 1000, 2999],
      ['listDesignAgentGroups', null, null, null, null], ['listDesignAgentGroups', DAY_2, DAY_3, 2000, 2001], ['listDesignAgentGroups', DAY_3, null, 3000, null],
      ['listUsageCostGroups', null, null, 3_600_000], ['listUsageCostGroups', null, DAY_3, 86_400_000], ['listUsageCostGroups', DAY_2, null, 900_000],
      ['countSessionsRepresented', null, null, []], ['countSessionsRepresented', null, null, ['s-1', 's-2', 'gone']], ['countSessionsRepresented', DAY_2, DAY_3, ['s-1', 's-2']],
      ['sumSessionsRepresented', null, null, []], ['sumSessionsRepresented', null, null, ['s-1', 's-2', 'gone']], ['sumSessionsRepresented', DAY_2, null, ['s-1', 's-2']], ['sumSessionsRepresented', null, null, ['gone']],
      ['sql', "UPDATE usage_history SET session_started_at = 'not a time' WHERE session_record_id = 's-3'"], ['listUsageCostGroups', null, null, 3_600_000],
      ['sql', 'DROP TABLE design_agent_usage'], ['listDesignAgentGroups', null, null, null, null],
    ],
    // The task and its sessions go, and what they cost stays.
    [
      ['sql', task('t', { display_id: 1 }), session('s-1', 't'), session('s-2', 't')], ...SOME_USAGE, ['getUsageTotals', null],
      ['sql', "DELETE FROM sessions WHERE task_id = 't'"], ['deleteTask', 't'], ['getUsageTotals', null], ['listUsageRollup', null],
    ],
  ]) },
};
