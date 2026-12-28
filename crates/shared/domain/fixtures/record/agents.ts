import { dispositionOf, isActive, requiresUserInteraction } from '../../../../../src/shared/activity-engine/activity-state';
import {
  MARK_BACKGROUND_SERVICE_TOOL,
  NO_ACTIVITY_HOLD_FLAG,
} from '../../../../../src/shared/activity-engine/background-shell-hold';
import {
  accountDisplayName,
  accountFreesAt,
  isAgentAccountKind,
  isHiddenAccount,
  isLiveRateLimitWindow,
  isSignedOutStatus,
  rateLimitWindowKey,
  type AgentAccount,
  type AgentAccountStatus,
} from '../../../../../src/shared/agent/agent-accounts';
import { agentSessionCap } from '../../../../../src/shared/agent/agent-session-cap';
import { SHELL_ID_PATTERN_SOURCE, type BackgroundCommandSpec } from '../../../../../src/shared/agent/background-command-spec';
import { effortLevelsForModel, sessionEffortLevels } from '../../../../../src/shared/agent/effort-levels';
import * as models from '../../../../../src/shared/agent/model-id';
import { DEFAULT_CONFIG, type AgentCapabilities, type RateLimitWindow } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';

const usageWindow = (usedPercentage: number, resetsAt: number): RateLimitWindow => ({
  id: 'five-hour',
  label: '5h session',
  iconKind: 'session',
  usedPercentage,
  resetsAt,
});
const account = (changes: Partial<AgentAccount>): AgentAccount => ({
  id: 'account-1',
  agent: 'claude',
  kind: 'folder',
  folderPath: null,
  keyFilePath: null,
  keyNames: [],
  email: null,
  orgId: null,
  plan: null,
  status: 'ok',
  position: 0,
  historyPrivate: false,
  lastUsage: null,
  lastUsageAt: null,
  absentWindowIds: [],
  refusedAt: null,
  refusalText: null,
  createdAt: '2026-01-01T00:00:00.000Z',
  ...changes,
});

const capabilities: (AgentCapabilities | null | undefined)[] = [
  null,
  undefined,
  {},
  { effortLevels: ['low', 'high'] },
  { effortLevels: ['low', 'high'], effortLevelsByModel: { 'model-a': ['max'], 'model-b': [], '': ['never'] } },
  {
    effortLevels: ['low', 'high'],
    effortLevelsByModel: { 'model-a': ['max'], 'model-b': [] },
    sessionEffortFollowsModel: true,
  },
  { effortLevelsByModel: { 'model-a': ['max'] }, sessionEffortFollowsModel: true },
  { effortLevels: ['low'], effortLevelsByModel: { 'model-a': ['max'] }, sessionEffortFollowsModel: false },
];
const capabilityModels = [null, undefined, '', 'model-a', 'model-b', 'model-c', 'constructor'];

const modelIds = [
  '', 'opus', 'OPUS', 'claude-opus-4-8', 'claude-opus-4-8[1m]', 'claude-haiku-4-5-20251001', 'claude-opus-4-8-20260301[1m]',
  'claude-opus-4-8-20251399', 'claude-opus-4-8-20250100', 'claude-opus-4-8-20250132', 'some-model-19991231', '20251001', '-20251001',
  'x-120251001', 'gpt-5-mini', 'gpt-5.5', 'gemini-2.5-pro', 'claude-', 'Claude-Sonnet-4', 'claude--opus---4', 'claude-opus[1m]-4', '[1m]',
  '[]', '[[1m]', 'opus[1m][2m]', 'opus[]', ' claude-opus-4-8 ', '\uFEFFopus\u00A0', '\u0085opus', 'éclair-3', '🚀-rocket-2', 'ßeta-1', 'claude-opus-4-123456',
  'claude-opus-4-12345', 'claude-123456', 'o3', 'o4-mini', 'glm-4.7', 'claude-opus-٤', 'provider/model-1', 'opus-4-8-20260301[1M]', 'a-', '-', 'claude-opus-007',
  'claude-opus-4-8-20260301-20260302', 'opus\n', 'ab[ß]',
];

