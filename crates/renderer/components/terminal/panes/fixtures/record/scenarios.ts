// What each component under a terminal is drawn with.
import type { PerToolStat, RateLimitWindow, SessionUsage, Swimlane } from '../../../../../../../src/shared/types';
import { LANES, NOW, PROJECT, ago, project, session, task } from '../../../../board/fixtures/record/scenarios';
import type { Scenario } from './draw';

export { NOW, ago };
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const at = (milliseconds: number) => new Date(ago(milliseconds)).toISOString();
const inSeconds = (milliseconds: number) => (NOW + milliseconds) / 1000;
const flags = [false, true];

/** Of `tests/ui/model-picker-aliases.spec.ts`. */
export const CAPABILITIES = {
  effortLevels: ['low', 'medium', 'high', 'xhigh', 'max'],
  supportsModelOverride: true,
  models: [
    'claude-fable-5', 'claude-fable-5-1', 'claude-haiku-4-5', 'claude-opus-4-8', 'claude-opus-5-5', 'claude-opus-5-5[1m]', 'claude-sonnet-5',
    'claude-sonnet-5-5', 'sonnet', 'sonnet[1m]',
  ],
  modelDisplayNames: {
    'claude-fable-5': 'Fable 5', 'claude-fable-5-1': 'Fable 5.1', 'claude-haiku-4-5': 'Haiku 4.5', 'claude-opus-4-8': 'Opus 4.8',
    'claude-opus-5-5': 'Opus 5.5', 'claude-opus-5-5[1m]': 'Opus 5.5 (1M)', 'claude-sonnet-5': 'Sonnet 5', 'claude-sonnet-5-5': 'Sonnet 5.5',
    opus: 'Opus', fable: 'Fable', sonnet: 'Sonnet', 'sonnet[1m]': 'Sonnet (1M)',
  },
  modelAliases: [
    { id: 'opus', resolvesTo: 'claude-opus-5-5' }, { id: 'fable', resolvesTo: 'claude-fable-5-1' }, { id: 'sonnet', resolvesTo: 'claude-sonnet-5-5' },
  ],
};
const agent = (name: string, displayName: string, more: object = {}) => ({
  name, displayName, found: true, path: name, version: '2.1.0', permissions: [], defaultPermission: 'default', ...more,
});
export const AGENTS = [
  agent('claude', 'Claude Code', { version: '2.1.0 (Claude Code)', capabilities: CAPABILITIES, reportsRateLimits: true }),
  agent('aider', 'Aider', { version: null, liveTelemetryUnsupported: { unavailableLabel: 'No live data', unavailableTitle: 'Aider reports no usage while it runs.' } }),
  // Its levels depend on the model, and it has no aliases.
  agent('opencode', 'OpenCode', {
    version: '1.0.0',
    capabilities: {
      effortLevels: ['low'], effortLevelsByModel: { 'openai/gpt-5': ['minimal', 'high'] }, sessionEffortFollowsModel: true, supportsModelOverride: true,
      models: ['openai/gpt-5', 'anthropic/claude-opus-4-8'], modelDisplayNames: { 'openai/gpt-5': 'GPT-5' },
    },
  }),
  agent('gemini', 'Gemini CLI', { version: '0.9.1', capabilities: { effortLevels: [], supportsModelOverride: false, models: [] } }),
];

type UsageChanges = { window?: object; model?: object; cost?: object } & Omit<Partial<SessionUsage>, 'model' | 'cost'>;
export const usage = ({ window = {}, model = {}, cost = {}, ...changes }: UsageChanges = {}): SessionUsage => ({
  contextWindow: { usedPercentage: 42, usedTokens: 84_000, cacheTokens: 12_345, totalInputTokens: 84_000, totalOutputTokens: 1_250, contextWindowSize: 200_000, ...window },
  cost: { totalCostUsd: 1.5, totalDurationMs: 754_000, ...cost },
  model: { id: 'claude-opus-5-5', displayName: 'Opus 5.5', effort: 'high', reportedByAgent: true, ...model },
  toolCallCount: 12, ...changes,
}) as SessionUsage;
export const limit = (id: string, changes: Partial<RateLimitWindow> = {}): RateLimitWindow => ({
  id, agent: 'claude', label: id === 'five-hour' ? '5h session' : '7d weekly', iconKind: id === 'five-hour' ? 'session' : 'period', usedPercentage: 37.5,
  resetsAt: inSeconds(id === 'five-hour' ? 2 * HOUR : 3 * DAY), windowDurationSeconds: id === 'five-hour' ? 5 * 3600 : 7 * 86_400, ...changes,
}) as RateLimitWindow;
export const latest = (rateLimits: RateLimitWindow[]) => ({ rateLimits, sourceSessionId: 'session-1', capturedAt: ago(4 * MINUTE) });
export const LIMITS = [limit('seven-day', { usedPercentage: 81 }), limit('five-hour')];
const profile = (id: string, name: string, description?: string) => ({ id, name, ...(description ? { description } : {}), columns: {} });
export const PROFILES = [profile('fast', 'Fast', 'Small models'), profile('careful', 'Careful & slow')];

