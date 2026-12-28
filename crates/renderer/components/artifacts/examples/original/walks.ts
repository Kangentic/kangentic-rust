// What is played in both pages with `scripts/port-walk.ts`. `fixtures/record/markup.ts` records the first drawing of
// each. Most cases are those of `tests/ui/task-artifacts.spec.ts`, `tests/ui/artifacts-view.spec.ts`,
// `tests/ui/onboarding-walkthrough.spec.ts` and `tests/ui/display-language.spec.ts`.
import type { Step, Walk } from '../../../../../../scripts/port-walk';
import type { LocalArtifact, LocalArtifactSummary, Swimlane, TaskArtifact } from '../../../../../../src/shared/types';
import { artifact, executing, link, original, planning, project, toDo } from '../../fixtures/record/samples';
import './guest';
import { walksOfViews } from './walks-of-views';

const day = (number: number) => `2026-12-0${number}T09:00:00.000Z`;
const figma = 'https://www.figma.com/design/k1/Login-flow';
const other = 'https://wiki.example.com/spec';
const claude = 'https://claude.ai/public/artifacts/0b1c2d3e-4f50-6172-8394-a5b6c7d8e9f0';
const published = { url: 'https://claude.ai/code/artifact/a1', version: 2, publishedAt: day(4) };

const summary = (id: string, more: Partial<LocalArtifactSummary> = {}): LocalArtifactSummary => ({
  id, name: `Page ${id}`, kind: 'page', latestVersion: 2, originalKind: null, originalUrl: null, published: null, createdAt: day(1), updatedAt: day(3), ...more,
});
const task = (artifacts: TaskArtifact[], local?: LocalArtifactSummary[]) => ({ task: { id: 't1', artifacts, ...(local ? { local_artifacts: local } : {}) } });
const publish = (url: string, account: string, at: string, more: Partial<TaskArtifact> = {}) => link(url, { source: 'publish', account_id: account, added_at: at, ...more });
const twoAccounts = [publish(claude, 'a', day(1), { name: 'Checkout' }), publish('https://claude.ai/public/artifacts/9', 'b', day(2))];
const names = { removedNames: { a: 'Work', b: 'A second account with a name that is much too long for its row' } };

const chips: Walk[] = (['chip', 'card-chip'] as const).flatMap((draw) => {
  const click: Step[] = [{ hover: 'chip' }, { wait: 700 }, { click: 'chip' }];
  return [
    { name: `${draw} none`, draw, props: task([]) },
    { name: `${draw} link`, draw, width: 200, props: task([link(figma)]), steps: click },
    { name: `${draw} local`, draw, width: 200, props: task([], [summary('one')]), steps: click },
    { name: `${draw} link with its copy`, draw, props: task([link(figma)], [summary('one', { originalUrl: figma })]), steps: click },
    { name: `${draw} several`, draw, width: 200, props: task([link(figma), link(other)], [summary('one', { originalUrl: figma }), summary('two')]), steps: click },
  ];
});
const long = 'A page whose name is longer than the menu can ever be, so that it has to be cut short somewhere';
const several = task([link(figma, { added_at: day(2) }), link(other, { added_at: day(4) })], [summary('one', { name: long, published }), summary('two', { latestVersion: null, updatedAt: day(5) })]);
const menus: Walk[] = [
  {
    name: 'card-chip menu', draw: 'card-chip', width: 160, props: several,
    steps: [{ click: 'chip' }, { hover: 'artifact-menu-name@2' }, { wait: 700 }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'Escape' }],
  },
  { name: 'card-chip menu local row', draw: 'card-chip', width: 160, props: several, steps: [{ click: 'chip' }, { click: 'css:[data-artifact-id="one"]' }] },
  { name: 'card-chip menu link row', draw: 'card-chip', width: 160, props: several, steps: [{ click: 'chip' }, { click: `css:[data-artifact-url="${figma}"]` }] },
  { name: 'card-chip menu edit', draw: 'card-chip', width: 160, props: several, steps: [{ click: 'chip' }, { click: 'text:Edit artifacts' }] },
  { name: 'card-chip menu closed outside', draw: 'card-chip', width: 160, props: several, steps: [{ click: 'chip' }, { press: 'page' }, { click: 'chip' }, { click: 'chip' }] },
  { name: 'card-chip accounts', draw: 'card-chip', width: 160, state: names, props: task(twoAccounts), steps: [{ click: 'chip' }] },
];

