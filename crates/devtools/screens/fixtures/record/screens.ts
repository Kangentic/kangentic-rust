// The two screens: what they draw, and what each of their buttons does in the app.
import '../../../../../scripts/port-record-page';
import * as react from 'react';
import { Fragment, createElement as h, isValidElement } from 'react';
import type { ReactElement, ReactNode } from 'react';
import { drawn } from '../../../../../scripts/port-record-page';
import { DevToolsSections } from '../../../../../src/devtools/renderer/DevToolsSections';
import { TestHarness } from '../../../../../src/devtools/renderer/TestHarness';
import { SettingsPanelProvider } from '../../../../../src/renderer/components/settings/shared';
import { SETTINGS_BY_ID } from '../../../../../src/renderer/components/settings/settings-registry';
import registryText from '../../../../../src/renderer/components/settings/settings-registry.ts?raw';
import { useAnnouncementsStore } from '../../../../../src/renderer/stores/announcements-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { DEFAULT_CONFIG } from '../../../../../src/shared/types';

// A recording is built as a packaged app is, whose registry leaves these out. Their words are the original's own.
for (const [, id, label, description] of registryText.matchAll(/id: '(developer\.\w+)', tabId: 'developer', label: msg`([^`]*)`, description: msg`([^`]*)`/g)) {
  SETTINGS_BY_ID[id] ??= { id, tabId: 'developer', label, description, scope: 'global' };
}

const page = (globalThis as unknown as { window: Record<string, unknown> }).window;
const inDocument = (globalThis as unknown as { document: Record<string, unknown> }).document;