const lanes = (changes: Partial<Swimlane>) => LANES.map((lane) => (lane.id === 'lane-code' ? { ...lane, ...changes } : lane));
/** The app around one task and its running session. */
export const base = ({ board, session: sessions, config, projects, ...more }: Partial<Scenario> & { component: string }): Scenario => ({
  board: { tasks: [task()], swimlanes: LANES, ...board },
  session: { sessions: [session()], sessionUsage: { 'session-1': usage() }, ...sessions },
  config: { agentList: AGENTS, ...config },
  projects: { projects: [project()], currentProject: project(), ...projects },
  ...more,
});
export const bar = (more: Partial<Scenario> = {}, props: object = {}): Scenario => base({ component: 'ContextBar', props: { sessionId: 'session-1', ...props }, ...more });
const withUsage = (changes: UsageChanges) => bar({ session: { sessionUsage: { 'session-1': usage(changes) } } });
export const withSettings = (contextBar: object, more: object = {}) => bar({ config: { agentList: AGENTS, config: { contextBar } }, ...more });
const limited = (rateLimits: RateLimitWindow[], more: object = {}) => bar({ session: { latestRateLimits: latest(rateLimits), ...more } });
const PILLS = [
  'showShell', 'showVersion', 'showCost', 'showToolCalls', 'showAgentActive', 'showElapsed', 'showTokens', 'showContextFraction', 'showProgressBar', 'showRateLimits',
];
export const every = (shown: boolean) => Object.fromEntries(PILLS.map((name) => [name, shown]));
export const agentTask = (name: string | null, more: object = {}) => ({ tasks: [task({ agent: name, ...more })] });
export const terminal = (changes: object = {}) => ({ sessions: [session({ transient: true, taskId: 'terminal-1', ...changes } as never)] });
const withLimits = { session: { latestRateLimits: latest(LIMITS) } };

