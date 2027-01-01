// kangentic.json and kangentic.local.json, without a database: the format, the merge, the checks, one column's automations.
import fs from 'node:fs';
import os from 'node:os';
import { englishText } from '../../../../../src/shared/i18n/english';
import type { BoardColumnConfig, BoardConfig, BoardProfile } from '../../../../../src/shared/types';
import { fileHoldsUnreadableAutomations, planColumnAutomations } from '../../../../../src/main/config/board-config/apply-automations';
import { atomicWriteJson, computeFingerprint, contentMatchesRaw } from '../../../../../src/main/config/board-config/atomic-write';
import {
  BoardConfigUnreadableError,
  LEGACY_FILE_KEYS,
  type LegacyFileKey,
  fileFormatVersionFor,
  isNewerFileFormat,
  legacyKeyReadable,
  mergeBoardConfigs,
  migrateBoardColumnFields,
  newerFormatReason,
  readServeConfig,
  validateBoardConfig,
} from '../../../../../src/main/config/board-config/config-helpers';
import { boardPriorityLevels, setBoardPriorityLevelLookup } from '../../../../../src/main/config/board-config/priority-levels';
import { pruneDeletedColumnFromProfiles } from '../../../../../src/main/config/board-config/prune-profile-references';
import { jsonEqual } from '../../../../../src/main/config/board-config/split-config';

/** A value read from a file, so of any shape. */
type Json = unknown;

/** The same value with every key in order: the port's type has an order of its own for a row's fields. */
const sorted = (value: Json): Json => {
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
};

const column = (automations: Json, rest: Record<string, Json> = {}) => ({ name: 'Build', automations, ...rest });
const inGroup = (key: string, ...rows: Json[]) => column({ [key]: rows });
const message = (rest: Record<string, Json> = {}) => ({ name: 'Say', type: 'send_message', message: '/go', ...rest });
const move = (rest: Record<string, Json> = {}) => ({ name: 'Move', type: 'move_to_column', targetColumn: 'Done', ...rest });

const board = (rest: Record<string, Json> = {}, columns: Json = [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }]) => ({ version: 1, columns, ...rest });