const links = [link(figma), link(other), link(claude, { name: 'Checkout' })];
const field = (name: string, artifacts: TaskArtifact[], steps: Step[] = [], more: Partial<Walk> = {}): Walk => ({ name: `field ${name}`, draw: 'field', props: { artifacts }, steps, ...more });
const fields: Walk[] = [
  field('empty', [], [{ click: 'artifact-add' }, { key: 'Escape' }]),
  field('add', links, [{ click: 'artifact-add' }, { type: 'https://excalidraw.com/#json=1' }, { key: 'Enter' }, { type: 'https://b.example.com/x' }, { press: 'page' }]),
  field('add not a link', links, [{ click: 'artifact-add' }, { type: 'no link' }, { key: 'Enter' }, { type: 'no links' }, { press: 'page' }]),
  field('add not a link to an empty one', [], [{ click: 'artifact-add' }, { type: 'no link' }, { key: 'Enter' }, { key: 'Escape' }]),
  field('add nothing', links, [{ click: 'artifact-add' }, { key: 'Enter' }, { press: 'page' }]),
  field('add thrown away', links, [{ click: 'artifact-add' }, { type: other }, { key: 'Escape' }, { click: 'artifact-add' }]),
  field('paste', links, [{ click: 'artifact-add' }, { paste: 'see https://a.example.com/one and https://b.example.com/two' }, { paste: 'no link' }, { type: 'some' }, { paste: 'https://c.example.com' }]),
  // The first link puts the field in its labeled frame. That makes the input again, and the keyboard is not in it then.
  field('paste to an empty one', [], [{ click: 'artifact-add' }, { paste: 'https://a.example.com/one' }, { press: 'page' }, { wait: 60 }, { click: 'artifact-add-input' }, { press: 'page' }]),
  field('add to an empty one', [], [{ click: 'artifact-add' }, { type: 'https://a.example.com/one' }, { key: 'Enter' }, { focus: 'artifact-add-input' }, { type: 'https://b.example.com/two' }, { press: 'page' }]),
  field('paste one again', links, [{ click: 'artifact-add' }, { paste: figma }, { click: 'artifact-remove' }]),
  field('rename', links, [
    { click: 'artifact-rename' }, { type: 'Login ' }, { type: 'Login page' }, { key: 'Enter' }, { click: 'artifact-rename' }, { type: 'Gone' }, { key: 'Escape' },
    { click: 'artifact-rename@2' }, { type: '' }, { press: 'page' },
  ]),
  field('rename pressed twice', links, [{ click: 'artifact-rename@1' }, { click: 'artifact-rename@2' }, { click: 'artifact-rename@2' }]),
  field('remove', links, [{ click: 'artifact-remove@1' }, { click: 'artifact-remove' }, { click: 'artifact-remove' }]),
  field('open', links, [{ hover: 'artifact-link' }, { wait: 700 }, { click: 'artifact-link' }, { hover: 'artifact-rename' }, { wait: 700 }]),
  field('accounts', twoAccounts, [{ click: 'artifact-rename@1' }], { state: names }),
  field('changed before', links, [], { props: { artifacts: links, changes: { add: [{ url: 'https://new.example.com' }], remove: [other], rename: [{ url: figma, name: 'Sign in' }] } } }),
  field('full', Array.from({ length: 50 }, (_, index) => link(`https://example.com/${index}`)), [{ click: 'artifact-remove' }, { click: 'artifact-add' }, { paste: 'https://a.example.com https://b.example.com' }, { type: 'https://a.example.com https://b.example.com' }, { key: 'Enter' }]),
];

