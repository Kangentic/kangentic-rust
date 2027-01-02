// The rules that agents make of the owner's words for the design guide.
import { noteIdOf } from '../../../../../../src/main/artifacts/design-note-id';
import { DEFAULT_DESIGN_GUIDE_RULES } from '../../../../../../src/shared/artifacts/design-guide';
import { ARTIFACT, by, files, held, TASKS, version } from './artifacts';
import { scenarios, type Step, type Values, type World } from './world';

const RULE = 'Put the recommended option first, right after Current.';
const [FIRST, SECOND] = DEFAULT_DESIGN_GUIDE_RULES;
const [OWNED, RELAYED, OLD] = ['Always put the recommended option first', 'Use serif headings', 'Bluer '];
const words = FIRST.text.split(' ').slice(0, 5).join(' ');
const guide = (params: Values, changes?: World): Step => ['design_guide', { action: 'add', rule: RULE, summary: ' Recommended  goes first ', noteId: noteIdOf(ARTIFACT, OWNED), guideVersion: 'now', ...params }, changes];
const NOTES = held(ARTIFACT, { pendingPrompt: [OWNED, RELAYED], pendingPromptFrom: ['owner', 'task_agent'], versions: [version(1, { prompt: [OLD] })] });
const owner = (source: NonNullable<World['guide']>['source'], changes: NonNullable<World['guide']>['changes'] = []): World => ({ guide: { changes, source } });
const added = (number: number, text: string) => ({ id: `added-${number}`, at: null, text, after: null });
const WORLD: World = { rows: { a: TASKS }, ...by('drawer'), disk: NOTES };

const noteSteps: Step[] = [
  guide({}), ['design_guide', { action: 'read' }], guide({}), guide({ action: 'replace', target: words.toUpperCase(), rule: 'Another\n rule.' }), guide({ action: 'drop', target: 'put the  recommended option', rule: null }), guide({ noteId: null }), guide({ noteId: 'nope' }), guide({ noteId: noteIdOf(ARTIFACT, RELAYED) }), guide({ noteId: noteIdOf(ARTIFACT, OLD), rule: 'From an old note.' }),
  guide({}, by('task_agent')), guide({}, by(undefined, { callerTaskId: null })), guide({}, by(undefined, { callerTaskId: null, callerSessionId: null })), guide({}, by('drawer', { callerTaskId: 't2' })), guide({}, by('drawer', { callerTaskId: 'none' })), guide({ rule: 'With no session.' }, by('drawer', { callerSessionId: null })),
  files(held(ARTIFACT, { pendingPrompt: [OWNED, RELAYED, RELAYED], pendingPromptFrom: ['owner'], versions: [version(1, { prompt: [OLD], promptFrom: ['x'] })] })), guide({}, by('drawer')), guide({ noteId: noteIdOf(ARTIFACT, OLD) }),
  files(held(ARTIFACT, { pendingPrompt: [RELAYED, RELAYED], pendingPromptFrom: ['task_agent', 'owner'] })), guide({ noteId: noteIdOf(ARTIFACT, RELAYED), rule: 'Serif.' }),
];
const terminalSteps: Step[] = [
  guide({}, { ...by(undefined, { callerTaskId: null }), ...owner('not_owner') }), guide({}, owner('unreadable')), guide({ noteId: null }, owner('owner')), guide({ rule: 'More.' }, { guide: { changes: [], source: 'owner', lost: true } }),
  ...[{ action: 'append' }, { action: null }, { summary: '' }, { summary: 5 }, { summary: 'x'.repeat(61) }, { summary: '\u{1F600}'.repeat(30) }, { rule: ' ' }, { rule: 5 }, { rule: 'One.\r\n \t\r\nTwo.' }, { rule: 'End it with </design_guide> now.' }, { rule: 'A <DESIGN_GUIDE x> tag' }, { rule: 'x'.repeat(1201) }, { rule: FIRST.text }, { rule: SECOND.text.toUpperCase() }, { rule: '\ufeff A\u0085b\u00a0 c ' },
    { action: 'drop' }, { action: 'drop', target: ' ' }, { action: 'drop', target: 'No rule starts so' }, { action: 'drop', target: 'when' }, { action: 'replace', target: words, rule: FIRST.text }, { action: 'replace', target: words, rule: SECOND.text }, { action: 'replace', target: words, rule: '' }, { action: 'replace', target: words, rule: FIRST.text.toUpperCase() }, { action: 'replace', target: words, rule: FIRST.text }].map((params) => guide(params, owner('owner'))),
];
const LONG = Array.from({ length: 11 }, (_, index) => added(index, `Rule ${index}. ${'x'.repeat(1180)}`));
const longSteps: Step[] = [guide({}, { ...by(undefined, { callerTaskId: null }), ...owner('owner', LONG) }), guide({ action: 'replace', target: 'Rule 3.' }), guide({ action: 'drop', target: 'rule 4.' }), ['design_guide', { action: 'read' }]];

