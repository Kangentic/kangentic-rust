import type { MessageDescriptor } from '@lingui/core';
import {
  AUTOMATION_VALUE_MAX,
  describeAutomationCondition,
  describeAutomationGuards,
  describeAutomationMarks,
  describeAutomationMarksInWords,
  describeAutomationSentence,
  describeFirstMessageConditionMark,
  firstLine,
  hostOf,
  textMatchRule,
  wholeFirstLine,
  wholeValue,
} from '../../../../../src/shared/automations/automation-describe';
import {
  BOARD_FILTER_SHAPE,
  TASK_FILTER_MODES,
  boardFilterUsesModes,
  hasTaskFilter,
  matchesTaskFilter,
  normalizeTaskFilter,
  priorityLevelIndex,
  remapTaskFilterPriorities,
  taskFilterFromBoard,
  taskFilterFromJson,
  taskFilterReadProblem,
  taskFilterToBoard,
  taskFilterToJson,
} from '../../../../../src/shared/automations/automation-filter';
import type { TaskFilterInput } from '../../../../../src/shared/automations/automation-filter';
import {
  AUTOMATIONS_DISABLED_REASON,
  AUTOMATION_MANIFEST,
  AUTOMATION_TRIGGERS,
  AUTOMATION_TRIGGER_FILE_KEYS,
  AUTOMATION_TRIGGER_LABELS,
  AUTOMATION_TRIGGER_PHRASES,
  DEFAULT_SCRIPT_TIMEOUT_MINUTES,
  EXIT_GROUP_BUDGET_MS,
  RESERVED_AUTOMATION_KEYS,
  RETIRED_ACTION_TYPES,
  USER_MESSAGES_UNREPORTED_REASON,
  automationMoveTargetName,
  automationMovesTask,
  canColumnOfferTrigger,
  canColumnRun,
  canTaskRunAutomations,
  canTriggerRun,
  isExitAgentRow,
  isRetiredActionType,
  stableAutomationTypes,
  systemColumnNeverRuns,
} from '../../../../../src/shared/automations/automation-manifest';
import type { AutomationField, AutomationRunnability } from '../../../../../src/shared/automations/automation-manifest';
import {
  AGENT_CONDITION_MAX_LENGTH,
  PATTERN_LINE_BREAK,
  TEXT_MATCH_EXAMPLES,
  TEXT_MATCH_MAX_PATTERNS,
  TEXT_MATCH_MAX_PATTERN_LENGTH,
  TEXT_MATCH_PLACEHOLDER,
  TEXT_MATCH_UNAVAILABLE_REASON,
  TEXT_MATCH_USER_PLACEHOLDER,
  boardConditionOf,
  conditionKindsAsStored,
  finalMatchLine,
  legacyTextMatch,
  lineMatchesPattern,
  matchFinalLine,
  matchUserMessage,
  normalizeForMatch,
  normalizeTextMatch,
  parseTextMatch,
  textMatchCanMatch,
  textMatchFileValue,
  textMatchLines,
  textMatchMatches,
  textMatchVerdict,
  unmatchablePattern,
} from '../../../../../src/shared/automations/final-line-match';
import {
  DEFAULT_FIRST_MESSAGE,
  firstMessageGuardFor,
  firstMessageTemplateFor,
  isFirstMessageReworded,
  readFirstMessageConfig,
  serializeFirstMessage,
} from '../../../../../src/shared/automations/first-message';
import type { FirstMessageFields } from '../../../../../src/shared/automations/first-message';
import { englishI18n, englishText } from '../../../../../src/shared/i18n/english';
import type { LocalizedText } from '../../../../../src/shared/i18n/text';
import { DEFAULT_PRIORITY_CONFIG } from '../../../../../src/shared/types';
import type { AutomationConfig, AutomationTaskFilter, AutomationTrigger, AutomationType, SwimlaneRole, TextMatchSource } from '../../../../../src/shared/types';
import { constant, each } from './shared';

