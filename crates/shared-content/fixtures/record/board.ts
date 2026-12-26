import type { MessageDescriptor } from '@lingui/core';
import { pruneProfileReferencesForColumn } from '../../../../src/shared/board/board-profile-references';
import {
  BOARD_PROMPT_IDENTIFIER,
  BOARD_PROMPT_MESSAGE_MAX_CHARS,
  BOARD_PROMPT_NAME_MAX_CHARS,
  DEFAULT_BOARD_PROMPT_ICON,
  PROMPT_STARTERS,
  PROMPT_STARTER_IDS,
  applyBoardPromptChange,
  boardPromptNameKey,
  isBoardPromptChange,
  isValidBoardPromptBody,
  isValidBoardPromptName,
  normalizeBoardPromptEntries,
  removedPromptStarters,
  resolveBoardPrompts,
  starterIdOfPrompt,
  starterPromptId,
} from '../../../../src/shared/board/board-prompts';
import type {
  BoardPromptChange,
  BoardPromptFiles,
  BoardPromptInput,
  OwnPromptEntry,
} from '../../../../src/shared/board/board-prompts';
import { legacyLibraryToEntries, normalizeLegacyBoardPromptLibrary } from '../../../../src/shared/board/board-prompts-legacy';
import { resolveResizeTarget } from '../../../../src/shared/board/image-fidelity';
import { HEX_LABEL_COLOR, LABEL_PALETTE, describeLabelPalette } from '../../../../src/shared/board/label-palette';
import { boardLabelUsage, tallyLabelUsage } from '../../../../src/shared/board/label-usage';
import { restoredLaneOrder } from '../../../../src/shared/board/restore-lane-order';
import { taskDescriptionOverage, taskDescriptionRefusal } from '../../../../src/shared/board/task-description-limit';
import { MOVED_BY_A_PERSON, isMoveByAPerson } from '../../../../src/shared/board/task-move-origin';
import { matchesTicketPrefix, parseTicketQuery } from '../../../../src/shared/board/ticket-query';
import { englishText } from '../../../../src/shared/i18n/english';
import type { BoardProfile, TaskMoveRecordOrigin } from '../../../../src/shared/types';
import { constant, each } from './shared';

const text = (message: MessageDescriptor) => [message.id, message.message];
const NONE: BoardPromptFiles = { team: [], local: [] };
const STARTERS = PROMPT_STARTER_IDS.map((starterId) => starterPromptId(starterId));
const shippedMessages = new Map<string, string>(PROMPT_STARTERS.map(({ id, message }) => [id, englishText(message)]));

// The Rust structs write an entry's fields in one order. The original's depends on what made the entry.
const inOrder = (entry: BoardPromptEntry): BoardPromptEntry => {
  if (isStarterEntry(entry)) {
    const { starter, name, icon, message, removed } = entry;
    return { starter, name, icon, message, removed };
  }
  const { id, name, message, icon } = entry;
  return { id, name, message, icon };
};
const older = (id: unknown, name: unknown, body: unknown, icon?: unknown) => ({ id, name, body, ...(icon === undefined ? {} : { icon }) });
const filesInOrder = ({ team, local }: BoardPromptFiles): BoardPromptFiles => ({
  team: team.map(inOrder),
  local: local.map(inOrder),
});
const own = (id: string, name = `Prompt ${id}`, message = `Body ${id}`): OwnPromptEntry => ({
  id,
  name,
  icon: DEFAULT_BOARD_PROMPT_ICON,
  message,
});
const input = (id: string, name = `Prompt ${id}`, body = `Body ${id}`, icon = DEFAULT_BOARD_PROMPT_ICON): BoardPromptInput => ({
  id,
  name,
  body,
  icon,
});
const shipped = (place: number, overrides: Partial<BoardPromptInput> = {}): BoardPromptInput => {
  const { id, name, body, icon } = resolveBoardPrompts(NONE, englishText)[place];
  return { id, name, body, icon, ...overrides };
};
const create = (prompt: BoardPromptInput, scope: 'team' | 'personal', position?: number): BoardPromptChange => ({
  kind: 'create',
  prompt,
  scope,
  ...(position === undefined ? {} : { position }),
});
const update = (prompt: BoardPromptInput, scope?: 'team' | 'personal', position?: number): BoardPromptChange => ({
  kind: 'update',
  prompt,
  ...(scope ? { scope } : {}),
  ...(position === undefined ? {} : { position }),
});
const remove = (id: string): BoardPromptChange => ({ kind: 'delete', id });
const reorder = (...ids: string[]): BoardPromptChange => ({ kind: 'reorder', ids });