const PICTURE = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const page = (versions: number[], more: Partial<LocalArtifact> = {}) => artifact(versions, { taskId: 't1', ...more });
const card = (name: string, props: Record<string, unknown>, more: Partial<Walk> = {}): Walk => ({ name: `card ${name}`, draw: 'card', width: 240, props: { name: 'Pricing page', age: '2 days ago', ...props }, ...more });
const drawn = { state: { stills: { 'p1:t1:art-1': PICTURE } } };
const file = (kind: string, name: string, more: Record<string, unknown> = {}) => page([], { original: original({ kind: kind as never, file: name, bytes: 2_345_678, ...more }) });
const cards: Walk[] = [
  card('version', { artifact: page([1, 2]) }, { steps: [{ click: 'card' }, { rightClick: 'card' }] }),
  card('link', { url: figma, platformId: 'figma' }),
  card('unknown link', { url: other, age: null, name: long }),
  card('account', { url: claude, account: { name: 'Work', time: 'Dec 1, 10:00 AM' } }),
  card('busy', { artifact: page([1]), busy: true }),
  card('published', { artifact: page([1, 2], { published }) }, { steps: [{ hover: 'artifact-card-published' }, { wait: 700 }, { click: 'artifact-card-published' }] }),
  card('published from an account', { artifact: page([1, 2], { published: { ...published, accountId: 'a' } }), account: { name: 'Work', time: 'Dec 1' } }, { state: names, steps: [{ hover: 'artifact-card-published' }, { wait: 700 }] }),
  card('picture', { artifact: page([1, 2]) }, { ...drawn, answers: { 'localArtifacts.copyPicture': { ok: true } }, steps: [{ rightClick: 'card' }, { click: 'artifact-picture-menu-copy' }] }),
  card('picture not drawn', { artifact: page([1, 2]) }, { ...drawn, answers: { 'localArtifacts.copyPicture': { ok: false } }, steps: [{ rightClick: 'card' }, { click: 'artifact-picture-menu-copy' }] }),
  card('picture failed', { artifact: page([]) }, { ...drawn, answers: { 'localArtifacts.copyPicture': { error: 'the disk is full' } }, steps: [{ rightClick: 'card' }, { click: 'artifact-picture-menu-copy' }] }),
  card('picture menu closed', { artifact: page([1]) }, { ...drawn, steps: [{ rightClick: 'card' }, { key: 'Escape' }, { rightClick: 'card' }, { press: 'page' }] }),
  card('video', { artifact: file('video', 'clip.mp4') }, drawn),
  ...([
    ['image', 'a.png'], ['video', 'a.mp4'], ['audio', 'a.mp3'], ['text', 'a.txt'], ['pdf', 'a.pdf'], ['document', 'a.docx'], ['document', 'a.xlsx'], ['document', 'a.pptx'], ['file', 'a.zip'], ['web', undefined], ['figma', undefined],
  ] as const).map(([kind, name]) => card(`original ${name ?? kind}`, { artifact: file(kind, name as string) })),
];

const session = (status: string) => ({ id: 's', taskId: 't1', projectId: 'p1', pid: null, status, shell: 'bash', cwd: '/work', startedAt: day(1), exitCode: null, resuming: false, agentSessionId: null, accountId: null });
const agent = (name: string, status: string, activity?: string, reason?: Record<string, unknown>): Walk => ({
  name: `agent ${name}`, draw: 'agent-back', state: { sessions: [session(status)], sessionActivity: activity ? { s: activity } : {}, sessionActivityReason: reason ? { s: reason } : {} },
  steps: [{ hover: 'artifacts-view-agent' }, { wait: 700 }, { click: 'artifacts-view-agent' }],
});
const agentWithMessage = (name: string, sessionId: string): Walk => {
  const idle = agent(name, 'running', 'idle', { kind: 'idle', since: 0 });
  const building = { 'p1:t1': { sessionId, artifactId: 'art-1', latestAtSend: 1, startedAt: Date.parse('2026-12-05T10:00:00.000Z') - 4500 } };
  return { ...idle, state: { ...idle.state, building }, steps: [{ wait: 100 }, { wait: 700 }] };
};
const agents: Walk[] = [
  { name: 'agent none', draw: 'agent-back' },
  agent('ended', 'exited', 'thinking'),
  agent('at work', 'running', 'thinking'),
  agent('idle', 'running', 'idle', { kind: 'idle', since: 0 }),
  agent('stopped', 'running', 'idle', { kind: 'idle', since: 0, stopped: true }),
  agent('asks', 'running', 'permission', { kind: 'permission', since: 0, waitKind: 'question' }),
  agent('wants a yes', 'running', 'permission', { kind: 'permission', since: 0, waitKind: 'approval' }),
  agent('not known yet', 'running'),
  // A message it was handed counts as work for five seconds, and only its own.
  agentWithMessage('has a message', 's'),
  agentWithMessage('next to one with a message', 'another'),
];

