/** The automations of the columns while the board manager edits them. */
import {
  appendRow,
  automationCounts,
  canRunRow,
  copyAutomation,
  countAutomationChanges,
  describeAutomationChanges,
  describeDraft,
  detectTemplateVariableTrigger,
  dirtyColumnIds,
  draftConditionKinds,
  draftsByColumn,
  dropIndexFor,
  findEmptyName,
  findNameConflict,
  formatHeaderLines,
  isColumnDirty,
  isUnsaved,
  makeNewAutomation,
  moveRow,
  normalizeDraftCondition,
  normalizeDraftMaxRuns,
  parseHeaderLines,
  parseLineList,
  pickerTypes,
  planAutomationSave,
  pruneColumnRows,
  remapDraftIds,
  removeRow,
  renameColumnsInDrafts,
  replaceRow,
  rowsFor,
  runnableAutomationCounts,
  runnableRows,
  serializeAutomation,
  setEnabled,
  spliceAtRange,
  splitTemplateSegments,
  takenNamesFor,
  TRIGGERS,
  type AutomationColumnInput,
  type AutomationDraft,
  type AutomationDraftsByColumn,
} from '../../../../../../../src/renderer/components/dialogs/board-manager/automation-drafts';
import { englishText } from '../../../../../../../src/shared/i18n/english';
import type { AutomationRunnability } from '../../../../../../../src/shared/automations/automation-manifest';
import type { AutomationTrigger, AutomationType, ColumnAutomation } from '../../../../../../../src/shared/types';

const types: AutomationType[] = ['send_message', 'run_script', 'webhook', 'notify', 'move_to_column', 'spawn_agent'];
const blankFilter = { priorities: { with: [], without: [] }, labels: { with: [], without: [] } };

const draft = (overrides: Partial<AutomationDraft> = {}): AutomationDraft => ({
  id: 'a1', name: 'Ping', type: 'webhook', trigger: 'enter', enabled: true, config: { url: 'https://example.com' },
  condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null, ...overrides,
});
const automation = (overrides: Partial<ColumnAutomation> = {}): ColumnAutomation => ({
  ...draft(), swimlane_id: 'lane-1', position: 0, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z', ...overrides,
});
const answerOf = (runnable: AutomationRunnability) => (runnable.ok ? null : englishText(runnable.reason));
/** The config's keys sorted where the port's shared type has another order than the original. */
const sorted = <Row extends { type: string; config: object }>(row: Row): Row => (!['webhook', 'notify', 'move_to_column'].includes(row.type) ? row : { ...row, config: Object.fromEntries(Object.entries(row.config).sort(([left], [right]) => (left < right ? -1 : 1))) });
const ids = (rows: AutomationDraft[]) => rows.map((row) => row.id);

const five = [
  draft({ id: 'a1', name: 'One' }), draft({ id: 'a2', name: 'Two' }), draft({ id: 'a3', name: 'Three' }),
  draft({ id: 't1', name: 'Hand off', type: 'move_to_column', trigger: 'turn_end', config: { targetColumn: 'Testing' } }),
  draft({ id: 'x1', name: 'Out', trigger: 'exit' }),
];
const everyRow = types.flatMap((type) => TRIGGERS.map((trigger) => draft({ id: `${type} ${trigger}`, type, trigger })))
  .concat([
    draft({ id: 'off', enabled: false }),
    draft({ id: 'user text', trigger: 'turn_end', final_line: '*signed off*', text_match_source: 'user' }),
    draft({ id: 'user text on enter', final_line: '*signed off*', text_match_source: 'user' }),
    draft({ id: 'agent text', trigger: 'turn_end', final_line: 'Done' }),
  ]);
const columns: AutomationColumnInput[] = [
  { auto_spawn: true, role: null },
  { auto_spawn: false, role: null },
  { auto_spawn: false, role: 'todo' },
  { auto_spawn: true, role: 'done' },
  { auto_spawn: true, role: null, reportsTurnEnd: false, reportsUserMessages: false },
  { auto_spawn: true, role: null, reportsTurnEnd: true, reportsUserMessages: false },
  { auto_spawn: true, role: null, reportsTurnEnd: true, reportsUserMessages: true },
];