const LEVELS = DEFAULT_PRIORITY_CONFIG;
const TYPES = Object.keys(AUTOMATION_MANIFEST) as AutomationType[];
const TRIGGERS: AutomationTrigger[] = ['enter', 'turn_end', 'exit'];

/** A message by its ID, a fixed text as it is. */
const shown = (text: LocalizedText) => (typeof text === 'string' ? text : { id: text.id });
const only = <Value, Shown>(value: Value | undefined, show: (value: Value) => Shown) => (value === undefined ? undefined : show(value));
const field = (declared: AutomationField) => ({
  key: declared.key,
  label: shown(declared.label),
  kind: declared.kind,
  escape: declared.escape,
  placeholder: only(declared.placeholder, shown),
  options: only(declared.options, (options) => options.map(({ value, label, icon, testId }) => [value, shown(label), icon ?? null, testId ?? null])),
  templateVariables: declared.templateVariables,
  hint: only(declared.hint, shown),
  min: declared.min,
  max: declared.max,
  defaultValue: declared.defaultValue,
  rows: declared.rows,
  unit: only(declared.unit, shown),
  hidden: declared.hidden,
  optional: declared.optional,
  info: only(declared.info, shown),
  unavailableOn: only(declared.unavailableOn, ({ trigger, reason }) => [trigger, reason.id]),
});
const manifest = TYPES.map((type) => {
  const { label, description, icon, status, needs, timeoutMs, retry, triggers, triggerUnavailableReason, endsGroup, systemColumnEnter, fields } =
    AUTOMATION_MANIFEST[type];
  return {
    type,
    label: label.id,
    description: description.id,
    icon,
    status,
    needsAgent: needs.includes('agent'),
    timeoutMs,
    retry: retry?.attempts ?? null,
    triggers: triggers ?? null,
    triggerUnavailableReason: triggerUnavailableReason?.id ?? null,
    endsGroup: endsGroup === true,
    systemColumnEnter: typeof systemColumnEnter === 'string' ? [systemColumnEnter, systemColumnEnter] : [systemColumnEnter.todo, systemColumnEnter.done],
    fields: fields.map(field),
  };
});
const reason = (answer: AutomationRunnability) => (answer.ok ? null : englishText(answer.reason));
const maybe = (message: MessageDescriptor | null) => message && englishText(message);

const filterOf = (priorities: number[], labels: string[], withoutPriorities: number[] = [], withoutLabels: string[] = []): AutomationTaskFilter => ({
  priorities: { with: priorities, without: withoutPriorities },
  labels: { with: labels, without: withoutLabels },
});
const filters = [
  null, {}, 'High', [], { priorities: [], labels: [] }, { priorities: [3, 1, 3], labels: [' ui ', 'bug', 'ui', '\ufeffui'] }, { priorities: [], labels: ['  ', ''] },
  { priorities: [-1, 1.5, 2, '3', null, 0, 9], labels: [5, null, 'a', ['b']] }, { priorities: [-1] }, { priorities: { with: [4], without: [3, 0] }, labels: { with: 'bug', without: ['x', ' x'] } },
  { priorities: { without: [9] }, labels: null }, { priorities: 3, labels: { without: ['bug'] } }, filterOf([4, 3], ['bug']), filterOf([], ['bug'], [], ['ui']), filterOf([], [], [1]),
  filterOf([9], []), filterOf([1, 9], []), { priorities: [1e21, 5e-324, 2.0] },
];

const boardFilters = [
  null, 'High', 5, false, ['High'], {}, { priorities: ['urgent', ' High '], labels: ['bug'] }, { priorities: ['Low', 'Critical', 'Low', ''] }, { priorities: ['High'], extra: 1 },
  { priorities: 'High' }, { priorities: null }, { labels: [1] }, { labels: 'bug' }, { priorities: [2] }, { priorities: { with: ['High'], without: ['low'] }, labels: { without: ['bug', ' bug '] } },
  { priorities: { without: ['Critical "x"\n'], with: ['\u00c9'] } }, { labels: { only: ['bug'] } }, { labels: { without: 'bug' } }, { labels: { with: [1] } }, { labels: { with: null, without: null } },
  { labels: {} }, { labels: [' '] },
];