const publisher = (publishes: boolean) => ({ artifacts: { designAgent: { agent: 'claude' } }, agentList: [{ name: 'claude', displayName: 'Claude Code', found: true, path: null, version: null, permissions: [], defaultPermission: 'default', publishesArtifacts: publishes }] });
const button = (name: string, props: Record<string, unknown>, more: Partial<Walk> = {}): Walk => ({ name: `publish ${name}`, draw: 'publish', props: { artifact: page([1, 2]), shown: 2, ...props }, state: publisher(true), ...more });
const press: Step[] = [{ hover: 'artifact-publish' }, { wait: 700 }, { click: 'artifact-publish' }];
const buttons: Walk[] = [
  button('a version', {}, { steps: press }),
  button('fails', {}, { answers: { 'localArtifacts.publish': { error: 'no agent is there', after: 100 } }, steps: [...press, { wait: 200 }] }),
  button('running', {}, { state: { ...publisher(true), publishing: { 'p1:t1:art-1': 1 } }, steps: [{ set: { publishing: {} } }] }),
  button('published', { artifact: page([1, 2], { published }) }, { steps: press }),
  button('an older one', { artifact: page([1, 2], { published }), shown: 1 }),
  button('from an account', { artifact: page([1, 2], { published: { ...published, accountId: 'a' } }) }, { state: { ...publisher(true), ...names }, steps: press }),
  button('the original', { shown: 'original' }),
  button('no agent that can', {}, { state: publisher(false) }),
  button('no agent chosen', {}, { state: {} }),
];

const zoom = (name: string, props: Record<string, unknown>): Walk => ({
  name: `zoom ${name}`, draw: 'zoom', props,
  steps: [{ hover: 'artifact-fit-view' }, { wait: 700 }, { click: 'artifact-fit-view' }, { click: 'artifact-zoom-percent' }, ...(props.hasWidth ? [{ click: 'artifact-fit-width' }] : [])],
});
const place = (number: number, x: number, y: number, pending = false) => ({ number, pending, x, y, width: 80, height: 40 });
const note = (name: string, marks: object[], steps: Step[] = [], more: Record<string, unknown> = {}): Walk => ({
  name: `note ${name}`, draw: 'mark-note', width: 640,
  props: { number: 1, places: { width: 1200, height: 800, marks }, clear: { top: 52, bottom: 60 }, focusKey: 1, ...more }, steps,
});

const mascots: Walk[] = [
  { name: 'mascot at rest', draw: 'mascot', props: { scale: 2 } },
  { name: 'mascot blinks', draw: 'mascot', props: { scale: 3, sequence: 'blink-loop', className: 'mx-auto' } },
  { name: 'mascot waves first', draw: 'mascot', props: { scale: 8, sequence: 'blink-loop', intro: 'wave-once' }, steps: [{ wait: 100 }] },
];

const prompt = (name: string, locale: string, wordsIn: string, steps: Step[] = []): Walk => ({ name: `restart ${name}`, draw: 'language-restart', props: { locale, wordsIn }, steps });
const offered = (locale: string | null) => ({ 'language.getInfo': { ok: { locale: 'en', shippedLocales: ['en', 'de', 'ja'], suggestion: locale } } });
const suggestion = (name: string, locale: string | null, steps: Step[] = [], more: Partial<Walk> = {}): Walk => ({
  name: `suggestion ${name}`, draw: 'language-suggestion', answers: offered(locale), steps: [{ wait: 400 }, ...steps], ...more,
});
const confirm = 'language-suggestion-confirm-confirm';
const languages: Walk[] = [
  prompt('to German', 'de', 'en', [{ click: 'language-restart-confirm-cancel' }]),
  prompt('in German', 'de', 'de', [{ wait: 400 }, { click: 'language-restart-confirm-confirm' }]),
  prompt('in Japanese', 'ja', 'ja', [{ wait: 400 }, { key: 'Escape' }, { wait: 300 }]),
  prompt('confirmed by Enter', 'de', 'en', [{ key: 'Enter' }]),
  suggestion('none', null),
  suggestion('that is not known', null, [], { answers: { 'language.getInfo': { error: 'the file is gone' } } }),
  suggestion('closed', 'ja', [{ click: 'toast-close' }]),
  suggestion('asks and is canceled', 'de', [{ click: 'toast-action' }, { click: 'language-suggestion-confirm-cancel' }, { wait: 300 }]),
  suggestion('restarts', 'de', [{ answers: { 'language.setLanguageAndRestart': { ok: null } } }, { click: 'toast-action' }, { click: confirm }, { wait: 300 }]),
  suggestion('fails to restart', 'de', [{ answers: { 'language.setLanguageAndRestart': { error: 'the file is read only', after: 100 } } }, { click: 'toast-action' }, { click: confirm }, { wait: 300 }]),
  suggestion('confirmed twice', 'de', [{ click: 'toast-action' }, { click: confirm }, { click: confirm }]),
  suggestion('leaves with its screen', 'de', [{ click: 'leave' }, { click: 'leave' }, { wait: 400 }]),
  suggestion('leaves before it is there', 'de', [], { answers: { 'language.getInfo': { ...offered('de')['language.getInfo'], after: 200 } }, steps: [{ click: 'leave' }, { wait: 500 }] }),
];