/** One column's rows, whatever the version. */
const rowInputs: Json[] = [
  { name: 'Build' },
  ...[null, 'text', 5, [], [message()]].map((automations) => column(automations)),
  column({ onEnter: 'text' }),
  column({ onEnter: {}, onTurnEnd: 5, onExit: null }),
  column({ onEnter: null, onTurnEnd: [] }),
  column({ later: [message()] }),
  inGroup('onEnter', null, 'text', [], { type: 'send_message' }, { name: '  ', type: 'notify' }, { name: 5, type: 'notify' }),
  inGroup('onEnter', { name: 'Old', type: 'kill_session' }, { name: 'Later', type: 'from_later' }, { name: 'None' }, { name: 'Number', type: 5 }),
  inGroup('onEnter', message({ name: '  Trimmed ' }), message({ name: 'trimmed' }), message({ name: 'TRIMMED', enabled: false })),
  column({ onEnter: [message({ name: 'Same' })], onExit: [{ name: 'Same', type: 'webhook', url: 'https://example.test', method: 'PUT', headers: { one: 'two' }, body: '{}' }] }),
  inGroup('onEnter', { name: 'Old name', type: 'send_command', command: '/old', mode: 'deferred' }),
  inGroup('onEnter', message({ command: '/both' }), { name: 'Command', type: 'send_message', command: '/from-command' }, { name: 'Neither', type: 'send_message' }),
  inGroup('onEnter', { name: 'Run', type: 'run_script', script: 'npm ci', timeoutMinutes: 5, workingDir: 'project', later: true }),
  inGroup('onEnter', { name: 'Spawn', type: 'spawn_agent', promptTemplate: 'Do {{title}}' }),
  inGroup('onEnter', move()),
  inGroup('onExit', move(), message()),
  inGroup('onTurnEnd', move(), { name: 'Tell', type: 'notify', title: 'T', body: 'B' }),
  // What the row asks before it runs.
  ...[1, 0, -2, 2.5, 0.5, '3', true, null].map((maxRuns) => inGroup('onTurnEnd', move({ maxRuns }))),
  ...[
    { priorities: ['High'] },
    { priorities: ['high', 'Nothing', 'Other'] },
    { priorities: { with: ['High'], without: ['Low'] }, labels: { without: ['bug'] } },
    { labels: ['bug', ' ', 'bug'] },
    { labels: 'bug' },
    { later: [] },
    'text',
    null,
    {},
  ].map((filter) => inGroup('onEnter', message({ filter }))),
  ...[
    'Is it done?',
    '  ',
    { agent: 'Is it done?' },
    { agent: '  ' },
    { agent: 5 },
    { agent: null, text: 5 },
    { text: 'Ready *' },
    { text: ['Ready', '!Not', ' '] },
    { text: ['Ready', 5] },
    { text: { from: 'user', patterns: ['Go', '!Stop'] } },
    { text: { from: 'agent', patterns: 'Go' }, agent: 'Really?' },
    { text: { from: 'user', patterns: ' ' } },
    { text: { from: 'someone', patterns: 'Go' } },
    { text: { patterns: 'Go' } },
    { text: { from: 'user', patterns: 'Go', later: 1 } },
    { text: { from: 'user', patterns: 5 } },
    { text: '...' },
    { text: ['Ready', '...'] },
    { text: '' },
    {},
    { later: 1 },
    { text: 'Ready', later: 1 },
    5,
    [],
    null,
  ].map((condition) => inGroup('onTurnEnd', move({ condition }))),
  ...['DONE', '!DONE', '  ', '', '...', 5, null, 'one\ntwo'].map((finalLine) => inGroup('onTurnEnd', move({ finalLine }))),
  inGroup('onTurnEnd', move({ finalLine: 'DONE', condition: 'Is it?' })),
  inGroup('onTurnEnd', move({ finalLine: 'DONE', condition: { agent: 'Is it?' } })),
  inGroup('onTurnEnd', move({ finalLine: 'DONE', condition: { text: 'READY' } })),
  inGroup('onTurnEnd', move({ finalLine: 'DONE', condition: { text: ' ' } })),
  inGroup('onEnter', message({ finalLine: 'DONE' })),
  inGroup('onExit', message({ condition: { text: 'DONE' } })),
  // Every problem of one row, and a good row beside it.
  inGroup('onEnter', message({ maxRuns: 'x', filter: 'x', condition: 5, finalLine: 5 }), message({ name: 'Good' })),
  // The columns that do not run some types.
  ...['todo', 'done', 'other', 5].flatMap((role) => [
    column({ onEnter: [message(), { name: 'Tell', type: 'notify', title: 'T' }], onTurnEnd: [move()], onExit: [message()] }, { role }),
    { name: 'Old', role, autoCommand: '/go' },
  ]),
  // The message of older builds.
  { name: 'Old', autoCommand: '  /go  ', autoCommandMode: 'deferred' },
  { name: 'Old', autoCommand: '/go' },
  { name: 'Old', autoCommand: '/go', autoCommandMode: null },
  ...[' ', '', 5, {}, null].map((autoCommand) => ({ name: 'Old', autoCommand })),
  { name: 'Both', autoCommand: '/go', automations: { onEnter: [message()] } },
  { name: 'Both', autoCommand: '/go', automations: { onEnter: [{ name: 'Later', type: 'from_later' }] } },
  // The first message is read elsewhere, and still makes the file one that this build cannot write.
  ...[{ enabled: false }, { filter: 'x' }, { filter: { priorities: ['Nothing'] } }, { condition: 5 }, 'text'].flatMap((firstMessage) => [
    column({ firstMessage }),
    column({ firstMessage }, { role: 'done' }),
  ]),
];

const versions: Json[] = [1, 2, 8];

const pointers = {
  onEnter: [message()],
  onTurnEnd: [move({ targetColumn: 'A' }), move({ targetColumn: 'B' }), move({ targetColumn: 5 }), null],
  onExit: 'text',
};

/** What a later version answers otherwise. `fixtures/newer/record.ts` plays these. */
export const later = {
  'board-file-version': {
    call: ({ version }: { version?: Json }) => [
      isNewerFileFormat(version),
      englishText(newerFormatReason(version)),
      (Object.keys(LEGACY_FILE_KEYS) as LegacyFileKey[]).map((key) => legacyKeyReadable(key, version)),
    ],
    inputs: [{}, ...[null, 1, 2, 4, 5, 6, 7, 1.5, 0, -1, '1', 'later', true, {}, [1]].map((version) => ({ version }))].map((config) => [config]),
  },
};