const REWORDED = '/opsx-apply {{title}}';
const columns: Partial<FirstMessageFields>[] = [
  {}, { first_message_enabled: false }, { first_message_enabled: false, first_message: REWORDED }, { first_message: '   ' }, { first_message: '' }, { first_message: `  ${REWORDED}\n` },
  { first_message: DEFAULT_FIRST_MESSAGE }, { first_message: `  ${DEFAULT_FIRST_MESSAGE}\n` }, { first_message_condition: '   ' }, { first_message_condition: '  The task is a bug fix  ' },
  { first_message_filter: filterOf([4], [], [], ['bug']), first_message_condition: 'Is it a bug?' }, { first_message_filter: filterOf([], []) }, { first_message_filter: filterOf([9], []) },
];
const firstMessageConfigs = [
  null, 'firstMessage', [{ firstMessage: { enabled: false } }], { onEnter: [] }, { firstMessage: [{ enabled: false }] }, { firstMessage: null }, { firstMessage: 'x' }, { firstMessage: {} },
  ...[
    { enabled: 'no' }, { enabled: null }, { enabled: false, message: REWORDED }, { enabled: 0 }, { message: 42 }, { message: '  ' }, { message: DEFAULT_FIRST_MESSAGE }, { message: ` ${REWORDED} ` },
    { filter: { labels: 'bug' }, condition: 42 }, { filter: { priorities: ['Critical', 'High'] }, condition: null }, { condition: 42 }, { condition: null }, { condition: ' ' },
    { condition: ' Is it? ', filter: { priorities: ['Urgent'], labels: { without: ['bug'] } } }, { filter: null },
  ].map((firstMessage) => ({ firstMessage })),
];

const SIGN_OFF = '*signed off*\n!*not signed off*';
const lineCases: [string, string][] = [
  ['Verdict: *', 'Verdict: Blocked'], ['Verdict: *', 'The verdict: Ready'], ['* applied', 'Findings: applied'], ['*ready*', 'PR: ready to merge'], ['*', 'anything at all'], ['*', ''], ['*', '...'],
  ['', ''], ['', 'a'], ['---', '...'], ['Ready for *', 'Ready for testing'], ['Ready for *', 'Ready forever'], ['Ready for *', 'Ready for'], ['* for review', 'for review'], ['Done (all)', 'Done all'], ['a.b', 'axb'],
  ['a.b', 'a b'], ['Verdict: **', 'Verdict: Ready'], ['**ready***', 'PR: ready to merge'], ['*ready*merge', 'PR: ready to merge'], ['*merge*ready', 'PR: ready to merge'], ['ab*ba', 'aba'], ['ab*ba', 'abba'],
  ['a*b*b', 'ab'], ['a*b*b', 'abb'], ['*a*a*', 'a'], [' * ', 'x'], ['x *- y', 'x y'], ['x * y', 'x  y'], ['x * y', 'x a y'],
  ['Verdict: Ready', '  **Verdict:  Ready.**  '], ['Verdict: Ready', '\u2705\ufe0f Verdict: Ready'], ['Verdict: Ready', 'Verdict: Ready\u200b'], ['Verdict: Ready', '\ufeffVerdict: Ready'],
  ['Verdict: Ready', 'Verdict: Ready #\ufe0f\u20e3'], ['verdict ready', 'VERDICT READY'], ['\u0130', 'i\u0307'], ['\u039f\u03a3', '\u03bf\u03c2'], ['\u00e9', 'e\u0301'], ['caf\u00e9 \u4e2d\u6587', 'CAF\u00c9 \u4e2d\u6587'],
  ['\u{1f600}*', '\u{1f600}'], ['a\u{1f600}b', 'a b'], ['!wait', 'wait'], ['! wait', 'go'], ['!*', 'x'], ['!', 'x'], ['!---', 'go ahead'], ['Ready for *\n!Ready for review', 'Ready for review'],
  ['!Ready for review\nReady for *', 'Ready for testing'], ['!Ready for review\nReady for *', 'Done'], ['!a\n!b', 'c'], ['!a\n!b', 'b'], ['!---\n!b', 'c'], ['Ready\n---', '...'], [SIGN_OFF, 'not signed off'],
];
const values = [
  null, '', ' \n \n', ' Ready ', 'A\nB', 'A\rB', 'A\r\nB\nC\rD', '  A \r\n\r\n B  \n', 'Ready for *\n !  Ready for review \n\nDone', '!', '!!', '!---', '---', '---\n!A', '...\n*', 'Verdict: Ready\n!---\n...',
  'Verdict: Ready\n!Design: *', '!Ready', '!! Ready', ' ! \ufeff!Ready!', 'Ready!', '\u2028a\u2028', '! \n! ',
];