const lanes = [toDo, planning, executing];
/** What `buildSwimlaneSignature` makes of columns with nothing but a name, a color and a start in them. */
const signature = (columns: Swimlane[]) => columns.map((column) => [column.id, column.name, column.color, '', '', column.auto_spawn ? '1' : '0', '', column.permission_mode ?? '', '', '', ''].join('\u001f')).join('\u001e');
const untouched = { p1: { defaultAgent: 'claude', defaultModel: null, defaultEffort: null, permissionMode: 'acceptEdits', swimlaneSignature: signature(lanes) } };
const steps = ['defaultsChosen', 'boardShaped', 'taskCreated', 'draggedToAutoSpawnLane', 'taskDetailOpened'];
const fresh = { project: project('p1'), swimlanes: lanes, tasks: [], permissionMode: 'acceptEdits' };
const card1 = { id: 'one', title: 'First task', swimlane_id: toDo.id };
const card2 = { id: 'two', title: 'Second task', swimlane_id: planning.id };

const welcome = (name: string, state: Record<string, unknown>, played: Step[] = []): Walk => ({
  name: `welcome ${name}`, draw: 'welcome', state: { ...fresh, onboardingBaseline: untouched, onboardingChecklistOpen: true, ...state }, steps: played,
});
const welcomes: Walk[] = [
  welcome('of a new project', { onboardingBaseline: undefined }, [{ wait: 300 }, { click: 'onboarding-primary' }, { wait: 400 }]),
  welcome('with no columns yet', { swimlanes: [], onboardingBaseline: undefined }, [{ set: { swimlanes: lanes } }]),
  welcome('without a project', { project: null }),
  ...steps.map((key) => welcome(`to ${key}`, {}, [{ click: `onboarding-step-${key}` }, { wait: 400 }, { set: { onboardingChecklistOpen: true } }])),
  welcome('skipped', { walkthroughStep: 'boardShaped' }, [{ click: 'onboarding-skip' }, { wait: 400 }]),
  welcome('left by Escape', {}, [{ key: 'Escape' }, { wait: 400 }]),
  welcome('goes on', { tasks: [card1], permissionMode: 'plan' }, [{ click: 'onboarding-primary' }, { wait: 400 }]),
  welcome('with another column name', { swimlanes: [toDo, { ...planning, name: 'Design first' }, executing], tasks: [card2] }),
  welcome('with no column that starts an agent', { swimlanes: [toDo] }, [{ click: 'onboarding-step-boardShaped' }, { wait: 400 }]),
  welcome('all done', { onboardingStepsCompleted: { p1: steps } }, [{ click: 'onboarding-primary' }, { wait: 400 }]),
];

