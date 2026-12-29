/** The columns and the profiles while the board manager edits them, and what a save sends. */
import {
  buildCreateInput,
  buildUpdateInput,
  carryUnmappedEntryKeys,
  diffStrategyAgainstBase,
  foldProfileOverDraft,
  getReorderedColumnIds,
  isDirty,
  isNewDraftId,
  isOrderChanged,
  overviewValueChanged,
  planExitChoices,
  profileSetsField,
  reconcileLaneOrder,
} from '../../../../../../../src/renderer/components/dialogs/BoardManagerDialog';
import type { BoardProfile, BoardProfileEntry, Swimlane } from '../../../../../../../src/shared/types';

const lane = (id: string, position: number, overrides: Partial<Swimlane> = {}): Swimlane => ({
  id, name: id, description: null, role: null, position, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false,
  permission_mode: null, auto_spawn: true, auto_command: null, auto_command_mode: 'immediate',
  first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null,
  plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null, handoff_context: false,
  session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: '2026-01-01T00:00:00.000Z', ...overrides,
});
const byId = (lanes: Swimlane[]): Record<string, Swimlane> => Object.fromEntries(lanes.map((one) => [one.id, one]));

const todo = lane('todo', 0, { role: 'todo', icon: 'layers' });
const plan = lane('plan', 1, { permission_mode: 'plan', plan_exit_target_id: 'work', plan_approval: 'automatic', color: '#8b5cf6' });
const work = lane('work', 2, { model_override: 'claude-opus-5', effort_override: 'high', permission_mode: 'auto' });
const review = lane('review', 3, { icon: 'eye' });
const done = lane('done', 4, { role: 'done' });
const board = [todo, plan, work, review, done];
const old = lane('old', 5, { role: 'planning' as never });

const full: BoardProfileEntry = {
  agentOverride: 'codex', modelOverride: 'gpt-5', effortOverride: 'low', permissionMode: 'plan', autoCommand: '/review', autoCommandMode: 'deferred',
  autoSpawn: false, handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new', planExitTarget: 'Merge',
};
const cleared: BoardProfileEntry = { agentOverride: null, modelOverride: null, effortOverride: null, permissionMode: null, autoCommand: null };
const profile = (columns: BoardProfile['columns']): BoardProfile => ({ id: 'p1', name: 'Heavy', columns });
const profiles = [null, profile({}), profile({ work: full }), profile({ work: cleared }), profile({ work: { modelOverride: 'claude-haiku-4-5' }, plan: {} })];
const fields: (keyof BoardProfileEntry)[] = [
  'agentOverride', 'modelOverride', 'effortOverride', 'permissionMode', 'autoCommand', 'autoCommandMode', 'autoSpawn', 'handoffContext', 'sessionTarget', 'sessionSpawnStrategy',
];

const orders = [
  [], ['todo', 'plan', 'work', 'review', 'done'], ['todo', 'work', 'plan', 'review', 'done'], ['todo', 'plan', 'new:1', 'work', 'new:2', 'review', 'done'],
  ['todo', 'work', 'gone', 'new:2', 'done', 'new:1'], ['todo', 'review', 'done'], ['new:1'],
];
const stores = [board, [...board].reverse(), board.filter(({ id }) => id !== 'review'), board.filter(({ id }) => id !== 'done'), [todo, lane('late', 1), lane('later', 1), done], []];
const staged = [[], ['review'], ['plan', 'review'], ['done']];

const filter = { priorities: { with: [3], without: [] }, labels: { with: [' bug ', ''], without: [] } };
const written = lane('written', 2, {
  name: '  Written  ', description: '  What it is for ', auto_command: ' /go ', first_message: ' Hello ', first_message_filter: filter, first_message_condition: ' Clean ',
  model_override: ' opus ', agent_override: 'codex', effort_override: 'low', max_agents: 2, handoff_context: true, session_target: 'isolated',
});
const blank = lane('blank', 2, {
  description: '   ', auto_command: '', first_message: '  ', first_message_condition: '  ', model_override: '  ', agent_override: '', effort_override: '', plan_exit_target_id: '',
  first_message_filter: { priorities: { with: [], without: [] }, labels: { with: [], without: [] } }, permission_mode: 'plan',
});
/** The type of the port has these fields in another order. The core reads each by its name. */
const byName = (input: object) => Object.fromEntries(Object.entries(input).sort(([left], [right]) => (left < right ? -1 : 1)));
const drafts = [
  ...board, old, written, blank, { ...written, permission_mode: 'plan' as const, plan_exit_target_id: 'done' },
  // A strategy the dialog does not offer, as a file may hold it: a save keeps it.
  lane('kept', 2, { session_spawn_strategy: 'always_spawn_new' }),
];