const lane = (...rows: AutomationDraft[]): AutomationDraftsByColumn => ({ 'lane-1': rows });
const movesTo = (id: string, targetColumn: string) => draft({ id, type: 'move_to_column', trigger: 'turn_end', config: { targetColumn } });
const script = (config: AutomationDraft['config']) => draft({ type: 'run_script', config });
const saves: Array<[AutomationDraftsByColumn, AutomationDraftsByColumn]> = [
  [{}, {}],
  [{}, { 'lane-1': [] }],
  [{ 'lane-1': [] }, {}],
  [lane(script({ script: 'npm ci' })), lane(script({ script: 'npm ci', url: 'https://leftover.example.com' }))],
  [lane(draft()), lane(draft({ config: { url: 'https://example.com', body: '', headers: {} } }))],
  [lane(draft()), lane(draft({ config: { url: 'https://example.com', headers: { Zed: '1', Accept: '' }, method: 'PUT' } }))],
  [lane(draft({ config: { url: 'u', headers: { A: '1', B: '2' } } })), lane(draft({ config: { url: 'u', headers: { B: '2', A: '1' } } }))],
  [lane(draft()), lane(draft({ name: ' \u00a0Ping  ' }))],
  [lane(draft(), draft({ id: 'a2', name: 'Two' })), lane(draft({ id: 'a2', name: 'Two' }), draft())],
  // Rows that differ in their id alone read as the same.
  [lane(draft()), lane(draft({ id: 'a2' }))],
  [lane(draft()), lane(draft({ enabled: false }))],
  [lane(draft()), lane(draft({ trigger: 'exit' }))],
  [lane(draft()), lane(draft(), draft({ id: 'new:1', name: 'Second' }))],
  [lane(draft()), lane(draft(), draft({ id: 'new:1', name: 'Second' }), draft({ id: 'new:2', name: 'Third' }))],
  [lane(draft(), draft({ id: 'a2' })), lane()],
  [lane(draft()), { 'lane-2': [draft({ id: 'a2' })] }],
  [{ 'lane-2': [draft()], 'lane-1': [draft()] }, { 'lane-3': [draft()], 'lane-1': [draft({ name: 'Renamed' })], 'lane-2': [draft()] }],
  [lane(draft({ trigger: 'turn_end', final_line: 'Verdict: Ready' })), lane(draft({ trigger: 'turn_end', final_line: ' Verdict: Ready \n\n', condition: '  ' }))],
  [lane(draft({ trigger: 'turn_end', final_line: 'Verdict: Ready' })), lane(draft({ trigger: 'turn_end', final_line: 'Verdict: *', text_match_source: 'user', condition: ' The review is clean ' }))],
  [lane(draft()), lane(draft({ final_line: 'Verdict: Ready', text_match_source: 'user' }))],
  [lane(draft()), lane(draft({ filter: blankFilter, max_runs: 0 }))],
  [lane(draft()), lane(draft({ filter: { priorities: { with: [3, 1, 3], without: [] }, labels: { with: [' bug ', ''], without: ['x'] } }, max_runs: 2.9 }))],
  [lane(draft({ type: 'spawn_agent', config: { agent: 'claude', promptTemplate: '{{title}}', nonInteractive: false } })), lane(draft({ type: 'spawn_agent', config: { agent: 'claude' } }))],
  [lane(script({ script: 'a', timeoutMinutes: 10 })), lane(script({ script: 'a', timeoutMinutes: 2.5, workingDir: 'project' }))],
];

const texts = ['', '   ', 'Ping', ' ping ', 'PING', 'Two', 'Fresh', 'STRASSE', 'stra\u00dfe'];
const fields = [
  '', 'plain', '{{title}}', '{{title}}{{taskId}}', 'Fix {{title}} now', 'a {{ b', '{{a b}} {{c}}', '{{{title}}}', '\ud83d\ude00 {{title}} \ud83d\ude00', '{{t\u00eftel}}', '{{}}',
  'echo "{{fromCol', '{{title}} and {{tas', '{{title', '{title}}', '{{ti\u00a0tle}}', '{{ti-tle}}', '{{title}', 'x{{\ntitle', '\ud83d\ude00{{ti',
];