export const bars: Scenario[] = [
  bar(),
  withSettings(every(true), withLimits), withSettings(every(false), withLimits),
  ...PILLS.flatMap((name) => flags.map((shown) => withSettings({ ...every(!shown), [name]: shown }, withLimits))),
  // Before the agent reports anything.
  bar({ session: { sessionUsage: {} } }),
  bar({ session: { sessionUsage: {}, sessions: [session({ resuming: true })] } }),
  bar({ session: { sessionUsage: {}, sessions: [] } }),
  bar({ session: { sessionUsage: {} }, board: agentTask('aider') }),
  withUsage({ model: { displayName: '' } }),
  bar({ board: agentTask('aider') }),
  // Whose model and effort it says.
  ...flags.flatMap((reportedByAgent) => ['high', undefined].map((effort) => withUsage({ model: { reportedByAgent, effort } }))),
  withUsage({ model: { effort: '' } }),
  bar({ board: agentTask('claude', { model_override: 'opus', effort_override: 'max' }) }),
  bar({ board: agentTask('gemini') }),
  bar({ board: agentTask('gemini'), session: { sessionUsage: { 'session-1': usage({ model: { reportedByAgent: false, effort: 'low' } }) } } }),
  bar({ board: agentTask('opencode'), session: { sessionUsage: { 'session-1': usage({ model: { id: 'openai/gpt-5', displayName: 'GPT-5', effort: 'high' } }) } } }),
  bar({ board: agentTask('nobody') }),
  bar({ board: agentTask(null) }),
  bar({ board: agentTask(null) }, { agentFallback: 'claude' }),
  bar({ board: { tasks: [] } }),
  bar({ board: { tasks: [] }, session: { sessionUsage: { 'session-1': usage({ model: { reportedByAgent: false, effort: undefined } }) } } }),
  // A Command Terminal.
  bar({ board: { tasks: [] }, session: terminal() }, { agentFallback: 'claude' }),
  bar({ board: { tasks: [] }, session: terminal() }),
  bar({ board: { ...agentTask('claude'), boardProfiles: PROFILES } }),
  // The agent was started again, and the task still names the session before.
  bar({ board: agentTask('claude', { session_id: 'session-0' }), session: { sessionUsage: { 'session-0': usage({ toolCallCount: 99 }), 'session-1': usage() } } }),
  bar({ board: agentTask('claude', { session_id: 'session-0' }), session: { sessionUsage: { 'session-0': usage({ toolCallCount: 99 }) } } }),
  // How full the window is.
  ...[0, 49, 50, 79.6, 80, 95, 100, 130].map((usedPercentage) => withUsage({ window: { usedPercentage, usedTokens: usedPercentage * 2000 } })),
  withUsage({ window: { contextWindowSize: 0 } }),
  withUsage({ window: { contextWindowSize: 0, usedPercentage: 0, usedTokens: 0 } }),
  withUsage({ window: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0 } }),
  withUsage({ window: { usedTokens: 1000, cacheTokens: 5000, contextWindowSize: 1_000_000 } }),
  ...['showProgressBar', 'showContextFraction'].map((name) => (
    withSettings({ [name]: false }, { session: { sessionUsage: { 'session-1': usage({ window: { contextWindowSize: 0 } }) } } })
  )),
  // Counts.
  withUsage({ toolCallCount: undefined }),
  withUsage({ toolCallCount: 1234 }),
  ...[0, 0.004, 0.01, 12.345, 1234.5].map((totalCostUsd) => withUsage({ cost: { totalCostUsd } })),
  ...[0, 900, 59_999, HOUR, 25 * HOUR + 61_000].map((totalDurationMs) => withUsage({ cost: { totalDurationMs } })),
  ...[5000, 65_000, 26 * HOUR].map((since) => bar({ session: { sessions: [session({ startedAt: at(since) })] } })),
  bar({ session: { sessions: [session({ startedAt: '' })] } }),
  bar({ session: { sessions: [] } }),
  // Shells, and one on a host.
  ...['bash', '/usr/bin/zsh', 'C:\\Program Files\\PowerShell\\7\\pwsh.exe', 'powershell', 'cmd.exe', 'wsl -d Ubuntu', 'nu', ''].map((shell) => (
    withSettings(every(true), { session: { sessions: [session({ shell })] } })
  )),
  withSettings(every(true), {
    session: { sessions: [session({ shell: '/bin/bash' })] }, projects: { projects: [project({ remote: { hostId: 'build', path: '/srv/sample' } } as never)] },
  }),
  // The limits of the agent and of the account.
  limited(LIMITS),
  limited([]),
  limited([limit('five-hour', { agent: 'codex' })]),
  limited([limit('five-hour', { agent: undefined })]),
  limited([limit('five-hour', { resetsAt: inSeconds(-MINUTE) }), limit('seven-day')]),
  limited([limit('five-hour', { resetsAt: 0 })]),
  limited([limit('five-hour', { windowDurationSeconds: undefined, usedPercentage: 100 })]),
  limited([limit('five-hour', { usedPercentage: 0 }), limit('seven-day', { usedPercentage: 0.4 })]),
  limited([limit('five-hour', { accountId: 'one' }), limit('five-hour', { accountId: 'two', usedPercentage: 90 })], { sessions: [session({ accountId: 'two' } as never)] }),
  limited([limit('five-hour', { accountId: 'one' })], { sessionUsage: { 'session-1': usage({ rateLimits: [limit('five-hour', { accountId: 'one' })] }) } }),
  bar({ board: agentTask('gemini'), session: { latestRateLimits: latest([limit('five-hour', { agent: undefined })]) } }),
  // The session names no account or another agent than its task, so what it reported itself says whose limits these are.
  limited([limit('five-hour', { accountId: 'one' }), limit('five-hour', { accountId: 'two', usedPercentage: 90 }), limit('seven-day')], {
    sessionUsage: { 'session-1': usage({ rateLimits: [limit('seven-day'), limit('five-hour', { accountId: 'two' })] }) },
  }),
  limited([limit('five-hour', { agent: 'codex', usedPercentage: 90 }), limit('seven-day')], {
    sessionUsage: { 'session-1': usage({ rateLimits: [limit('seven-day', { agent: undefined }), limit('five-hour', { agent: 'codex' })] }) },
  }),
];

