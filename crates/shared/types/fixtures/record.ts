import { DEFAULT_AGENT_ACCOUNTS_CONFIG } from '../../../../src/shared/agent/agent-accounts';
import { COMMAND_RAIL_DEFAULT_WIDTH_PX } from '../../../../src/shared/command-terminal/command-terminal-rail';
import { normalizeBoardPromptEntries } from '../../../../src/shared/board/board-prompts';
import { DOCS_BASE_URL, DOCS_URLS } from '../../../../src/shared/docs-links';
import {
  IPC,
  PROJECT_FOLDER_NOT_WRITABLE_PREFIX,
  PROJECT_NOT_FOUND_PREFIX,
  PROJECT_PATH_MISSING_PREFIX,
} from '../../../../src/shared/ipc-channels';
import { PREVIOUS_TERMINAL_DEFAULTS } from '../../../../src/shared/terminal/terminal-native-defaults';
import * as types from '../../../../src/shared/types';
import type {
  AgentDetectionInfo,
  RateLimitWindow,
  ThemeChoice,
  TranscriptDeltaResponse,
  TranscriptEntry,
} from '../../../../src/shared/types';
import { modules } from './samples';
import { samples as agentSamples } from './samples/agents';
import { samples as swimlaneSamples } from './samples/swimlanes';
import { samples as transcriptSamples } from './samples/transcripts';
import { samples as usageSamples } from './samples/usage';

const constant = (value: unknown) => ({ call: () => value, inputs: [[]] });

// Each type's samples as the text JSON.stringify writes. The port reads each text and writes it again.
const samplesOf = (samples: Record<string, unknown[]>) => ({
  call: (_name: string, texts: string[]) => texts.map((text) => JSON.stringify(JSON.parse(text))),
  inputs: Object.entries(samples).map(([name, rows]) => [name, rows.map((row) => JSON.stringify(row))]),
});

const numbers = [0, 1, -1, 1.5, -0.25, 0.1, 1e-5, 123456.789, 1e15, 2 ** 53 - 1, 1e-6, 1.7976931348623157e308];

const theme = (themeFollowsSystem: boolean, themeLight: string, themeDark: string, picked = 'ember') =>
  ({ theme: picked, themeFollowsSystem, themeLight, themeDark }) as ThemeChoice;
const themeIds = [...types.NAMED_THEMES.map(({ id }) => id), 'from-a-newer-version', ''];

const agent = (name: string, modes: string[], defaultPermission: string) =>
  ({
    ...agentSamples.AgentDetectionInfo[1],
    name,
    permissions: modes.map((mode) => ({ mode, label: `${name} ${mode}` })),
    defaultPermission,
  }) as AgentDetectionInfo;
const agents = [
  agent('claude', ['plan', 'default', 'acceptEdits', 'from-a-newer-version'], 'acceptEdits'),
  agent('codex', ['default', 'bypassPermissions'], 'default'),
  agent('empty', [], 'from-a-newer-version'),
];

const user = (uuid: string, text = uuid): TranscriptEntry => ({ kind: 'user', uuid, ts: 1, text });
const result = (uuid: string, toolUseId: string): TranscriptEntry => ({
  kind: 'tool_result',
  uuid,
  ts: 2,
  toolUseId,
  content: 'done',
});
const delta = (length: number, upserts: [number, TranscriptEntry][]) =>
  ({ ...transcriptSamples.TranscriptDeltaResponse[1], length, upserts }) as TranscriptDeltaResponse;
const held = [user('a'), user('b'), user('c')];

const rateLimitWindow = usageSamples.RateLimitWindow[1] as RateLimitWindow;

