/**
 * Plays steps on the windows of `src/renderer/pop-out/` and writes down, after each step, what the original did:
 *
 * - `log`: every call to the main process and to a part of another crate, and every failure report, in order;
 * - `hears` and `stops`: the pushes it began or ended to listen to, by name, since their order says nothing;
 * - `html`, `title` and `focused` (the terminals this window shows), when the step changed them;
 * - `sessions`: what changed in the session state, as `scenario.ts` writes it;
 * - `closing`: the window was marked as one that closes;
 * - `project`: the path of the project that is open, when it changed.
 *
 * `tests/recorded/pop_out/` plays the same steps on the port.
 */
import { main, settle, timers } from './window';
import { body, click, dispatch, PageElement, pageFacts, written } from './pop-out-page';
import { createElement, type ComponentType, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { changes, dataOf, emptyBoard, emptySessions, realSessionActions, revive, type Data } from './scenario';
import { acts, commandWindowManager, monitorWindowManager, plain, taskChanges } from './pop-out-parts';
import * as closing from '../../../../../../src/renderer/utils/window-closing';
import { isTerminalFocused, syncFocusedTerminals } from '../../../../../../src/renderer/utils/focused-terminals';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import * as panelModule from '../../../../../../src/renderer/stores/session-store/task-changes-panel-slice';
import { buildSessionByTaskId } from '../../../../../../src/renderer/stores/session-store/session-index';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../../src/renderer/stores/knowledge-graph-store';
import { useLocalArtifactsStore } from '../../../../../../src/renderer/stores/local-artifacts-store';
import { useMonitorStore } from '../../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useUsageDashboardStore } from '../../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowStore } from '../../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import { DetachableSurfaceHeader } from '../../../../../../src/renderer/pop-out/DetachableSurfaceHeader';
import { PopOutButton } from '../../../../../../src/renderer/pop-out/PopOutButton';
import { PopOutSurfaceRoot, PopOutWarmShell } from '../../../../../../src/renderer/pop-out/PopOutSurfaceRoot';
import { PopOutWindowControls } from '../../../../../../src/renderer/pop-out/PopOutWindowControls';
import { receivePopOutOpenSet } from '../../../../../../src/renderer/pop-out/pop-out-changed';
import { isPopOutWindow, readPopOutDescriptor, readWarmPopOutKind } from '../../../../../../src/renderer/pop-out/read-descriptor';
import { getSurface } from '../../../../../../src/renderer/pop-out/surface-registry';
import { isTaskPoppedOut, useTaskPoppedOut } from '../../../../../../src/renderer/pop-out/task-popped-out';
import { usePopOut } from '../../../../../../src/renderer/pop-out/usePopOut';
import { usePopOutPrewarm } from '../../../../../../src/renderer/pop-out/usePopOutPrewarm';
import { changesFileDiffPaneLoader } from '../../../../../../src/renderer/pop-out/roots/changes-file-diff-pane-loader';
import { changesPanelLoader } from '../../../../../../src/renderer/pop-out/roots/changes-panel-loader';
import { POPOUT_KINDS, type PopOutDescriptor, type PopOutKind } from '../../../../../../src/shared/pop-out/pop-out';
import type { Session } from '../../../../../../src/shared/types';

/** Whether a call goes to the main process, and not to a store or a part. The main process reports its own failures. */
const isMessage = (name: string): boolean => !/^(config\.load|session\.|diff\.)/.test(name);

/** What a step changes in the stores. The names are those of the Rust half. */
interface Changed {
  sessions?: Data;
  board?: Data;
  project?: { id: string; path: string } | null;
  config?: Data;
  configLoaded?: boolean;
  openPopOuts?: string[];
  commandSlots?: string[];
  taskWindow?: string | null;
  watchedWorkflows?: string[];
  taskChanges?: Data;
  windowInALayer?: boolean;
}

export interface PopOutScenario {
  about: string;
  /** What the preload says this window is. */
  window?: { descriptor?: PopOutDescriptor; warmKind?: string; hash?: string };
  start?: Changed;
  /** Answers that come at once. Any other call waits for an `answer` or a `fail` step. */
  replies?: Data;
  steps: PopOutStep[];
}

export type PopOutStep =
  /** Shows a component, or gives the one that shows other properties. */
  | { mount: string; with: unknown }
  | { unmount: true }
  | { push: string; with?: unknown[] }
  | { answer: string; value?: unknown }
  | { fail: string; message: string }
  | { click: string }
  | { act: string; with?: unknown[] }
  | { key: string; owned?: true }
  | { unload: true }
  | { openSet: string[] }
  | { set: Changed }
  | { wait: number };

