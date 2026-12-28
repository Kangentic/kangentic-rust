/** The Condition of an automation: which lines a row has, and the row the lines make. */
import {
  addableConditionKinds,
  conditionKindUnavailable,
  filterFromLines,
  linesFromDraft,
  type ConditionLineKind,
  type ConditionLines,
} from '../../../../../../../src/renderer/components/dialogs/board-manager/ConditionList';
import { applyConditionLines } from '../../../../../../../src/renderer/components/dialogs/board-manager/EditAutomationDialog';
import { TRIGGERS, type AutomationDraft } from '../../../../../../../src/renderer/components/dialogs/board-manager/automation-drafts';
import { englishText } from '../../../../../../../src/shared/i18n/english';
import type { AutomationTrigger, TextMatchSource } from '../../../../../../../src/shared/types';

const kinds: ConditionLineKind[] = ['priority', 'labels', 'reply', 'prompt', 'evaluation'];
const draft = (overrides: Partial<AutomationDraft> = {}): AutomationDraft => ({
  id: 'a1', name: 'Ping', type: 'notify', trigger: 'turn_end', enabled: true, config: {}, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null, ...overrides,
});
const none = { with: [], without: [] };
const both = { priorities: { with: [3, 1], without: [0] }, labels: { with: ['bug'], without: ['ui', 'docs'] } };
const sources: TextMatchSource[] = ['agent', 'user'];
const drafts = [
  draft(),
  draft({ condition: '' }),
  draft({ condition: 'Clean', filter: both }),
  draft({ filter: { priorities: none, labels: { with: [' bug ', '', 'bug'], without: [] } } }),
  draft({ filter: { priorities: none, labels: none } }),
  ...sources.flatMap((text_match_source) => ['', '*green*'].map((final_line) => draft({ final_line, text_match_source, filter: both, condition: 'Clean' }))),
];
const entry = (kind: ConditionLineKind, mode: 'with' | 'without' = 'with') => ({ key: `${kind} ${mode}`, kind, mode });
const lines = (...entries: ReturnType<typeof entry>[]): ConditionLines => ({ entries, ...both, textMatch: '*green*', evaluation: 'Clean' });
const lists = [
  lines(),
  ...kinds.map((kind) => lines(entry(kind))),
  lines(entry('labels', 'without')),
  lines(entry('priority', 'without'), entry('priority')),
  lines(entry('evaluation'), entry('prompt'), entry('labels'), entry('labels', 'without')),
  lines(entry('reply'), entry('prompt')),
  { ...lines(entry('priority'), entry('labels')), priorities: none, labels: none },
];

export default {
  'condition-lines': { call: linesFromDraft, inputs: drafts.map((given) => [given]) },
  'condition-filter': { call: filterFromLines, inputs: lists.flatMap((given) => [true, false].map((on): [ConditionLines, boolean] => [given, on])) },
  'condition-applied': {
    call: applyConditionLines,
    inputs: [draft({ text_match_source: 'user', final_line: 'old', condition: 'old' }), draft()].flatMap((given) => lists.flatMap((list) => [true, false].map((on): [AutomationDraft, ConditionLines, boolean] => [given, list, on]))),
  },
  'condition-addable': {
    call: (list: ConditionLines, trigger: AutomationTrigger, reportsUserMessages: boolean | null, excluded: ConditionLineKind[]) => addableConditionKinds(list.entries, trigger, reportsUserMessages ?? undefined, excluded),
    inputs: lists.flatMap((list) => TRIGGERS.flatMap((trigger) => [true, false, null].flatMap((reports) => [[], ['reply', 'prompt'] as ConditionLineKind[]].map((excluded): [ConditionLines, AutomationTrigger, boolean | null, ConditionLineKind[]] => [list, trigger, reports, excluded])))),
  },
  'condition-unavailable': {
    call: (kind: ConditionLineKind, trigger: AutomationTrigger) => {
      const reason = conditionKindUnavailable(kind, trigger);
      return reason && englishText(reason);
    },
    inputs: kinds.flatMap((kind) => TRIGGERS.map((trigger): [ConditionLineKind, AutomationTrigger] => [kind, trigger])),
  },
};