const plain = (text: string): string => text.replace(/&quot;/g, '"').replace(/&#x27;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
const shown: Record<string, (value: string) => string> = {
  class: (value) => value.split(/\s+/).filter(Boolean).join(' '),
  style: (value) => value.split(';').filter(Boolean).map((part) => part.replace(/\s*:\s*/, ': ').trim()).sort().join('; '),
};
/** The markup as a list of tags and texts, each tag with its attributes sorted. */
const pieces = (html: string): string[] => (html.match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .map(([, key, value]) => `${key}=${(shown[key] ?? String)(plain(value))}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});

type Props = Record<string, unknown> & { children?: ReactNode };

/** The element with this test id, as it is written in the screen. A part of its own is not drawn. */
function find(node: ReactNode, testId: string): Props | undefined {
  if (Array.isArray(node)) {
    for (const child of node) {
      const found = find(child, testId);
      if (found) return found;
    }
    return undefined;
  }
  if (!isValidElement(node)) return undefined;
  const props = node.props as Props;
  if (props['data-testid'] === testId || props.testId === testId || props.label === testId) return props;
  return find(props.children, testId);
}

/** What a screen returns, with the props of everything in it. */
function written(screen: () => ReactElement, around: (inside: ReactElement) => ReactElement = (inside) => inside): ReactElement {
  let result: ReactElement | null = null;
  const Reads = () => {
    result = screen();
    return null;
  };
  drawn(around(h(Reads)));
  if (!result) throw new Error('the screen drew nothing');
  return result;
}

interface Scenario {
  /** No `window.electronAPI.dev`, as outside a preview. */
  noDev?: boolean;
  answers?: Record<string, unknown>;
  /** The text of the error a call ends with. */
  fails?: Record<string, string>;
  project?: { id: string; path: string } | null;
  lanes?: { id: string; role: string | null }[];
  worktrees?: (string | null)[];
  seed?: number;
  /** A page that cannot draw. */
  noCanvas?: boolean;
  /** The switch of the low memory was pressed before. */
  isLowMemory?: boolean;
}

/** The page's `Math.random`, the same one in the test. */
function dice(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state * 16807) % 2147483647;
    return state / 2147483647;
  };
}

/** Two of the states hold the time the original was loaded at. A status only goes to a store, so its keys are sorted. */
const undated = (status: object) => Object.fromEntries(Object.entries(status).sort().map(([key, value]) => [key, key.endsWith('Date') || key.endsWith('At') ? new Date(0).toISOString() : value]));

function prepare(scenario: Scenario): unknown[][] {
  const said: unknown[][] = [];
  const call = (name: string, value: (...given: never[]) => unknown = () => undefined) => async (...given: never[]) => {
    said.push([name, ...given]);
    const failure = scenario.fails?.[name];
    if (failure !== undefined) throw new Error(failure);
    return value(...given);
  };
  const asks = ['createEphemeralProject', 'seedGitChanges', 'seedLargeConversation', 'seedUsageData', 'seedArtifacts', 'simulateLowMemory', 'seedKnowledgeGraph', 'seedKnowledgeGraphReal'];
  const dev = Object.fromEntries(asks.map((name) => [name, call(name, () => scenario.answers?.[name])]));
  page.electronAPI = { platform: 'win32', dev: scenario.noDev ? undefined : dev };
  page.openArtifactsView = (taskId: string, artifactId: string | null) => void said.push(['openArtifactsView', taskId, artifactId]);
  const project = scenario.project === undefined ? { id: 'project-1', path: '/work/app' } : scenario.project;
  useProjectStore.setState({ currentProject: project, loadProjects: call('loadProjects'), openProject: call('openProject') } as never);
  useBoardStore.setState({
    swimlanes: scenario.lanes ?? [{ id: 'lane-plan', role: null }, { id: 'lane-todo', role: 'todo' }, { id: 'lane-second', role: 'todo' }],
    tasks: (scenario.worktrees ?? []).map((worktree_path) => ({ worktree_path })),
    createTask: call('createTask', () => ({ id: 'task-9', display_id: 41 })),
    loadBoard: call('loadBoard'),
  } as never);
  useToastStore.setState({ addToast: ({ title, message, variant }: Record<string, string>) => void said.push(['toast', variant, title, message]) } as never);
  useSessionStore.setState({ setConversationSessionId: (id: string) => void said.push(['showConversation', id]) } as never);
  useUsageDashboardStore.setState({ loadDashboardStats: call('reloadUsage') } as never);
  useConfigStore.setState({
    updateConfig: call('updateConfig'),
    resetOnboarding: call('resetOnboarding'),
    setOnboardingChecklistOpen: (open: boolean) => void said.push(['openChecklist', open]),
  } as never);
  useUpdaterStore.setState({ receiveStatus: (status: object) => void said.push(['updateStatus', undated(status)]), openPage: () => void said.push(['openUpdates']) } as never);
  useAnnouncementsStore.setState({ receiveHistory: (history: unknown) => void said.push(['announcements', history]) } as never);
  return said;
}

// The first states of the panel, in its order: each says whether a button works, or is on.
const BUTTONS = ['dev-create-task', 'dev-create-project', 'dev-seed-changes', 'dev-seed-large-conversation', 'dev-seed-usage-data', 'dev-seed-artifacts', 'dev-simulate-low-memory', 'dev-seed-knowledge-graph'];
type UseState = (initial: unknown) => [unknown, (next: unknown) => void];
const inside = (react as unknown as { __CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE: { H: { useState: UseState } } }).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;

/** The panel as it is written. Drawing to text keeps no state, so each change is written down in `works`. */
function harness(works: [string, unknown][], isLowMemory: boolean): ReactElement {
  const real = inside.H;
  let states = 0;
  inside.H = {
    ...real,
    useState: (initial) => {
      const button = BUTTONS[states];
      states += 1;
      const [value, set] = real.useState(button === 'dev-simulate-low-memory' ? isLowMemory : initial);
      return [value, button ? (next) => void works.push([button, next]) : set];
    },
  };
  try {
    return TestHarness();
  } finally {
    inside.H = real;
  }
}

const settled = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** Lets a button draw a picture, and writes down how. */
function canvas(drew: string[], canDraw: boolean): void {
  inDocument.createElement = () => {
    const context = {
      fillStyle: '',
      font: '',
      fillRect: (...box: number[]) => void drew.push([context.fillStyle, ...box].join(' | ')),
      fillText: (...text: unknown[]) => void drew.push([context.fillStyle, context.font, ...text].join(' | ')),
    };
    return { width: 0, height: 0, getContext: () => (canDraw ? context : null), toDataURL: (type: string) => `data:${type};base64,cGljdHVyZQ==` };
  };
}

async function pressHarness(testId: string, scenario: Scenario): Promise<{ said: unknown[][]; drew: string[]; works: [string, unknown][] }> {
  const said = prepare(scenario);
  const drew: string[] = [];
  const works: [string, unknown][] = [];
  canvas(drew, !scenario.noCanvas);
  const [random, info] = [Math.random, console.info];
  console.info = (line: string) => void said.push(['log', line]);
  Math.random = dice(scenario.seed ?? 1);
  try {
    const button = find(written(() => harness(works, scenario.isLowMemory ?? false)), testId);
    if (!button) throw new Error(`nothing is called ${testId}`);
    (button.onClick as () => void)();
    await settled();
  } finally {
    Object.assign(Math, { random });
    console.info = info;
  }
  return { said, drew, works };
}

type Developer = Record<string, boolean> | null;
const configOf = (developer: Developer) => ({ ...DEFAULT_CONFIG, developer: developer ?? undefined }) as never;

async function pressSections(name: string, value: boolean | null, scenario: Scenario): Promise<unknown[][]> {
  const said = prepare(scenario);
  const warn = console.warn;
  console.warn = (line: string, error: Error) => void said.push(['warn', `${line} ${String(error)}`]);
  const updateSetting = (partial: unknown, scope: string) => void said.push(['setting', partial, scope]);
  const around = (inside: ReactElement) => h(SettingsPanelProvider, { value: { updateSetting } }, inside);
  try {
    const props = find(written(() => DevToolsSections({ globalConfig: configOf(null) }), around), name);
    if (!props) throw new Error(`nothing is called ${name}`);
    if (value === null) (props.onClick as () => void)();
    else (props.onChange as (next: boolean) => void)(value);
    await settled();
  } finally {
    console.warn = warn;
  }
  return said;
}

const changes = (repos: number) => ({ dir: '/work', repos, commits: 3, committed: 9, staged: 2, working: 5 });
const real = (pendingChunks: number, modelTag = 'bge-small@q8-cls') => ({ documents: 812, chunks: 9001, tasks: 12, dimensions: 384, sourceProject: 'web', pendingChunks, modelTag });
const synthetic = (pendingChunks: number, modelTag: string) => ({ documents: 240, chunks: 1200, clusters: 8, tasks: 4, dimensions: 768, pendingChunks, modelTag });
const conversation = { sessionId: 'session-7', taskId: 'task-7', filePath: '/work/a.jsonl', turnsAdded: 3000, totalTurns: 6000 };
const usage = (projects: number) => ({ sessions: 120, turns: 3400, days: 60, projects });
const added = { id: 'project-2', name: 'preview two', path: '/work/two', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 1, last_opened: '', created_at: '' };
const REMOTE = "Error invoking remote method 'dev:x': Error: the disk is full";

export default {
  'test-harness-markup': {
    call: (stored: string | null) => {
      prepare({});
      (page.localStorage as { getItem: unknown }).getItem = () => stored;
      const html = pieces(drawn(h(TestHarness)));
      (page.localStorage as { getItem: unknown }).getItem = () => null;
      return html;
    },
    inputs: [[null], ['true']],
  },
  'dev-sections-markup': {
    call: (developer: Developer, hasProject: boolean) => {
      prepare({ project: hasProject ? undefined : null });
      return pieces(drawn(h(Fragment, null, h(DevToolsSections, { globalConfig: configOf(developer) }))));
    },
    // A switch with nothing stored follows how the original was built, which the walks look at.
    inputs: [[{ previewInspectionServer: true, previewEvalEnabled: true, stallProfiler: true }, true], [{ previewInspectionServer: true, previewEvalEnabled: true, stallProfiler: true }, false], [{ previewInspectionServer: false, previewEvalEnabled: false, stallProfiler: false }, true], [{ previewInspectionServer: true, previewEvalEnabled: false, stallProfiler: true }, true]],
  },
  'press-test-harness': {
    call: pressHarness,
    inputs: [
      ...[1, 2, 3, 77, 1234, 99999, 20240607, 2147483600].map((seed) => ['dev-create-task', { seed }]),
      ['dev-create-task', { seed: 3, noCanvas: true }],
      ['dev-create-task', { lanes: [{ id: 'a', role: null }, { id: 'b', role: 'done' }] }],
      ['dev-create-task', { seed: 5, fails: { createTask: REMOTE } }],
      ['dev-create-project', { answers: { createEphemeralProject: added } }],
      ['dev-create-project', { noDev: true }],
      ['dev-create-project', { fails: { createEphemeralProject: REMOTE } }],
      ['dev-seed-changes', { answers: { seedGitChanges: changes(1) } }],
      ['dev-seed-changes', { answers: { seedGitChanges: changes(3) }, worktrees: ['/w/1', null, '', '/w/2', '/w/1', '/work/app'] }],
      ['dev-seed-changes', { project: null }],
      ['dev-seed-changes', { noDev: true }],
      ['dev-seed-changes', { fails: { seedGitChanges: 'No repository here.' } }],
      ['dev-seed-large-conversation', { answers: { seedLargeConversation: conversation } }],
      ['dev-seed-large-conversation', { project: null }],
      ['dev-seed-large-conversation', { noDev: true }],
      ['dev-seed-large-conversation', { fails: { seedLargeConversation: REMOTE } }],
      ['dev-seed-usage-data', { answers: { seedUsageData: usage(1) } }],
      ['dev-seed-usage-data', { answers: { seedUsageData: usage(0) }, project: null }],
      ['dev-seed-usage-data', { noDev: true }],
      ['dev-seed-usage-data', { fails: { seedUsageData: REMOTE } }],
      ['dev-seed-artifacts', { answers: { seedArtifacts: { artifacts: 9 } } }],
      ['dev-seed-artifacts', { noDev: true }],
      ['dev-seed-artifacts', { project: null }],
      ['dev-seed-artifacts', { lanes: [] }],
      ['dev-seed-artifacts', { fails: { createTask: 'no' } }],
      ['dev-seed-artifacts', { fails: { seedArtifacts: REMOTE } }],
      ['dev-simulate-low-memory', {}],
      ['dev-simulate-low-memory', { noDev: true }],
      ['dev-simulate-low-memory', { fails: { simulateLowMemory: REMOTE } }],
      ['dev-simulate-low-memory', { isLowMemory: true }],
      ['dev-simulate-low-memory', { isLowMemory: true, fails: { simulateLowMemory: REMOTE } }],
      ['dev-seed-knowledge-graph', { answers: { seedKnowledgeGraphReal: real(0) } }],
      ['dev-seed-knowledge-graph', { answers: { seedKnowledgeGraphReal: real(64, 'a model nobody knows') } }],
      ['dev-seed-knowledge-graph', { answers: { seedKnowledgeGraphReal: { unavailable: 'no index' }, seedKnowledgeGraph: synthetic(40, 'granite-r2@q8-cls') } }],
      ['dev-seed-knowledge-graph', { answers: { seedKnowledgeGraphReal: { unavailable: 'no index' }, seedKnowledgeGraph: synthetic(0, 'nothing') } }],
      ['dev-seed-knowledge-graph', { noDev: true }],
      ['dev-seed-knowledge-graph', { fails: { seedKnowledgeGraphReal: REMOTE } }],
      ['dev-seed-knowledge-graph', { answers: { seedKnowledgeGraphReal: { unavailable: 'no index' } }, fails: { seedKnowledgeGraph: REMOTE } }],
      ['dev-seed-knowledge-graph', { answers: { seedKnowledgeGraphReal: real(1) }, fails: { updateConfig: 'the settings are locked' } }],
    ],
  },
  'press-dev-sections': {
    call: pressSections,
    // A test of the port runs with no page, and has this time there.
    now: '1970-01-01T00:00:00.000Z',
    inputs: [
      ['Inspection bridge', false, {}], ['Allow unsafe operations', true, {}], ['Stall profiler', false, {}],
      ...['checking', 'ready', 'ready-password', 'waiting', 'blocked-password', 'up-to-date'].map((state) => [`dev-trigger-update-${state}`, null, {}]),
      ['dev-trigger-announcements-feed', null, {}],
      ['dev-trigger-onboarding-checklist', null, {}],
      ['dev-trigger-onboarding-checklist', null, { project: null }],
      ['dev-trigger-onboarding-checklist', null, { fails: { resetOnboarding: 'the file is locked' } }],
    ],
  },
};