export default {
  'column-new-id': { call: isNewDraftId, inputs: [['new:1'], ['work'], ['renew:1'], ['']] },
  'column-plan-exits': {
    call: (order: string[], lanes: Swimlane[], column: Swimlane, newIds: string[]) => planExitChoices(order, byId(lanes), column, new Set(newIds)),
    inputs: [plan, work, done, { ...plan, plan_exit_target_id: 'done' }, lane('new:1', 0)].flatMap((column) => [['new:1', 'new:2'], []].flatMap((newIds) => [orders[1], orders[3], orders[4]].map((order): [string[], Swimlane[], Swimlane, string[]] => [order, [...board, lane('new:1', 0), lane('new:2', 0)], column, newIds]))),
  },
  'profile-folded': {
    call: (base: Swimlane, over: BoardProfile | null) => foldProfileOverDraft(base, over),
    inputs: [work, plan].flatMap((base) => profiles.map((over): [Swimlane, BoardProfile | null] => [base, over])),
  },
  'profile-sets': { call: profileSetsField, inputs: profiles.flatMap((over) => fields.map((field): [BoardProfile | null, string, keyof BoardProfileEntry] => [over, 'work', field])) },
  'profile-chip': {
    call: overviewValueChanged,
    inputs: profiles.flatMap((over) => [true, false].map((pins): [BoardProfile | null, string, keyof BoardProfileEntry, boolean] => [over, 'work', 'modelOverride', pins])),
  },
  'profile-diff': {
    call: diffStrategyAgainstBase,
    inputs: [
      ...profiles.map((over): [Swimlane, Swimlane] => [foldProfileOverDraft(work, over)!, work]),
      [work, lane('work', 2)], [lane('work', 2, { name: 'Other', color: '#000000' }), lane('work', 2)], [lane('work', 2, { auto_command: '' }), lane('work', 2)],
    ] as [Swimlane, Swimlane][],
  },
  'profile-carried': { call: (entry: BoardProfileEntry | null) => carryUnmappedEntryKeys(entry ?? undefined), inputs: [[null], [{}], [full], [cleared]] as [BoardProfileEntry | null][] },
  // What an edit that ends where it began stores, as text: `mergedEntry` of the dialog's `updateActive`.
  'profile-edited': {
    call: (base: Swimlane, text: string) => {
      const stored = JSON.parse(text) as BoardProfileEntry;
      const folded = foldProfileOverDraft(base, { id: 'p', name: 'P', columns: { [base.id]: stored } })!;
      return JSON.stringify({ ...carryUnmappedEntryKeys(stored), ...diffStrategyAgainstBase(folded, base) });
    },
    inputs: [
      '{"modelOverride":"big","effortOverride":"xhigh"}', '{"effortOverride":"xhigh","modelOverride":"big"}',
      '{"planExitTarget":"Done","modelOverride":"big"}', '{"modelOverride":"big","planExitTarget":"Done"}',
      '{"autoCommand":"/x","permissionMode":"plan"}', '{"planExitTarget":"Done"}', '{}',
    ].map((text): [Swimlane, string] => [work, text]),
  },
  'column-dirty': {
    call: (draft: Swimlane, original: Swimlane | null) => isDirty(draft, original ?? undefined),
    inputs: [[work, null], [work, work], [{ ...work, name: 'Works' }, work], [{ ...work, max_agents: 1 }, work], [{ ...written, first_message_filter: null }, written]] as [Swimlane, Swimlane | null][],
  },
  'column-order': {
    call: (previous: string[], lanes: Swimlane[], local: boolean, ids: string[]) => reconcileLaneOrder(previous, lanes, local, new Set(ids)),
    inputs: orders.flatMap((order) => stores.flatMap((lanes) => [true, false].flatMap((local) => staged.map((ids): [string[], Swimlane[], boolean, string[]] => [order, lanes, local, ids])))),
  },
  'column-reordered': {
    call: (order: string[], lanes: Swimlane[], ids: string[]) => [[...getReorderedColumnIds(order, byId(lanes), new Set(ids))], isOrderChanged(order, byId(lanes), new Set(ids))],
    inputs: [...orders, ['todo', 'work', 'plan', 'done']].flatMap((order) => stores.slice(0, 5).flatMap((lanes) => staged.map((ids): [string[], Swimlane[], string[]] => [order, lanes, ids]))),
  },
  'column-update': { call: (draft: Swimlane, original: Swimlane) => byName(buildUpdateInput(draft, original)), inputs: [
    ...drafts.map((draft): [Swimlane, Swimlane] => [draft, draft]),
    // The role of the original decides what is sent.
    [written, { ...written, role: 'todo' }], [{ ...written, role: 'todo' }, written], [{ ...written, role: 'done' }, written], [plan, { ...plan, role: 'done' }],
  ] as [Swimlane, Swimlane][] },
  'column-create': { call: buildCreateInput, inputs: drafts.map((draft): [Swimlane] => [draft]) },
};
