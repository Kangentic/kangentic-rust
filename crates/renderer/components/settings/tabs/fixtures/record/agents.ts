// Agents as the main process lists them, one for each thing a tab reads of them.
import type { AgentDetectionInfo } from '../../../../../../../src/shared/types';

const PERMISSIONS: AgentDetectionInfo['permissions'] = [
  { mode: 'plan', label: 'Plan (Read-Only)' }, { mode: 'default', label: 'Default (Allowlist)' },
  { mode: 'acceptEdits', label: 'Accept Edits' }, { mode: 'bypassPermissions', label: 'Bypass (Unsafe)' },
];

export const agent = (name: string, displayName: string, more: Partial<AgentDetectionInfo> = {}): AgentDetectionInfo => ({
  name, displayName, found: true, path: `C:\\Users\\dev\\bin\\${name}.exe`, version: '1.2.3', permissions: PERMISSIONS, defaultPermission: 'acceptEdits', ...more,
});

const ANSWERS = { streaming: true, search: true, model: true, effort: true, defaultEffort: 'low' };

export const CLAUDE = agent('claude', 'Claude Code', {
  version: '2.1.88 (Claude Code)', authenticated: true, reportsTurnEnd: true, supportsSummarize: true, supportsAnswerFromContext: true, supportsWorkflowAgent: true,
  answerCapabilities: ANSWERS, designModel: 'opus', designEffort: 'high', publishesArtifacts: true, supportsWslCli: true, kangenticMcp: 'per-session',
  capabilities: {
    effortLevels: ['low', 'medium', 'high'], supportsModelOverride: true, models: ['claude-opus-5-5', 'claude-sonnet-5-5'],
    modelDisplayNames: { 'claude-opus-5-5': 'Opus 5.5', 'claude-sonnet-5-5': 'Sonnet 5.5', opus: 'Opus' }, modelAliases: [{ id: 'opus', resolvesTo: 'claude-opus-5-5' }],
  },
});
/** It takes a model when it works, and none when it answers. */
export const CODEX = agent('codex', 'Codex CLI', {
  version: 'v0.99.0', supportsAnswerFromContext: true, supportsWorkflowAgent: true, supportsWslCli: true, defaultPermission: 'default',
  answerCapabilities: { streaming: false, search: false, model: false, effort: true, defaultEffort: 'xhigh' },
  capabilities: { effortLevels: ['low', 'high'], supportsModelOverride: true, models: ['gpt-5.5'] },
  launchOptions: [{ id: 'disableApps', label: 'Disable ChatGPT Apps', description: 'Starts without the apps of the account.', default: true }, { id: 'quiet', label: 'Quiet', description: 'Says less.', default: false }],
});
/** Its levels depend on the model, and it is no agent for a workflow. */
export const DROID = agent('droid', 'Droid', {
  supportsAnswerFromContext: true, answerCapabilities: { streaming: true, search: false, model: true, effort: true },
  capabilities: { effortLevelsByModel: { 'droid-a': ['none', 'max'], 'droid-b': [] }, supportsModelOverride: true, models: ['droid-a', 'droid-b'] },
});
export const OPENCODE = agent('opencode', 'OpenCode', {
  found: false, path: null, version: null, supportsAnswerFromContext: true, supportsWorkflowAgent: true,
  remoteExecution: { urlPlaceholder: 'http://10.0.0.5:4096', authKind: 'basic', workingDirectoryScope: 'per-invocation', remoteModeCaveat: 'The board tools do not work on a server.' },
});
export const AGENTS = [CLAUDE, CODEX, DROID, OPENCODE];
