import type { AgentCallUsage, AgentCapabilities, AgentCommand, AgentDetectionInfo, AgentExecutionServer, AgentExecutionServerAuth, AgentLaunchOptionInfo, AgentLiveTelemetryUnsupported, AgentProjectExecution, AgentRemoteExecutionInfo, AgentSummarizeInput, AgentSummarizeResult, AnswerCapabilities, McpConnectionCheck, McpConnectionFailure, ModelAliasOption, PastedImageCapability, RemoteServerStatus, ResolvedExecutionTarget, StoredCliTarget, StoredSshCliTarget, StoredWslCliTarget } from '../../../../../src/shared/types';

export const samples = {
  AgentLiveTelemetryUnsupported: [
    { unavailableLabel: 'text 4', unavailableTitle: 'text 5' },
    { unavailableLabel: 'text 6', unavailableTitle: 'text 7' },
  ] satisfies AgentLiveTelemetryUnsupported[],
  AgentCapabilities: [
    { supportsModelOverride: true, models: ['text 8'], modelDisplayNames: { b: 'text 9', a: 'text 0' }, effortLevels: ['text 1'], effortLevelsByModel: { b: ['text 2'], a: ['text 3'] }, sessionEffortFollowsModel: true, modelAliases: [{ id: 'text 4', resolvesTo: 'text 5' }], permissions: [{ mode: 'auto', label: 'text 6' }] },
    {  },
  ] satisfies AgentCapabilities[],
  ModelAliasOption: [
    { id: 'text 7', resolvesTo: 'text 8' },
    { id: 'text 9' },
  ] satisfies ModelAliasOption[],
  AnswerCapabilities: [
    { streaming: true, search: true, model: true, effort: true, defaultEffort: 'text 0' },
    { streaming: false, search: false, model: false, effort: false },
  ] satisfies AnswerCapabilities[],
  AgentCallUsage: [
    { model: 'text 1', inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5 },
    { model: null, inputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null },
  ] satisfies AgentCallUsage[],
  StoredCliTarget: [
    { kind: 'wsl', distro: 'text 2', homeLinux: 'text 3', homeUnc: 'text 4', uncRoot: 'text 5', env: { b: 'text 6', a: 'text 7' }, linuxCliPath: 'text 8' },
    { kind: 'wsl', distro: 'text 9' },
    { kind: 'ssh', hostId: 'text 0', home: 'text 1', shellName: 'text 2', localHome: 'text 3', roots: [{ local: 'text 4', host: 'text 5' }], linuxCliPath: 'text 6' },
    { kind: 'ssh', hostId: 'text 7', home: 'text 8', shellName: 'text 9', localHome: 'text 0', roots: [] },
  ] satisfies StoredCliTarget[],
  StoredSshCliTargetRoot: [
    { local: 'text 1', host: 'text 2' },
    { local: 'text 3', host: 'text 4' },
  ] satisfies NonNullable<StoredSshCliTarget['roots']>[number][],
  StoredSshCliTarget: [
    { kind: 'ssh', hostId: 'text 5', home: 'text 6', shellName: 'text 7', localHome: 'text 8', roots: [{ local: 'text 9', host: 'text 0' }], linuxCliPath: 'text 1' },
    { kind: 'ssh', hostId: 'text 2', home: 'text 3', shellName: 'text 4', localHome: 'text 5', roots: [] },
  ] satisfies StoredSshCliTarget[],
  StoredWslCliTarget: [
    { kind: 'wsl', distro: 'text 6', homeLinux: 'text 7', homeUnc: 'text 8', uncRoot: 'text 9', env: { b: 'text 0', a: 'text 1' }, linuxCliPath: 'text 2' },
    { kind: 'wsl', distro: 'text 3' },
  ] satisfies StoredWslCliTarget[],
  AgentDetectionInfo: [
    { name: 'text 4', displayName: 'text 5', found: true, path: 'text 6', version: 'text 7', cliTarget: { kind: 'ssh', hostId: 'text 8', home: 'text 9', shellName: 'text 0', localHome: 'text 1', roots: [{ local: 'text 2', host: 'text 3' }], linuxCliPath: 'text 4' }, detectionError: 'text 5', unsupportedTarget: true, supportsWslCli: true, hostId: 'text 6', hostStatus: 'unknown', unsupportedOnHost: true, authenticated: true, permissions: [{ mode: 'auto', label: 'text 7' }], defaultPermission: 'auto', liveTelemetryUnsupported: { unavailableLabel: 'text 8', unavailableTitle: 'text 9' }, reportsRateLimits: true, pastedImageNativeExtensions: ['text 0'], pastedImageReferenceTemplate: 'text 1', supportsSummarize: true, reportsTurnEnd: true, reportsUserMessages: true, supportsAnswerFromContext: true, answerCapabilities: { streaming: true, search: true, model: true, effort: true, defaultEffort: 'text 2' }, kangenticMcp: 'shared-folder', designModel: 'text 3', designEffort: 'text 4', supportsWorkflowAgent: true, supportsPlanAutoApproval: true, publishesArtifacts: true, capabilities: { supportsModelOverride: true, models: ['text 5'], modelDisplayNames: { b: 'text 6', a: 'text 7' }, effortLevels: ['text 8'], effortLevelsByModel: { b: ['text 9'], a: ['text 0'] }, sessionEffortFollowsModel: true, modelAliases: [{ id: 'text 1', resolvesTo: 'text 2' }], permissions: [{ mode: 'auto', label: 'text 3' }] }, remoteExecution: { urlPlaceholder: 'text 4', authKind: 'none', workingDirectoryScope: 'server-bound', remoteModeCaveat: 'text 5' }, launchOptions: [{ id: 'text 6', label: 'text 7', description: 'text 8', default: true }] },
    { name: 'text 9', displayName: 'text 0', found: false, path: null, version: null, permissions: [], defaultPermission: 'default' },
    { name: 'text 9', displayName: 'text 0', found: false, path: null, version: null, authenticated: null, permissions: [], defaultPermission: 'default' },
  ] satisfies AgentDetectionInfo[],
  PastedImageCapability: [
    { pastedImageNativeExtensions: ['text 1'], pastedImageReferenceTemplate: 'text 2' },
    {  },
  ] satisfies PastedImageCapability[],
  AgentLaunchOptionInfo: [
    { id: 'text 3', label: 'text 4', description: 'text 5', default: true },
    { id: 'text 6', label: 'text 7', description: 'text 8', default: false },
  ] satisfies AgentLaunchOptionInfo[],
  AgentRemoteExecutionInfo: [
    { urlPlaceholder: 'text 9', authKind: 'none', workingDirectoryScope: 'server-bound', remoteModeCaveat: 'text 0' },
    { urlPlaceholder: 'text 1', authKind: 'basic', workingDirectoryScope: 'per-invocation' },
  ] satisfies AgentRemoteExecutionInfo[],
  AgentExecutionServerAuth: [
    { kind: 'none' },
    { kind: 'basic', username: 'text 2', password: 'text 3' },
    { kind: 'basic', username: 'text 4', password: 'text 5' },
    { kind: 'bearerEnv', envVarName: 'text 6' },
    { kind: 'bearerEnv', envVarName: 'text 7' },
  ] satisfies AgentExecutionServerAuth[],
  AgentExecutionServer: [
    { url: 'text 8', auth: { kind: 'bearerEnv', envVarName: 'text 9' } },
    { url: null, auth: { kind: 'none' } },
  ] satisfies AgentExecutionServer[],
  AgentProjectExecution: [
    { mode: 'remote', workingDirectory: 'text 0' },
    { mode: 'local', workingDirectory: null },
  ] satisfies AgentProjectExecution[],
  ResolvedExecutionTarget: [
    { url: 'text 1', auth: { kind: 'bearerEnv', envVarName: 'text 2' }, workingDirectory: 'text 3' },
    { url: 'text 4', auth: { kind: 'none' }, workingDirectory: null },
  ] satisfies ResolvedExecutionTarget[],
  RemoteServerStatus: [
    { reachable: true, version: 'text 5', latencyMs: 1.5 },
    { reachable: true, version: null },
    { reachable: false, reason: 'text 6' },
    { reachable: false, reason: 'text 7' },
  ] satisfies RemoteServerStatus[],
  McpConnectionCheck: [
    { connected: true },
    { connected: false, error: 'text 8' },
    { connected: false, error: 'text 9' },
  ] satisfies McpConnectionCheck[],
  McpConnectionFailure: [
    { error: 'text 0' },
    { error: 'text 1' },
  ] satisfies McpConnectionFailure[],
  AgentSummarizeInput: [
    { prompt: 'text 2', projectId: 'text 3', taskId: 'text 4' },
    { prompt: 'text 5' },
    { prompt: 'text 5', projectId: null, taskId: null },
  ] satisfies AgentSummarizeInput[],
  AgentSummarizeResult: [
    { ok: true, title: 'text 6' },
    { ok: true, title: 'text 7' },
    { ok: false, reason: 'text 8' },
    { ok: false, reason: 'text 9' },
  ] satisfies AgentSummarizeResult[],
  AgentCommand: [
    { name: 'text 0', displayName: 'text 1', description: 'text 2', argumentHint: 'text 3', source: 'skill' },
    { name: 'text 4', displayName: 'text 5', description: 'text 6', argumentHint: 'text 7', source: 'command' },
  ] satisfies AgentCommand[],
};

