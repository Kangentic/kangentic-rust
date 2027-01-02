import { parseTaskReportWire } from '../../../packages/protocol/src/capabilities/task-report';
import { CAPABILITY_VERBS, isCapabilityVerb } from '../../../packages/protocol/src/capabilities/verbs';
import { parsePushClearEntries, parsePushEnvelopePlaintext, PUSH_CATEGORIES } from '../../../packages/protocol/src/crypto/push-envelope';
import { parsePushClearPlaintext } from '../../../packages/protocol/src/crypto/push-clear';
import { isBridgeEvent, parseActivityEventPayload } from '../../../packages/protocol/src/events/event';
import * as eventPayloads from '../../../packages/protocol/src/events/payloads';
import * as wirePayloads from '../../../packages/protocol/src/wire/payloads';
import type { JsonValue } from '../../../packages/protocol/src/wire/messages';

type Parser = (value: JsonValue) => unknown;
type Path = (string | number)[];
/** One change to a sample: the value at `path` replaced, or with no value, taken out. */
type Change = [path: Path] | [path: Path, value: JsonValue];

/** Every parser that takes one JSON value, by its own name. The parsers of requests go by their verb. */
const parsers: Record<string, Parser> = {
  isBridgeEvent, parseActivityEventPayload, parsePushClearEntries, parsePushClearPlaintext, parsePushEnvelopePlaintext, parseTaskReportWire,
  ...Object.fromEntries(
    [...Object.entries(eventPayloads), ...Object.entries(wirePayloads)]
      .filter(([name, member]) => typeof member === 'function' && name !== 'parsePullRequestCheckWire' && /^(parse.*(Wire|Payload)|isActivityReasonWire)$/.test(name) && (!name.endsWith('RequestPayload') || name === 'parseRegisterPushRequestPayload')),
  ) as Record<string, Parser>,
};
const parserFor = (name: string): Parser =>
  isCapabilityVerb(name) ? (value) => wirePayloads.parseCapabilityRequestPayload(name, value) : parsers[name];

function changed(sample: JsonValue, [path, ...value]: Change): JsonValue {
  const copy = { root: structuredClone(sample) } as Record<string, JsonValue>;
  const steps: Path = ['root', ...path];
  let holder = copy as Record<string | number, JsonValue>;
  for (const step of steps.slice(0, -1)) holder = holder[step] as Record<string | number, JsonValue>;
  const last = steps[steps.length - 1];
  if (value.length === 0) delete holder[last];
  else holder[last] = value[0] as JsonValue;
  return copy.root;
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
/** The `kind` of every transcript entry and every activity reason. */
const kindsWithUnknownMembers: unknown[] = ['user', 'assistant', 'tool_result', 'system', 'idle', 'permission', 'tool', 'subagent', 'background-shell', 'turn-active'];
/**
 * The value with the members of each transcript entry and activity reason in the order of their names.
 * The port writes a member it does not know last in those.
 */
const sorted = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(sorted);
  if (!isObject(value)) return value;
  const keys = kindsWithUnknownMembers.includes(value.kind) ? Object.keys(value).sort() : Object.keys(value);
  return Object.fromEntries(keys.map((key) => [key, sorted(value[key])]));
};
const same = (left: unknown, right: unknown): boolean => JSON.stringify(left) === JSON.stringify(right);

/** What a parser made of a changed sample, short: its error, or only the members that are not as before. */
function outcome(parse: Parser, value: JsonValue, before: unknown): unknown {
  let result: unknown;
  try {
    result = sorted(parse(value));
  } catch (error) {
    return { error: (error as Error).message };
  }
  if (!isObject(result) || !isObject(before)) return same(result, before) ? 'the same' : { result };
  const text = JSON.parse(JSON.stringify(result)) as Record<string, unknown>;
  return {
    gone: Object.keys(before).filter((key) => before[key] !== undefined && !(key in text)),
    members: Object.fromEntries(Object.entries(text).filter(([key, member]) => !same(member, before[key]))),
  };
}

/** Every place in a sample, the sample itself first. */
function paths(value: JsonValue, at: Path = []): Path[] {
  const inside: [string | number, JsonValue][] = Array.isArray(value)
    ? value.map((item, index) => [index, item])
    : isObject(value) ? Object.entries(value) as [string, JsonValue][] : [];
  return [at, ...inside.flatMap(([key, item]) => paths(item, [...at, key]))];
}

