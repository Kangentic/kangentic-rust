import { DEFAULT_DESIGN_GUIDE, DEFAULT_DESIGN_GUIDE_RULES } from '../../../../../src/shared/artifacts/design-guide';
import type { DesignGuideRule } from '../../../../../src/shared/artifacts/design-guide';
import {
  applyGuideChanges,
  designGuideInEffect,
  guideChangesFromText,
  guideDiff,
  guideParagraphs,
  guideRulesInEffect,
  mergeGuideEdit,
  settledGuideChanges,
  storedGuideChanges,
  withGuideRule,
  withoutGuideChange,
} from '../../../../../src/shared/artifacts/design-guide-changes';
import type { DesignGuideChange } from '../../../../../src/shared/types';
import { constant, each } from './shared';

const RULES: DesignGuideRule[] = [
  { key: 'boards', text: 'Put one decision on each board.' },
  { key: 'codes', text: 'Give every option a code the owner can answer with.' },
  { key: 'wells', text: 'Write two short sentences under each heading.' },
];
const EARLIER = '2026-12-01T10:00:00.000Z';
const NOW = '2026-12-21T10:00:00.000Z';
const REWORDED = 'Write one short sentence under each heading.';
const ADDED = 'Recommended option goes first after Current.';
const texts = RULES.map((rule) => rule.text);
const paragraphs = (...parts: string[]) => parts.join('\n\n');
const change = (id: string, text: string | null, after: string | null, at: string | null = EARLIER): DesignGuideChange => ({ id, at, text, after });

const ruleSets: [DesignGuideRule[], DesignGuideChange[]][] = [
  [RULES, []],
  [RULES, [change('boards', null, null), change('wells', REWORDED, 'codes'), change('added-1', ADDED, 'codes')]],
  [[RULES[0], { key: 'codes', text: 'Codes are A1, A2.' }, { key: 'wells', text: 'Write three sentences.' }], [change('wells', REWORDED, 'codes')]],
  [RULES.slice(0, 2), [change('wells', REWORDED, 'codes')]],
  [RULES.slice(0, 2), [change('wells', null, 'codes')]],
  [RULES, [change('added-1', ADDED, 'gone')]],
  [[RULES[0], RULES[1], { key: 'wells', text: REWORDED }, { key: 'order', text: ADDED }], [change('wells', REWORDED, 'codes'), change('added-1', ADDED, 'wells')]],
  [RULES, [change('added-1', ADDED, 'boards'), change('wells', REWORDED, 'codes', null), change('boards', null, null)]],
  // Several after one rule, one after another added rule, two that wait on each other, and an id stored twice.
  [RULES, [change('added-1', 'One.', 'boards'), change('added-2', 'Two.', 'boards'), change('added-3', 'Three.', 'added-4'), change('added-4', 'Four.', null)]],
  [RULES, [change('added-1', 'One.', 'added-2'), change('added-2', 'Two.', 'added-1'), change('added-3', 'Three.', 'wells')]],
  [RULES, [change('boards', 'First.', null), change('boards', 'Second.', null, NOW), change('added-1', 'One.', null), change('added-1', 'Other.', null)]],
  [RULES, [change('boards', texts[0], null), change('added-1', texts[1], 'boards'), change('added-2', '', 'wells')]],
  [[], [change('added-1', 'One.', null)]],
  [[...DEFAULT_DESIGN_GUIDE_RULES], [change('purpose', null, null), change('added-1', ADDED, 'fidelity')]],
];

const both = withGuideRule(RULES, withGuideRule(RULES, [], null, ADDED, NOW), 'wells', REWORDED, NOW);
const opened = paragraphs(...texts);

