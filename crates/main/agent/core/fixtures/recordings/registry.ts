/** What each adapter of the original declares: every member of the interface as its value, or as "function". */
import type { SpawnCommandOptions } from '../../../../../../src/main/agent/agent-adapter';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';

/** A member as JSON shows it. A member that is not there is left out, as the original's own checks see it. */
function described(value: unknown): unknown {
  if (typeof value === 'function') return 'function';
  if (value instanceof RegExp) return `/${value.source}/${value.flags}`;
  if (Array.isArray(value)) return value.map(described);
  if (value === null || typeof value !== 'object') return value;
  const shown: Record<string, unknown> = {};
  for (const [key, member] of Object.entries(value)) {
    if (member !== undefined) shown[key] = described(member);
  }
  return shown;
}

/** The members of AgentAdapter, in the order of the interface. */
const MEMBERS = [
  'name', 'displayName', 'sessionType', 'processNames', 'supportsCallerSessionId', 'resumePromptDelivery',
  'freshPromptDelivery', 'firstPromptMayBeTyped', 'permissions', 'defaultPermission', 'detect', 'supportsWslCli',
  'remoteCliName', 'remoteFiles', 'invalidateDetectionCache', 'discoverCapabilities', 'onCapabilitiesChanged',
  'ensureTrust', 'probeAuth', 'remoteExecution', 'launchOptions', 'supportsReadOnlyLaunch',
  'supportsPlanAutoApproval', 'artifactPublishing', 'restoresPermissionModeOnResume',
  'statedPermissionModeWinsOnResume', 'resumeKeepsSessionModel', 'kangenticMcp', 'kangenticMcpMissesFirstTurn',
  'capturesInteractiveSessionId', 'createSessionId', 'abandonFreshSession', 'reportsLaunchSessionId',
  'kangenticMcpBlockedReason', 'supportsReadableDirectories', 'takesSystemPrompt', 'reportsCompaction',
  'runsCallsInOrder', 'designModel', 'designEffort', 'buildCommand', 'buildEnv', 'interpolateTemplate',
  'removeHooks', 'takeSpawnHookTrust', 'takeSpawnFolderTrust', 'takeSpawnPluginMajor', 'detectFirstOutput',
  'configuredModelFromCommand', 'modelDisplayName', 'getExitSequence', 'consoleCloseIsGraceful', 'promptEndKeys',
  'reportsAgentStart', 'hooksRunNode', 'hungTurn', 'mayApprovePlanTool', 'backgroundCommands',
  'locateSessionHistoryFile', 'locateResumeHistoryFile', 'runningHomeMayHoldConversation', 'stopBackgroundSession',
  'declineExternalInstructionImports', 'backgroundSessionOf', 'resolveResumableSessionId', 'proveConversationGone',
  'provesConversationGoneWithoutReportedPath', 'proveConversationGoneOnHost', 'describeResumeTranscript',
  'parseTranscript', 'parseTranscriptWindow', 'readQueuedUserMessages', 'readTranscriptPage',
  'transcriptHasTimestamps', 'statSubagentTranscripts', 'parseSubagentUsage', 'subagentSpawnToolName',
  'fileChangeTools', 'transcriptUsage', 'transcriptToolCounts', 'transcriptToolResultTokens',
  'deliversSessionStartContext', 'transcriptToolResultsWritten', 'getSubmissionVerifier', 'describeStartupFailure',
  'identifyUserSetupFailure', 'namesMissingConversation', 'namesStartupScreen', 'startupScreenWaitsOnUser',
  'promptHoldingKeys', 'canVerifySlashSubmission', 'canEscalateOnVerificationFailure',
  'requiresAgentSessionIdForVerification', 'getInjectionSequence', 'runtime', 'liveTelemetryUnsupported',
  'reportsRateLimits', 'accounts', 'scopesTranscriptReadsByTime', 'pastedImageNativeExtensions',
  'pastedImageReferenceTemplate', 'attachSession', 'usageFromOutput', 'summarize', 'answerCapabilities',
  'answerFromContext', 'openAnswerSession', 'onProjectRelocated', 'onWorktreeRemoved', 'sweepRemovedFolderTrust',
];

const PLAIN = { agentPath: '/opt/agent', taskId: 't1', cwd: '/work', permissionMode: 'default', shell: 'bash' };
const SERVER = { mcpServerEnabled: true, mcpServerUrl: 'http://127.0.0.1:4100/mcp/p1', mcpServerToken: 'the-token' };
/** Each option of a start, so that one an adapter leaves out shows. The files of a start are the agents' own crates'. */
const STARTS: object[] = [
  {},
  { prompt: 'Do "this" and \'that\' for $HOME\nnow' },
  { prompt: 'Go', nonInteractive: true },
  ...['plan', 'acceptEdits', 'dontAsk', 'bypassPermissions', 'auto', 'newer'].flatMap((permissionMode) => [
    { permissionMode }, { permissionMode, bypassAvailable: true }, { permissionMode, nonInteractive: true, prompt: 'Go' },
    { permissionMode, sessionId: 'id-1', resume: true, keepSessionPermissionMode: true },
  ]),
  { sessionId: 'id-1' },
  { sessionId: 'id-1', prompt: 'Go' },
  { sessionId: 'id-1', resume: true },
  { sessionId: 'id-1', resume: true, prompt: 'Go', model: 'model-1', effort: 'high' },
  { model: 'model-1' },
  { effort: 'high' },
  { model: 'model-1', effort: 'high', shell: 'pwsh' },
  { readOnly: true },
  { readOnly: true, readableDirectories: ['/a b', '/c'] },
  { readableDirectories: ['/a b', '/c'] },
  { systemPrompt: 'You draw.' },
  { sessionStartContext: 'Read this.' },
  { editFolders: ['/draw'] },
  { editFolders: [] },
  { skipBypassWarning: true, permissionMode: 'bypassPermissions' },
  { projectRoot: '/repo' },
  { ptySessionId: 'pty-1', taskProcessTag: 'tag-1' },
  { browserAutomationEnabled: true },
  SERVER,
  { ...SERVER, mcpServerEnabled: false },
  { ...SERVER, sessionId: 'id-1', ptySessionId: 'pty-1', prompt: 'Go', browserAutomationEnabled: true },
  { executionTarget: { url: 'http://127.0.0.1:4096', auth: { kind: 'none' }, workingDirectory: '/there' }, prompt: 'Go', sessionId: 'id-1' },
  { account: { id: 'a1', agent: 'x', kind: 'folder', env: { AGENT_HOME: '/accounts/1' } } },
];