const guide = (name: string, step: string | null, played: Step[] = [], state: Record<string, unknown> = {}): Walk => ({
  name: `guide ${name}`, draw: 'walkthrough', width: 700, state: { ...fresh, onboardingBaseline: untouched, walkthroughStep: step, ...state }, steps: [{ wait: 200 }, ...played],
});
const nextStep: Step[] = [{ click: 'walkthrough-next-step' }, { wait: 300 }];
const guides: Walk[] = [
  guide('settings', 'defaultsChosen', [{ set: { permissionMode: 'plan' } }, { wait: 200 }, { set: { settingsOpen: false } }, { wait: 200 }], { settingsOpen: true }),
  guide('settings that are not open yet', 'defaultsChosen', [{ set: { settingsOpen: true } }, { wait: 200 }]),
  guide('board manager', 'boardShaped', [{ key: 'Escape' }, { wait: 200 }, { set: { swimlanes: [toDo, { ...planning, name: 'Design' }, executing] } }, { wait: 200 }], { boardManagerOpen: true }),
  guide('new task', 'taskCreated', [], { boardManagerOpen: true }),
  guide('drag', 'draggedToAutoSpawnLane', [{ click: 'drag' }, { wait: 200 }, { click: 'drag' }, { wait: 200 }, { set: { tasks: [card2] } }, { wait: 200 }], { tasks: [card1] }),
  guide('drag to another column name', 'draggedToAutoSpawnLane', [], { swimlanes: [toDo, { ...planning, name: 'Design first' }] }),
  guide('drag with no column that starts an agent', 'draggedToAutoSpawnLane', [], { swimlanes: [toDo] }),
  guide('task', 'taskDetailOpened', [{ set: { tasks: [] } }, { wait: 200 }], { tasks: [card1, card2] }),
  guide('task that is nowhere', 'taskDetailOpened', [{ set: { tasks: [card2] } }, { wait: 200 }]),
  guide('all the way', 'defaultsChosen', Array.from({ length: 4 }, () => nextStep).flat(), { settingsOpen: true, tasks: [card1] }),
  guide('back to one that was left out', 'taskDetailOpened', nextStep, { tasks: [card2] }),
  guide('stopped', 'draggedToAutoSpawnLane', [{ click: 'walkthrough-skip' }, { wait: 200 }]),
  guide('stopped by Escape', 'draggedToAutoSpawnLane', [{ key: 'Escape' }, { wait: 200 }]),
  guide('under the checklist', 'draggedToAutoSpawnLane', [{ set: { onboardingChecklistOpen: false } }, { wait: 200 }], { onboardingChecklistOpen: true }),
  guide('of another project', 'draggedToAutoSpawnLane', [{ set: { project: project('p2') } }, { wait: 200 }]),
  guide('none', null),
];

export const walks: Walk[] = [
  ...chips, ...menus, ...fields, ...cards, ...agents, ...buttons, ...mascots, ...languages, ...welcomes, ...guides, ...walksOfViews,
  { name: 'floating', draw: 'floating', props: { hasRight: true }, steps: [{ hover: 'artifacts-view-back' }, { wait: 700 }, { click: 'artifacts-view-back' }] },
  { name: 'floating alone', draw: 'floating' },
  zoom('unknown', { zoom: null, fit: null }),
  zoom('full size', { zoom: 0.9961, fit: null, hasWidth: true }),
  zoom('fits its width', { zoom: 0.4375, fit: 'width', hasWidth: true }),
  zoom('fits the view', { zoom: 2.5, fit: 'view', hasWidth: true }),
  ...(['draw', 'select', 'none'] as const).map((tool): Walk => ({
    name: `toolbar ${tool}`, draw: 'toolbar', props: { tool }, steps: [{ hover: 'artifact-tool-draw' }, { wait: 700 }, { click: 'artifact-tool-draw' }, { click: 'artifact-tool-select' }, { click: 'artifact-tool-select' }],
  })),
  { name: 'no agent', draw: 'no-agent', steps: [{ click: 'artifact-choose-agent' }] },
  { name: 'intro', draw: 'intro', width: 900, steps: [{ press: 'artifacts-intro-card' }, { key: 'Escape' }, { press: 'page' }, { click: 'artifacts-intro-dismiss' }] },
  { name: 'intro narrow', draw: 'intro', width: 480 },
  note('beside its mark', [place(1, 100, 200), place(2, 260, 200)], [{ type: 'Bluer' }, { key: 'Shift+Enter' }, { type: 'Bluer\nand\nbigger\nand\nround\nand\nmore\nof it' }, { key: 'Enter' }, { key: 'Enter', repeats: true }, { key: 'Mod+Enter' }, { key: 'Escape' }]),
  note('at the right edge', [place(1, 1100, 700)]),
  note('not drawn yet', [place(2, 100, 200)]),
  note('of a mark that is new', [place(1, 700, 20, true)], [], { pending: true, focusKey: 0 }),
  note('while the canvas moves', [place(1, 100, 200)], [], { moving: true }),
];