const otherValues: JsonValue[] = [null, true, false, '', 'other', 0, -1, 1.5, 9007199254740992, [], ['a'], [1], {}];

/**
 * Each place taken out, each place set to every other value, an unknown member in each object, and a bad
 * second item in each list of objects.
 */
function allChanges(sample: JsonValue): Change[] {
  const at = (path: Path): JsonValue => path.reduce<JsonValue>((value, step) => (value as Record<string | number, JsonValue>)[step], sample);
  return paths(sample).flatMap((path): Change[] => [
    ...(typeof path[path.length - 1] === 'string' ? [[path] as Change] : []),
    ...otherValues.map((value): Change => [path, value]),
    ...(isObject(at(path)) ? [[[...path, 'unknownMember'], { nested: [1] }] as Change] : []),
    ...badSecondItems(at(path)).map((list): Change => [path, list]),
  ]);
}

/** A list of objects with one more item: no object, and an object with nothing in it. */
function badSecondItems(list: JsonValue): JsonValue[] {
  return Array.isArray(list) && isObject(list[0]) ? [5, {}].map((item) => [list[0], item]) : [];
}

/**
 * The errors of a parser in the order it looks for them. Every member starts out wrong. The one behind
 * the error is put right, which brings up the next error, until nothing changes any more.
 */
function checkOrder(parse: Parser, sample: Record<string, JsonValue>): string[] {
  const errorOf = (wrong: string[]): string | null => {
    const members = Object.entries(sample).map(([name, value]) => [name, wrong.includes(name) ? (isObject(value) ? 5 : {}) : value]);
    try {
      parse(Object.fromEntries(members) as JsonValue);
      return null;
    } catch (error) {
      return (error as Error).message;
    }
  };
  const errors: string[] = [];
  let wrong = Object.keys(sample);
  for (;;) {
    const error = errorOf(wrong);
    if (error === null) return errors;
    errors.push(error);
    const behind = wrong.find((name) => errorOf(wrong.filter((other) => other !== name)) !== error);
    if (behind === undefined) return errors;
    wrong = wrong.filter((name) => name !== behind);
  }
}