const aliases = [{ id: 'opus', resolvesTo: 'claude-opus-4-8' }, { id: 'sonnet' }, { id: 'haiku[1m]', resolvesTo: '' }];
const lists = [
  [],
  ['claude-opus-4-8'],
  ['claude-opus-4-8', 'claude-opus-4-8[1m]', 'claude-opus-4-8-20260301', 'claude-opus-4-8-20260401', 'claude-opus-4-8-20260301[1m]', 'claude-opus-4-8'],
  ['claude-opus-4-8[1m]', 'claude-opus-4-8-20260301[1m]'],
  ['claude-haiku-4-5-20251001', 'claude-haiku-4-5-20250901', 'claude-haiku-4-5-20251001[1m]'],
  ['claude-opus-4-8-20260301[1m]', 'claude-opus-4-8-20260401[1m]'],
  ['claude-opus-4', 'claude-opus-4-5', 'claude-opus-4-10', 'claude-opus-4-9', 'claude-opus-4-0', 'claude-sonnet-4-5', 'claude-sonnet-5'],
  ['opus', 'sonnet', 'haiku', 'claude-opus-4-8', 'claude-opus-4-7', 'claude-sonnet-4-5', 'claude-sonnet-4-5-20250929', 'claude-haiku-4-5-20251001'],
  ['gpt-5.5', 'gpt-5-mini', 'gpt-5', 'GPT-5', 'gpt-4', 'o3', 'o4-mini', 'gemini-2.5-pro', 'gemini-2.5-flash', 'Gemini-3', 'éclair-1', 'eclair-2', 'eclair-1', 'z_a', 'z.a', 'z-a', 'z/a', 'za'],
  ['4-8', '4-7', '', '5'],
  ['haiku[1m]', 'haiku', 'haiku-3', 'haiku-4', 'claude-haiku-4'],
  ['claude-x-1-20260401[1m]', 'claude-x-1-20260301'],
  ['claude-a-1[1m]', 'claude-a-1-20260101'],
];

const spec: BackgroundCommandSpec = {
  launch: {
    toolField: 'tool_name',
    tools: ['Bash', 'Shell'],
    when: [{ path: ['tool_input', 'background'], equals: true }],
    unless: [
      { path: ['a'], equals: null },
      { path: [], equals: 1.5 },
      { path: ['b'], equals: '' },
    ],
    idSources: [{ path: ['tool_response', 'id'] }, { path: ['text'], before: 'ID: ', after: '\n', atStart: true }, { path: ['text'], before: '' }],
    commandPath: ['tool_input', 'command'],
  },
  stop: { toolField: 'tool_name', tools: ['KillShell'], when: [], unless: [], idSources: [] },
  hintReply: { hookSpecificOutput: { list: [1, 'two', null, false], text: 'x' } },
};