// What the menu shows. The text of a starter is recorded once, in `prompt-starters`.
const menu = (files: BoardPromptFiles) => [
  resolveBoardPrompts(files, englishText).map(({ id, name, body, icon, tag, file, starterId }) => [
    id,
    `${name} | ${icon} | ${starterId && body === shippedMessages.get(starterId) ? 'shipped' : body}`,
    starterId ?? '',
    tag,
    file,
  ]),
  removedPromptStarters(files),
];

function changeAll(start: BoardPromptFiles, changes: BoardPromptChange[]) {
  let files = start;
  const steps: unknown[] = [[null, menu(files)]];
  for (const change of changes) {
    const result = applyBoardPromptChange(files, change, englishText);
    if (result.ok) files = result.files;
    steps.push([result.ok ? { ok: true, files: result.files } : result, menu(files)]);
  }
  return steps;
}

const mixed: BoardPromptFiles = {
  team: [own('t1'), { starter: 'review-backlog', name: 'Triage' }, own('t2'), { starter: 'review-board', removed: true }],
  local: [own('l1'), { starter: 'suggest-prompts' }, own('t1', 'Prompt t1 mine')],
};

const runs: [BoardPromptFiles, BoardPromptChange[]][] = [
  [NONE, [
    create(input('a'), 'team'),
    create(input('b'), 'personal'),
    create(input('c'), 'team', 1),
    create(input('d'), 'team', 0),
    create(input('e'), 'team', 99),
    create(input('f'), 'personal', 2),
    create(input('g'), 'team', 3.9),
    create(input('h'), 'team', -4),
    create(input('a', 'Another name'), 'personal'),
    create(input('starter:review-board', 'Mine'), 'team'),
    create(input('bad id', 'Bad id'), 'team'),
    create(input('i', ' prompt A '), 'personal'),
    create(input('i', 'REVIEW my board'), 'team'),
    remove('a'),
    remove('a'),
    remove('b'),
  ]],
  [NONE, [
    create(input('x', '   '), 'team'),
    create(input('x', 'Name', '\n \t'), 'team'),
    create(input('x', 'Name', '\u001b[201~'), 'team'),
    create(input('x', 'Name', 'Body', '@bad'), 'team'),
    create(input('x', ' Name ', 'Line one\n\tLine two'), 'team'),
  ]],
  [NONE, [
    update(shipped(0, { name: ' My review ' })),
    update(shipped(0, { name: 'My review', body: 'Own text', icon: 'rocket' })),
    update(shipped(0)),
    update(shipped(1), 'personal'),
    update(shipped(1), 'team'),
    update(shipped(2, { name: 'My pick' }), undefined, 1),
    update(shipped(2)),
    update(shipped(3), 'team', 1),
    remove(STARTERS[2]),
    { kind: 'add-starter', starterId: 'review-backlog' },
    { kind: 'add-starter', starterId: 'review-backlog' },
    update(shipped(0), 'personal'),
    remove(STARTERS[0]),
    update(shipped(0)),
  ]],
  [NONE, [
    create(input('a'), 'team'),
    create(input('b'), 'team'),
    create(input('p'), 'personal'),
    update(input('a', 'Prompt a', 'New body')),
    update(input('a', 'Prompt b')),
    update(input('a'), 'personal'),
    update(input('a'), 'team'),
    update(input('b'), undefined, 1),
    update(input('ghost')),
    reorder('b', 'a', 'p', ...STARTERS),
    reorder('p', ...[...STARTERS].reverse(), 'a', 'b'),
    reorder('a', 'b', 'p'),
    reorder('a', 'a', 'p', ...STARTERS),
    reorder('a', 'b', 'p', ...STARTERS.slice(1), 'ghost'),
    reorder(...STARTERS, 'a', 'b', 'p'),
  ]],
  [mixed, [
    reorder(...resolveBoardPrompts(mixed, englishText).map(({ id }) => id)),
    remove('t1'),
    { kind: 'add-starter', starterId: 'review-board' },
    { kind: 'add-starter', starterId: 'suggest-prompts' },
    update({ ...shipped(3), name: 'Suggest' }, 'team'),
    remove(STARTERS[3]),
    remove('l1'),
  ]],
  // The id of both files, which a change to it brings back to one.
  [{ team: [own('same', 'One')], local: [own('same', 'Two')] }, [update(input('same', 'Three'), 'team')]],
  [{ team: [own('same', 'One')], local: [own('same', 'Two')] }, [update(input('same', 'Three'))]],
  // A starter in both files counts once, as Personal.
  [{ team: [{ starter: 'review-board', removed: true }], local: [{ starter: 'review-board', icon: 'rocket' }] }, [remove(STARTERS[0])]],
  // Entries no change would write: they are cleaned first.
  [{ team: [own('bad id', 'Named'), own('blank', ' '), { starter: 'review-board', name: ' ', icon: '@', message: '' }], local: [own('l1'), own('l1', 'Again')] }, [create(input('n'), 'personal')]],
  // With no scope a prompt stays in the file it is in.
  [NONE, [create(input('p'), 'personal'), update(input('p', 'Prompt p', 'New body')), create(input('b'), 'team'), update(input('ghost', 'Prompt b'))]],
  [NONE, [update(shipped(1, { icon: 'rocket' }))]],
  [NONE, [update(shipped(2, { body: 'Own text' }))]],
  [NONE, [update(shipped(0, { body: `${shipped(0).body}\n` }))]],
  [NONE, [update(shipped(0, { name: ' Review my board ' }))]],
  [{ team: [{ starter: 'review-board', name: 'Team name' }], local: [{ starter: 'review-board', icon: 'rocket' }] }, []],
  [{ team: [{ starter: 'review-board', name: 'Mine' }], local: [{ starter: 'review-board', removed: true }] }, [{ kind: 'add-starter', starterId: 'review-board' }]],
];