const usage = {
  contextWindow: { usedPercentage: 42.5, usedTokens: 1000, cacheTokens: 500, totalInputTokens: 1500, totalOutputTokens: 300, contextWindowSize: 200000 },
  cost: { totalCostUsd: 1.25, totalDurationMs: 60000 },
  toolCallCount: 12,
  model: { id: 'claude-opus-4-8', displayName: 'Opus 4.8', effort: 'high' },
};
const reasons = {
  idle: { kind: 'idle', since: 5, stopped: true },
  permission: { kind: 'permission', since: 5, waitKind: 'question' },
  tool: { kind: 'tool', pendingCount: 1, currentTool: 'Bash' },
  subagent: { kind: 'subagent', depth: 2 },
  shell: { kind: 'background-shell', count: 1, ids: ['shell-1'] },
  turn: { kind: 'turn-active' },
};
const summary = {
  sessionId: 's-1', totalCostUsd: 1.5, totalInputTokens: 10, totalOutputTokens: 20, modelDisplayName: 'Opus 4.8', durationMs: 5000, toolCallCount: 3,
  compactionCount: 0, linesAdded: 5, linesRemoved: 1, filesChanged: 2, taskCreatedAt: '2026-07-13T00:00:00.000Z', startedAt: '2026-07-13T00:00:00.000Z',
  exitedAt: '2026-07-13T01:00:00.000Z', exitCode: 0,
};
const column = {
  id: 'lane-1', name: 'To Do', description: 'First', role: 'todo', position: 0, color: '#888888', icon: 'code', is_archived: false, is_ghost: false, spawns_session: true,
};
const workflow = {
  id: 'wf-1', title: 'Usage budgets', project_id: 'p-1', state: 'running', color_slot: 3, route: ['lane-2'], waiting_for: ['#413'],
  lock_reason: '#7 is locked while Usage budgets runs.', gate_target_id: 'lane-3', automations_pausable: true,
};
const queuePlace = { kind: 'column', position: 2, total: 3, column_name: 'Executing', max_agents: 2 };
const artifacts = [{ url: 'https://example.com/a', name: 'A page' }];
const issueLinks = [{ url: 'https://example.com/1', tracker: 'github', display_id: '#1', title: 'An issue' }];
const task = {
  id: 't-1', display_id: 7, title: 'Fix the bug é😀', description: 'Text', swimlane_id: 'lane-1', position: 0.5, agent: 'claude', session_id: 's-1', worktree_path: 'worktrees/7',
  branch_name: 'fix-the-bug', pr_number: 12, pr_url: 'https://example.com/pull/12', pr_state: 'open', pr_merge_readiness: 'ready', base_branch: 'main', labels: ['bug'], priority: 1,
  attachment_count: 2, archived_at: '2026-07-14T00:00:00.000Z', created_at: '2026-07-13T00:00:00.000Z', updated_at: '2026-07-13T00:00:00.000Z', spawn_progress: 'Starting agent...',
  resumable: false, paused: true, paused_session_id: 's-2', paused_by: 'idle', pausable: true, automations_disabled: false, workflow, queue_place: queuePlace, artifacts,
  issue_links: issueLinks, start_blocked_reason: 'signed-out',
};
const requiredOnly = {
  task: { id: 't-1', display_id: 7, title: 'Fix the bug', swimlane_id: 'lane-1', position: 0, created_at: 'a', updated_at: 'b' },
  column: { id: 'lane-1', name: 'To Do', position: 0, color: '#888888', is_archived: false, is_ghost: false },
};
const backlogItem = {
  id: 'b-1', title: 'Later', description: 'Text', priority: 2, labels: ['idea'], position: 1, item_type: 'bug', external_url: 'https://example.com/2', attachment_count: 1,
  created_at: '2026-07-13T00:00:00.000Z', updated_at: '2026-07-13T00:00:00.000Z',
};
const terminal = { sessionId: 's-1', projectId: 'p-1', slot: 1, name: 'Terminal 1', named: false, activity: { state: 'idle', reason: { kind: 'idle' } } };
const entries = {
  user: { kind: 'user', uuid: 'u-1', ts: 1, text: 'hello' },
  assistant: {
    kind: 'assistant', uuid: 'a-1', ts: 2, model: 'claude-opus-4-8', agentName: 'Explore',
    usage: { inputTokens: 1, outputTokens: 2, cacheCreationInputTokens: 3, cacheReadInputTokens: 4 },
    blocks: [{ type: 'text', text: 'hi' }, { type: 'thinking', text: 'hmm' }, { type: 'tool_use', id: 'tool-1', name: 'Bash', input: { command: 'ls' } }],
  },
  toolResult: { kind: 'tool_result', uuid: 'r-1', ts: 3, toolUseId: 'tool-1', content: 'ok', isError: false },
  system: { kind: 'system', uuid: 's-1', ts: 4, subtype: 'session_boundary', text: 'new session' },
};
const delta = { mode: 'delta', revision: 3, totalEntries: 2, upserts: [{ index: 1, entry: entries.user }] };
const diffFile = { path: 'src/a.ts', status: 'R', insertions: 3, deletions: 1, oldPath: 'src/b.ts', binary: false };
const diffList = { files: [diffFile], totalInsertions: 3, totalDeletions: 1 };
const diffContent = { original: 'a', modified: 'b', language: 'typescript' };
const dimensions = { cols: 48, rows: 26 };
const clearEntry = { category: 'input-required', projectId: 'p-1', taskId: 't-1', sessionId: 's-1', notifiedAt: 5, sessionKind: 'command-terminal' };
const envelope = {
  category: 'input-required', projectId: 'p-1', taskId: 't-1', sessionId: 's-1', taskTitle: 'Fix the bug', detail: 'Text', sentAt: 5, sessionKind: 'command-terminal',
  waitKind: 'approval', title: 'A title', body: 'A body', clears: [clearEntry],
};
const report = {
  taskId: 't-1', startedAt: '2026-10-20T09:04:00.000Z', endedAt: '2026-10-20T11:03:00.000Z',
  route: [{ swimlaneId: 'lane-1', name: 'Executing', color: '#888888', icon: 'code', role: 'todo', totalMs: 5, visits: [{ startedAt: '2026-10-20T09:24:00.000Z', durationMs: 5 }], visitCount: 4 }],
  commits: [{ sha: 'b'.repeat(40), subject: 'Add the report read', committedAt: '2026-10-20T10:40:00.000Z' }], commitCount: 4,
  changes: { files: [diffFile], fileCount: 2, totals: { insertions: 130, deletions: 6, filesChanged: 2 }, emptyReason: 'no-commits' },
  changesError: 'git failed', summaryState: { kind: 'written', text: 'Done.' },
};
const readStreamResponse = {
  scrollback: 'text', activity: { state: 'permission', reason: reasons.permission }, usage, awaitedPromptId: 's-1:tool-1', awaitedPromptOptions: ['Yes', 'No'],
  ptyDimensions: dimensions, sessionStatus: 'running', resuming: false, resumable: true, resumeOnOpenOffered: true,
};
const snapshot = {
  projectId: 'p-1', columns: [requiredOnly.column], boards: [{ id: 'b-1', name: 'Default', columns: [requiredOnly.column] }], tasks: [requiredOnly.task], backlog: [backlogItem], projectColor: '#12abEF', showTicketNumbers: true, showTaskPriority: false,
  showTaskLabels: true, showTaskArtifacts: false, showTaskIssues: true, showTaskPullRequests: false, view: 'sessions', taskCountsByColumnId: { 'lane-1': 3 },
  commandTerminals: [terminal], commandTerminalsOffered: true, earlierConversationsOffered: false, resumeOnOpenOffered: true, attachmentsOffered: false,
  pullRequestChecksOffered: true, grantedCapabilities: ['read-board'], priorities: [{ label: 'Low', color: '#00ff00' }],
};
const pushKey = Buffer.alloc(32, 7).toString('base64url');