const REPLY = ['**Verification.**', '- 174 of 174 passed.', '', 'Findings: applied'].join('\n');
const finalLines: [string, string | null][] = [
  ['Findings: applied', REPLY], ['Findings: applied', `${REPLY}.`], ['Findings: applied', `${REPLY}\n\`\`\``], ['Findings: applied', `${REPLY}\n\n---\n`], ['Findings: applied', REPLY.replace(/\n/g, '\r\n')],
  ['Findings: applied', `${REPLY}   \r\n\r\n  \r\n\r`], ['Findings: applied', `${REPLY} (3 of 3)`], ['!Design: waiting on you', REPLY], ['!Findings: applied', REPLY], ['Findings: applied', null], ['Findings: applied', ''],
  // No reply is no line that a ! pattern lets through.
  ['!Design: waiting on you', null], ['!Design: waiting on you', ''], ['!Design: waiting on you', '\n```\n'],
  ['Findings: applied', '\n  \n```\n---\n'], ['x', 'x'.repeat(300)], ['x', 'x'.repeat(120)], ['x', 'x'.repeat(121)], ['*', `one\r${'\u{1f600}'.repeat(3)} two\rthree`], ['*', `${'\u00e9'.repeat(118)}\u{1f600}\u{1f600}`],
];
const userReads: [string, string[] | null, boolean, number | null][] = [
  ['*', null, false, null],
  ...[false, true].flatMap((carried): [string, string[] | null, boolean, number | null][] => [
    ['*', [], carried, null], ['!*not*', ['   ', '...'], carried, null], [SIGN_OFF, ['Design is signed off'], carried, null], [SIGN_OFF, ['not signed off'], carried, null], [SIGN_OFF, ['looks good'], carried, null],
    [SIGN_OFF, ['signed off', 'Does it need a task?'], carried, null], [SIGN_OFF, ['signed off', 'wait, not signed off', 'one more thing'], carried, null], [SIGN_OFF, ['not signed off', 'ok, signed off'], carried, null],
    [SIGN_OFF, ['looks good', 'one question'], carried, null], ['!*wait*', ['wait', 'go ahead'], carried, null], ['!*wait*', ['go ahead', 'wait'], carried, null], ['!---', ['signed off', 'go ahead'], carried, null],
    [SIGN_OFF, ['signed off', '...', 'a question'], carried, null], ['*signed off*', ['signed off'], carried, 1], ['*signed off*', ['signed off'], carried, 0], ['*signed off*', ['signed off', 'wait'], carried, 1],
    ['*signed off*', ['wait', 'signed off'], carried, 1], [SIGN_OFF, ['not signed off'], carried, 1], ['*signed off*', ['   ', 'signed off', 'wait'], carried, 2], ['*signed off*', ['   ', 'signed off', 'wait'], carried, 1],
  ]),
];

