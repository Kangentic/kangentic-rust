// The tabs that also ask for something when they open, as they are before the answer.
import { AGENTS, CLAUDE, DROID } from './agents';
import { OPEN, PROJECTS, type TabState } from './state';

const flipped = {
  graphicsAccelerationEnabled: false, animationsEnabled: false, closeIdleBrowsers: false, stayAwake: false,
  agent: { maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 1, idleTimeoutEnabled: false },
};
const git = (own: Record<string, unknown>): TabState => ({ ...OPEN, overrides: { git: own } });
const jobs = (workflows: Record<string, unknown> | null, automation: Record<string, unknown> | null = null): TabState => ({ agents: AGENTS, global: { workflows, automation } });

export const configTabs: [string, TabState][] = [
  ['git', OPEN],
  ['git', { ...OPEN, settingsPath: null }],
  ['git', { projects: PROJECTS }],
  ['git', git({ worktreesEnabled: false, autoFetch: false, prAutoRefresh: false, prBypassCountsAsReady: true, defaultBaseBranch: 'develop' })],
  ['git', git({ initScript: 'npm ci', holdPromptForInitScript: false, copyFiles: ['.env', '{a,b}.json'], linkFolders: ['.cache', 'data/models'], autoCleanup: false, linkNodeModules: true })],
  ['git', git({ initScript: '   ' })],
  ['privacy', {}],
  ['language', {}],
  ['performance', {}],
  ['performance', { global: flipped }],
  ['performance', { global: { ...flipped, graphicsAccelerationOffBy: 'app' } }],
  ['performance', { global: { graphicsAccelerationOffBy: 'app', agent: { maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 12, idleTimeoutMinutes: 240 } } }],
  ['performance', { global: { graphicsAccelerationEnabled: false, graphicsAccelerationOffBy: 'user' } }],
  // Written by hand.
  ['performance', { global: { agent: { maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 2.5, idleTimeoutEnabled: true, idleTimeoutMinutes: 240.25 } } }],
  ['mcpServer', {}],
  ['mcpServer', { global: { mcpServer: { enabled: false } } }],
  ['workflows', {}],
  ['workflows', { agents: [] }],
  ['workflows', jobs(null)],
  ['workflows', { global: { workflows: { agent: 'claude' }, automation: { agent: 'codex' } } }],
  ['workflows', jobs({ agent: 'claude' }, { agent: 'claude' })],
  ['workflows', jobs({ agent: 'claude', model: 'opus', effort: 'high' }, { agent: 'claude', model: 'claude-sonnet-5-5', effort: 'medium' })],
  ['workflows', jobs({ agent: 'codex', model: 'someone-elses' }, { agent: 'codex' })],
  ['workflows', jobs({ agent: 'droid', model: 'droid-a' }, { agent: 'droid', model: 'droid-a', effort: 'max' })],
  ['workflows', jobs({ agent: 'opencode' }, { agent: 'droid', model: 'droid-b' })],
  ['workflows', { agents: [CLAUDE, DROID], global: { workflows: { agent: 'gone', agentPrompt: 'Plan {{request}} & <then> {{unknown}}' }, automation: { agent: 'droid' } } }],
  ['workflows', { global: { workflows: { agentPrompt: '  ' } } }],
];
