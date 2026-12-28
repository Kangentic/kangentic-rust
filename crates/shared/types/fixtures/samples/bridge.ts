import type { ElectronAPI } from '../../../../../src/shared/types';

export const samples = {
  DevSeedKnowledgeGraphOptions: [
    { documentCount: 1.5, chunksPerDocument: 1.5, embeddingBacklog: 1.5 },
    {  },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['dev']>['seedKnowledgeGraph']>>[0]>[],
  DevSeedKnowledgeGraphRealOptions: [
    { documentLimit: 1.5, sourceProject: 'text 0', embeddingBacklog: 1.5 },
    {  },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['dev']>['seedKnowledgeGraphReal']>>[0]>[],
  DevSeedKnowledgeGraphRealOutcome: [
    { sourceProject: 'text 1', documents: 1.5, chunks: 1.5, tasks: 1.5, dimensions: 1.5, modelTag: 'text 2', pendingChunks: 1.5 },
    { sourceProject: 'text 3', documents: 0, chunks: 0, tasks: 0, dimensions: 0, modelTag: 'text 4', pendingChunks: 0 },
    { unavailable: 'text 5' },
    { unavailable: 'text 6' },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['dev']>['seedKnowledgeGraphReal']>>>>[],
  LocalArtifactsCopyPictureCrop: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['localArtifacts']>['copyPicture']>>[5]>[],
  AttachmentsAddInput: [
    { task_id: 'text 7', filename: 'text 8', data: 'text 9', media_type: 'text 0' },
    { task_id: 'text 1', filename: 'text 2', data: 'text 3', media_type: 'text 4' },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['attachments']>['add']>>[0]>[],
  SessionsSpawnInput: [
    { projectId: 'text 5', taskId: 'text 6', agentName: 'text 7', id: 'text 8', command: 'text 9', cwd: 'text 0', mintedAgentSessionId: true, agentCliVersion: 'text 1', agentCliPath: 'text 2', resumeEvidence: { turns: 'no', agentReport: 'none', transcript: 'unknown', cwd: 'unknown', account: 'none', transcriptFolder: 'unknown', transcriptMessages: 'unknown', goneCheck: 'error', previousEnd: 'queued' }, env: { b: 'text 3', a: 'text 4' }, statusOutputPath: 'text 5', eventsOutputPath: 'text 6', resuming: true, resumedBy: 'recovery', transient: true, workflowId: 'text 7', shellFor: { kind: 'command-terminal', slot: 'text 8' }, designAgentFor: 'text 9', designAgentLastTurnMs: 1.5, processTag: 'text 0', commandTerminalSlot: 'text 1', commandTerminalBranch: 'text 2', accountId: 'text 3', accountKind: 'key-file', permissionMode: 'auto', exitSequence: [{ delayMs: 1.5 }], agentSessionId: 'text 4', isolatedSwimlaneId: 'text 5', cols: 1.5, rows: 1.5, restoredGrid: { cols: 1.5, rows: 1.5 }, hasUserInput: true, shell: 'text 6', cliTarget: { kind: 'ssh', hostId: 'text 7', home: 'text 8', shellName: 'text 9', localHome: 'text 0', roots: [{ local: 'text 1', host: 'text 2' }], linuxCliPath: 'text 3' }, remote: { hostId: 'text 4', cwd: 'text 5', shellName: 'text 6' }, seedIdle: true, hiddenUntilAdopted: true, inputInAlternateScreen: true },
    { projectId: 'text 7', taskId: 'text 8', command: 'text 9', cwd: 'text 0' },
    { projectId: 'text 7', taskId: 'text 8', command: 'text 9', cwd: 'text 0', agentCliVersion: null, agentCliPath: null, resumeEvidence: null, workflowId: null, shellFor: null, designAgentFor: null, designAgentLastTurnMs: null, commandTerminalSlot: null, commandTerminalBranch: null, accountId: null, accountKind: null, permissionMode: null, agentSessionId: null, isolatedSwimlaneId: null, cliTarget: null },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['sessions']>['spawn']>>[0]>[],
  SessionsKillTransientOptions: [
    { respawn: true },
    {  },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['sessions']>['killTransient']>>[1]>[],
  ShellGetAvailableResultItem: [
    { name: 'text 1', path: 'text 2' },
    { name: 'text 3', path: 'text 4' },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['shell']>['getAvailable']>>>>[number][],
  ShellExecResult: [
    { pid: 1.5 },
    { pid: undefined },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['shell']>['exec']>>>>[],
  GitDetectResult: [
    { found: true, path: 'text 5', version: 'text 6', meetsMinimum: true },
    { found: false, path: null, version: null, meetsMinimum: false },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['git']>['detect']>>>>[],
  GitResolveRefOptions: [
    { fetchTag: true },
    {  },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['git']>['resolveRef']>>[2]>[],
  WindowCaptureRegionRect: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['window']>['captureRegion']>>[0]>[],
  McpServerCheckConnectionOptions: [
    { explicit: true },
    {  },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['mcpServer']>['checkConnection']>>[0]>[],
  BacklogAttachmentsAddInput: [
    { backlog_task_id: 'text 7', filename: 'text 8', data: 'text 9', media_type: 'text 0' },
    { backlog_task_id: 'text 1', filename: 'text 2', data: 'text 3', media_type: 'text 4' },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['backlogAttachments']>['add']>>[0]>[],
  BacklogImportSourcesAddInput: [
    { source: 'script', url: 'text 5', taskLabel: 'text 6', name: 'text 7' },
    { source: 'github_issues', url: 'text 8' },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['backlog']>['importSourcesAdd']>>[0]>[],
  BacklogImportSourcesUpdateInput: [
    { id: 'text 9', taskLabel: 'text 0', name: 'text 1' },
    { id: 'text 2', taskLabel: 'text 3' },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['backlog']>['importSourcesUpdate']>>[0]>[],
  WorkflowsUpdateTaskInput: [
    { title: 'text 4', description: 'text 5', labels: ['text 6'], priority: 1.5, projectId: 'text 7', base_branch: 'text 8', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 9', agent_override: 'text 0', model_override: 'text 1', effort_override: 'text 2', permission_mode: 'auto' },
    {  },
    { projectId: null, base_branch: null, use_worktree: null, profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['workflows']>['updateTask']>>[3]>[],
  TaskDetailOwnershipSyncOwnedEntry: [
    { projectId: 'text 3', taskId: 'text 4' },
    { projectId: 'text 5', taskId: 'text 6' },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['taskDetailOwnership']>['syncOwned']>>[1]>[number][],
  SshDetectClientOptions: [
    { refresh: true },
    {  },
  ] satisfies NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['ssh']>['detectClient']>>[0]>[],
  BoardConfigGetShortcutsResultItem: [
    { id: 'text 7', label: 'text 8', icon: 'text 9', command: 'text 0', source: 'local' },
    { label: 'text 1', command: 'text 2', source: 'team' },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['boardConfig']>['getShortcuts']>>>>[number][],
  BrowserCaptureAndSendResult: [
    { filePath: 'text 3' },
    { filePath: 'text 4' },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['browser']>['captureAndSend']>>>>[],
  BrowserGetUrlsResult: [
    { projectDefault: 'text 5', taskOverride: 'text 6' },
    { projectDefault: null, taskOverride: null },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['browser']>['getUrls']>>>>[],
  TranscriptsGetResult: [
    { sessionId: 'text 7', taskId: 'text 8', taskTitle: 'text 9', agentName: 'text 0', startedAt: 'text 1', sessionStatus: 'orphaned', source: 'none', sourcePath: 'text 2', entries: [{ kind: 'system', uuid: 'text 3', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 4', origin: { conversationId: 'text 5', position: 1.5 }, earlierHistory: { conversationId: 'text 6', cursor: 'text 7', position: 1.5 } }], degraded: true, unavailableReason: 'file_missing', sessions: [{ sessionId: 'text 8', agentSessionId: 'text 9', agentName: 'text 0', startedAt: 'text 1', exitedAt: 'text 2', isolatedSwimlaneId: 'text 3', status: 'orphaned' }], revision: 1.5, archivedAgentName: 'text 4', conversations: [{ conversationId: 'text 5', totalPosition: 1.5, tailStartPosition: 1.5, pageable: true, hasTimestamps: true }] },
    { sessionId: 'text 6', taskId: null, taskTitle: 'text 7', agentName: 'text 8', startedAt: 'text 9', sessionStatus: null, source: 'live', sourcePath: null, entries: [], degraded: false, sessions: [], revision: 0 },
    { unchanged: true, revision: 1.5 },
    { unchanged: true, revision: 0 },
    { sessionId: 'text 0', taskId: 'text 1', taskTitle: 'text 2', agentName: 'text 3', startedAt: 'text 4', sessionStatus: 'orphaned', source: 'none', sourcePath: 'text 5', degraded: true, unavailableReason: 'file_missing', sessions: [{ sessionId: 'text 6', agentSessionId: 'text 7', agentName: 'text 8', startedAt: 'text 9', exitedAt: 'text 0', isolatedSwimlaneId: 'text 1', status: 'orphaned' }], revision: 1.5, archivedAgentName: 'text 2', conversations: [{ conversationId: 'text 3', totalPosition: 1.5, tailStartPosition: 1.5, pageable: true, hasTimestamps: true }], delta: true, baseRevision: 1.5, length: 1.5, upserts: [[1.5, { kind: 'system', uuid: 'text 4', ts: 1.5, tsPrecision: 'minute', subtype: 'truncated', text: 'text 5', origin: { conversationId: 'text 6', position: 1.5 }, earlierHistory: { conversationId: 'text 7', cursor: 'text 8', position: 1.5 } }]] },
    { sessionId: 'text 9', taskId: null, taskTitle: 'text 0', agentName: 'text 1', startedAt: 'text 2', sessionStatus: null, source: 'live', sourcePath: null, degraded: false, sessions: [], revision: 0, delta: true, baseRevision: 0, length: 0, upserts: [] },
    { sessionId: 'text 6', taskId: null, taskTitle: 'text 7', agentName: 'text 8', startedAt: 'text 9', sessionStatus: null, source: 'live', sourcePath: null, entries: [], degraded: false, sessions: [], revision: 0, archivedAgentName: null },
    { sessionId: 'text 9', taskId: null, taskTitle: 'text 0', agentName: 'text 1', startedAt: 'text 2', sessionStatus: null, source: 'live', sourcePath: null, degraded: false, sessions: [], revision: 0, archivedAgentName: null, delta: true, baseRevision: 0, length: 0, upserts: [] },
  ] satisfies NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['transcripts']>['get']>>>>[],
};

export const values = {
  KeybindingsProbeGlobalResultValue: Object.keys({ available: true, taken: true, unsupported: true } satisfies Record<NonNullable<NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['keybindings']>['probeGlobal']>>>>>[string], true>),
  UpdaterCheckForUpdateReason: Object.keys({ manual: true, network: true } satisfies Record<NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['updater']>['checkForUpdate']>>[0]>, true>),
  BoardConfigGetShortcutsResultItemSource: Object.keys({ team: true, local: true } satisfies Record<NonNullable<NonNullable<Awaited<ReturnType<NonNullable<NonNullable<ElectronAPI['boardConfig']>['getShortcuts']>>>>[number]['source']>, true>),
  BoardConfigSetShortcutsTarget: Object.keys({ team: true, local: true } satisfies Record<NonNullable<Parameters<NonNullable<NonNullable<ElectronAPI['boardConfig']>['setShortcuts']>>[1]>, true>),
};