const tool = (toolName: string, callCount: number, more: Partial<PerToolStat> = {}): PerToolStat => ({ toolName, callCount, totalDurationMs: 0, interruptedCount: 0, ...more });
export const TOOLS: PerToolStat[] = [
  tool('Bash', 12, { totalDurationMs: 59_950, interruptedCount: 1, waitedCount: 2, resultTokens: 12_400 }),
  tool('Read', 40, { totalDurationMs: 1250, resultTokens: 0 }),
  tool('read', 40, { totalDurationMs: 999.5 }),
  tool('mcp__kangentic__kangentic_find_task', 3, { totalDurationMs: 754_000 }),
  tool('AskUserQuestion', 1, { waitedCount: 1 }),
  tool('_private', 3, { totalDurationMs: 59_999 }),
];
export const PRICED = [
  tool('Edit', 2, { totalDurationMs: 20, costUsd: 0.25, inputTokens: 1500, outputTokens: 20 }),
  tool('Write', 1, { totalDurationMs: 30 }),
];
export const tables: Scenario[] = [
  [], [tool('Bash', 1)], TOOLS, PRICED, [tool('Bash', 3, { totalDurationMs: 300, waitedCount: 1 })],
  [tool('Bash', 0, { interruptedCount: 2, totalDurationMs: 50 }), tool('Read', 0, { interruptedCount: 1, waitedCount: 1 })],
].flatMap((rows) => [{ component: 'ByToolTable', props: { rows } }, { component: 'ToolBreakdownPopover', props: { rows, placement: 'below', testId: 'tools' } }]);

const option = (value: string, label: string, more: object = {}) => ({ value, label, ...more });
const popover = (props: object): Scenario => ({ component: 'ContextBarPopover', props: { title: 'Model', options: [], currentValue: null, swimlaneDefault: null, ...props } });
const OPTIONS = [
  option('opus-5', 'Opus 5', { oneMillionValue: 'opus-5[1m]', contextLabel: '200K' }), option('haiku', 'Haiku', { oneMillionValue: null, contextLabel: '200K' }),
  option('plain', 'Plain', { oneMillionValue: null, contextLabel: null }),
];
const PINNED = [option('opus-4', 'Opus 4', { oneMillionValue: 'opus-4[1m]' }), option('sonnet-4', 'Sonnet 4')];
const ALIASES = [
  { value: 'opus', label: 'Opus', target: 'Opus 5', title: 'opus runs opus-5' }, { value: 'fable', label: 'Fable', target: null, title: 'fable' },
];
export const popovers: Scenario[] = [
  popover({}),
  ...['opus-5', 'opus-5[1m]', 'plain', 'unknown'].map((currentValue) => popover({ options: OPTIONS, currentValue, testId: 'models' })),
  ...[null, 'opus-4', 'opus-4[1m]', 'sonnet-4'].flatMap((currentValue) => flags.map((expandToCurrent) => (
    popover({ options: OPTIONS, pinnedOptions: PINNED, currentValue, expandToCurrent, testId: 'models' })
  ))),
  ...['opus', null].map((currentValue) => (
    popover({ aliasOptions: ALIASES, options: OPTIONS, pinnedOptions: PINNED, currentValue, swimlaneDefault: 'opus-5', swimlaneDefaultLabel: 'Opus 5', testId: 'models' })
  )),
  popover({ aliasOptions: ALIASES, currentValue: 'fable' }),
  popover({ title: 'Effort', options: [option('low', 'low')], currentValue: 'low', swimlaneDefault: 'high' }),
];

