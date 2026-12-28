import type { AssistantMessageTrailEntry, ConversationExtent, ConversationSessionMeta, ConversationTurnUsageRecord, SessionHistoryParseResult, SubagentUsageTotals, TaskFanOut, TranscriptBlock, TranscriptDeltaResponse, TranscriptEarlierHistory, TranscriptEntry, TranscriptEntryOrigin, TranscriptGetRequest, TranscriptGetResponse, TranscriptHistoryPage, TranscriptLocateRequest, TranscriptLocateResponse, TranscriptPageDirection, TranscriptPageRequest, TranscriptPageResponse, TranscriptPageUnavailableReason, TranscriptQuestionAnswer, TranscriptSource, TranscriptSystemSubtype, TranscriptTimelineRequest, TranscriptTimelineResponse, TranscriptTimestampPrecision, TranscriptToolApproval, TranscriptTurnUsage, TranscriptUnavailableReason, TranscriptUnchangedResponse } from '../../../../../src/shared/types';

export const samples = {
  SessionHistoryParseResult: [
    { usage: { contextWindow: { usedPercentage: 1.5, usedTokens: 1.5, cacheTokens: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, contextWindowSize: 1.5 }, cost: { totalCostUsd: 1.5, totalDurationMs: 1.5 }, model: { id: 'text 2', displayName: 'text 3', effort: 'text 4', reportedByAgent: true }, sessionId: 'text 5', transcriptPath: 'text 6', rateLimits: [{ id: 'text 7', label: 'text 8', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 9', accountId: 'text 0', windowDurationSeconds: 1.5, generation: 1.5 }], toolCallCount: 1.5, firstCaptureSessionId: 'text 1' }, events: [{ ts: 1.5, type: 'tool_approval_sent', tool: 'text 2', detail: 'text 3', toolId: 'text 4', subagentId: 'text 5', planMode: true, noActivityHold: true, expiresAfterMs: 1.5, urls: ['text 6'], urlsTitle: 'text 7', urlsMissing: true, launchesSubagent: true, waitKind: 'approval', costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5 }], activity: 'idle' },
    { usage: null, events: [], activity: null },
  ] satisfies SessionHistoryParseResult[],
  TranscriptTurnUsage: [
    { inputTokens: 1.5, outputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5 },
    { inputTokens: 0, outputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0 },
  ] satisfies TranscriptTurnUsage[],
  ConversationTurnUsageRecord: [
    { turnUuid: 'text 8', agentSessionId: 'text 9', sessionId: 'text 0', taskId: 'text 1', model: 'text 2', ts: 1.5, usage: { inputTokens: 1.5, outputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5 }, recordedAt: 'text 3', subagentId: 'text 4', agentType: 'text 5', spawnDepth: 1.5, parentToolUseId: 'text 6' },
    { turnUuid: 'text 7', agentSessionId: null, sessionId: null, taskId: null, model: null, ts: null, usage: { inputTokens: 0, outputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0 }, recordedAt: 'text 8', subagentId: null, agentType: null, spawnDepth: null, parentToolUseId: null },
  ] satisfies ConversationTurnUsageRecord[],
  SubagentUsageTotals: [
    { agentType: 'text 9', inputTokens: 1.5, outputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, turnCount: 1.5, subagentCount: 1.5, nestedTurnCount: 1.5, nestedSubagentCount: 1.5, maxSpawnDepth: 1.5 },
    { agentType: null, inputTokens: 0, outputTokens: 0, cacheCreationTokens: 0, cacheReadTokens: 0, turnCount: 0, subagentCount: 0, nestedTurnCount: 0, nestedSubagentCount: 0, maxSpawnDepth: null },
  ] satisfies SubagentUsageTotals[],
  TaskFanOut: [
    { driverTurnUuid: 'text 0', driverTs: 1.5, inputTokens: 1.5, outputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, turnCount: 1.5, subagentCount: 1.5, maxSpawnDepth: 1.5, agentTypes: ['text 1'] },
    { driverTurnUuid: null, driverTs: null, inputTokens: 0, outputTokens: 0, cacheCreationTokens: 0, cacheReadTokens: 0, turnCount: 0, subagentCount: 0, maxSpawnDepth: null, agentTypes: [] },
  ] satisfies TaskFanOut[],
  AssistantMessageTrailEntry: [
    { uuid: 'text 2', ts: 1.5, text: 'text 3' },
    { uuid: 'text 4', ts: 0, text: 'text 5' },
  ] satisfies AssistantMessageTrailEntry[],
  TranscriptEntryOrigin: [
    { conversationId: 'text 6', position: 1.5 },
    { conversationId: 'text 7', position: 0 },
  ] satisfies TranscriptEntryOrigin[],
  TranscriptEarlierHistory: [
    { conversationId: 'text 8', cursor: 'text 9', position: 1.5 },
    { conversationId: 'text 0', cursor: 'text 1', position: 0 },
  ] satisfies TranscriptEarlierHistory[],
  TranscriptEntry: [
    { kind: 'user', uuid: 'text 2', ts: 1.5, tsPrecision: 'minute', text: 'text 3', origin: { conversationId: 'text 4', position: 1.5 }, interrupt: true },
    { kind: 'user', uuid: 'text 5', ts: 0, text: 'text 6' },
    { kind: 'assistant', uuid: 'text 7', ts: 1.5, tsPrecision: 'minute', model: 'text 8', agentName: 'text 9', usage: { inputTokens: 1.5, outputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5 }, blocks: [{ type: 'tool_use', id: 'text 0', name: 'text 1', input: { any: [1, null] }, asksUser: true }], origin: { conversationId: 'text 2', position: 1.5 } },
    { kind: 'assistant', uuid: 'text 3', ts: 0, blocks: [] },
    { kind: 'tool_result', uuid: 'text 4', ts: 1.5, tsPrecision: 'minute', toolUseId: 'text 5', content: 'text 6', isError: true, approval: 'user', plan: 'text 7', answers: [{ question: 'text 8', answer: 'text 9' }], origin: { conversationId: 'text 0', position: 1.5 } },
    { kind: 'tool_result', uuid: 'text 1', ts: 0, toolUseId: 'text 2', content: 'text 3' },
    { kind: 'system', uuid: 'text 4', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 5', origin: { conversationId: 'text 6', position: 1.5 }, earlierHistory: { conversationId: 'text 7', cursor: 'text 8', position: 1.5 } },
    { kind: 'system', uuid: 'text 9', ts: 0, subtype: 'compaction', text: 'text 0' },
  ] satisfies TranscriptEntry[],
  TranscriptBlock: [
    { type: 'text', text: 'text 1' },
    { type: 'text', text: 'text 2' },
    { type: 'thinking', text: 'text 3' },
    { type: 'thinking', text: 'text 4' },
    { type: 'tool_use', id: 'text 5', name: 'text 6', input: { any: [1, null] }, asksUser: true },
    { type: 'tool_use', id: 'text 7', name: 'text 8', input: null },
  ] satisfies TranscriptBlock[],
  TranscriptQuestionAnswer: [
    { question: 'text 9', answer: 'text 0' },
    { question: 'text 1', answer: 'text 2' },
  ] satisfies TranscriptQuestionAnswer[],
  TranscriptGetRequest: [
    { sessionId: 'text 3', projectId: 'text 4', knownRevision: 1.5 },
    { sessionId: 'text 5' },
    { sessionId: 'text 5', projectId: null },
  ] satisfies TranscriptGetRequest[],
  TranscriptGetResponse: [
    { sessionId: 'text 6', taskId: 'text 7', taskTitle: 'text 8', agentName: 'text 9', startedAt: 'text 0', sessionStatus: 'orphaned', source: 'none', sourcePath: 'text 1', entries: [{ kind: 'system', uuid: 'text 2', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 3', origin: { conversationId: 'text 4', position: 1.5 }, earlierHistory: { conversationId: 'text 5', cursor: 'text 6', position: 1.5 } }], degraded: true, unavailableReason: 'file_missing', sessions: [{ sessionId: 'text 7', agentSessionId: 'text 8', agentName: 'text 9', startedAt: 'text 0', exitedAt: 'text 1', isolatedSwimlaneId: 'text 2', status: 'orphaned' }], revision: 1.5, archivedAgentName: 'text 3', conversations: [{ conversationId: 'text 4', totalPosition: 1.5, tailStartPosition: 1.5, pageable: true, hasTimestamps: true }] },
    { sessionId: 'text 5', taskId: null, taskTitle: 'text 6', agentName: 'text 7', startedAt: 'text 8', sessionStatus: null, source: 'live', sourcePath: null, entries: [], degraded: false, sessions: [], revision: 0 },
    { sessionId: 'text 5', taskId: null, taskTitle: 'text 6', agentName: 'text 7', startedAt: 'text 8', sessionStatus: null, source: 'live', sourcePath: null, entries: [], degraded: false, sessions: [], revision: 0, archivedAgentName: null },
  ] satisfies TranscriptGetResponse[],
  ConversationExtent: [
    { conversationId: 'text 9', totalPosition: 1.5, tailStartPosition: 1.5, pageable: true, hasTimestamps: true },
    { conversationId: 'text 0', totalPosition: 0, tailStartPosition: 0, pageable: false, hasTimestamps: false },
  ] satisfies ConversationExtent[],
  TranscriptPageRequest: [
    { projectId: 'text 1', conversationId: 'text 2', direction: 'around', cursor: 'text 3', position: 1.5, untilPosition: 1.5, sourceToken: 'text 4', requestKey: 'text 5' },
    { conversationId: 'text 6', direction: 'before' },
    { projectId: null, conversationId: 'text 6', direction: 'before' },
  ] satisfies TranscriptPageRequest[],
  TranscriptHistoryPage: [
    { conversationId: 'text 7', sourceToken: 'text 8', startCursor: 'text 9', endCursor: 'text 0', startPosition: 1.5, endPosition: 1.5, totalPosition: 1.5, reachedStart: true, reachedEnd: true, entries: [{ kind: 'system', uuid: 'text 1', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 2', origin: { conversationId: 'text 3', position: 1.5 }, earlierHistory: { conversationId: 'text 4', cursor: 'text 5', position: 1.5 } }] },
    { conversationId: 'text 6', sourceToken: 'text 7', startCursor: 'text 8', endCursor: 'text 9', startPosition: 0, endPosition: 0, totalPosition: 0, reachedStart: false, reachedEnd: false, entries: [] },
  ] satisfies TranscriptHistoryPage[],
  TranscriptPageResponse: [
    { status: 'ok', conversationId: 'text 0', sourceToken: 'text 1', startCursor: 'text 2', endCursor: 'text 3', startPosition: 1.5, endPosition: 1.5, totalPosition: 1.5, reachedStart: true, reachedEnd: true, entries: [{ kind: 'system', uuid: 'text 4', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 5', origin: { conversationId: 'text 6', position: 1.5 }, earlierHistory: { conversationId: 'text 7', cursor: 'text 8', position: 1.5 } }] },
    { status: 'ok', conversationId: 'text 9', sourceToken: 'text 0', startCursor: 'text 1', endCursor: 'text 2', startPosition: 0, endPosition: 0, totalPosition: 0, reachedStart: false, reachedEnd: false, entries: [] },
    { status: 'reset', conversationId: 'text 3' },
    { status: 'reset', conversationId: 'text 4' },
    { status: 'unavailable', reason: 'worker_unavailable' },
    { status: 'unavailable', reason: 'unsupported_agent' },
    { status: 'superseded' },
    { status: 'busy' },
  ] satisfies TranscriptPageResponse[],
  TranscriptLocateRequest: [
    { projectId: 'text 5', sessionId: 'text 6', turnUuid: 'text 7', requestKey: 'text 8', turnTs: 1.5, chunkId: 1.5 },
    { sessionId: 'text 9', turnUuid: 'text 0' },
    { projectId: null, sessionId: 'text 9', turnUuid: 'text 0', turnTs: null, chunkId: null },
  ] satisfies TranscriptLocateRequest[],
  TranscriptLocateResponse: [
    { status: 'found', page: { conversationId: 'text 1', sourceToken: 'text 2', startCursor: 'text 3', endCursor: 'text 4', startPosition: 1.5, endPosition: 1.5, totalPosition: 1.5, reachedStart: true, reachedEnd: true, entries: [{ kind: 'system', uuid: 'text 5', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 6', origin: { conversationId: 'text 7', position: 1.5 }, earlierHistory: { conversationId: 'text 8', cursor: 'text 9', position: 1.5 } }] } },
    { status: 'found', page: { conversationId: 'text 0', sourceToken: 'text 1', startCursor: 'text 2', endCursor: 'text 3', startPosition: 0, endPosition: 0, totalPosition: 0, reachedStart: false, reachedEnd: false, entries: [] } },
    { status: 'in_tail' },
    { status: 'not_found' },
    { status: 'unavailable', reason: 'worker_unavailable' },
    { status: 'unavailable', reason: 'unsupported_agent' },
    { status: 'superseded' },
    { status: 'busy' },
  ] satisfies TranscriptLocateResponse[],
  TranscriptTimelineRequest: [
    { projectId: 'text 4', conversationId: 'text 5', requestKey: 'text 6' },
    { conversationId: 'text 7' },
    { projectId: null, conversationId: 'text 7' },
  ] satisfies TranscriptTimelineRequest[],
  TranscriptTimelineResponseOkSample: [
    { position: 1.5, ts: 1.5 },
    { position: 0, ts: 0 },
  ] satisfies NonNullable<Extract<TranscriptTimelineResponse, { "status": 'ok' }>['samples']>[number][],
  TranscriptTimelineResponse: [
    { status: 'ok', conversationId: 'text 8', samples: [{ position: 1.5, ts: 1.5 }] },
    { status: 'ok', conversationId: 'text 9', samples: [] },
    { status: 'unavailable', reason: 'worker_unavailable' },
    { status: 'unavailable', reason: 'unsupported_agent' },
    { status: 'superseded' },
    { status: 'busy' },
  ] satisfies TranscriptTimelineResponse[],
  TranscriptUnchangedResponse: [
    { unchanged: true, revision: 1.5 },
    { unchanged: true, revision: 0 },
  ] satisfies TranscriptUnchangedResponse[],
  TranscriptDeltaResponse: [
    { sessionId: 'text 0', taskId: 'text 1', taskTitle: 'text 2', agentName: 'text 3', startedAt: 'text 4', sessionStatus: 'orphaned', source: 'none', sourcePath: 'text 5', degraded: true, unavailableReason: 'file_missing', sessions: [{ sessionId: 'text 6', agentSessionId: 'text 7', agentName: 'text 8', startedAt: 'text 9', exitedAt: 'text 0', isolatedSwimlaneId: 'text 1', status: 'orphaned' }], revision: 1.5, archivedAgentName: 'text 2', conversations: [{ conversationId: 'text 3', totalPosition: 1.5, tailStartPosition: 1.5, pageable: true, hasTimestamps: true }], delta: true, baseRevision: 1.5, length: 1.5, upserts: [[1.5, { kind: 'system', uuid: 'text 4', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 5', origin: { conversationId: 'text 6', position: 1.5 }, earlierHistory: { conversationId: 'text 7', cursor: 'text 8', position: 1.5 } }]] },
    { sessionId: 'text 9', taskId: null, taskTitle: 'text 0', agentName: 'text 1', startedAt: 'text 2', sessionStatus: null, source: 'live', sourcePath: null, degraded: false, sessions: [], revision: 0, delta: true, baseRevision: 0, length: 0, upserts: [] },
    { sessionId: 'text 9', taskId: null, taskTitle: 'text 0', agentName: 'text 1', startedAt: 'text 2', sessionStatus: null, source: 'live', sourcePath: null, degraded: false, sessions: [], revision: 0, archivedAgentName: null, delta: true, baseRevision: 0, length: 0, upserts: [] },
  ] satisfies TranscriptDeltaResponse[],
  ConversationSessionMeta: [
    { sessionId: 'text 3', agentSessionId: 'text 4', agentName: 'text 5', startedAt: 'text 6', exitedAt: 'text 7', isolatedSwimlaneId: 'text 8', status: 'orphaned' },
    { sessionId: 'text 9', agentName: 'text 0', startedAt: 'text 1', exitedAt: null, isolatedSwimlaneId: null, status: 'running' },
    { sessionId: 'text 9', agentSessionId: null, agentName: 'text 0', startedAt: 'text 1', exitedAt: null, isolatedSwimlaneId: null, status: 'running' },
  ] satisfies ConversationSessionMeta[],
};

export const values = {
  TranscriptToolApproval: Object.keys({ automatic: true, user: true } satisfies Record<TranscriptToolApproval, true>),
  TranscriptTimestampPrecision: Object.keys({ minute: true } satisfies Record<TranscriptTimestampPrecision, true>),
  TranscriptSystemSubtype: Object.keys({ compaction: true, command: true, command_output: true, session_boundary: true, truncated: true } satisfies Record<TranscriptSystemSubtype, true>),
  TranscriptSource: Object.keys({ live: true, archive: true, index: true, none: true } satisfies Record<TranscriptSource, true>),
  TranscriptUnavailableReason: Object.keys({ unsupported_agent: true, no_agent_session_id: true, file_missing: true } satisfies Record<TranscriptUnavailableReason, true>),
  TranscriptPageDirection: Object.keys({ before: true, after: true, around: true } satisfies Record<TranscriptPageDirection, true>),
  TranscriptPageUnavailableReason: Object.keys({ unsupported_agent: true, not_found: true, file_missing: true, read_failed: true, record_too_large: true, worker_unavailable: true } satisfies Record<TranscriptPageUnavailableReason, true>),
};