/** A sample of each payload, whole, so every member is changed at least once. */
const samples: [parser: string, sample: unknown][] = [
  ['parseTranscriptEntriesWire', Object.values(entries)],
  ['parseTranscriptEventPayload', delta],
  ['parseTranscriptEventPayload', { mode: 'reset', revision: 3, totalEntries: 2 }],
  ['parseTerminalDimensionsWire', dimensions],
  ...Object.values(reasons).flatMap((reason): [string, unknown][] => [['parseActivityReasonWire', reason], ['isActivityReasonWire', reason]]),
  ['parseSessionUsageWire', usage],
  ['parseSessionSummaryWire', summary],
  ['parseSessionEventWire', { ts: 5, type: 'tool_start', tool: 'Bash', toolId: 'tool-1', detail: 'ls' }],
  ['parseBoardColumnWire', column],
  ['parseBoardTaskWire', task],
  ['parseBoardTaskWorkflowWire', workflow],
  ['parseBoardTaskQueuePlaceWire', queuePlace],
  ['parseBoardTaskArtifactsWire', artifacts],
  ['parseBoardTaskIssueLinksWire', issueLinks],
  ['parseCommandTerminalWire', terminal],
  ['parseBacklogItemWire', backlogItem],
  ['parseDiffFileListWire', diffList],
  ['parseDiffFileContentWire', diffContent],
  ['parseActivityEventPayload', { type: 'activity', state: 'idle', reason: reasons.idle }],
  ['parseActivityEventPayload', { type: 'usage', usage: { ...usage, toolCallCount: undefined } }],
  ['parseActivityEventPayload', { type: 'event', event: { ts: 5, type: 'tool_start' } }],
  ['parseActivityEventPayload', { type: 'permission', promptId: 's-1:tool-1', pending: true, options: ['Yes'] }],
  ['parseActivityEventPayload', { type: 'session-ended', intentional: true, spawnProgressLabel: 'Switching model...', successorSessionId: 's-2' }],
  ['parseActivityEventPayload', { type: 'status', status: 'suspended', resuming: false, resumable: true }],
  ['parseActivityEventPayload', { type: 'message-preview', text: 'hi' }],
  ['isBridgeEvent', { kind: 'transcript', sessionId: 's-1', taskId: 't-1', payload: delta }],
  ['isBridgeEvent', { kind: 'activity', sessionId: 's-1', taskId: 't-1', payload: { type: 'message-preview', text: 'hi' }, at: 5 }],
  ['isBridgeEvent', { kind: 'terminal', sessionId: 's-1', taskId: 't-1', payload: { data: 'x' } }],
  ['isBridgeEvent', { kind: 'terminal-resize', sessionId: 's-1', taskId: 't-1', payload: dimensions }],
  ['isBridgeEvent', { kind: 'board', projectId: 'p-1', taskId: 't-1', payload: { change: 'task-created', ids: ['t-1'] } }],
  ['isBridgeEvent', { kind: 'diff', taskId: 't-1', payload: null }],
  ['isBridgeEvent', { kind: 'diff', projectId: 'p-1', payload: null }],
  ['parsePushClearEntries', [clearEntry]],
  ['parsePushClearPlaintext', { clears: [clearEntry], sentAt: 5 }],
  ['parsePushEnvelopePlaintext', envelope],
  ['parseTaskReportWire', report],
  ['parseReadStreamResponsePayload', readStreamResponse],
  ['parseTranscriptWindowResponsePayload', { revision: 3, totalEntries: 2, startIndex: 1, entries: [entries.user] }],
  ['parseReadBoardResponsePayload', { projects: [{ id: 'p-1', name: 'One', color: '#abcdef', groupId: 'g-1', position: 1 }], groups: [{ id: 'g-1', name: 'Work', position: 0 }], pushRegistered: true }],
  ['parseReadBoardResponsePayload', snapshot],
  ['parseReadBoardResponsePayload', { projectId: 'p-1', archivedTasks: [requiredOnly.task], archivedTotalCount: 9, summariesByTaskId: { 't-1': summary } }],
  ['parseReadDiffResponsePayload', diffList],
  ['parseReadDiffResponsePayload', diffContent],
  ['parsePullRequestChecksResponsePayload', {
    pullRequestChecks: { checks: [{ id: 'c-1', name: 'unit', group: 'CI', url: 'https://example.com/c', status: 'failed' }], checksPageUrl: 'https://example.com', signInRequired: { host: 'example.com' } },
  }],
  ['parseSendPullRequestProblemsResponsePayload', { outcome: 'held', count: 2 }],
  ['parseUnsavedWorkRefusalPayload', { uncommittedFileCount: 2, unpushedCommitCount: 1 }],
  ['parseStartSessionResponsePayload', { ok: true, outcome: 'not-eligible' }],
  ['parsePauseSessionResponsePayload', { ok: false }],
  ['parseCommandTerminalStartResponsePayload', { ok: true, sessionId: 's-1', slot: 2, name: 'Terminal 2' }],
  ['parseCommandTerminalEarlierResponsePayload', { ok: true, projectId: 'p-1', conversations: [{ agentSessionId: 'c-1', name: 'Fix it', endedAt: '2026-07-13T00:00:00.000Z' }] }],
  ['parseUploadAttachmentBeginResponsePayload', { uploadId: 'up-1', pieceBytes: 1000 }],
  ['parseUploadAttachmentPieceResponsePayload', { receivedBytes: 1000 }],
  ['parseUploadAttachmentStatusResponsePayload', { receivedBytes: 1000, finished: true }],
  ['parseUploadAttachmentFinishResponsePayload', { uploadId: 'up-1', sizeBytes: 1000, mediaType: 'image/png' }],
  ['read-stream', { sessionId: 's-1', action: 'transcript-window', beforeIndex: 5, limit: 10, terminal: false }],
  ['read-board', { projectId: 'p-1', action: 'archived', view: 'full', limit: 10, offset: 5 }],
  ['read-diff', { taskId: 't-1', projectId: 'p-1', filePath: 'src/a.ts', scope: 'branch', action: 'pull-request-checks' }],
  ['read-diff', { taskId: '', projectId: 'p-1', action: 'subscribe' }],
  ['send-user-message', { sessionId: 's-1', text: 'hello', uploadIds: ['up-1'] }],
  ['send-user-message', { action: 'pull-request-problems', taskId: 't-1', projectId: 'p-1' }],
  ['move-task', { taskId: 't-1', targetSwimlaneId: 'lane-2', targetPosition: 1.5, projectId: 'p-1', confirmUnsavedWork: true }],
  ['answer-permission-prompt', { sessionId: 's-1', promptId: 's-1:tool-1', keystrokes: '1' }],
  ['interactive-terminal', { sessionId: 's-1', action: 'write', data: 'ls\r' }],
  ['interactive-terminal', { sessionId: 's-1', action: 'resize', dimensions }],
  ['interactive-terminal', { sessionId: 's-1', action: 'release-size' }],
  ['board-tool-read', { tool: 'list_tasks', params: { column: 'To Do' } }],
  ['board-tool-write', { tool: 'create_task', params: null }],
  ['register-push', { action: 'register', expoPushToken: 'token', pushKeyBase64: pushKey, platform: 'ios', categories: ['turn-complete'], acceptsClears: true }],
  ['register-push', { action: 'unregister' }],
  ['start-session', { taskId: 't-1', projectId: 'p-1', trigger: 'open' }],
  ['pause-session', { taskId: 't-1', projectId: 'p-1' }],
  ['command-terminal', { action: 'start', projectId: 'p-1' }],
  ['command-terminal', { action: 'resume', projectId: 'p-1', agentSessionId: 'c-1' }],
  ['command-terminal', { action: 'list-earlier', projectId: 'p-1' }],
  ['command-terminal', { action: 'stop', sessionId: 's-1' }],
  ['upload-attachment', { action: 'begin', projectId: 'p-1', filename: 'a.png', mediaType: 'image/png', sizeBytes: 1000 }],
  ['upload-attachment', { action: 'piece', uploadId: 'up-1', offset: 0, data: 'AAAA' }],
  ['upload-attachment', { action: 'status', uploadId: 'up-1' }],
  ['upload-attachment', { action: 'finish', uploadId: 'up-1' }],
  ['upload-attachment', { action: 'discard', uploadId: 'up-1' }],
  ['upload-attachment', { action: 'paste', sessionId: 's-1', uploadIds: ['up-1'] }],
];