const prompt = input('daily');
const profile = (id: string, columns: BoardProfile['columns']): BoardProfile => ({ id, name: `Profile ${id}`, columns });

export const board = {
  'prune-profile-references': {
    call: (profiles: BoardProfile[], columnId: string, columnName: string) =>
      pruneProfileReferencesForColumn(profiles, { columnId, columnName }),
    inputs: [
      [[], 'gone', 'Review'],
      [[profile('one', { gone: { modelOverride: 'opus' }, keep: { modelOverride: 'sonnet' } })], 'gone', 'Brand Review'],
      [[
        profile('one', { planning: { modelOverride: 'opus', planExitTarget: '  brand review  ' }, other: { planExitTarget: 'Executing' } }),
        profile('two', { gone: { planExitTarget: 'Brand Review' }, planning: { planExitTarget: 'BRAND REVIEW' }, last: {} }),
        profile('three', {}),
      ], 'gone', ' Brand Review'],
      [[{ ...profile('one', { gone: {} }), description: 'Kept' }], 'gone', ''],
      [[profile('one', { planning: { planExitTarget: '\ufeffReview' } })], 'gone', 'Review'],
    ],
  },
  'prompt-starters': constant([
    PROMPT_STARTERS.map(({ id, icon, name, message }) => [id, icon, [text(name), text(message)]]),
    PROMPT_STARTER_IDS,
    DEFAULT_BOARD_PROMPT_ICON,
    [BOARD_PROMPT_MESSAGE_MAX_CHARS, BOARD_PROMPT_NAME_MAX_CHARS],
  ]),
  'board-prompt-checks': {
    call: (value: string) => [
      isValidBoardPromptName(value),
      isValidBoardPromptBody(value),
      BOARD_PROMPT_IDENTIFIER.test(value),
      starterIdOfPrompt(value),
      boardPromptNameKey(value),
    ],
    inputs: each([
      '', ' ', '\ufeff', 'Name', ' Name ', 'a\tb', 'a\nb', 'a\rb', 'a\u0000b', 'a\u000bb', 'a\u000cb', 'a\u001fb', 'a\u007fb', 'a\u0085b',
      'x\n', '-lead', '_lead', '9-ok_A', 'caf\u00e9', 'a'.repeat(128), 'a'.repeat(129), `  ${'n'.repeat(80)}  `, '\u{1f600}'.repeat(40), '\u{1f600}'.repeat(41),
      'starter:review-board', 'starter:nobody', 'starter:', 'Starter:review-board', '\u0130STANBUL', '\u039f\u0394\u039f\u03a3', 'STRASSE \u1e9e', '\u0085',
    ]),
  },
  'board-prompt-lengths': {
    // A text and how often it stands there after what is ahead of it, so the recording stays small.
    call: (ahead: string, part: string, times: number) => [isValidBoardPromptName(ahead + part.repeat(times)), isValidBoardPromptBody(ahead + part.repeat(times))],
    inputs: [
      ['', 'a', 20_000], ['', 'a', 20_001], [' ', 'a', 20_000], ['', '\u00e9', 20_000], ['', '\u00e9', 20_001], ['', '\u{1f600}', 10_000], ['', '\u{1f600}', 10_001],
      ['', '\u00e9', 80], ['', '\u00e9', 81],
    ],
  },
  'normalize-board-prompt-entries': {
    call: (value: unknown) => normalizeBoardPromptEntries(value),
    inputs: each([
      null,
      {},
      'text',
      [],
      [
        { id: 'ok', name: ' Fine ', message: ' Body ' },
        { id: 'ok', name: 'Repeat id', message: 'Other' },
        { id: 'blank', name: '   ', message: 'Body' },
        { id: 'unsafe', name: 'Unsafe', message: '\u001b[201~' },
        { id: 'typed', name: 5, message: 'Body' },
        { id: 'typed', name: 'No message' },
        { starter: 'no-such-starter' },
        { starter: null, id: 'x', name: 'Null starter', message: 'Body' },
        { starter: 'review-board' },
        { starter: 'review-board', name: 'Second' },
        'a string',
        null,
        [{ id: 'nested', name: 'Nested', message: 'Body' }],
      ],
      [
        { starter: 'right-size-models', name: ' Sizes ', icon: '@bad', message: '  ', removed: 'yes' },
        { starter: 'review-backlog', name: 7, icon: 'rocket', message: ' Text ', removed: true, extra: 1 },
        { starter: 'suggest-prompts', id: 'own', name: 'Both', message: 'Kinds' },
      ],
      [
        { name: 'No id', message: 'Body' },
        { name: ' no ID ', message: 'The same id' },
        { id: 'bad id', name: 'Bad id', message: 'Body', icon: 'rocket' },
        { id: 5, name: 'A', message: 'Body', icon: 5 },
        { name: 'b', message: 'Body' },
        { name: '\u{1f600} \u00e9\u4e2d', message: 'Body' },
        { name: 'A name long enough to pass thirty-two bits', message: 'Body' },
      ],
    ]),
  },
  'older-board-prompts': {
    call: (value: unknown) => [normalizeLegacyBoardPromptLibrary(value), legacyLibraryToEntries(value)?.map(inOrder) ?? null],
    inputs: each([
      null, 7, 'text', [], {}, { actions: [] }, { custom: {}, builtIn: [], order: 'one' },
      { custom: [], order: ['built-in-plan-workflow'] },
      { custom: [older('one', 'One', 'First', 'rocket'), older('two', 'Two', 'Second', 'layers')], builtIn: { name: 'Plan work' }, order: ['two', 'built-in-plan-workflow', 'one'] },
      { custom: [older('x', '  ', 'x')] },
      { custom: [older('plan-a-workflow', 'My plan', 'Mine', 'rocket')], builtIn: { name: 'Plan work' } },
      { custom: [older('plan-a-workflow', 'One', 'a'), older('plan-a-workflow-2', 'Two', 'b')], builtIn: { icon: 'rocket' } },
      { custom: [older('a', ' A ', ' Body '), older('a', 'Again', 'Body'), older('b', 'B', 'Body', '@bad'), older('built-in-plan-workflow', 'Taken', 'Body'), older('bad id', 'C', 'Body'), older('typed', 5, 'Body'), null, 'text', [older('n', 'N', 'Body')], { id: 'c', name: 'C' }, older('d', 'D', '\u001b[201~')], order: ['c', 'b', 'b', 5, null, 'gone', 'a'] },
      { custom: [older('a', 'A', 'Body'), older('b', 'B', 'Body'), older('c', 'C', 'Body')], order: ['c'] },
      { custom: [older('a', 'A', 'Body')], order: ['gone'], builtIn: { name: ' Plan a workflow ', icon: 'workflow', body: ' ' } },
      { builtIn: { name: 'Plan a workflow', icon: 'workflow', body: 'My own text' } },
      { builtIn: { name: 5, icon: 5, body: 5 } },
      { builtIn: { name: '\u0007', icon: 'x y', body: ' Kept as it is \n' }, extra: 1 },
      { builtIn: { icon: 'rocket' }, order: ['built-in-plan-workflow', 'built-in-plan-workflow'] },
    ]),
  },
  'is-board-prompt-change': {
    call: isBoardPromptChange,
    inputs: each([
      { kind: 'create', prompt, scope: 'team' },
      { kind: 'create', prompt, scope: 'personal', position: 2 },
      { kind: 'update', prompt },
      { kind: 'update', prompt, scope: 'personal', position: 1.5 },
      { kind: 'delete', id: 'daily' },
      { kind: 'reorder', ids: ['a', 'b'] },
      { kind: 'reorder', ids: [] },
      { kind: 'add-starter', starterId: 'review-board' },
      null, 'create', 7, [], {}, { kind: 'rename' }, { kind: 5 },
      { kind: 'create', prompt },
      { kind: 'create', prompt, scope: 'local' },
      { kind: 'create', prompt: { id: 'x', name: 'X', body: 'b' }, scope: 'team' },
      { kind: 'create', prompt: { ...prompt, name: 5 }, scope: 'team' },
      { kind: 'create', prompt: [], scope: 'team' },
      { kind: 'create', scope: 'team' },
      { kind: 'create', prompt, scope: 'team', position: '2' },
      { kind: 'update', prompt, scope: 'local' },
      { kind: 'update', prompt, scope: null },
      { kind: 'update', prompt: { id: 'x' } },
      { kind: 'update' },
      { kind: 'update', prompt, position: null },
      { kind: 'delete' },
      { kind: 'delete', id: 3 },
      { kind: 'reorder' },
      { kind: 'reorder', ids: 'a,b' },
      { kind: 'reorder', ids: ['a', 2] },
      { kind: 'add-starter', starterId: 'not-a-starter' },
      { kind: 'add-starter' },
    ]),
  },
  'board-prompt-changes': { call: changeAll, inputs: runs },
  'resize-target': {
    call: (width: number, height: number, longEdge?: number) => resolveResizeTarget(width, height, longEdge ?? undefined),
    inputs: [
      [2000, 1000], [2001, 1000], [4000, 3000], [3000, 4000], [10_000, 1], [1, 10_000], [0, 10], [10, 0], [-5, 3000],
      [4001, 3001], [100, 50, 10], [25, 5, 10], [35, 5, 10], [100, 50, 0], [2000.5, 1999.5], [3, 2, 1], [4000, 1001],
    ],
  },
  'label-palette': constant([LABEL_PALETTE, describeLabelPalette()]),
  'hex-label-color': {
    call: (value: string) => HEX_LABEL_COLOR.test(value),
    inputs: each(['#6b7280', '#ABCDEF', '#abc', 'abcdef', '#abcdeg', '#abcdef0', '#abcdef\n', ' #abcdef', '', '#', '#\u00e9\u00e9\u00e9']),
  },
  'tally-label-usage': {
    call: (lists: (string[] | null)[]) => {
      const { counts, labelledItems } = tallyLabelUsage(lists);
      return [[...counts], labelledItems];
    },
    inputs: each([[], [null, []], [['b', 'a'], null, ['a', 'c', 'a'], []]]),
  },
  'board-label-usage': {
    call: (itemLabelLists: (string[] | null)[], olderLabelCounts: [string, number][], coloredLabels: string[]) => [
      ...boardLabelUsage({ itemLabelLists, olderLabelCounts, coloredLabels }),
    ],
    inputs: [
      [[], [], []],
      [[['b', 'a'], null, ['a']], [['old', 4], ['a', 2], ['old', 1]], ['red', 'a', 'red']],
    ],
  },
  'restored-lane-order': {
    call: (laneTaskIds: string[], restoredId: string, requestedIndex: number | null) =>
      restoredLaneOrder(laneTaskIds, restoredId, requestedIndex ?? undefined),
    inputs: [
      [[], 'x', 0], [[], 'x', 1], [['a', 'b', 'c'], 'x', 1], [['a', 'b', 'c'], 'x', 3], [['a', 'b', 'c'], 'x', 4], [['a', 'b', 'c'], 'x', -1],
      [['a', 'b', 'c'], 'x', 1.5], [['a', 'b', 'c'], 'x', null], [['a', 'x', 'b'], 'x', 2], [['a', 'x', 'b'], 'x', 0], [['a', 'x', 'b'], 'x', 3],
    ],
  },
  'task-description-limit': {
    // A letter and how many of it, so the recording stays small.
    call: (written: [string, number], previous: [string, number] | null) => {
      const description = written[0].repeat(written[1]);
      const before = previous && previous[0].repeat(previous[1]);
      return [taskDescriptionOverage(description, before), taskDescriptionRefusal(description, before)];
    },
    inputs: [
      [['a', 27_500], null], [['a', 27_501], null], [['\u{1f600}', 13_751], null], [['\u00e9', 27_500], null], [['a', 27_600], ['b', 27_600]],
      [['a', 27_600], ['b', 27_599]], [['a', 27_600], ['b', 30_000]], [['a', 27_600], ['b', 10]], [['a', 0], null], [['a', 40_000], null],
      [['a', 27_600], ['\u{1f600}', 13_800]],
    ],
  },
  'move-by-a-person': { call: isMoveByAPerson, inputs: each(Object.keys(MOVED_BY_A_PERSON) as TaskMoveRecordOrigin[]) },
  'ticket-query': {
    call: parseTicketQuery,
    inputs: each(['#529', ' #0529\n', '529', '#', '#52a', '# 529', '##5', '', '#\u0665', '\ufeff#7']),
  },
  'ticket-prefix': {
    call: matchesTicketPrefix,
    inputs: [[529, '5'], [529, '529'], [529, '29'], [529, '5290'], [529, ''], [0, '0']],
  },
};