export default {
  'activity-disposition': {
    call: (state: 'idle' | 'permission' | 'thinking' | undefined) => [state && dispositionOf(state), requiresUserInteraction(state), isActive(state)],
    inputs: each(['idle', 'permission', 'thinking', undefined] as const),
  },
  'activity-constants': constant([NO_ACTIVITY_HOLD_FLAG, MARK_BACKGROUND_SERVICE_TOOL, SHELL_ID_PATTERN_SOURCE]),

  'rate-limit-window-key': {
    call: (id: string, accountId?: string) => rateLimitWindowKey({ id, accountId }),
    inputs: [['five-hour'], ['five-hour', ''], ['five-hour', 'account-1'], ['', 'a:b']],
  },
  'is-agent-account-kind': {
    call: isAgentAccountKind,
    inputs: each(['default', 'folder', 'key-file', 'Folder', '', 'constructor', null, 1, true, ['folder'], {}]),
  },
  'is-signed-out-status': {
    call: isSignedOutStatus,
    inputs: each<AgentAccountStatus>(['ok', 'signed-out', 'no-subscription', 'not-found', 'link-failed', 'replaced']),
  },
  'account-name-and-hidden': {
    call: (value: AgentAccount) => [accountDisplayName(value), isHiddenAccount(value)],
    inputs: [
      account({}),
      account({ email: 'dev@example.com', keyFilePath: '/keys/work.json' }),
      account({ email: '', keyFilePath: '/keys/work.json' }),
      account({ keyFilePath: '/keys/work.json' }),
      account({ keyFilePath: 'C:\\keys\\wörk 🚀.json' }),
      account({ keyFilePath: 'C:\\keys/' }),
      account({ keyFilePath: '' }),
      account({ hiddenAt: null }),
      account({ hiddenAt: '' }),
      account({ hiddenAt: '2026-01-02T00:00:00.000Z' }),
    ].map((value) => [value]),
  },
  'is-live-rate-limit-window': {
    call: isLiveRateLimitWindow,
    inputs: [[usageWindow(1, 0), 100], [usageWindow(1, -1), 100], [usageWindow(1, 100), 100], [usageWindow(1, 101), 100], [usageWindow(1, 99.5), 99.4]],
  },
  'account-frees-at': {
    call: accountFreesAt,
    inputs: [
      [[], 100],
      [[usageWindow(99.9, 200)], 100],
      [[usageWindow(100, 200)], 100],
      [[usageWindow(100, 200), usageWindow(100, 300), usageWindow(50, 900)], 100],
      [[usageWindow(100, 300), usageWindow(120, 200)], 100],
      [[usageWindow(100, 200), usageWindow(100, 0)], 100],
      [[usageWindow(100, 50)], 100],
      [[usageWindow(100, 50), usageWindow(100, 101)], 100],
    ],
  },
  'agent-session-cap': {
    call: agentSessionCap,
    inputs: [
      [null],
      [undefined],
      [DEFAULT_CONFIG.agent],
      [{ ...DEFAULT_CONFIG.agent, maxConcurrentSessionsEnabled: false }],
      [{ ...DEFAULT_CONFIG.agent, maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 0 }],
    ],
  },
  'shell-id-pattern': {
    call: (text: string) => new RegExp(SHELL_ID_PATTERN_SOURCE).test(text),
    inputs: each(['', 'a', 'bash_1-2', 'a b', 'é', 'a\n', 'x'.repeat(64), 'x'.repeat(65), '٤']),
  },
  'background-command-spec': {
    call: (value: BackgroundCommandSpec) => JSON.stringify(value),
    inputs: each([spec, { launch: { ...spec.launch, idSources: [] } }, { ...spec, hintReply: null }]),
  },
  'effort-levels-for-model': { call: effortLevelsForModel, inputs: pairs(capabilities, capabilityModels) },
  'session-effort-levels': { call: sessionEffortLevels, inputs: pairs(capabilities, capabilityModels) },

  'parse-model-id': { call: models.parseModelId, inputs: each(modelIds) },
  'humanize-model-id': { call: models.humanizeModelId, inputs: each(modelIds) },
  'base-model-label': {
    call: models.baseModelLabel,
    inputs: [
      ...[null, '', '  ', 'Opus 4.8', 'Opus 4.8 (1M context)', 'Opus 4.8 ( 1.5 m )', 'Opus (200K)  ', '(1M)', 'Opus (1Mb)', 'Opus (1M_x)', 'Opus (1M-é) ', 'Opus (1M) (200k)', 'Opus (1M) x',
        'Opus\u00A0(1M)\uFEFF', 'Opus (٤M)', 'Opus (1.M)', 'Opus (x)'].map((name): [string | null, string] => [name, 'claude-opus-4-8']),
      [null, '123456'],
      ['', ''],
    ],
  },
  'resolve-model-selector': {
    call: (input: string) => [
      models.resolveModelSelector(input),
      models.resolveSpacedModelName(input),
      models.hasModelIdShape(input),
      models.resolveEffortSelector(input),
    ],
    inputs: each([
      '', ' ', 'Opus', 'opus', 'OPUS', 'Opus 4.8', 'Opus 4.8 (1M)', 'Opus 4.8(1m)', 'Opus (1M)', 'Opus(1M)', 'opus 4', 'Opus  4.8.1', 'Opus 4.', 'Opus 4.8 (2M)', 'claude-opus-4-8',
      '  Haiku 4.5\t', 'GPT 5', 'o3', 'X', 'Xy', 'Opus\u00A04', 'Opus\u00854', 'Opus ٤', 'Opus\n4', ' High ', 'ΑΣ', 'İ', 'Opus 4.8 (1M) ', 'my model',
    ]),
  },
  'parse-model-family': {
    call: models.parseModelFamily,
    inputs: each(['', 'opus', 'claude-opus-4-8', '4-8', 'claude-opus-4-x-8', 'a-007', 'a--1', '-', '1', 'a-٤', 'a-99999999999999999999', 'gpt-5.5']),
  },
  'compare-model-version': {
    call: (first: number[], second: number[]) => Math.sign(models.compareModelVersion(first, second)),
    inputs: pairs([[], [4], [4, 0], [4, 8], [4, 10], [5]], [[], [4], [4, 0], [4, 8], [4, 10], [5]]),
  },
  'group-model-ids': { call: models.groupModelIds, inputs: each(lists) },
  'plan-model-picker-rows': {
    call: models.planModelPickerRows,
    inputs: [...lists.map((list): [string[]] => [list]), ...lists.map((list): [string[], typeof aliases] => [list, aliases])],
  },
  'newer-model-for': {
    call: models.newerModelFor,
    inputs: pairs(['', 'opus', 'claude-opus-4', 'claude-opus-4-8[1m]', 'claude-opus-4-10', 'claude-sonnet-4-5-20250929', 'gpt-4', 'claude-haiku-4-5'], lists),
  },
};