/** Values the changes above do not reach: a text that has to be one of a list, and limits. */
const singles: [parser: string, ...values: unknown[]][] = [
  ['parseBoardTaskWire', requiredOnly.task, { ...requiredOnly.task, labels: 'bug', workflow: [], queue_place: 5, artifacts: {}, issue_links: 'x' }],
  ['parseBoardColumnWire', requiredOnly.column, { ...requiredOnly.column, role: 'a-newer-role' }],
  ['parseSessionUsageWire', { ...usage, transcriptPath: 'session.jsonl' }],
  ['parseTerminalDimensionsWire', ...[[2, 1], [1, 1], [2, 0], [1000, 1000], [1001, 1], [2, 1001], [2.5, 1]].map(([cols, rows]) => ({ cols, rows }))],
  ['parseBoardTaskQueuePlaceWire', ...[[1, 1], [2, 1], [0, 1], [1, 1.5], [1.5, 2]].map(([position, total]) => ({ kind: 'later', position, total }))],
  ['parseReadBoardResponsePayload',
    { projects: [] }, { projects: 'x' }, { projects: [], archivedTasks: [] }, { projectId: 'p-1', archivedTasks: [], archivedTotalCount: 0 },
    { projectId: 'p-1', columns: [], tasks: [] }, { projectId: 'p-1', columns: [], tasks: [], backlog: 'x', view: 'x' },
    { projects: [{ id: 'p', name: 'n', color: '#12345' }] }, { projects: [{ id: 'p', name: 'n', color: '#12345g' }] }, { projects: [{ id: 'p', name: 'n', color: '#1234567' }] },
    { projects: [{ id: 'p', name: 'n', color: '#123456\n' }] }, { projects: [{ id: 'p', name: 'n', groupId: null }], groups: [{ id: 'g' }, { id: 'g', name: 'n', position: 1 }] },
    { ...snapshot, grantedCapabilities: ['run-shell', 'move-task'], priorities: [null, 5, { label: 5 }, { label: 'a', color: 'red' }], taskCountsByColumnId: { a: 1.5, b: -1, c: 0, d: 'x' } },
    { projectId: 'p-1', archivedTasks: [], archivedTotalCount: 1, summariesByTaskId: { a: summary, b: {}, c: null } },
    // What a list holds is read after other members are checked, and before some of them.
    { projectId: 'p-1', archivedTasks: [5] }, { projectId: 'p-1', archivedTasks: [5], archivedTotalCount: 1, summariesByTaskId: 5 },
    { ...snapshot, columns: [5], priorities: 5 }, { ...snapshot, columns: [5], tasks: [5] }, { ...snapshot, tasks: [5], backlog: [5] },
    { ...snapshot, columns: [5], boards: 5 }, { ...snapshot, boards: 5, tasks: [5] }, { ...snapshot, boards: [snapshot.boards[0], null] }, { ...snapshot, boards: [] }, { ...snapshot, boards: null }, { ...snapshot, backlog: [5], projectColor: 5 },
    { ...snapshot, projectColor: 5, taskCountsByColumnId: 5 }, { ...snapshot, taskCountsByColumnId: 5, commandTerminals: [5] },
    { projects: [{ id: 'p', name: 'n' }, { id: 'q', name: 'n', color: 'red' }] }],
  ['parseReadDiffResponsePayload', { files: null, ...diffContent }],
  ['parseReadStreamResponsePayload', { scrollback: '', activity: { state: null, reason: null }, awaitedPromptId: null }],
  ['parsePullRequestChecksResponsePayload', ...['passed', 'pending', 'skipped', 'later'].map((status) => ({ pullRequestChecks: { checks: [{ id: '', name: '', group: null, url: '', status }], checksPageUrl: null } }))],
  ['parsePullRequestChecksResponsePayload', { pullRequestChecks: { checks: [5], checksPageUrl: 5 } }],
  ['parseUploadAttachmentBeginResponsePayload', ...[262143, 262144, 262145, 9007199254740991].map((pieceBytes) => ({ uploadId: 'up-1', pieceBytes }))],
  ['parsePushClearEntries', [clearEntry, { ...clearEntry, category: 'later' }, null, { ...clearEntry, sessionKind: 'later' }]],
  ['parsePushEnvelopePlaintext', ...PUSH_CATEGORIES.map((category) => ({ ...envelope, category }))],
  ['parseTranscriptEntriesWire', ...['compaction', 'command', 'command_output', 'session_boundary', 'later'].map((subtype) => [{ ...entries.system, subtype }])],
  ['parseTaskReportWire', ...['no-commits', 'indexing-off', 'not-in-clone', 'later'].map((emptyReason) => ({ taskId: 't-1', route: [], changes: { files: [], emptyReason } }))],
  ['parseTaskReportWire', ...['pending', 'off', 'indexing-off', 'written', 'later'].map((kind) => ({ taskId: 't-1', route: [], summaryState: { kind } })), { taskId: 't-1', route: [], changes: { files: [] }, commits: [] }],
  // In the second column, so the error has to name both places.
  ['parseTaskReportWire', { ...report, route: [report.route[0], { ...report.route[0], visits: [report.route[0].visits[0], 5] }] }, { ...report, route: [5], commits: [5] },
    { ...report, commits: [5], taskId: 5 }, { ...report, taskId: 5, route: 5 }, { ...report, route: 5, changes: 5 }],
  ['isBridgeEvent', { kind: 'diff', taskId: 't-1', projectId: 'p-1', payload: null }, { kind: 'later', payload: null }],
  ['read-diff', { projectId: 'p-1' }, { projectId: 'p-1', action: 'pull-request-checks' }],
  ['read-board', {}],
  ['send-user-message', { sessionId: 's-1', text: '', uploadIds: Array(10).fill('up') }, { sessionId: 's-1', text: '', uploadIds: Array(11).fill('up') },
    { sessionId: 's-1', text: '', uploadIds: ['', ...Array(10).fill('up')] }, { action: 'pull-request-problems', taskId: 't-1', projectId: 'p-1', uploadIds: [], text: '' },
    ...['sessionId', 'text', 'uploadIds'].map((field) => ({ action: 'pull-request-problems', taskId: 't-1', projectId: 'p-1', [field]: null }))],
  ['interactive-terminal', { sessionId: 's-1', data: 'ls' }],
  ['register-push', { action: 'register' }, { action: 'register', expoPushToken: 'token' }, { action: 'register', pushKeyBase64: pushKey }, { action: 'unregister', pushKeyBase64: 'AAAA' }, { action: 'unregister', pushKeyBase64: '!' },
    { action: 'unregister', categories: ['later', 'turn-complete'] }],
];