export default {
  // The dialog asks which columns are dirty in its first drawing. Only a newer version writes an unknown type.
  'automation-unknown-type': {
    call: (automations: ColumnAutomation[]) => dirtyColumnIds(draftsByColumn(automations), draftsByColumn(automations)),
    inputs: [[[]], [[automation()]], [[automation(), automation({ id: 'a2', type: 'later_type' as AutomationType })]]],
  },
  'drafts-by-column': {
    call: (automations: ColumnAutomation[]) => Object.entries(draftsByColumn(automations)).map(([columnId, drafts]) => [columnId, drafts, drafts.map(describeDraft)]),
    inputs: [
      [[
        automation({ id: 'a1', trigger: 'exit' }), automation({ id: 'b1', swimlane_id: 'lane-2' }), automation({ id: 'a2' }), automation({ id: 'a3', trigger: 'turn_end' }), automation({ id: 'a4' }),
      ]],
      [[automation({ filter: blankFilter, max_runs: 3, condition: 'Tests pass', final_line: 'Done', text_match_source: 'user' })]],
      [[automation({ filter: { priorities: { with: [2, 1], without: [] }, labels: { with: [], without: [' a '] } }, config: {} })]],
      [[]],
    ],
  },
  'new-automation': {
    call: (type: AutomationType, trigger: AutomationTrigger) => {
      const { id, ...rest } = makeNewAutomation(type, trigger);
      return { rest: sorted(rest), isUnsaved: isUnsaved({ id, ...rest }), hasUuid: id.length === 'new:'.length + 36 };
    },
    inputs: types.flatMap((type) => (['enter', 'exit'] as const).map((trigger): [AutomationType, AutomationTrigger] => [type, trigger])),
  },
  'copy-automation': {
    call: (source: AutomationDraft, trigger: AutomationTrigger, taken: string[]) => {
      const { id, ...rest } = copyAutomation(source, trigger, taken);
      return { rest, isUnsaved: isUnsaved({ id, ...rest }) };
    },
    inputs: ([
      ['Ping', ['Ping']], ['Ping', ['Other']], [' Ping ', ['ping', 'PING (2) ', 'ping (4)']], ['  ', []], ['', ['automation']], ['\u00c4 (2)', ['\u00e4 (2)']],
    ] as Array<[string, string[]]>).map(([name, taken]): [AutomationDraft, AutomationTrigger, string[]] => [
      draft({ name, enabled: false, trigger: 'turn_end', condition: 'c', final_line: 'l', text_match_source: 'user', max_runs: 2 }), 'exit', taken,
    ]),
  },
  'automation-rows': {
    call: (id: string, trigger: AutomationTrigger, index: number, overId: string | null) => ({
      moved: moveRow(five, id, trigger, index).map((row) => [row.id, row.trigger]),
      dropIndex: dropIndexFor(five, trigger, overId),
      group: ids(rowsFor(five, trigger)),
      removed: ids(removeRow(five, id)),
      replaced: replaceRow(five, draft({ id, name: 'Replaced' })).map((row) => row.name),
      off: setEnabled(five, id, false).map((row) => row.enabled),
      appended: ids(appendRow(five, draft({ id }))),
      takenNames: [takenNamesFor(five, id), takenNamesFor(five)],
    }),
    inputs: ['a1', 'a2', 't1', 'x1', 'none'].flatMap((id) => TRIGGERS.flatMap((trigger) => ([[0, null], [1, 'a2'], [2, 'x1'], [99, 'none']] as const).map(
      ([index, over]): [string, AutomationTrigger, number, string | null] => [id, trigger, index, over],
    ))),
  },
  'automation-names': {
    call: (names: string[], name: string) => {
      const rows = names.map((rowName, index) => draft({ id: `a${index}`, name: rowName }));
      return { conflict: findNameConflict(rows, name), exceptFirst: findNameConflict(rows, name, 'a0'), empty: findEmptyName(rows)?.id ?? null };
    },
    inputs: [['Ping', 'Two', 'Stra\u00dfe'], [' Ping', 'ping '], ['Ping', ' \u00a0'], []].flatMap((names) => texts.map((name): [string[], string] => [names, name])),
  },
  'automations-that-run': {
    call: (column: AutomationColumnInput) => ({
      reasons: everyRow.map((row) => [row.id, answerOf(canRunRow(row, column))]),
      counts: automationCounts(everyRow),
      runnable: runnableAutomationCounts(everyRow, column),
      rows: TRIGGERS.map((trigger) => ids(runnableRows(everyRow, column, trigger))),
      picker: TRIGGERS.map((trigger) => pickerTypes(column, trigger).map(({ type, runnable }) => [type, answerOf(runnable)])),
    }),
    inputs: columns.map((column): [AutomationColumnInput] => [column]),
  },
  'automation-save': {
    call: (originals: AutomationDraftsByColumn, drafts: AutomationDraftsByColumn) => ({
      dirty: dirtyColumnIds(originals, drafts),
      firstIsDirty: isColumnDirty(originals['lane-1'], drafts['lane-1']),
      count: countAutomationChanges(originals, drafts),
      lines: describeAutomationChanges(originals, drafts, (columnId) => `Column ${columnId}`),
      plan: planAutomationSave(originals, drafts).map(({ columnId, automations }) => ({ columnId, automations: automations.map(sorted) })),
      serialized: Object.values(drafts).flat().map(serializeAutomation),
      kinds: Object.values(drafts).flat().map((row) => draftConditionKinds(row)),
    }),
    inputs: saves,
  },
  'automation-guards': {
    call: (condition: string | null, maxRuns: number | null) => [normalizeDraftCondition(condition), normalizeDraftMaxRuns(maxRuns)],
    inputs: [[null, null], ['', 0], ['  ', 1], [' a ', 1.99], ['a\nb', 0.5], ['x', -3], ['x', 1e6]] as Array<[string | null, number | null]>,
  },
  'automation-column-renames': {
    call: (drafts: AutomationDraftsByColumn, renames: Array<{ oldName: string; newName: string }>) => {
      const renamed = renameColumnsInDrafts(drafts, renames);
      return { rows: Object.values(renamed).flat(), same: renamed === drafts };
    },
    inputs: ([
      [['Testing', 'Merge'], [['Testing', 'Verify']]],
      [['Review', 'Verify'], [['Review', 'Verify'], ['Verify', 'Ship']]],
      [['Review', 'Verify'], [['Verify', 'Ship'], ['Review', 'Verify']]],
      [['Planning', 'Testing'], [['Planning', 'Testing'], ['Testing', 'Planning']]],
      [['testing', '  TESTING  ', 'Testing'], [['  tESTing ', '  Verify  ']]],
      [['Testing'], []],
      [['Testing'], [['Planning', 'Verify']]],
      [['Verify'], [['Verify', 'Verify']]],
      [['Testing'], [['Testing', 'One'], ['testing', 'Two']]],
      [[''], [['', 'Named']]],
    ] as Array<[string[], Array<[string, string]>]>).map(([targets, renames]): [AutomationDraftsByColumn, Array<{ oldName: string; newName: string }>] => [
      { 'lane-1': targets.map((target, index) => movesTo(`m${index}`, target)), 'lane-2': [draft({ config: { url: 'Testing' } }), draft({ type: 'move_to_column', trigger: 'turn_end', config: {} })] },
      renames.map(([oldName, newName]) => ({ oldName, newName })),
    ]),
  },
  'automation-column-ids': {
    call: (from: string, to: string) => {
      const drafts = { 'new:1': [draft()], 'lane-2': [draft({ id: 'a2' })] };
      const shown = (lists: AutomationDraftsByColumn) => Object.entries(lists).map(([columnId, rows]) => [columnId, ids(rows)]);
      return { remapped: shown(remapDraftIds(drafts, from, to)), pruned: shown(pruneColumnRows(drafts, from)) };
    },
    inputs: [['new:1', 'lane-1'], ['new:1', 'lane-2'], ['new:1', 'new:1'], ['none', 'lane-1']],
  },
  'splice-at-range': {
    call: spliceAtRange,
    inputs: [['Fix  now', 4, 4, '{{title}}'], ['Fix it now', 4, 6, '{{title}}'], ['', 0, 0, 'a'], ['ab', 5, 9, 'c'], ['\ud83d\ude00a', 2, 3, '\ud83d\ude00'], ['abc', 2, 1, 'x']] as Array<[string, number, number, string]>,
  },
  'split-template-segments': { call: splitTemplateSegments, inputs: fields.map((value): [string] => [value]) },
  'template-variable-trigger': {
    call: (value: string) => Array.from({ length: value.length + 2 }, (_, caret) => detectTemplateVariableTrigger(value, caret)).concat([detectTemplateVariableTrigger(value, 0, 1)]),
    inputs: fields.map((value): [string] => [value]),
  },
  'header-lines': {
    call: (value: string) => ({ lines: parseLineList(value), headers: Object.entries(parseHeaderLines(value)), text: formatHeaderLines(parseHeaderLines(value)) }),
    inputs: [[''], ['X-Token: abc\nAccept:  text/html  '], [' A:1\r\n\n  : none\nnone\nB:\nA:2:3 '], ['\u00a0Name\u00a0:\u00a0Value'],
      // An object has its whole numbers first, and `__proto__` is no key of it.
      ['B: 1\n10: ten\n2: two\n__proto__: x\n01: one\n4294967295: past the last index\n10: again']],
  },
};