export default {
  'board-json-equal': {
    call: jsonEqual,
    inputs: [
      [1, 1.0], [1, '1'], [null, null], [null, false], ['', null], [[], []], [[], {}], [[1, 2], [2, 1]], [[1], [1, 2]],
      [{ a: 1, b: [2, { c: null }] }, { b: [2, { c: null }], a: 1 }],
      [{ a: 1 }, { a: 1, b: null }], [{ a: 1 }, { b: 1 }], [{ a: { b: 1 } }, { a: { b: 2 } }],
    ],
  },

  'board-file-format-version': {
    call: (columns: BoardColumnConfig[], prompts: Json, serve: Json) => [fileFormatVersionFor(columns, prompts, serve), readServeConfig(serve)],
    inputs: [
      [[], null, null],
      [[{ name: 'A' }, { name: 'B', automations: null }, { name: 'C', automations: [] }], [], {}],
      [[inGroup('onEnter', message(), null, 'text')], 'text', 'text'],
      [[inGroup('onEnter', message({ filter: { labels: ['a'] } }))], null, { command: 'x' }],
      [[inGroup('onExit', message({ filter: null }))], null, { command: ' ', url: 'y' }],
      [[inGroup('onTurnEnd', move({ condition: { text: 'a', agent: 'b' } }))], {}, { command: 5, url: 'y' }],
      [[inGroup('onTurnEnd', move({ condition: { agent: 'b' } }))], null, null],
      [[column({ firstMessage: { enabled: false } })], null, null],
      [[column({ firstMessage: null })], null, null],
      [[column({ firstMessage: { filter: null } })], null, null],
      [[column({ firstMessage: { condition: 'x' } }), column({})], null, null],
      [[column({ firstMessage: { message: 'x' } }), inGroup('onEnter', message({ filter: { labels: { with: ['a'] } } }))], null, null],
      [[inGroup('onEnter', message({ filter: { labels: { without: ['a'] } } }))], null, null],
      [[column({ later: [message({ filter: { labels: ['a'] } })] })], null, null],
      [[column({ firstMessage: { condition: 'x' } })], [{ id: 'one' }], null],
      [[], [null], { command: ' npm start ', url: ' http://localhost:{{port}} ' }],
    ] as Json[][],
  },

  'board-migrate-columns': {
    call: (config: BoardConfig) => {
      const copy = structuredClone(config);
      migrateBoardColumnFields(copy);
      return copy;
    },
    inputs: [1, 2].flatMap((version) => [
      [{
        version,
        columns: [
          null,
          { name: 'A', permissionStrategy: 'manual', color: 'x' },
          { name: 'B', permissionMode: 'plan', permissionStrategy: 'manual' },
          { name: 'C', permissionMode: '', permissionStrategy: 'dangerously-skip', color: 'x' },
          { name: 'D', permissionMode: 'bypass-permissions' },
          { name: 'E', permissionStrategy: '' },
          { name: 'F', permissionMode: 'later' },
          { name: 'G', permissionMode: 5 },
        ],
      }],
      [{ version, columns: 'text' }],
      [{ version }],
    ]) as unknown as [BoardConfig][],
  },

  'board-validate': {
    call: (config: BoardConfig) => validateBoardConfig(config),
    inputs: [
      {}, { version: 0 }, { version: '' }, { version: 1 }, { version: 1, columns: null }, { version: 1, columns: [] }, { version: 1, columns: {} },
      { version: 'x', columns: 'text' }, board({}, [null]), board({}, [{ name: 'A' }, []]), board({}, [{ id: 'a' }]), board({}, [{ name: 5 }]),
      board({}, [{ name: '' }]), board({}, [{ name: 'A' }, { name: 'B' }, { name: 'A' }]), board({}, [{ name: 'A' }, { name: 'a' }]),
      board({ actions: 'text' }), board({ actions: null }), board({ actions: [null] }), board({ actions: [{ name: 'x' }, { name: 'x' }] }),
      board({ actions: [{}, {}] }), board({ actions: [{ name: 5 }, { name: '5' }, { name: 5 }] }), board({ actions: [{ name: {} }, { name: {} }] }),
      board({ transitions: 5 }), board({ transitions: null }), board({ transitions: ['x'] }), board({ transitions: [{ from: 'A', to: 'B' }] }),
      board({ transitions: [{ from: 'A', to: 'B', actions: [] }] }), board({ version: 99 }),
    ].map((config) => [config]) as unknown as [BoardConfig][],
  },

  'board-merge': {
    call: (team: BoardConfig, local: Partial<BoardConfig>) => mergeBoardConfigs(team, local),
    inputs: ([
      [board({ later: 1 }), {}],
      [board(), { version: 9, later: 1, profiles: [], prompts: [], columns: [] }],
      [board(), { columns: 'text' }],
      [board({}, 'text'), { columns: [{ name: 'Mine' }] }],
      [board({}, [{ name: 'A' }, null]), { columns: [{ name: 'Mine' }] }],
      [board(), { columns: [null, { id: 'b', color: 'x', name: 'B' }, { id: 'a', description: null }, { id: 'a', color: 'second' }] }],
      [board(), { columns: [{ id: 'gone' }, { name: 'Mine' }, { id: 'mine', name: 'With id' }, { id: '', name: 'B' }, { id: 'a' }] }],
      [board({}, [{ id: 'a', name: 'A' }, { id: 'd', name: 'Done', role: 'done' }, { name: 'After' }]), { columns: [{ name: 'Mine' }, { name: 'Mine too' }] }],
      [board({}, [{ id: 'a', name: 'A' }]), { columns: [{ id: 'a', role: 'done' }, { name: 'Mine' }] }],
      // A renamed column, and what names it.
      [
        board({}, [
          { id: 'a', name: 'A', planExitTarget: 'A', automations: pointers },
          { id: 'b', name: 'B', planExitTarget: 'A', automations: pointers },
          { id: 'c', name: 'C', planExitTarget: 'B', automations: pointers },
          { id: 'd', name: 'D', planExitTarget: 5, automations: 'text' },
        ]),
        {
          columns: [
            { id: 'a', name: 'My A' },
            { id: 'b', planExitTarget: 'A', autoCommandMode: 'deferred' },
            { id: 'd', name: 'D', automations: { onTurnEnd: [move({ targetColumn: 'A' })] } },
          ],
        },
      ],
      [board({}, [{ id: 'a', name: 'A' }, { id: 'b', name: 'B', planExitTarget: 'A' }]), { columns: [{ id: 'a', name: 5 }, { id: 'b', name: 'A' }] }],
      // The other lists.
      [board({ actions: [{ id: 'x', name: 'X' }, { name: 'No id' }] }), { actions: [{ id: 'x', name: 'Mine' }, { name: 'New' }, null, { id: 'y' }, { id: 'y', name: 'Twice' }] }],
      [board({ actions: null, shortcuts: 'text', transitions: [null] }), { actions: [{ id: 'x' }], shortcuts: [{ id: 'x' }], transitions: [{ from: 'A', to: 'B' }] }],
      [
        board({ transitions: [{ from: 'A', to: 'B', actions: ['x'] }, { from: '*', to: 'B', actions: [] }] }),
        { transitions: [{ from: 'A', to: 'B', actions: ['y'] }, { from: 'B', to: 'A', actions: [] }, { actions: [] }, { actions: ['z'] }] },
      ],
      [board({ shortcuts: [{ id: 's', label: 'S' }], serve: { command: 'a', url: 'b' } }), { shortcuts: [{ id: 's', label: 'Mine' }, { label: 'New' }], defaultBaseBranch: '', stopScript: null, serve: null }],
      [board({ defaultBaseBranch: 'main', stopScript: 'x' }), { defaultBaseBranch: 'develop' }],
    ] as Json[][]) as unknown as [BoardConfig, Partial<BoardConfig>][],
  },

  'board-content-matches': {
    call: (existing: string, config: Partial<BoardConfig>) => {
      const { matches, contentHash } = contentMatchesRaw(existing, config);
      return [matches, contentHash];
    },
    inputs: [
      ['{"version":1,"columns":[]}', { version: 1, columns: [], _modifiedBy: 'me' }],
      ['{"version":1,"_modifiedBy":"you","columns":[]}', { version: 1, columns: [], _modifiedBy: 'me' }],
      ['{"columns":[],"version":1}', { version: 1, columns: [] }],
      ['{"version":1.0,"columns":[]}', { version: 1, columns: [] }],
      ['\uFEFF{"version":1,"columns":[]}', { version: 1, columns: [] }],
      ['{"version":1,', { version: 1, columns: [] }],
      ['', {}],
      ['é ☃', {}],
    ] as [string, Partial<BoardConfig>][],
  },

  'board-serialize': {
    platform: 'linux' as const,
    call: (value: Json) => {
      const hash = atomicWriteJson('/repo/kangentic.json', value);
      return [fs.readFileSync('/repo/kangentic.json', 'utf-8'), hash];
    },
    files: { '/repo/.keep': '' },
    inputs: [[{}], [{ version: 1, columns: [], 10: 'ten', 2: 'two', deep: { list: [{}, [], null, 1.5, 1e21] }, text: 'é ☃ \u2028 "quoted" \\ \n' }]],
  },

  'board-fingerprint': {
    call: (hostname: string, username: string) => {
      Object.assign(os, { hostname: () => hostname, userInfo: () => ({ username }) });
      return computeFingerprint();
    },
    inputs: [['desk', 'dev'], ['', ''], ['Bürö', '用户']],
  },

  'board-unreadable-error': {
    call: (file: string, reason: string, newerFormat: boolean) => new BoardConfigUnreadableError(file, reason, { newerFormat }).message,
    inputs: [['kangentic.json', 'Why.', false], ['kangentic.local.json', 'Why.', true]] as [string, string, boolean][],
  },

  'board-priority-levels': {
    call: (kind: string, levels: string[] | null, project: string | null) => {
      setBoardPriorityLevelLookup(kind === 'none' ? null : () => {
        if (kind === 'fails') throw new Error('no database');
        return levels?.map((label) => ({ label })) ?? null;
      });
      return boardPriorityLevels(project).map((level) => level.label);
    },
    inputs: [['none', null, 'p'], ['fails', null, 'p'], ['answers', null, 'p'], ['answers', [], 'p'], ['answers', ['Low', 'High'], 'p'], ['answers', ['Low'], null], ['answers', ['Low'], '']] as [string, string[] | null, string | null][],
  },

  'board-prune-profiles': {
    call: (profiles: BoardProfile[], columnId: string, columnName: string) => {
      let written: BoardProfile[] | null = null;
      const pruned = pruneDeletedColumnFromProfiles({ getBoardProfiles: () => profiles, setBoardProfiles: (next) => { written = next; } }, { columnId, columnName });
      return [pruned, written];
    },
    inputs: ([
      [[], 'gone', 'Gone'],
      [[{ id: 'p', name: 'P', columns: { stays: {} } }], 'gone', 'Gone'],
      [[{ id: 'p', name: 'P', columns: { gone: { autoSpawn: true }, stays: { later: 1, planExitTarget: ' GONE ', autoSpawn: false }, other: { planExitTarget: 'Stays' }, junk: null, text: 'x', list: [] }, later: 1 }, { id: 'q', name: 'Q' }], 'gone', 'Gone'],
      [[{ id: 'p', columns: { a: { planExitTarget: 'gone' } }, name: 'After' }, { id: 'q', name: 'Q', columns: null }], 'x', ' gone '],
      [[{ id: 'p', name: 'P', columns: [{ later: 1 }, { planExitTarget: 'Gone', autoSpawn: true }] }, { id: 'q', name: 'Q', columns: ['a', 'b'] }], '1', 'Gone'],
      [[{ id: 'p', name: 'P', columns: 'text' }, { id: 'q', name: 'Q', columns: 5 }, { id: 'r', name: 'R', columns: [{ planExitTarget: 'Gone' }] }], '1', 'Gone'],
    ] as Json[][]) as unknown as [BoardProfile[], string, string][],
  },

  'board-column-automations': {
    call: (file: Json, version: Json) => {
      const levels = [{ label: 'None' }, { label: 'Low' }, { label: 'High' }];
      const plan = planColumnAutomations(file as BoardColumnConfig, { formatVersion: version, priorityLevels: levels });
      return [plan.keepExisting, plan.warnings, sorted(plan.rows), fileHoldsUnreadableAutomations([null, file], version, levels)];
    },
    inputs: rowInputs.flatMap((file) => versions.map((version) => [file, version])),
  },
};
