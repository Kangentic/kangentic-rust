// What `scripts/port-walk.ts` plays, in the original and in the port: how the test panel is dragged, folded and opened, how
// its buttons look while they work, and what the two cards of a development build do. No spec of the original covers
// these screens, so the cases are the branches of the originals. What each button does in the app is recorded, so one
// that works, one that fails and one that is refused are enough here.
import type { Answers, State, Step, Walk } from '../../../../../scripts/port-walk';

const harness = (name: string, steps: Step[], state: State = {}, answers: Answers = {}): Walk => ({ name, draw: 'harness', width: 700, state, answers, steps });
const sections = (name: string, steps: Step[], state: State = {}, width = 700): Walk => ({ name, draw: 'sections', width, state, steps });

const FOLD = 'dev-test-harness-collapse';
const OPEN = 'dev-test-harness-expand';
const later = (ok: unknown) => ({ ok, after: 300 });
const usage = { sessions: 120, turns: 3400, days: 60, projects: 2 };
const drag = (what: string, ...ways: [number, number][]): Step[] => [{ down: what }, ...ways.map((moveTo): Step => ({ moveTo })), { up: true }];
const row = (name: string) => `css:[data-testid="setting-row-developer.${name}"]`;

export const walks: Walk[] = [
  harness('the panel folds to its icon and opens in place', [{ click: FOLD }, { click: OPEN }, { click: FOLD }]),
  harness('a panel that was folded comes up folded', [{ click: OPEN }], { collapsed: true }),
  harness('the panel is dragged', drag(FOLD, [2, 2], [3, 3], [120.5, 60.25], [1, 1], [200, -90])),
  harness('a press that hardly moves is a click', [{ focus: FOLD }, ...drag(FOLD, [2, 2]), { key: 'Enter' }]),
  harness('the click at the end of a drag does not fold it, and the next one does', [{ focus: FOLD }, ...drag(FOLD, [80, 40]), { key: 'Enter' }, { key: 'Enter' }]),
  harness('it stays in the window and below the title bar', drag(FOLD, [-900, -900], [4000, 4000], [-900, 4000], [4000, -900])),
  harness('it follows the pointer no more once that is up', [...drag(FOLD, [50, 50]), { moveTo: [300, 100] }]),
  harness('the icon is dragged', [...drag(OPEN, [150, 100]), { click: OPEN }], { collapsed: true }),
  harness('a panel that opens at the lower edge moves up', [{ click: FOLD }, ...drag(OPEN, [300, 4000]), { click: OPEN }, { click: FOLD }]),
  harness('one that was never open is not moved up', [...drag(OPEN, [300, 4000]), { click: OPEN }, { click: FOLD }, { click: OPEN }], { collapsed: true }),
  harness('another button of the mouse does not drag it', [{ down: FOLD, button: 1 }, { moveTo: [100, 50], on: FOLD }, { up: true, on: FOLD }]),
  harness('a button is off while it works', [{ click: 'dev-seed-usage-data' }, { click: 'dev-seed-usage-data' }, { wait: 400 }, { click: 'dev-seed-usage-data' }, { wait: 400 }], {}, { seedUsageData: later(usage) }),
  harness('a button is on again after a failure', [{ click: 'dev-seed-changes' }, { wait: 400 }], {}, { seedGitChanges: { error: 'the disk is full', after: 300 } }),
  harness('two buttons work side by side', [{ click: 'dev-create-project' }, { click: 'dev-seed-artifacts' }, { wait: 200 }, { wait: 300 }], {}, {
    createEphemeralProject: { error: 'no', after: 300 }, seedArtifacts: { ok: { artifacts: 9 }, after: 150 },
  }),
  harness('a button goes on while the panel is folded', [{ click: 'dev-seed-usage-data' }, { click: FOLD }, { click: OPEN }, { wait: 400 }], {}, { seedUsageData: later(usage) }),
  harness('each other button says that it works', [
    { click: 'dev-seed-large-conversation' }, { click: 'dev-seed-knowledge-graph' }, { click: 'dev-create-task' }, { wait: 400 },
  ], {}, {
    seedLargeConversation: { error: 'no', after: 300 }, seedKnowledgeGraphReal: { error: 'no', after: 300 }, createTask: { error: 'no', after: 300 },
  }),
  // Its picture is in what the app was asked to add, so this compares what the two pages draw. With this seed the
  // labels take as many random numbers in Chromium as in the port. How V8 shuffles them differs between its versions.
  harness('a task is added with its pictures', [{ click: 'dev-create-task' }], { seed: 8 }),
  harness('low memory goes on and off', [{ click: 'dev-simulate-low-memory' }, { click: 'dev-simulate-low-memory' }]),
  harness('low memory shows as on once the app took it', [{ click: 'dev-simulate-low-memory' }, { wait: 400 }], {}, { simulateLowMemory: later(null) }),
  harness('low memory that fails stays as it was', [
    { click: 'dev-simulate-low-memory' }, { answers: { simulateLowMemory: { ok: null } } }, { click: 'dev-simulate-low-memory' },
    { answers: { simulateLowMemory: { error: 'the disk is full' } } }, { click: 'dev-simulate-low-memory' },
  ], {}, { simulateLowMemory: { error: 'the disk is full' } }),
  harness('outside a preview it says so', [{ click: 'dev-create-project' }, { click: 'dev-simulate-low-memory' }], { noDev: true }),

  sections('a switch nobody touched is on', [{ click: row('previewInspectionServer') }, { click: row('previewInspectionServer') }]),
  sections('the row of a switch turns it too', [{ click: 'css:div:has(> [data-testid="setting-row-developer.stallProfiler"])' }, { click: row('previewEvalEnabled') }], { developer: { stallProfiler: false } }),
  sections('what is stored shows', [{ set: { developer: { previewInspectionServer: true, previewEvalEnabled: false } } }], { developer: { previewInspectionServer: false } }),
  sections('the info of a switch', [{ moveOn: 'css:[aria-label="About Allow unsafe operations"]' }, { wait: 500 }]),
  sections('the checklist needs a project', [
    { click: 'dev-trigger-onboarding-checklist' }, { set: { project: { id: 'project-2', path: '/work/two' } } }, { click: 'dev-trigger-onboarding-checklist' }, { set: { project: null } },
  ], { project: null }),
  sections('an updater status is shown', [{ click: 'dev-trigger-update-checking' }, { click: 'dev-trigger-update-blocked-password' }]),
  sections('the cards in little room', [], {}, 420),
];