export const values = {
  StoredSshCliTargetKind: Object.keys({ ssh: true } satisfies Record<NonNullable<StoredSshCliTarget['kind']>, true>),
  StoredWslCliTargetKind: Object.keys({ wsl: true } satisfies Record<NonNullable<StoredWslCliTarget['kind']>, true>),
  AgentDetectionInfoHostStatus: Object.keys({ found: true, missing: true, unknown: true } satisfies Record<NonNullable<AgentDetectionInfo['hostStatus']>, true>),
  AgentDetectionInfoKangenticMcp: Object.keys({ 'per-session': true, 'shared-folder': true } satisfies Record<NonNullable<AgentDetectionInfo['kangenticMcp']>, true>),
  AgentRemoteExecutionInfoAuthKind: Object.keys({ basic: true, bearerEnv: true, none: true } satisfies Record<NonNullable<AgentRemoteExecutionInfo['authKind']>, true>),
  AgentRemoteExecutionInfoWorkingDirectoryScope: Object.keys({ 'per-invocation': true, 'server-bound': true } satisfies Record<NonNullable<AgentRemoteExecutionInfo['workingDirectoryScope']>, true>),
  AgentProjectExecutionMode: Object.keys({ local: true, remote: true } satisfies Record<NonNullable<AgentProjectExecution['mode']>, true>),
  AgentCommandSource: Object.keys({ command: true, skill: true } satisfies Record<NonNullable<AgentCommand['source']>, true>),
};