const TERMINALS = ['s1', 's2', 'shell-1'];

/** Small components around what the main window uses of these files. */
const tests: Record<string, ComponentType<never>> = {
  surface: PopOutSurfaceRoot as ComponentType<never>,
  warm: PopOutWarmShell as ComponentType<never>,
  button: (({ descriptor, opens, ...rest }: { descriptor: PopOutDescriptor; opens?: boolean }) =>
    createElement(PopOutButton, { ...descriptor, ...rest, ...(opens ? { onOpen: () => main.call('onOpen', []) } : {}) })) as ComponentType<never>,
  header: (({ descriptor, actions, ...rest }: { descriptor: PopOutDescriptor; actions?: string }) =>
    createElement(DetachableSurfaceHeader, { ...descriptor, ...rest, actions, children: 'A title' })) as ComponentType<never>,
  window: (({ descriptor }: { descriptor: PopOutDescriptor }) => {
    const { isOpen, close } = usePopOut(descriptor.kind, descriptor.params);
    return createElement('button', { 'data-testid': 'close', onClick: close }, isOpen ? 'open' : 'closed');
  }) as ComponentType<never>,
  controls: (({ closes }: { closes?: boolean }) =>
    createElement(PopOutWindowControls, closes ? { onClose: () => main.call('onClose', []) } : {})) as ComponentType<never>,
  prewarm: (({ kind, wanted }: { kind: PopOutKind; wanted: boolean }) => {
    usePopOutPrewarm(kind, wanted);
    return null;
  }) as ComponentType<never>,
  poppedOut: (({ projectId, taskId }: { projectId: string | null; taskId: string }) =>
    `${useTaskPoppedOut(projectId, taskId)} ${isTaskPoppedOut(projectId ?? '', taskId)}`) as unknown as ComponentType<never>,
};

/** Puts functions that only write down their call in place of actions of stores that other crates own. */
function stand(store: { setState: (state: never) => void }, name: string, actions: string[]): void {
  store.setState(Object.fromEntries(actions.map((action) => [action, (...values: unknown[]) => main.call(`${name}.${action}`, values)])) as never);
}
const emptyConfig = useConfigStore.getState().config;
function standIns(): void {
  stand(useProjectStore, 'project', ['loadProjects', 'loadCurrent']);
  stand(useConfigStore, 'config', ['loadConfig', 'loadAgentList', 'updateConfig']);
  stand(useSessionStore, 'session', ['syncSessions', 'syncQueueSnapshot', 'removeSession', 'updateSessionStatus',
    'markFirstOutput', 'updateActivity', 'updateMessageTrail', 'setQueueSnapshot', 'setSpawnProgress']);
  stand(useMonitorStore, 'monitor', ['open', 'hydrateView', 'applyActivity', 'applySnapshot', 'loadSnapshot']);
  stand(useKnowledgeGraphStore, 'knowledgeGraph', ['open', 'close']);
  stand(useUsageDashboardStore, 'usage', ['open']);
  stand(useWorkflowStore, 'workflow', ['loadAllWorkflows', 'loadWatchedDetails', 'handleChanged']);
  stand(useWorkflowsPageStore, 'workflowsPage', ['open', 'openWorkflow']);
  stand(useLocalArtifactsStore, 'localArtifacts', ['applyPublishEnded', 'applyBuildEnded', 'loadKnownTasks']);
}

function change(changed: Changed): void {
  if (changed.sessions) {
    const sessions = revive(changed.sessions) as Data;
    if (sessions.sessions) sessions._sessionByTaskId = buildSessionByTaskId(sessions.sessions as Session[]);
    useSessionStore.setState(sessions as never);
  }
  if (changed.board) useBoardStore.setState(revive(changed.board) as never);
  if (changed.project !== undefined) useProjectStore.setState({ currentProject: changed.project as never });
  if (changed.config) {
    const config: Data = { ...useConfigStore.getState().config };
    for (const [key, value] of Object.entries(changed.config)) {
      config[key] = typeof value === 'object' ? { ...(config[key] as Data), ...(value as Data) } : value;
    }
    useConfigStore.setState({ config: config as never });
  }
  if (changed.configLoaded !== undefined) useConfigStore.setState({ configLoaded: changed.configLoaded });
  if (changed.openPopOuts) usePopOutStore.getState().setOpen(changed.openPopOuts);
  if (changed.commandSlots) {
    commandWindowManager.store.setState({ windows: Object.fromEntries(changed.commandSlots.map((anchor) => [`of-${anchor}`, { id: `of-${anchor}`, anchor }])) });
  }
  if (changed.taskWindow !== undefined) {
    const anchor = changed.taskWindow;
    monitorWindowManager.store.setState({ windows: anchor === null ? {} : { 'window-1': { id: 'window-1', anchor } } });
  }
  if (changed.watchedWorkflows) {
    useWorkflowStore.setState({ watchedDetails: Object.fromEntries(changed.watchedWorkflows.map((id) => [id, {}])) as never });
  }
  if (changed.taskChanges) taskChanges.setState(changed.taskChanges);
  if (changed.windowInALayer !== undefined) pageFacts.hasWindowInALayer = changed.windowInALayer;
}