/** Every text a list may hold, tried where a parser takes one of the list. */
const listed: [parser: string, sample: Record<string, unknown>, field: string, texts: readonly string[]][] = [
  ['parseDiffFileListWire', { ...diffList }, 'status', eventPayloads.DIFF_FILE_STATUSES],
  ['parseActivityEventPayload', { type: 'activity', reason: reasons.turn }, 'state', ['thinking', 'idle', 'permission', 'busy']],
  ['parseActivityEventPayload', { type: 'status', resuming: false, resumable: false }, 'status', ['running', 'queued', 'suspended', 'exited', 'paused']],
  ['parsePushEnvelopePlaintext', envelope, 'waitKind', eventPayloads.PERMISSION_WAIT_KINDS],
  ['read-stream', { sessionId: 's-1' }, 'action', ['subscribe', 'unsubscribe', 'transcript-window', 'later']],
  ['read-board', {}, 'action', ['subscribe', 'unsubscribe', 'archived', 'later']],
  ['read-board', {}, 'view', ['full', 'sessions', 'later']],
  ['read-diff', { taskId: 't-1', projectId: 'p-1' }, 'action', ['subscribe', 'unsubscribe', 'pull-request-checks', 'later']],
  ['read-diff', { projectId: 'p-1' }, 'scope', ['working', 'staged', 'branch', 'later']],
  ['register-push', { action: 'unregister' }, 'platform', ['android', 'ios', 'windows']],
  ['parseSendPullRequestProblemsResponsePayload', { count: 1 }, 'outcome', ['sent', 'held', 'later']],
  ['parseStartSessionResponsePayload', { ok: true }, 'outcome', ['starting', 'live', 'not-eligible', 'later']],
];