/** A status as Claude writes one. */
const STATUS = JSON.stringify({
  model: { id: 'model-1', display_name: 'Model 1' }, cost: { total_cost_usd: 1.5, total_duration_ms: 10 },
  context_window: { used_percentage: 40, context_window_size: 200_000, total_input_tokens: 80_000, total_output_tokens: 10, current_usage: { input_tokens: 80_000, output_tokens: 10, cache_creation_input_tokens: 0, cache_read_input_tokens: 0 } },
});

export const recordings = {
  'adapter-commands': {
    platform: 'linux',
    files: { '/opt/agent': '' },
    call: (name: string, start: object) => {
      const adapter = agentRegistry.getOrThrow(name);
      const options = { ...PLAIN, ...start } as unknown as SpawnCommandOptions;
      const command = adapter.buildCommand(options);
      return { command, variables: adapter.buildEnv?.(options) ?? null, model: adapter.configuredModelFromCommand?.(command) ?? null };
    },
    inputs: agentRegistry.list().flatMap((name) => [
      ...STARTS, ...(agentRegistry.getOrThrow(name).launchOptions ?? []).flatMap(({ id }) => [true, false].map((isOn) => ({ launchOptions: { [id]: isOn } }))),
    ]
      // Goose starts a script of the original's for the server's tools, and the port its own program.
      .filter((start) => name !== 'goose' || !('mcpServerUrl' in start))
      .map((start) => [name, start])),
  },
  'adapter-injections': {
    call: (name: string, ...change: [string | null, boolean, string | null, boolean]) => {
      const [model, modelChanged, effort, effortChanged] = change;
      return agentRegistry.getOrThrow(name).getInjectionSequence?.({ model, modelChanged, effort, effortChanged }) ?? null;
    },
    inputs: agentRegistry.list().flatMap((name) => [
      ['m-1', true, 'high', true], ['m-1', true, 'high', false], ['m-1', false, 'high', true], ['m-1', false, 'high', false], [null, true, null, true],
    ].map((change) => [name, ...change])),
  },
  'adapter-members': {
    call: (name: string) => {
      const adapter = agentRegistry.getOrThrow(name) as unknown as Record<string, unknown>;
      const members: Record<string, unknown> = {};
      for (const member of MEMBERS) {
        if (adapter[member] !== undefined) members[member] = described(adapter[member]);
      }
      return members;
    },
    inputs: [...agentRegistry.list(), 'nobody', 'constructor'].map((name) => [name]),
  },
  'runtime-parts': {
    call: (name: string, status: string) => {
      const { statusFile, sessionId, sessionHistory } = agentRegistry.getOrThrow(name).runtime;
      return {
        statusFile: statusFile !== undefined,
        readsStatus: (statusFile?.parseStatus(status) ?? null) !== null,
        fromHook: sessionId?.fromHook !== undefined,
        fromOutput: sessionId?.fromOutput !== undefined,
        fromFilesystem: sessionId?.fromFilesystem !== undefined,
        sessionHistory: sessionHistory !== undefined,
      };
    },
    inputs: agentRegistry.list().map((name) => [name, STATUS]),
  },
  'adapter-answers': {
    call: (name: string) => {
      const adapter = agentRegistry.getOrThrow(name);
      return {
        remoteFiles: adapter.remoteFiles?.() ?? null,
        exitSequence: adapter.getExitSequence?.() ?? null,
        consoleCloseIsGraceful: (['win32', 'darwin', 'linux'] as const).map(
          (platform) => adapter.consoleCloseIsGraceful?.(platform) ?? null,
        ),
        canVerifySlashSubmission: adapter.canVerifySlashSubmission?.() ?? null,
        canEscalateOnVerificationFailure: adapter.canEscalateOnVerificationFailure?.() ?? null,
        requiresAgentSessionIdForVerification: adapter.requiresAgentSessionIdForVerification?.() ?? null,
        verifiers: (['paste', 'command-injection'] as const).map(
          (kind) => typeof adapter.getSubmissionVerifier?.(kind) === 'function',
        ),
      };
    },
    inputs: agentRegistry.list().map((name) => [name]),
  },
  'registry': {
    call: (question: string, name?: string) => {
      if (question === 'list') return agentRegistry.list();
      if (question === 'processes') return agentRegistry.agentProcessNames();
      if (question === 'has') return agentRegistry.has(name ?? '');
      return agentRegistry.getBySessionType(name ?? '')?.name ?? null;
    },
    inputs: [
      ['list'], ['processes'], ['has', 'claude'], ['has', 'Claude'], ['has', 'qwen-code'], ['has', ''],
      ...agentRegistry.list().map((name) => ['session-type', agentRegistry.getOrThrow(name).sessionType]),
      ['session-type', 'claude'], ['session-type', ''],
    ],
  },
};