const long = `${'x'.repeat(298)} yz and more`;
const configs: [AutomationType, AutomationConfig][] = [
  ...TYPES.map((type): [AutomationType, AutomationConfig] => [type, {}]),
  ...['Review it', '  First "line"\r\nSecond line\rThird  ', '   ', '{a} <0>#</0>', long, `${'a'.repeat(298)}\u{1f600}bcd`].flatMap((value): [AutomationType, AutomationConfig][] => [
    ['send_message', { message: value, mode: 'deferred' }], ['run_script', { script: value }], ['notify', { title: value }], ['move_to_column', { targetColumn: value, message: 'x' }],
    ['spawn_agent', { promptTemplate: value }], ['webhook', { url: value }],
  ]),
  ['send_message', { command: '/legacy' }], ['send_message', { message: '', command: '/legacy' }], ['webhook', { url: 'https://hooks.example.com:8443/abc?signature=secret', method: 'PUT' }],
  ['webhook', { url: ' HTTPS://User:pw@EXAMPLE.com:443/x ', method: 'GET' }], ['webhook', { url: '{{url}}/a/long/address/that/is/no/address/at/all' }], ['webhook', { url: 'mailto:dev@example.com' }],
  ['webhook', { url: 'https://example.com', method: 'DELETE' }],
  ...['https://{{branchName}}.example.com/x', 'foo://HOST:80/x', 'http://0x7f.1/'].map((url): [AutomationType, AutomationConfig] => ['webhook', { url }]),
];

interface MarksRow {
  type: AutomationType;
  trigger: AutomationTrigger;
  config: AutomationConfig;
  condition: string | null;
  final_line: string | null;
  text_match_source?: TextMatchSource;
  filter: AutomationTaskFilter | null;
  max_runs: number | null;
}
const row = (overrides: Partial<MarksRow>): MarksRow => ({
  type: 'notify', trigger: 'turn_end', config: {}, condition: null, final_line: null, filter: null, max_runs: null, ...overrides,
});
const everything = { condition: 'The review is clean\nand   CI is green.', final_line: 'Verdict:   Ready\n!Done', filter: filterOf([3, 4], ['a  b', 'c', 'd'], [0, 9], ['ui']), max_runs: 3 };
const rows: MarksRow[] = [
  ...TRIGGERS.flatMap((trigger) => [
    row({ trigger, type: 'send_message', config: { message: 'Review', mode: 'deferred' } }),
    row({ trigger, type: 'move_to_column', config: { message: '  Fix these\r\nand these\n\nthen the tests  ' }, ...everything }),
    row({ trigger, type: 'send_message', config: { mode: 'deferred' }, ...everything, text_match_source: 'user' }),
    row({ trigger, final_line: 'Done' }),
  ]),
  row({ type: 'send_message', trigger: 'enter', config: { message: 'Review', mode: 'immediate' } }),
  row({ type: 'move_to_column', config: { message: '   ' } }),
  row({ type: 'webhook', trigger: 'exit', config: { url: 'https://example.com', body: '{"a":1}', headers: { Authorization: 'x' } } }),
  ...['', '  ', '...', 'CI is green', 'A test', 'I agree?!', 'It works. Always.', '\u00c9t\u00e9', '\n\n  Two\r\n\rlines \n', 'One.\nTwo.'].map((condition) => row({ condition })),
  ...[1, 2, 0, 1000, 1234567].map((max_runs) => row({ max_runs })),
  row({ filter: filterOf([], []) }), row({ filter: filterOf([1], []) }), row({ filter: filterOf([], ['a', 'b']) }), row({ filter: filterOf([], [], [1, 2, 3]) }),
];