export default {
  'docs-links': constant([DOCS_BASE_URL, Object.entries(DOCS_URLS)]),
  'ipc-channels': constant(Object.entries(IPC)),
  'ipc-error-prefixes': constant([
    PROJECT_PATH_MISSING_PREFIX,
    PROJECT_NOT_FOUND_PREFIX,
    PROJECT_FOLDER_NOT_WRITABLE_PREFIX,
  ]),
  'number-text': { call: String, inputs: [...numbers, 1e-7, -1.5e-9, 1e20, 1e21, 1.25e25].map((value) => [value]) },
  'number-json': { call: (value: number) => JSON.stringify(value), inputs: numbers.slice(0, 10).map((value) => [value]) },

  // JSON holds none of these, so each goes in as its text.
  'number-special': {
    call: (text: string) => [String(Number(text)), JSON.stringify(Number(text))],
    inputs: ['-0', 'NaN', 'Infinity', '-Infinity'].map((text) => [text]),
  },
  'number-arithmetic': {
    call: (left: number, right: number) => [left + right, left - right, left * right, left / right, -left].map(String),
    inputs: [
      [1.5, 0.25],
      [0.1, 0.2],
      [-3, 7],
      [1, 0],
      [0, 0],
      [2 ** 53 - 1, 1],
      [1e308, 1e308],
    ],
  },

  'union-values': {
    call: (name: string, folder: string) => modules[folder].values[name],
    inputs: Object.entries(modules).flatMap(([folder, { values }]) => Object.keys(values).map((name) => [name, folder])),
  },
  ...Object.fromEntries(
    Object.entries(modules)
      .filter(([, { samples }]) => Object.keys(samples).length > 0)
      .map(([folder, { samples }]) => [`samples-${folder}`, samplesOf(samples)]),
  ),

  // Every list the original also keeps as a value has to match the union the port wrote its enum from.
  'runtime-lists': constant({
    PRMergeReadiness: types.PR_MERGE_READINESS_VALUES,
    SwimlaneRole: types.SWIMLANE_ROLES,
    EventType: Object.values(types.EventType),
    AgentTool: Object.values(types.AgentTool),
    IdleReason: Object.values(types.IdleReason),
    PromptReason: Object.values(types.PromptReason),
    MobileCapabilityVerb: types.MOBILE_CAPABILITY_VERBS,
    AgentStartupScreen: types.AGENT_STARTUP_SCREENS,
    ProgramStatusState: types.PROGRAM_STATUS_STATES,
    Activity: Object.values(types.Activity),
    BrowserPaneVisibility: types.BROWSER_PANE_VISIBILITIES,
    BrowserPaneOpenPurpose: types.BROWSER_PANE_OPEN_PURPOSES,
    KnowledgeGraphGranularity: types.KNOWLEDGE_GRAPH_GRANULARITIES,
  }),
  'plain-constants': constant({
    UNNAMED_FORK_REPOSITORY: types.UNNAMED_FORK_REPOSITORY,
    RATE_LIMIT_RESET_EPSILON_SECONDS: types.RATE_LIMIT_RESET_EPSILON_SECONDS,
    ACTIVITY_TAB: types.ACTIVITY_TAB,
    WORKSPACE_SCHEMA_VERSION: types.WORKSPACE_SCHEMA_VERSION,
    MAX_DEVICE_NAME_LENGTH: types.MAX_DEVICE_NAME_LENGTH,
    BROWSER_PANE_OPEN_TIMEOUT_MS: types.BROWSER_PANE_OPEN_TIMEOUT_MS,
    BROWSER_PANE_REASON_MAX_LENGTH: types.BROWSER_PANE_REASON_MAX_LENGTH,
    COMMAND_RAIL_DEFAULT_WIDTH_PX,
    DEFAULT_AGENT_ACCOUNTS_CONFIG,
  }),

  'default-config': constant(JSON.stringify(types.DEFAULT_CONFIG)),
  'previous-terminal-defaults': constant(PREVIOUS_TERMINAL_DEFAULTS),
  'default-priority-config': constant(types.DEFAULT_PRIORITY_CONFIG),
  'permission-defaults': constant([types.DEFAULT_AGENT, types.DEFAULT_PERMISSION, types.DEFAULT_PERMISSIONS]),
  // A config file edited by hand, or written by a newer version.
  'edited-config': {
    call: (text: string) => JSON.stringify(JSON.parse(text)),
    inputs: [
      [
        JSON.stringify({
          ...types.DEFAULT_CONFIG,
          theme: 'from-a-newer-version',
          windowLightDismiss: 'sometimes',
          agent: { ...types.DEFAULT_CONFIG.agent, permissionMode: 'from-a-newer-version' },
        }),
      ],
    ],
  },

  // What a newer version, an older one or a hand edit leaves in a file, a database or an agent's output.
  'unknown-values': {
    call: (_name: string, text: string) => JSON.stringify(JSON.parse(text)),
    inputs: [
      ['Swimlane', { ...swimlaneSamples.Swimlane[0], role: 'planning', permission_mode: 'from-a-newer-version' }],
      ['AgentExecutionServerAuth', { kind: 'token', value: 'a' }],
      ['BrowserAnnotationItem', { kind: 'arrow', id: 'a', from: [1, 2] }],
      ['SerializedTileNode', { kind: 'tabs', children: [] }],
      ['TranscriptEntry', { kind: 'progress', uuid: 'a', ts: 1 }],
      ['TranscriptBlock', { type: 'image', source: null }],
      // A known tag whose fields do not fit.
      ['AgentExecutionServerAuth', { kind: 'basic', username: 'a' }],
      ['SerializedTileNode', { kind: 'leaf', taskId: 1 }],
      // A board file edited by hand. The original skips or repairs the one bad value and reads the rest.
      ...[{ text: 5, agent: 'a' }, { agent: 'a', newKind: 1 }, { judge: 'a' }, 5, { text: { from: 'user', patterns: 'a', flags: 'i' } }].map(
        (condition) => ['BoardAutomationConfig', { name: 'a', type: 'notify', condition }],
      ),
      ...[{ labels: 'bug' }, { labels: { with: ['a'], newKey: 1 } }, { owners: ['a'] }, ['bug']].map((filter) => [
        'BoardAutomationConfig',
        { name: 'a', type: 'notify', filter },
      ]),
      ['BoardColumnAutomations', { onEnter: [{ type: 'notify' }, { name: 'a' }, 'text', null] }],
      [
        'BoardConfig',
        {
          version: 3,
          columns: [{ name: 'a' }, { name: 5 }],
          actions: [{ name: 'a' }],
          transitions: [{ from: 'a' }],
          shortcuts: [{ label: 'a' }],
          prompts: { note: 'not a list' },
          profiles: [{ name: 'no id', columns: {} }],
        },
      ],
      [
        'BoardConfig',
        { version: 3, columns: [5], actions: [5], transitions: [5], shortcuts: [5], prompts: [{}, { name: 'no id', message: 'b' }], profiles: [{}] },
      ],
      // The type says `string`, and the original writes null to clear what the team file sets.
      ['BoardColumnConfig', { id: 'a', name: 'Review', icon: null, planExitTarget: null }],
    ].map(([name, value]) => [name, JSON.stringify(value)]),
  },

  // The prompts of a board file. An entry with a starter is that starter, whatever else it holds.
  'saved-prompts': {
    call: (text: string) => JSON.stringify(normalizeBoardPromptEntries(JSON.parse(text))),
    inputs: [
      [{ id: 'a', name: 'b', message: 'c', icon: 'd' }],
      [{ starter: 'review-board', name: 'b', icon: 'd', message: 'c', removed: true }],
      [{ starter: 'review-board', id: 'a', name: 'b', message: 'c' }],
      [{ starter: 'review-board' }, { id: 'a', name: 'b', message: 'c' }],
    ].map((entries) => [JSON.stringify(entries)]),
  },

  'event-type-activity': {
    call: (type: types.EventType) => types.EventTypeActivity[type],
    inputs: Object.values(types.EventType).map((type) => [type]),
  },
  'theme-records': {
    call: (id: types.ThemeMode) => [types.THEME_BACKGROUNDS[id], types.THEME_FOREGROUNDS[id], types.THEME_BASES[id]],
    inputs: Object.keys(types.THEME_BASES).map((id) => [id]),
  },
  'named-themes': constant(types.NAMED_THEMES),
  'never-auto-spawn-roles': constant([...types.NEVER_AUTO_SPAWN_ROLES]),

  'normalize-swimlane-role': {
    call: types.normalizeSwimlaneRole,
    inputs: ['todo', 'done', 'planning', 'running', 'backlog', 'Todo', ' todo', '', null, 1, true, {}, ['todo']].map(
      (value) => [value],
    ),
  },
  'rate-limit-generation': {
    call: types.rateLimitGeneration,
    inputs: [[rateLimitWindow], [{ ...rateLimitWindow, generation: 0 }], [{ ...rateLimitWindow, generation: 3 }]],
  },
  'get-permission-label': {
    call: types.getPermissionLabel,
    inputs: [
      ...types.DEFAULT_PERMISSIONS.map(({ mode }) => [[], mode]),
      [agents[0].permissions, 'plan'],
      [agents[0].permissions, 'auto'],
      [agents[0].permissions, 'from-a-newer-version'],
      [agents[1].permissions, 'nobody knows this'],
      [[{ mode: 'plan', label: '' }], 'plan'],
      [[], ''],
    ],
  },
  'get-agent-default-permission': {
    call: types.getAgentDefaultPermission,
    inputs: [
      ...['claude', 'codex', 'empty', 'missing', ''].map((name) => [agents, name]),
      [[], 'claude'],
    ],
  },
  'resolve-permission-for-agent': {
    call: types.resolvePermissionForAgent,
    inputs: ['claude', 'codex', 'empty', 'missing'].flatMap((name) =>
      ['plan', 'default', 'bypassPermissions', 'from-a-newer-version'].map((mode) => [agents, name, mode]),
    ),
  },
  'resolve-theme': {
    call: types.resolveTheme,
    inputs: [
      ...themeIds.flatMap((id) => [true, false].map((dark) => [theme(true, id, id), dark])),
      ...[true, false].map((dark) => [theme(false, 'sand', 'moon'), dark]),
      [theme(false, 'light', 'dark', 'from-a-newer-version'), true],
      [theme(true, 'sand', 'moon'), true],
      [theme(true, 'sand', 'moon'), false],
    ],
  },
  'apply-transcript-delta': {
    call: types.applyTranscriptDelta,
    inputs: [
      [held, delta(4, [[3, user('d')]])],
      [held, delta(3, [[1, user('b', 'changed')]])],
      [held, delta(2, [])],
      [held, delta(0, [])],
      [held, delta(5, [[0, user('z')], [3, user('d')], [4, result('d', 'call-1')]])],
      [[], delta(2, [[0, user('a')], [1, user('b')]])],
      [held, delta(9, [])],
    ],
  },
  'transcript-entry-key': {
    call: types.transcriptEntryKey,
    inputs: [
      ...transcriptSamples.TranscriptEntry.map((entry) => [entry]),
      [result('a', 'call-1')],
      [result('a', 'call-2')],
      [user('a')],
      [user('')],
      // A tool result whose other fields do not fit.
      ...[{ uuid: 'a', toolUseId: 'call-1' }, { uuid: 'a' }, { toolUseId: 'call-1' }, {}].map((entry) => [
        { kind: 'tool_result', ...entry } as TranscriptEntry,
      ]),
    ],
  },
};