interface Waiting { name: string; resolve: (value: unknown) => void; reject: (error: Error) => void }

async function settleAll(): Promise<void> {
  // An answer can draw something whose effect asks again.
  for (let round = 0; round < 4; round += 1) await settle();
}

async function play(scenario: PopOutScenario): Promise<unknown[]> {
  let log: unknown[] = [];
  let hears: string[] = [];
  let stops: string[] = [];
  const waiting: Waiting[] = [];
  const listeners = new Map<string, Set<(...values: unknown[]) => void>>();
  const replies = scenario.replies ?? {};
  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, Date: globalThis.Date, console: globalThis.console };
  timers.reset();
  class HeldDate extends real.Date {
    constructor(...values: unknown[]) { super(...(values.length === 0 ? [timers.now] : values) as [number]); }
    static now(): number { return timers.now; }
  }
  Object.assign(globalThis, {
    setTimeout: (run: () => void, delay: number) => {
      const id = timers.next++;
      timers.waiting.set(id, { due: timers.now + delay, run });
      return id;
    },
    clearTimeout: (id: number) => { timers.waiting.delete(id); },
    Date: HeldDate,
    // The originals also say on the console what they report.
    console: { ...real.console, warn: () => undefined, error: () => undefined },
  });
  main.call = (name, values) => {
    if (/\.on[A-Z]/.test(name)) {
      const listener = values[0] as (...values: unknown[]) => void;
      if (!listeners.has(name)) listeners.set(name, new Set());
      listeners.get(name)?.add(listener);
      hears.push(name);
      return () => { listeners.get(name)?.delete(listener); stops.push(name); };
    }
    // A missing value and `null` at the end say the same.
    const given = values.map((value) => (value === undefined || typeof value === 'function' ? null : plain(value)));
    while (given.length > 0 && given.at(-1) === null) given.pop();
    log.push(['call', name, ...given]);
    if (name in replies) return Promise.resolve(revive(replies[name]));
    return new Promise((resolve, reject) => { waiting.push({ name, resolve, reject }); });
  };
  main.facts = {
    'popOut.getDescriptor': () => scenario.window?.descriptor ?? null,
    'popOut.warmKind': scenario.window?.warmKind ?? null,
  };
  globalThis.location.hash = scenario.window?.hash ?? '';

  const panel = panelModule.taskChangesPanelModuleState;
  Object.assign(panel, { lastBrowserNavigateRequestId: 0, saveProjectId: null });
  panel.detailViewPendingSaves.clear();
  panel.detailViewSaveTimers.clear();
  panel.detailViewSavesInFlight.clear();
  closing.windowClosingState.closing = false;
  syncFocusedTerminals(new Set());
  resetRendererFailureReports();
  setRendererFailureSink((_error, tags) => { log.push(['report', tags.area, tags.op]); });
  acts.clear();
  Object.assign(pageFacts, { title: '', hasWindowInALayer: false });
  useBoardStore.setState(emptyBoard as never);
  useSessionStore.setState({ ...realSessionActions, ...emptySessions } as never);
  standIns();
  change({
    project: null, configLoaded: false, openPopOuts: [], commandSlots: [], taskWindow: null, watchedWorkflows: [],
    taskChanges: { changes: null, loading: true, error: null },
  });
  useConfigStore.setState({ config: emptyConfig });
  change(scenario.start ?? {});
  await settle();
  log = [];

  const container = body.appendChild(new PageElement('main')) as PageElement;
  let root: Root | null = null;
  const shows = (): { html: string; title: string; focused: string[]; project: string | null } => ({
    html: [...container.childNodes, ...body.childNodes.filter((child) => child !== container)].map(written).join(''),
    title: pageFacts.title,
    focused: TERMINALS.filter(isTerminalFocused),
    project: useProjectStore.getState().currentProject?.path ?? null,
  });
  const parts: unknown[] = [];
  let before = shows();
  try {
    for (const step of scenario.steps) {
      const sessionsBefore = dataOf(useSessionStore.getState());
      const wasClosing = closing.isWindowClosing();
      resetRendererFailureReports();
      if ('mount' in step) {
        root ??= createRoot(container as unknown as Element);
        const shown = createElement(tests[step.mount], step.with as never) as ReactNode;
        root.render(createElement(I18nProvider, { i18n }, shown));
      } else if ('unmount' in step) {
        root?.unmount();
      } else if ('push' in step) {
        const heard = listeners.get(step.push);
        if (!heard?.size) throw new Error(`nothing hears ${step.push} in "${scenario.about}"`);
        for (const listener of [...heard]) listener(...((step.with ?? []).map(revive)));
      } else if ('click' in step) {
        click(step.click);
      } else if ('act' in step) {
        const act = acts.get(step.act);
        if (!act) throw new Error(`no ${step.act} in "${scenario.about}"`);
        act(...((step.with ?? []) as never[]));
      } else if ('key' in step) {
        dispatch('keydown', { key: step.key, owned: step.owned });
      } else if ('unload' in step) {
        dispatch('beforeunload');
      } else if ('openSet' in step) {
        receivePopOutOpenSet(step.openSet);
      } else if ('set' in step) {
        change(step.set);
      } else if ('wait' in step) {
        timers.advance(step.wait);
      } else {
        const name = 'answer' in step ? step.answer : step.fail;
        const index = waiting.findIndex((call) => call.name === name);
        if (index < 0) throw new Error(`nothing waits for ${name} in "${scenario.about}"`);
        const [call] = waiting.splice(index, 1);
        if ('answer' in step) call.resolve(revive(step.value));
        else call.reject(new Error(isMessage(name) ? `Error invoking remote method '${name}': ${step.message}` : step.message));
      }
      await settleAll();
      const now = shows();
      const sessions = changes(sessionsBefore, dataOf(useSessionStore.getState()));
      parts.push({
        ...(log.length > 0 ? { log } : {}),
        ...(hears.length > 0 ? { hears: hears.sort() } : {}),
        ...(stops.length > 0 ? { stops: stops.sort() } : {}),
        ...(now.html !== before.html ? { html: now.html } : {}),
        ...(now.title !== before.title ? { title: now.title } : {}),
        ...(now.focused.join() !== before.focused.join() ? { focused: now.focused } : {}),
        ...(Object.keys(sessions).length > 0 ? { sessions } : {}),
        ...(closing.isWindowClosing() && !wasClosing ? { closing: true } : {}),
        ...(now.project !== before.project ? { project: now.project } : {}),
      });
      [log, hears, stops, before] = [[], [], [], now];
    }
    root?.unmount();
    await settleAll();
  } finally {
    Object.assign(globalThis, real);
    main.call = () => undefined;
    main.facts = {};
    setRendererFailureSink(null);
    for (const child of [...body.childNodes]) child.remove();
  }
  return parts;
}