const picker = (props: object, more: Partial<Scenario> = {}): Scenario => base({
  component: 'ModelEffortPicker', props: { target: { kind: 'task', taskId: 'task-1' }, agent: 'claude', mode: 'prespawn', ...props }, ...more,
});
const live = { mode: 'live', liveModelName: 'Opus 5.5', liveModelId: 'claude-opus-5-5', liveEffort: 'high' };
export const pickers: Scenario[] = [
  ...['claude', 'opencode', 'gemini', 'nobody', null].flatMap((name) => [
    picker({ agent: name }),
    ...['high', null].flatMap((liveEffort) => flags.map((telemetryLanded) => picker({ agent: name, ...live, liveEffort, telemetryLanded }))),
  ]),
  picker({ target: { kind: 'task', taskId: 'gone' } }),
  picker({ target: { kind: 'session', sessionId: 'session-1' }, ...live }),
  picker({}, { board: { swimlanes: lanes({ model_override: 'claude-sonnet-5', effort_override: 'low' }) } }),
  picker({}, { board: agentTask('claude', { model_override: 'opus', effort_override: 'xhigh' }) }),
  picker({}, { projects: { currentProject: project({ default_model: 'claude-haiku-4-5', default_effort: 'medium' }) } }),
  picker({ agent: 'opencode' }, { board: agentTask('opencode', { model_override: 'openai/gpt-5', effort_override: 'minimal' }) }),
  picker({ ...live, liveEffort: null }, { board: { swimlanes: lanes({ effort_override: 'low' }) } }),
  // An agent that takes a model but names none has no list to open.
  picker({ agent: 'empty', ...live }, { config: { agentList: [agent('empty', 'Empty', { capabilities: { effortLevels: [], supportsModelOverride: true, models: [] } })] } }),
];

const HOST = { projectId: PROJECT, defaultAgent: 'aider', swimlanes: LANES };
const queued = (changes: object, host: object = {}, more: Partial<Scenario> = {}): Scenario => (
  base({ component: 'QueuedContextBar', props: { task: task(changes), host: { ...HOST, ...host } }, ...more })
);
export const parts: Scenario[] = [
  ...[{}, { profile_id: 'fast' }, { profile_id: 'gone' }, { run_mode: 'agent_override' }, { profile_id: 'careful', run_mode: 'agent_override' }].flatMap((changes) => [
    ...['ProfilePicker', 'PreSpawnContextBar'].map((component) => (
      base({ component, props: { taskId: 'task-1' }, board: { tasks: [task(changes as never)], boardProfiles: PROFILES } })
    )),
    queued(changes, {}, { board: { boardProfiles: PROFILES } }),
  ]),
  base({ component: 'ProfilePicker', props: { taskId: 'task-1' } }),
  ...['ProfilePicker', 'PreSpawnContextBar'].map((component) => base({ component, props: { taskId: 'gone' }, board: { boardProfiles: PROFILES } })),
  ...['aider', null].flatMap((name) => ['gemini', 'nobody'].map((default_agent) => (
    base({ component: 'PreSpawnContextBar', props: { taskId: 'task-1' }, board: agentTask(name), projects: { currentProject: project({ default_agent } as never) } })
  ))),
  base({ component: 'PreSpawnContextBar', props: { taskId: 'task-1' }, board: agentTask(null), projects: { currentProject: null } }),
  queued({ agent: null }), queued({ agent: null }, { defaultAgent: null }),
  queued({ model_override: 'claude-opus-5-5', effort_override: 'max' }), queued({ model_override: 'unnamed-model' }),
  queued({}, { swimlanes: lanes({ model_override: 'opus', effort_override: 'low' }) }),
  ...[PROJECT, 'project-2'].map((projectId) => (
    queued({}, { projectId }, { projects: { currentProject: project({ default_model: 'sonnet', default_effort: 'medium' }) } })
  )),
  ...[[], ['shell'], ['shell', 'version', 'elapsed']].flatMap((items) => flags.map((open) => ({ component: 'ContextBarOverflow', props: { items, open } }))),
  ...flags.flatMap((fileDragActive) => flags.map((hoveringOverlay) => ({ component: 'FileDropOverlay', props: { fileDragActive, hoveringOverlay } }))),
  ...[at(0), at(59_000), at(3 * HOUR + 5 * MINUTE), at(50 * HOUR), at(-MINUTE), 'no date'].map((startedAt) => ({ component: 'ElapsedTime', props: { startedAt } })),
  { component: 'ElapsedTime', props: { startedAt: at(MINUTE), className: 'text-fg-faint' } },
  { component: 'RateLimitTrack', props: { limitWindow: null, now: NOW } },
  ...[
    {}, { usedPercentage: 0 }, { usedPercentage: 0.4 }, { usedPercentage: 0.5 }, { usedPercentage: 140 }, { windowDurationSeconds: undefined },
    { resetsAt: inSeconds(-1000) }, { resetsAt: inSeconds(9 * HOUR) },
  ].map((changes) => ({ component: 'RateLimitTrack', props: { limitWindow: limit('five-hour', changes), now: NOW } })),
  { component: 'RateLimitTrack', props: { limitWindow: limit('five-hour'), now: NOW, className: 'w-24' } },
];