export const designGuide = {
  'design-guide': constant([DEFAULT_DESIGN_GUIDE_RULES, DEFAULT_DESIGN_GUIDE]),
  'guide-paragraphs': {
    call: guideParagraphs,
    inputs: each([
      '', ' \n ', 'one', 'one\n\ntwo', 'one\r\n\r\ntwo\rthree', 'one\n \t \ntwo\n\n\nthree\n\n\n\nfour', '\n\none\n\n', 'a\nb\n\n  c  \n\u00a0\nd', '\n \n \n \n', 'a\n\n \n\nb', '\ufeffone\n\ntwo\u2028\n\n',
    ]),
  },
  'guide-changes': {
    call: (rules: DesignGuideRule[], changes: DesignGuideChange[]) => ({
      text: applyGuideChanges(rules, changes),
      diff: guideDiff(rules, changes),
      settled: settledGuideChanges(rules, changes).map(inOrder),
      inEffect: guideRulesInEffect(rules, changes),
    }),
    inputs: ruleSets,
  },
  'guide-changes-from-text': {
    call: (...parameters: Parameters<typeof guideChangesFromText>) => guideChangesFromText(...parameters).map(inOrder),
    inputs: [
      [RULES, paragraphs(texts[0], 'Give every option a short code the owner can answer with.', REWORDED, ADDED), [change('wells', REWORDED, 'codes')], NOW],
      [RULES, paragraphs(texts[0], texts[2]), [], NOW],
      [RULES, opened, [change('codes', null, 'boards', NOW)], NOW],
      [RULES, ' \n ', [change('wells', REWORDED, 'codes')], NOW],
      [RULES, texts.join('\r\n\r\n'), [], NOW],
      [RULES, paragraphs(texts[2], texts[0], texts[1]), [], NOW],
      [RULES, paragraphs('Something else.', texts[1], 'Another thing.', 'A third.'), [change('added-1', ADDED, null)], null],
      [RULES, paragraphs(texts[1], texts[2]), [change('added-1', ADDED, 'boards'), change('boards', null, null)], NOW],
      [RULES, paragraphs('PUT ONE decision, on EACH', 'Give every option', 'Write'), [], NOW],
      [[{ key: 'accents', text: 'Le caf\u00e9 \u00e9tait ferm\u00e9 \u4eca\u65e5 \u0130' }], 'le CAF\u00c9 \u00c9TAIT ouvert \u4eca\u65e5 i\u0307', [], NOW],
      [[...DEFAULT_DESIGN_GUIDE_RULES], DEFAULT_DESIGN_GUIDE.replace('The owner reviews', 'The boss reviews'), [], NOW],
      // Alike by exactly the least that counts, and a word that repeats, which counts once for each time.
      [[{ key: 'r', text: 'one two three four' }], 'one', [], NOW],
      [[{ key: 'r', text: 'x y z w v' }], 'x x x x x', [], NOW],
    ],
  },
  'merge-guide-edit': {
    call: mergeGuideEdit,
    inputs: [
      [paragraphs(opened, ADDED), opened, paragraphs(texts[0], texts[1], REWORDED)],
      [opened, opened, 'anything'],
      [paragraphs(opened, ADDED), opened, ' \n'],
      [paragraphs(texts[0], REWORDED), opened, paragraphs(texts[0], texts[1], texts[2], ADDED)],
      [paragraphs('New first.', texts[1]), opened, paragraphs(texts[0], 'Mine.', texts[1])],
    ],
  },
  'with-guide-rule': {
    call: (...parameters: Parameters<typeof withGuideRule>) => withGuideRule(...parameters).map(inOrder),
    inputs: [
      [RULES, [], null, ADDED, NOW],
      [RULES, both, null, 'Another.', NOW],
      [RULES, [], null, null, NOW],
      [RULES, [], 'wells', REWORDED, NOW],
      [RULES, both, 'wells', texts[2], NOW],
      [RULES, both, 'wells', null, NOW],
      [RULES, both, 'added-1', null, NOW],
      [RULES, both, 'added-1', 'Other.', EARLIER],
      [RULES, both, 'gone', 'Other.', EARLIER],
      [RULES, [change('added-1', texts[0], null)], null, 'New.', NOW],
    ],
  },
  'without-guide-change': {
    call: (...parameters: Parameters<typeof withoutGuideChange>) => withoutGuideChange(...parameters).map(inOrder),
    inputs: [
      [RULES, both, 'wells'],
      [RULES, both, 'added-1'],
      [RULES, both, 'gone'],
    ],
  },
  'stored-guide-changes': {
    call: (artifacts: Parameters<typeof storedGuideChanges>[0]) => [
      storedGuideChanges(artifacts).map(inOrder),
      designGuideInEffect(artifacts),
    ],
    inputs: each([
      undefined,
      {},
      { designGuideChanges: 'text' },
      { designGuideChanges: [change('wells', REWORDED, 'codes'), { id: 4 }, null, { id: 'a' }, { ...change('b', 'x', null), at: 5 }] },
      { designGuideChanges: [{ id: 'a', at: null, text: null }, { id: 'a', text: 'x', after: null }, { id: 'purpose', at: null, text: 'Mine.', after: null }] },
      { designGuideChanges: [['purpose', null, null, null]] },
    ]),
  },
};

function inOrder({ id, at, text, after }: DesignGuideChange): DesignGuideChange {
  return { id, at, text, after };
}