export const automations = {
  'normalize-task-filter': {
    call: (filter: TaskFilterInput | null) => {
      const normalized = normalizeTaskFilter(filter);
      return [normalized, taskFilterToJson(normalized), taskFilterToBoard(normalized, LEVELS), hasTaskFilter({ filter: normalized })];
    },
    inputs: each(filters),
  },
  'matches-task-filter': {
    call: (filter: AutomationTaskFilter | null, priority: number, labels: string[] | null) => matchesTaskFilter(filter, { priority, labels }),
    inputs: [null, filterOf([3, 4], []), filterOf([], ['bug', 'ui']), filterOf([3], ['bug']), filterOf([], [], [4], ['bug', 'feature']), filterOf([], ['bug'], [], ['ui'])].flatMap((filter) =>
      [[3, ['bug']], [4, ['ui', 'other']], [0, null], [3, ['bug', 'ui']], [1, []], [3, [' bug ', 'BUG']]].map((task) => [filter, ...task]),
    ),
  },
  'task-filter-from-json': {
    call: taskFilterFromJson,
    inputs: each([
      null, '', '  ', 'not json', '[1]', 'null', '5', '"x"', '{}', '{"priorities":[3],"labels":["bug"]}', '{"labels":{"without":["bug"]}}', '{"priorities":[1e0,2.0,-0],"labels":[" y "],"other":1}',
      '\ufeff{"priorities":[3]}', '{"priorities":[1e400,2],"labels":["a"]}', '{"priorities":[1e400]}',
    ]),
  },
  'task-filter-from-board': {
    call: (value: unknown) => {
      const read = taskFilterFromBoard(value, LEVELS);
      const written = typeof value === 'object' && !Array.isArray(value) ? (value as Parameters<typeof boardFilterUsesModes>[0]) : null;
      return [read, taskFilterReadProblem(read, LEVELS, 'filter'), boardFilterUsesModes(written)];
    },
    inputs: each(boardFilters),
  },
  'board-filter-shape': constant(BOARD_FILTER_SHAPE),
  'task-filter-modes': constant(TASK_FILTER_MODES),
  'missing-board-filter': constant(taskFilterFromBoard(undefined, LEVELS)),
  // Levels of the project's own, one of them with no name.
  'task-filter-to-board': {
    call: (filter: AutomationTaskFilter, labels: string[]) => taskFilterToBoard(filter, labels.map((label) => ({ label }))),
    inputs: [[filterOf([0, 1], []), [' ', 'Low']], [filterOf([0], []), ['']], [filterOf([0, 1, 7], [], [1, 2]), ['P0', 'P1 ', 'P2']]],
  },
  'priority-level-index': {
    call: (name: string, labels: string[]) => priorityLevelIndex(name, labels.map((label) => ({ label }))),
    inputs: [['MEDIUM', ['Low', ' medium ']], ['  ', ['', 'a']], ['a', ['A', 'a']], ['gone', ['a']], ['\u039f\u03a3', ['\u03bf\u03c2']], ['x', []]],
  },
  'remap-task-filter': {
    call: remapTaskFilterPriorities,
    inputs: [
      [filterOf([0, 2, 4], ['bug']), { 0: 0, 1: 1, 2: 0, 3: 2, 4: 3 }], [filterOf([1, 2], []), { 1: 2, 2: 1 }], [filterOf([4], []), { 1: 3 }], [null, { 1: 3 }],
      [filterOf([], [], [2, 4]), { 2: 1, 4: 3 }], [filterOf([1], []), { 1: -1 }], [filterOf([1], ['a']), {}],
    ],
  },
  'default-first-message': { call: () => null, inputs: [[DEFAULT_FIRST_MESSAGE]] },
  'first-message-of-column': {
    call: (role: SwimlaneRole | null, column: Partial<FirstMessageFields>) => {
      const lane = { first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null, ...column };
      return [
        firstMessageTemplateFor(column) ?? null,
        isFirstMessageReworded(column.first_message),
        firstMessageGuardFor(column),
        serializeFirstMessage({ role, ...lane }, LEVELS) ?? null,
      ];
    },
    inputs: [...columns.map((column) => [null, column]), ['todo', columns[2]], ['done', columns[2]], ['other', columns[2]]],
  },
  'read-first-message-config': { call: (automationsInFile: unknown) => readFirstMessageConfig(automationsInFile, LEVELS), inputs: each(firstMessageConfigs) },
  'text-match-constants': constant([
    [TEXT_MATCH_PLACEHOLDER, TEXT_MATCH_USER_PLACEHOLDER],
    [TEXT_MATCH_MAX_PATTERNS, TEXT_MATCH_MAX_PATTERN_LENGTH, AGENT_CONDITION_MAX_LENGTH],
    TEXT_MATCH_EXAMPLES.map(({ patterns, rule, matches, misses }) => ({ patterns, rule: rule.id, matches, misses })),
    TEXT_MATCH_UNAVAILABLE_REASON.id,
  ]),
  'line-matches-pattern': {
    call: (pattern: string, line: string) => [lineMatchesPattern(pattern, line), normalizeForMatch(line), textMatchVerdict(pattern, line), textMatchMatches(pattern, line)],
    inputs: lineCases,
  },
  'separator-characters': {
    // The characters that count, as the ranges of their numbers.
    call: (first: number, last: number) => {
      const ranges: [number, number][] = [];
      for (let code = first; code <= last; code += 1) {
        const isHalf = code >= 0xd800 && code <= 0xdfff;
        if (isHalf || normalizeForMatch(String.fromCodePoint(code)) === '') continue;
        const open = ranges.at(-1);
        if (open?.[1] === code - 1) open[1] = code;
        else ranges.push([code, code]);
      }
      return ranges;
    },
    inputs: [[0, 0x2fff], [0x3000, 0xffff], [0x10000, 0x1ffff], [0x20000, 0x33fff], [0xe0000, 0xe01ff]],
  },
  'text-match-value': {
    call: (value: string | null) => ({
      lines: textMatchLines(value),
      split: (value ?? '').split(PATTERN_LINE_BREAK),
      file: textMatchFileValue(value),
      parsed: parseTextMatch(value),
      canMatch: textMatchCanMatch(value),
      unmatchable: unmatchablePattern(value),
      legacy: legacyTextMatch(value ?? ''),
      normalized: normalizeTextMatch(value),
    }),
    inputs: each(values),
  },
  'condition-kinds': {
    call: (trigger: string, condition: string | null, finalLine: string | null, source: TextMatchSource | null) => [
      conditionKindsAsStored({ trigger, condition, final_line: finalLine, text_match_source: source }),
      boardConditionOf({ condition, final_line: finalLine, text_match_source: source as TextMatchSource }),
    ],
    inputs: [...TRIGGERS, 'other'].flatMap((trigger) =>
      [[' CI is green ', ' Verdict: Ready ', 'user'], [null, 'A\n\n !B ', 'user'], [null, 'A\nB', null], ['  ', '  ', 'user'], [null, null, null], ['', 'A', 'other'], ['x', null, 'agent']].map((kinds) => [trigger, ...kinds]),
    ),
  },
  'match-final-line': { call: (value: string, reply: string | null) => [finalMatchLine(reply), matchFinalLine(value, reply)], inputs: finalLines },
  'match-user-message': {
    call: (value: string, messages: string[] | null, carriedAcrossRestart: boolean, interruptedAfter: number | null) =>
      matchUserMessage(value, messages === null ? { readable: false } : { readable: true, messages, carriedAcrossRestart, interruptedAfter: interruptedAfter ?? undefined }),
    inputs: userReads,
  },
  'automation-manifest': constant(manifest),
  'automation-constants': constant([
    AUTOMATION_TRIGGERS.map((trigger) => [trigger, AUTOMATION_TRIGGER_FILE_KEYS[trigger], AUTOMATION_TRIGGER_LABELS[trigger].id, AUTOMATION_TRIGGER_PHRASES[trigger].id]),
    RESERVED_AUTOMATION_KEYS,
    RETIRED_ACTION_TYPES,
    RETIRED_ACTION_TYPES.map(isRetiredActionType),
    [EXIT_GROUP_BUDGET_MS, DEFAULT_SCRIPT_TIMEOUT_MINUTES],
    [USER_MESSAGES_UNREPORTED_REASON.id, AUTOMATIONS_DISABLED_REASON.id],
    stableAutomationTypes(),
  ]),
  'automation-runnability': {
    call: (trigger: AutomationTrigger, role: SwimlaneRole | null, autoSpawn: boolean, reportsTurnEnd: boolean | null, reportsUserMessages: boolean | null, source: TextMatchSource | null) => {
      const column = { role, autoSpawn, reportsTurnEnd: reportsTurnEnd ?? undefined, reportsUserMessages: reportsUserMessages ?? undefined };
      return [
        reason(canTriggerRun(column, trigger)),
        TYPES.map((type) => [
          reason(canColumnRun(type, column, trigger, { textMatchSource: source ?? undefined })),
          reason(canColumnOfferTrigger(type, column, trigger)),
          maybe(systemColumnNeverRuns(type, role, trigger)),
          isExitAgentRow(trigger, type),
          automationMovesTask(type),
        ]),
      ];
    },
    inputs: TRIGGERS.flatMap((trigger) => [
      ...[null, 'todo', 'done'].flatMap((role) => [true, false].map((autoSpawn) => [trigger, role, autoSpawn, null, null, null])),
      // Every way the answers can meet, so the recording shows which reason comes first.
      ...[null, 'todo', 'done'].flatMap((role) =>
        [true, false].flatMap((autoSpawn) =>
          [true, false].flatMap((turnEnd) => [true, false].flatMap((userMessages) => ['agent', 'user'].map((source) => [trigger, role, autoSpawn, turnEnd, userMessages, source]))),
        ),
      ),
      // An agent that does not say whether it reports the user's messages.
      [trigger, null, true, null, null, 'user'],
    ]),
  },
  'exit-agent-row-with-no-trigger': constant(TYPES.map((type) => isExitAgentRow(undefined, type))),
  'task-runs-automations': { call: (disabled: boolean) => reason(canTaskRunAutomations({ automations_disabled: disabled })), inputs: each([true, false]) },
  'automation-move-target': {
    call: automationMoveTargetName,
    inputs: [
      ['move_to_column', { targetColumn: ' Testing ' }], ['move_to_column', { targetColumn: '  ' }], ['move_to_column', {}], ['send_message', { targetColumn: 'Testing' }],
    ],
  },
  'describe-automation': { call: (type: AutomationType, config: AutomationConfig) => describeAutomationSentence(type, config, englishI18n), inputs: configs },
  'describe-automation-marks': {
    call: (marksRow: MarksRow, labels?: string[]) => {
      const levels = labels?.map((label) => ({ label }));
      return [
        describeAutomationMarks(marksRow, englishI18n, levels),
        describeAutomationMarksInWords(marksRow, englishI18n, levels),
        describeAutomationGuards(marksRow, englishI18n),
        describeFirstMessageConditionMark(marksRow, englishI18n, levels),
      ];
    },
    inputs: [...each(rows), [row({ filter: filterOf([0, 1, 2], []) }), ['', 'P  one']]],
  },
  'text-match-rule': {
    call: (finalLine: string) => textMatchRule(finalLine, englishI18n),
    inputs: each(['', 'A', 'A\nB', 'A\nB\nC', '!A', '!A\n!B', '!A\n!B\n!C', '!Ready for review\nReady for *\nDone', '!', '---\n!', 'A\n!', '!\n!A', 'Verdict:      Ready', '!A\n!  B  C', '---\n!A']),
  },
  'automation-values': {
    // A text and how often it stands there, so a long one stays small.
    call: (part: string, times: number) => {
      const value = part.repeat(times);
      return [wholeFirstLine(value), wholeValue(value).length, firstLine(value), hostOf(value), describeAutomationCondition(value, englishI18n)];
    },
    inputs: [['', 1], ['word ', 80], ['x', 300], ['x', 301], ['a\r\nb\rc\n', 2], [' spaced    out  \nnext', 1], ['abc ', 15], ['http://[::1]:3000/x', 1], ['https://example.com', 1], ['https://\u00e9xample.com:80/', 1]],
  },
  'automation-value-max': constant(AUTOMATION_VALUE_MAX),
};