/** What `read-descriptor.ts` makes of what a window was started with. */
function readWindow(descriptor: unknown, warmKind: unknown, hash: string): unknown {
  main.facts = { 'popOut.getDescriptor': () => descriptor, 'popOut.warmKind': warmKind };
  globalThis.location.hash = hash;
  const read = [readPopOutDescriptor(), readWarmPopOutKind(), isPopOutWindow()];
  main.facts = {};
  return read;
}

type Recorded = { input: unknown[]; output: unknown };

async function playAll(scenarios: PopOutScenario[]): Promise<Recorded[]> {
  // The port has its code in one piece, so the pieces of the original are there before a window starts.
  changesFileDiffPaneLoader.start();
  changesPanelLoader.start();
  await settleAll();
  const played: Recorded[] = [];
  for (const scenario of scenarios) played.push({ input: [scenario], output: await play(scenario) });
  return played;
}

export async function recordOnMac(scenarios: PopOutScenario[]): Promise<Record<string, Recorded[]>> {
  return { 'pop-out-mac': await playAll(scenarios) };
}

export async function record(scenarios: PopOutScenario[], windows: [unknown, unknown, string][]): Promise<Record<string, Recorded[]>> {
  return {
    'pop-out-scenarios': await playAll(scenarios),
    'pop-out-windows': windows.map((input) => ({ input, output: readWindow(...input) })),
    'pop-out-surfaces': POPOUT_KINDS.map((kind) => {
      const surface = getSurface(kind);
      return {
        input: [kind],
        output: {
          ownsTitleBar: surface.ownsTitleBar === true,
          asksToClose: surface.requestClose !== undefined,
          prewarms: surface.prewarm !== undefined,
        },
      };
    }),
  };
}
