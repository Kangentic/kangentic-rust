import type { AgentStartupScreen, ConversationGoneAnswer, ConversationGoneRefusal, ExitSequenceStep, HistoryViewOpenResult, LaunchStartPath, OpeningPromptDelivery, ProgramStatusFacts, ProgramStatusState, RemoteResumeSeed, RemoteTranscriptFile, RemoteTranscriptSearch, RemoteTranscriptSnapshot, ResumeAccountMatch, ResumeEvidenceSummary, ResumeTranscriptFacts, ResumedSessionEnd, SessionIdCreation, SessionIdCreationOutcome, SessionIdHookLoadEvidence, SessionIdHookLoadPhase, SessionIdLoginEvidence, SessionIdStoreEvidence, SessionResumer, SessionStartReport, SessionUsagePatch, SpawnFolderTrust, SpawnHookTrust, SpawnPluginMajor, SpawnSessionInput, StartupScreenFacts, SubmissionContext, SubmissionContextType } from '../../../../../src/shared/types';

export const samples = {
  SubmissionContext: [
    { type: 'paste' },
    { type: 'command-injection', text: 'text 0', agentSessionId: 'text 1', cwd: 'text 2', cliTarget: { kind: 'ssh', hostId: 'text 3', home: 'text 4', shellName: 'text 5', localHome: 'text 6', roots: [{ local: 'text 7', host: 'text 8' }], linuxCliPath: 'text 9' }, transcriptPath: 'text 0', sentAt: 1.5, mode: 'submitted' },
    { type: 'command-injection', text: 'text 1' },
    { type: 'command-injection', text: 'text 1', cliTarget: null, transcriptPath: null },
  ] satisfies SubmissionContext[],
  RemoteTranscriptSnapshot: [
    { file: 'text 2', args: ['text 3'], cwd: 'text 4', localPath: 'text 5' },
    { file: 'text 6', args: [], cwd: 'text 7', localPath: 'text 8' },
  ] satisfies RemoteTranscriptSnapshot[],
  RemoteTranscriptSearch: [
    { directory: 'text 9', depth: 1.5, fileName: 'text 0', localPath: 'text 1' },
    { directory: 'text 2', depth: 0, fileName: 'text 3', localPath: 'text 4' },
  ] satisfies RemoteTranscriptSearch[],
  RemoteTranscriptFile: [
    'text 5',
    'text 6',
    { directory: 'text 7', depth: 1.5, fileName: 'text 8', localPath: 'text 9' },
    { directory: 'text 0', depth: 0, fileName: 'text 1', localPath: 'text 2' },
  ] satisfies RemoteTranscriptFile[],
  RemoteResumeSeed: [
    { source: 'text 3', target: 'text 4' },
    { source: 'text 5', target: 'text 6' },
  ] satisfies RemoteResumeSeed[],
  ProgramStatusFacts: [
    { working: 'no_records', lastScreen: 'unknown' },
    { working: 'yes', lastScreen: 'bypass_warning' },
  ] satisfies ProgramStatusFacts[],
  SessionStartReport: [
    { agentSessionId: 'text 7', movesConversation: true, inBackgroundSession: true, transcriptPath: 'text 8' },
    { agentSessionId: 'text 9', movesConversation: false, inBackgroundSession: false },
  ] satisfies SessionStartReport[],
  SessionUsagePatchContextWindow: [
    { usedPercentage: 1.5, usedTokens: 1.5, cacheTokens: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, contextWindowSize: 1.5 },
    {  },
  ] satisfies NonNullable<SessionUsagePatch['contextWindow']>[],
  SessionUsagePatch: [
    { cost: { totalCostUsd: 1.5, totalDurationMs: 1.5 }, toolCallCount: 1.5, model: { id: 'text 0', displayName: 'text 1', effort: 'text 2', reportedByAgent: true }, sessionId: 'text 3', firstCaptureSessionId: 'text 4', transcriptPath: 'text 5', rateLimits: [{ id: 'text 6', label: 'text 7', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 8', accountId: 'text 9', windowDurationSeconds: 1.5, generation: 1.5 }], contextWindow: { usedPercentage: 1.5, usedTokens: 1.5, cacheTokens: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, contextWindowSize: 1.5 } },
    {  },
  ] satisfies SessionUsagePatch[],
  ExitSequencePause: [
    { delayMs: 1.5 },
    { delayMs: 0 },
  ] satisfies ExitSequenceStep[],
  ExitSequenceStep: [
    'text 0',
    'text 1',
    { delayMs: 1.5 },
    { delayMs: 0 },
  ] satisfies ExitSequenceStep[],
  SessionIdCreation: [
    { outcome: 'ok', agentSessionId: 'text 2' },
    { outcome: 'ok', agentSessionId: 'text 3' },
    { outcome: 'failed', agentSessionId: null },
    { outcome: 'timeout', agentSessionId: null },
    { outcome: 'no_id', agentSessionId: null },
    { outcome: 'not_asked', agentSessionId: null },
  ] satisfies SessionIdCreation[],
  StartupScreenFacts: [
    { hookTrust: 'no_hooks' },
    { hookTrust: null },
  ] satisfies StartupScreenFacts[],
  ResumeEvidenceSummary: [
    { turns: 'no', agentReport: 'none', transcript: 'unknown', cwd: 'unknown', account: 'none', transcriptFolder: 'unknown', transcriptMessages: 'unknown', goneCheck: 'error', previousEnd: 'queued' },
    { turns: 'yes', agentReport: 'status', transcript: 'on_disk', cwd: 'same' },
  ] satisfies ResumeEvidenceSummary[],
  ConversationGoneAnswer: [
    { gone: true },
    { gone: false, refusedBy: 'error' },
    { gone: false, refusedBy: 'no_path' },
  ] satisfies ConversationGoneAnswer[],
  ResumeTranscriptFacts: [
    { folder: 'unknown', messages: 'unknown' },
    { folder: 'cwd', messages: 'yes' },
  ] satisfies ResumeTranscriptFacts[],
  SpawnSessionInputRestoredGrid: [
    { cols: 1.5, rows: 1.5 },
    { cols: 0, rows: 0 },
  ] satisfies NonNullable<SpawnSessionInput['restoredGrid']>[],
  SpawnSessionInput: [
    { id: 'text 4', taskId: 'text 5', projectId: 'text 6', command: 'text 7', cwd: 'text 8', startPath: 'shell_pane', openingPrompt: 'none', sessionIdCreation: 'not_asked', mintedAgentSessionId: true, agentCliVersion: 'text 9', agentCliPath: 'text 0', resumeEvidence: { turns: 'no', agentReport: 'none', transcript: 'unknown', cwd: 'unknown', account: 'none', transcriptFolder: 'unknown', transcriptMessages: 'unknown', goneCheck: 'error', previousEnd: 'queued' }, env: { b: 'text 1', a: 'text 2' }, statusOutputPath: 'text 3', eventsOutputPath: 'text 4', resuming: true, resumedBy: 'recovery', transient: true, workflowId: 'text 5', shellFor: { kind: 'command-terminal', slot: 'text 6' }, designAgentFor: 'text 7', designAgentLastTurnMs: 1.5, processTag: 'text 8', commandTerminalSlot: 'text 9', commandTerminalBranch: 'text 0', agentName: 'text 1', accountId: 'text 2', accountKind: 'key-file', permissionMode: 'auto', exitSequence: [{ delayMs: 1.5 }], agentSessionId: 'text 3', isolatedSwimlaneId: 'text 4', cols: 1.5, rows: 1.5, restoredGrid: { cols: 1.5, rows: 1.5 }, hasUserInput: true, shell: 'text 5', cliTarget: { kind: 'ssh', hostId: 'text 6', home: 'text 7', shellName: 'text 8', localHome: 'text 9', roots: [{ local: 'text 0', host: 'text 1' }], linuxCliPath: 'text 2' }, remote: { hostId: 'text 3', cwd: 'text 4', shellName: 'text 5' }, seedIdle: true, hiddenUntilAdopted: true, inputInAlternateScreen: true },
    { taskId: 'text 6', projectId: 'text 7', command: 'text 8', cwd: 'text 9', startPath: 'board' },
    { taskId: 'text 6', projectId: 'text 7', command: 'text 8', cwd: 'text 9', startPath: 'board', agentCliVersion: null, agentCliPath: null, resumeEvidence: null, workflowId: null, shellFor: null, designAgentFor: null, designAgentLastTurnMs: null, commandTerminalSlot: null, commandTerminalBranch: null, accountId: null, accountKind: null, permissionMode: null, agentSessionId: null, isolatedSwimlaneId: null, cliTarget: null },
  ] satisfies SpawnSessionInput[],
};

export const values = {
  SubmissionContextCommandInjectionMode: Object.keys({ 'command-match': true, submitted: true } satisfies Record<NonNullable<Extract<SubmissionContext, { "type": 'command-injection' }>['mode']>, true>),
  SubmissionContextType: Object.keys({ paste: true, 'command-injection': true } satisfies Record<SubmissionContextType, true>),
  HistoryViewOpenResult: Object.keys({ opened: true, unsupported: true, 'not-fullscreen': true, 'not-running': true, 'did-not-open': true, 'unrecognized-view': true } satisfies Record<HistoryViewOpenResult, true>),
  AgentStartupScreen: Object.keys({ bypass_warning: true, trust_prompt: true, hooks_review: true, model_migration: true, sign_in: true } satisfies Record<AgentStartupScreen, true>),
  ProgramStatusState: Object.keys({ idle: true, working: true, blocked: true, done: true, error: true } satisfies Record<ProgramStatusState, true>),
  ProgramStatusFactsWorking: Object.keys({ yes: true, no: true, no_records: true } satisfies Record<NonNullable<ProgramStatusFacts['working']>, true>),
  ProgramStatusFactsLastScreen: Object.keys({ bypass_warning: true, trust_prompt: true, hooks_review: true, model_migration: true, sign_in: true, startup_dialog: true, blocked: true, done: true, idle: true, working: true, error: true, unknown: true } satisfies Record<NonNullable<ProgramStatusFacts['lastScreen']>, true>),
  SessionResumer: Object.keys({ user: true, recovery: true } satisfies Record<SessionResumer, true>),
  LaunchStartPath: Object.keys({ board: true, resume: true, command_terminal: true, workflow: true, phone: true, startup_recovery: true, retry: true, open: true, phone_open: true, agent: true, design_agent: true, shell_pane: true } satisfies Record<LaunchStartPath, true>),
  OpeningPromptDelivery: Object.keys({ command_line: true, typed: true, none: true } satisfies Record<OpeningPromptDelivery, true>),
  SessionIdCreationOutcome: Object.keys({ ok: true, failed: true, timeout: true, no_id: true, aborted: true, not_asked: true } satisfies Record<SessionIdCreationOutcome, true>),
  SessionIdStoreEvidence: Object.keys({ present: true, absent: true, unknown: true } satisfies Record<SessionIdStoreEvidence, true>),
  SessionIdLoginEvidence: Object.keys({ signed_in: true, signed_out: true, unknown: true } satisfies Record<SessionIdLoginEvidence, true>),
  SessionIdHookLoadEvidence: Object.keys({ events: true, setup: true, none: true, replaced: true, unknown: true } satisfies Record<SessionIdHookLoadEvidence, true>),
  SpawnHookTrust: Object.keys({ confirmed: true, not_confirmed: true, read_failed: true, unread: true, stale: true, setup_failed: true, no_hooks: true } satisfies Record<SpawnHookTrust, true>),
  SpawnPluginMajor: Object.keys({ '1': true, '2': true, none: true } satisfies Record<SpawnPluginMajor, true>),
  SpawnFolderTrust: Object.keys({ written: true, already_trusted: true, already_untrusted: true, untrusted_root: true, quote_in_path: true, write_failed: true, unknown: true } satisfies Record<SpawnFolderTrust, true>),
  SessionIdHookLoadPhase: Object.keys({ window: true, outcome: true } satisfies Record<SessionIdHookLoadPhase, true>),
  ResumeEvidenceSummaryTurns: Object.keys({ yes: true, no: true } satisfies Record<NonNullable<ResumeEvidenceSummary['turns']>, true>),
  ResumeEvidenceSummaryAgentReport: Object.keys({ status: true, session_start: true, none: true } satisfies Record<NonNullable<ResumeEvidenceSummary['agentReport']>, true>),
  ResumeEvidenceSummaryTranscript: Object.keys({ on_disk: true, missing: true, not_reported: true, unknown: true } satisfies Record<NonNullable<ResumeEvidenceSummary['transcript']>, true>),
  ResumeEvidenceSummaryCwd: Object.keys({ same: true, moved: true, unknown: true } satisfies Record<NonNullable<ResumeEvidenceSummary['cwd']>, true>),
  ResumedSessionEnd: Object.keys({ paused_user: true, paused_system: true, paused_auto: true, paused_low_memory: true, paused: true, exited_ok: true, exited_error: true, exited: true, orphaned: true, running: true, queued: true } satisfies Record<ResumedSessionEnd, true>),
  ConversationGoneRefusal: Object.keys({ no_path: true, recorded_path: true, running_home: true, other_home: true, root_unreadable: true, no_root: true, error: true } satisfies Record<ConversationGoneRefusal, true>),
  ResumeTranscriptFactsFolder: Object.keys({ cwd: true, other: true, unknown: true } satisfies Record<NonNullable<ResumeTranscriptFacts['folder']>, true>),
  ResumeTranscriptFactsMessages: Object.keys({ yes: true, no: true, unknown: true } satisfies Record<NonNullable<ResumeTranscriptFacts['messages']>, true>),
  ResumeAccountMatch: Object.keys({ same: true, changed: true, none: true } satisfies Record<ResumeAccountMatch, true>),
};