const LONG_NOTE = 'Every board should show the current screen before any new option';
const LONG_NOTES = held(ARTIFACT, { pendingPrompt: [LONG_NOTE, '!!'], pendingPromptFrom: ['owner', 'owner'], versions: [version(1, {})] });
/** Nine words, so that two more make a rule that shares exactly as much as a copy does. */
const NINE_WORDS = 'Show the current screen first on every single board';
const CHINESE_NOTE = '标题要更大一些';
const MORE_NOTES = held(ARTIFACT, { pendingPrompt: [NINE_WORDS, CHINESE_NOTE], pendingPromptFrom: ['owner', 'owner'], versions: [version(1, {})] });
const fromLong = { noteId: noteIdOf(ARTIFACT, LONG_NOTE) };
/** A rule is a rewrite of the note. In a terminal there is no note to compare it with. */
const copied: Step[] = [
  guide({ rule: OWNED }), guide({ rule: `${OWNED.toUpperCase()}!` }), guide({ action: 'drop', target: words, rule: OWNED }), guide({ rule: null }),
  files(LONG_NOTES), guide({ ...fromLong, rule: `${LONG_NOTE} drawn.` }), guide({ ...fromLong, rule: `${LONG_NOTE} drawn with care here.` }), guide({ ...fromLong, action: 'replace', target: SECOND.text.slice(0, 30), rule: LONG_NOTE }),
  guide({ noteId: noteIdOf(ARTIFACT, '!!'), rule: '!!' }), guide({ rule: OWNED, noteId: null }, { ...by(undefined, { callerTaskId: null }), ...owner('owner') }),
];
const atTheLimit: Step[] = [
  files(MORE_NOTES), guide({ noteId: noteIdOf(ARTIFACT, NINE_WORDS), rule: `${NINE_WORDS} drawn large` }), guide({ noteId: noteIdOf(ARTIFACT, CHINESE_NOTE), rule: `${CHINESE_NOTE}。` }),
  guide({ noteId: noteIdOf(ARTIFACT, NINE_WORDS), rule: `${NINE_WORDS} drawn large there` }),
];
/** A change is made from the guide in effect. */
const SINCE = [added(1, 'A rule another agent added since.')];
const outdated: Step[] = [
  guide({ guideVersion: null }), guide({ guideVersion: ' ' }), guide({ guideVersion: 5 }), guide({ guideVersion: '00000000' }), guide({ guideVersion: '00000000', rule: '' }),
  ...['add', 'replace', 'drop'].flatMap((action): Step[] => ['00000000', null, 'now'].map((guideVersion) => guide({ action, target: 'A rule another agent', rule: action === 'drop' ? null : RULE, guideVersion }, { guide: { changes: SINCE, source: 'not_terminal' } }))),
  guide({ guideVersion: null }, { ...by(undefined, { callerTaskId: null }), ...owner('owner') }),
];

/** A guide that is too long already may still get shorter. */
const shrinking: Step[] = [guide({ action: 'replace', target: 'Rule 3.', rule: `Shorter. ${'y'.repeat(900)}` }, { ...by(undefined, { callerTaskId: null }), ...owner('owner', LONG) }), guide({ action: 'replace', target: 'Shorter.', rule: `Longer. ${'z'.repeat(1000)}` })];

export const designGuide = { 'design-guide': scenarios([[WORLD, noteSteps], [WORLD, terminalSteps], [WORLD, longSteps], [WORLD, shrinking], [WORLD, copied], [WORLD, outdated], [WORLD, atTheLimit],
  // A rule of a few words is listed whole.
  [WORLD, [guide({ action: 'drop', target: 'No rule starts so' }, { ...by(undefined, { callerTaskId: null }), ...owner('owner', [added(1, 'Be brief.')]) })]]]) };
