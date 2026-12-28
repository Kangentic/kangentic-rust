// The Agent tab, with each agent of `agents.ts` and each thing that can be wrong with its command-line tool.
import type { AgentDetectionInfo } from '../../../../../../../src/shared/types';
import { AGENTS, CLAUDE, CODEX, DROID, OPENCODE } from './agents';
import { PROJECTS, project, type TabState } from './state';

/** The first project, which starts sessions like this. */
export const starting = (agent: string, more: TabState = {}, row: Parameters<typeof project>[2] = {}): TabState => ({
  projects: [project('one', 'Alpha', { default_agent: agent, ...row }), PROJECTS[1]], openProject: 'one', settingsPath: PROJECTS[0].path, agents: AGENTS, ...more,
});
/** With Claude Code as it was found, and the others after it. */
const found = (more: Partial<AgentDetectionInfo>): TabState => starting('claude', { agents: [{ ...CLAUDE, ...more }, CODEX, DROID, OPENCODE] });
const WSL = { kind: 'wsl', distro: 'Ubuntu' } as const;
const server = (own: Record<string, unknown>, execution: Record<string, unknown> = { mode: 'remote', workingDirectory: null }): TabState => starting('opencode', {
  global: { agent: { executionServers: { opencode: own } } }, overrides: { agent: { execution: { opencode: execution } } },
});
/** One that runs on a server like OpenCode, with less to say about it. */
const REMOTE: AgentDetectionInfo = { ...OPENCODE, name: 'qwen', displayName: 'Qwen Code', remoteExecution: { urlPlaceholder: 'http://10.0.0.5:4170', authKind: 'bearerEnv', workingDirectoryScope: 'server-bound' } };

export const agentTab: [string, TabState][] = [
  ['agent', {}],
  ['agent', { agents: AGENTS }],
  ['agent', starting('claude')],
  ['agent', starting('claude', { agents: [] })],
  ['agent', starting('claude', { overrides: { agent: { permissionMode: 'plan', cliPaths: { claude: 'C:\\Tools\\claude.exe' } } } }, { default_model: 'opus', default_effort: 'high' })],
  ['agent', starting('claude', {}, { default_model: 'someone-elses' })],
  ['agent', starting('claude', { settingsPath: PROJECTS[1].path })],
  ['agent', starting('claude', { settingsPath: 'C:\\Users\\dev\\gone' })],
  ['agent', starting('codex')],
  ['agent', starting('codex', { global: { agent: { launchOptions: { codex: { disableApps: false, quiet: true }, claude: { other: true } } } } })],
  ['agent', starting('droid', {}, { default_model: 'droid-a', default_effort: 'max' })],
  ['agent', starting('droid', {}, { default_model: 'droid-b' })],
  ['agent', starting('gone')],
  ['agent', found({ authenticated: false })],
  ['agent', found({ authenticated: null })],
  ['agent', found({ version: null })],
  ['agent', found({ version: 'v' })],
  ['agent', found({ path: null })],
  ['agent', found({ cliTarget: WSL })],
  ['agent', found({ cliTarget: WSL, found: false, version: null, detectionError: "/usr/bin/env: 'node': No such file or directory" })],
  ['agent', found({ found: false, version: null, detectionError: 'the file does not exist on disk' })],
  ['agent', found({ found: false, version: null, authenticated: false, detectionError: '' })],
  ['agent', found({ cliTarget: WSL, found: false, unsupportedTarget: true, supportsWslCli: false, detectionError: 'no' })],
  ['agent', starting('droid', { agents: [{ ...DROID, unsupportedTarget: true }] })],
  ['agent', found({ hostId: 'build-box', hostStatus: 'found', path: '/usr/bin/claude' })],
  ['agent', found({ hostId: 'build-box', hostStatus: 'unknown', found: false, path: null, capabilities: undefined })],
  ['agent', found({ hostId: 'build-box', hostStatus: 'missing', found: false, path: null, capabilities: undefined })],
  ['agent', found({ hostId: 'build-box', unsupportedOnHost: true, found: false, path: null })],
  ['agent', starting('opencode')],
  ['agent', server({ url: null, auth: { kind: 'none' } })],
  ['agent', server({ url: 'http://10.0.0.5:4096', auth: { kind: 'basic', username: 'dev', password: 'secret' } }, { mode: 'remote', workingDirectory: '/home/dev/one' })],
  ['agent', server({ url: 'http://10.0.0.5:4096', auth: { kind: 'bearerEnv', envVarName: 'TOKEN' } }, { mode: 'local', workingDirectory: '/home/dev/one' })],
  // Written by hand, with no password.
  ['agent', server({ url: 'http://10.0.0.5:4096', auth: { kind: 'basic', username: 'dev' } })],
  ['agent', starting('qwen', { agents: [REMOTE], overrides: { agent: { execution: { qwen: { mode: 'remote', workingDirectory: null } } } } })],
];