const plain = (value: unknown): JsonValue => JSON.parse(JSON.stringify(value)) as JsonValue;

const boardChanges = ['task-created', 'task-updated', 'task-deleted', 'swimlane-updated', 'backlog-changed', 'command-terminals-changed', 'grant-changed', 'later'];

export default {
  'payload-changes': {
    /** The parsed sample, then what each change to it makes of it. */
    call: (name: string, sample: JsonValue, changes: Change[]) => {
      const parse = parserFor(name);
      const parsed = parse(sample);
      const before = sorted(isObject(parsed) ? JSON.parse(JSON.stringify(parsed)) : parsed);
      return { parsed, changes: changes.map((change) => outcome(parse, changed(sample, change), before)) };
    },
    inputs: samples.map(([name, sample]) => [name, plain(sample), allChanges(plain(sample))]),
  },
  'payload-singles': {
    call: (name: string, value: JsonValue) => parserFor(name)(value),
    inputs: [
      ...singles.flatMap(([name, ...values]) => values.map((value) => [name, plain(value)])),
      ...listed.flatMap(([name, sample, field, texts]) => texts.map((text) => [name, field === 'status' && name === 'parseDiffFileListWire'
        ? plain({ ...diffList, files: [{ ...diffFile, status: text }] })
        : plain({ ...sample, [field]: text })])),
      ...boardChanges.map((change) => ['isBridgeEvent', plain({ kind: 'board', projectId: 'p-1', payload: { change, ids: [] } })]),
      ...CAPABILITY_VERBS.flatMap((verb) => [null, 'text', [], {}].map((value) => [verb, value])),
      ...Object.keys(parsers).flatMap((name) => [null, 'text', 5, [], {}].map((value) => [name, value])),
    ],
  },
  'payload-check-order': {
    call: (name: string, sample: Record<string, JsonValue>) => checkOrder(parserFor(name), sample),
    // One error has no order.
    inputs: samples.filter(([, sample]) => isObject(sample)).map(([name, sample]): [string, JsonValue] => [name, plain(sample)])
      .filter(([name, sample]) => checkOrder(parserFor(name), sample as Record<string, JsonValue>).length > 1),
  },
  'payload-constants': {
    call: () => ({
      priorityFallbackColor: wirePayloads.PRIORITY_FALLBACK_COLOR,
      sharedReadMs: wirePayloads.PULL_REQUEST_CHECKS_SHARED_READ_MS,
      pollMs: wirePayloads.PULL_REQUEST_CHECKS_POLL_MS,
      checksTimeoutMs: wirePayloads.PULL_REQUEST_CHECKS_TIMEOUT_MS,
      problemsTimeoutMs: wirePayloads.PULL_REQUEST_PROBLEMS_TIMEOUT_MS,
      checkStatuses: wirePayloads.PULL_REQUEST_CHECK_STATUSES,
      uploadMaxBytes: wirePayloads.UPLOAD_ATTACHMENT_MAX_BYTES,
      uploadPieceMaxBytes: wirePayloads.UPLOAD_PIECE_MAX_BYTES,
      uploadIdsMax: wirePayloads.UPLOAD_IDS_PER_REQUEST_MAX,
      artifactsMax: eventPayloads.BOARD_TASK_ARTIFACTS_WIRE_MAX,
      artifactUrlMax: eventPayloads.BOARD_TASK_ARTIFACT_URL_WIRE_MAX_LENGTH,
      issueLinksMax: eventPayloads.BOARD_TASK_ISSUE_LINKS_WIRE_MAX,
      issueLinkUrlMax: eventPayloads.BOARD_TASK_ISSUE_LINK_URL_WIRE_MAX_LENGTH,
      waitKinds: eventPayloads.PERMISSION_WAIT_KINDS,
      pausedBy: eventPayloads.PAUSED_BY_WIRE_VALUES,
      columnRoles: eventPayloads.BOARD_COLUMN_ROLES,
      diffStatuses: eventPayloads.DIFF_FILE_STATUSES,
    }),
    inputs: [[]],
  },
  'column-roles': {
    call: (role: string | null) => [eventPayloads.isTodoRole(role), eventPayloads.isDoneRole(role)],
    inputs: [['todo'], ['done'], ['Todo'], [''], [null]],
  },
};
