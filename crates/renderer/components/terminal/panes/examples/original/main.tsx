/**
 * The original's terminals and monitor, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the
 * port's. TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port> renderer/components/terminal/panes` serves it at
 * `/crates/renderer/components/terminal/panes/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { Component, useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../src/renderer/index.css';
import { TaskDetailHostProvider } from '../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { LazyMonitor } from '../../../../../../../src/renderer/components/monitor/LazyMonitor';
import { MonitorBody } from '../../../../../../../src/renderer/components/monitor/MonitorBody';
import { MonitorPage } from '../../../../../../../src/renderer/components/monitor/MonitorPage';
import { useMonitorDetailOwnership } from '../../../../../../../src/renderer/components/monitor/useMonitorDetailOwnership';
import { ShellPane } from '../../../../../../../src/renderer/components/shell-pane/ShellPane';
import { ActivityLog } from '../../../../../../../src/renderer/components/terminal/ActivityLog';
import { ContextBar } from '../../../../../../../src/renderer/components/terminal/ContextBar';
import { ModelEffortPicker } from '../../../../../../../src/renderer/components/terminal/ModelEffortPicker';
import { PreSpawnContextBar } from '../../../../../../../src/renderer/components/terminal/PreSpawnContextBar';
import { ProfilePicker } from '../../../../../../../src/renderer/components/terminal/ProfilePicker';
import { QueuedContextBar } from '../../../../../../../src/renderer/components/terminal/QueuedContextBar';
import { TerminalPanel } from '../../../../../../../src/renderer/components/terminal/TerminalPanel';
import { TerminalTab } from '../../../../../../../src/renderer/components/terminal/TerminalTab';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import { useAccountsStore } from '../../../../../../../src/renderer/stores/accounts-store';
import { useBacklogStore } from '../../../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useMonitorStore } from '../../../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../../../src/renderer/stores/workflows-page-store';
import { noteReasonStart, resetReasonStarts } from '../../../../../../../src/renderer/utils/activity-reason-start';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../src/renderer/utils/renderer-failure';
import { allWindowManagers, monitorWindowManager } from '../../../../../../../src/renderer/window-manager/store/window-store';
import { deepMergeConfig } from '../../../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../../../src/shared/types';
import type { ActivityReason, ActivityState, Session } from '../../../../../../../src/shared/types';
import type { Answers, Stage, State, Walk } from '../../../../../../../scripts/port-walk';
import type { TerminalPlay } from '../../fixtures/stand-ins/renderer/hooks/useTerminal';

/** The time both pages start at, which is `NOW` of the scenarios. A walk says when some has passed. */
const NOW = Date.UTC(2026, 0, 2, 12);
let passed = 0;
const RealDate = Date;
globalThis.Date = class extends RealDate {
  constructor(...given: unknown[]) {
    super(...((given.length > 0 ? given : [NOW + passed]) as [number]));
  }

  static now() {
    return NOW + passed;
  }
} as DateConstructor;

type Fields = Record<string, unknown>;
interface Kept { getState(): object; getInitialState(): object; setState(state: object, replace?: boolean): void }

let heard: [string, unknown[]][] = [];
let answers: Answers = {};
/** What hears the main process, by the names of `window.electronAPI`. */
const listeners = new Map<string, Set<(...given: unknown[]) => void>>();
const tell = (name: string) => (...given: unknown[]) => { heard.push(['told', [name, ...given]]); };

const AREAS = [
  'accounts', 'agents', 'analytics', 'app', 'automations', 'backlog', 'boardConfig', 'browser', 'config', 'git', 'localArtifacts', 'monitor', 'projectGroups', 'projects', 'sessions', 'ssh', 'swimlanes', 'tasks',
  'taskDetailOwnership', 'workflows',
];
const answered = (name: string, given: unknown[]) => {
  heard.push([name, given]);
  const answer = answers[name];
  if (!answer) return new Promise(() => {});
  const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
  return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
};

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of AREAS) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function') continue;
      const name = `${area}.${method}`;
      if (!/^on[A-Z]/.test(method)) {
        api[area][method] = (...given: unknown[]) => answered(name, given);
        continue;
      }
      api[area][method] = (listener: (...given: unknown[]) => void) => {
        const all = listeners.get(name) ?? new Set();
        listeners.set(name, all.add(listener));
        return () => { all.delete(listener); };
      };
    }
  }
}

const stores = {
  accounts: useAccountsStore, backlog: useBacklogStore, board: useBoardStore, monitor: useMonitorStore, popOut: usePopOutStore, projects: useProjectStore,
  session: useSessionStore, ssh: useSshStore, workflows: useWorkflowStore,
} as unknown as Record<string, Kept>;

/** The fields a store keeps in a Set or a Map, from the list or the object a walk writes. */
const asKept = (fields: Fields, kept: object): Fields => Object.fromEntries(Object.entries(fields).map(([name, value]) => {
  const now = (kept as Fields)[name];
  if (now instanceof Set) return [name, new Set(value as unknown[])];
  if (now instanceof Map) return [name, new Map(Object.entries(value as object))];
  return [name, value];
}));

function newPlay(state: Fields): TerminalPlay {
  return {
    hear: (...what) => { heard.push(['terminal', what]); },
    openHistory: async () => {
      try {
        return await (answered('terminal.openHistory', []) as Promise<boolean>);
      } catch {
        return false;
      }
    },
    mayFocus: true, holdReplay: false, fileDrag: false, reach: { alternate: false, lines: 0 }, finds: {},
    onSettle: new Set(), onResults: new Set(), onBuffer: new Set(), onResizeSettled: new Set(), ...state,
  };
}
const page = globalThis as { terminalPlay?: TerminalPlay };

function fillPlay(news: Fields) {
  const play = page.terminalPlay;
  if (!play) return;
  for (const [name, value] of Object.entries(news)) {
    if (name === 'settle') for (const call of [...play.onSettle]) call();
    else if (name === 'resizeSettled') for (const call of [...play.onResizeSettled]) call();
    else if (name === 'results') for (const call of [...play.onResults]) call(value as never);
    else {
      Object.assign(play, { [name]: value });
      if (name === 'reach') for (const call of [...play.onBuffer]) call();
    }
  }
}

function fill(state: State) {
  for (const [name, store] of Object.entries(stores)) {
    if (state[name]) store.setState(asKept(state[name] as Fields, store.getInitialState()));
  }
  const { sessions } = (state.session ?? {}) as { sessions?: Session[] };
  if (sessions) stores.session.setState({ _sessionByTaskId: new Map(sessions.map((session) => [session.taskId, session])) });
  if (state.config) {
    const { config: settings = {}, agentList } = state.config as { config?: Fields; agentList?: unknown[] };
    const config = deepMergeConfig(DEFAULT_CONFIG, settings as never);
    useConfigStore.setState({ config, globalConfig: config, configLoaded: true, ...(agentList ? { agentList: agentList as never } : {}) });
  }
}

/** What a walk does in the middle, besides filling a store. */
function act(state: State) {
  if (state.passes) passed += state.passes as number;
  if (state.openToast !== undefined) useToastStore.getState().toasts[state.openToast as number]?.onOpen?.();
  if (state.settingsOpen !== undefined) useConfigStore.setState({ settingsOpen: state.settingsOpen as boolean });
  fill(state);
  if (state.openMonitor) useMonitorStore.getState().open();
  if (state.snapshot) useMonitorStore.getState().applySnapshot(state.snapshot as never);
  if (state.activity) useMonitorStore.getState().applyActivity(...(state.activity as [string, ActivityState, ActivityReason | null]));
  if (state.terminal) fillPlay(state.terminal as Fields);
  if (state.says) {
    const [name, given] = state.says as [string, object];
    for (const listener of [...(listeners.get(name) ?? [])]) listener(...Object.values(given));
  }
}

function startOver() {
  const layers = allWindowManagers.map(({ store }) => store);
  for (const store of [...Object.values(stores), useConfigStore, useToastStore, useWorkflowsPageStore, ...layers] as unknown as Kept[]) store.setState(store.getInitialState(), true);
  resetRendererFailureReports();
  resetReasonStarts();
  passed = 0;
}

function whatShows() {
  const session = useSessionStore.getState();
  const settings = useConfigStore.getState();
  const monitor = useMonitorStore.getState();
  const layer = monitorWindowManager.store.getState();
  return {
    session: [session.activeSessionId, session.detailTaskId, session.detailTaskInitialEdit, session.remoteDetailTaskIds, [...session.changesOpenTasks], session.scrollToEventKey],
    monitor: [monitor.monitorOpen, monitor.view, monitor.rows.map(({ sessionId }) => sessionId), monitor.loading, monitor.loaded, monitor.snapshotGeneration],
    settings: [settings.settingsOpen, settings.projectSettingsPath, settings.projectSettingsInitialTab],
    kept: [settings.config.skipDeleteConfirm, settings.globalConfig.monitorWorkspace ?? null],
    windows: Object.values(layer.windows).map(({ id, anchor, state, geometry, zIndex, sessionId }) => [id, anchor, state, geometry, zIndex, sessionId ?? null, layer.focusedWindowId === id]),
    project: useProjectStore.getState().currentProject?.id ?? null,
  };
}

/** The panel with the app's part of folding it. */
function FoldingPanel() {
  const [isFolded, setFolded] = useState(false);
  return <TerminalPanel collapsed={isFolded} showContent={!isFolded} onToggleCollapse={() => { tell('toggle')(); setFolded(!isFolded); }} />;
}

/** The monitor as the app has it: its windows are heard of for as long as the app is there. */
function MonitorOverBoard() {
  useMonitorDetailOwnership();
  const isOpen = useMonitorStore((state) => state.monitorOpen);
  return (
    <>
      {/* The windows go here, and a walk sees them. */}
      <div id="monitor-detail-layer-root" />
      <button data-testid="toggle-monitor" onClick={() => useMonitorStore.getState().toggle()}>Monitor</button>
      {isOpen && <MonitorPage />}
    </>
  );
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- a walk's JSON picks the component and its props
type Any = any;
const room = (height: string, children: ReactNode) => <div style={{ height }}>{children}</div>;
const DRAWS: Record<string, (props: Any) => ReactNode> = {
  ActivityLog: ({ taskLabels, ...props }) => room('200px', <ActivityLog {...props} taskLabelMap={new Map(Object.entries(taskLabels))} />),
  ContextBar: (props) => <ContextBar {...props} />,
  ModelEffortPicker: ({ target, ...props }) => <ModelEffortPicker {...props} target={target.kind === 'session' ? { ...target, onInject: tell('inject') } : target} />,
  Monitor: () => <MonitorOverBoard />,
  MonitorBody: () => <div style={{ height: '600px', display: 'flex', flexDirection: 'column' }}><MonitorBody /></div>,
  PreSpawnContextBar: (props) => <PreSpawnContextBar {...props} />,
  ProfilePicker: (props) => <ProfilePicker {...props} />,
  QueuedContextBar: ({ task, host }) => <TaskDetailHostProvider value={host}><QueuedContextBar task={task} /></TaskDetailHostProvider>,
  ShellPane: ({ canExpand, canCollapse, ...props }) => room('400px', (
    <ShellPane {...props} onExpand={canExpand ? () => tell('expand')() : undefined} onCollapse={canCollapse ? () => tell('collapse')() : undefined} />
  )),
  TerminalPanel: () => room('400px', <FoldingPanel />),
  TerminalTab: (props) => room('400px', <TerminalTab {...props} />),
};

/** A walk that cannot be drawn shows nothing, and those after it are drawn. */
class Alone extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? 'it cannot be drawn' : this.props.children; }
}

/** What was asked, without the arguments at its end that say nothing. */
const spoken = ([name, given]: [string, unknown[]]) => {
  const said = [...given];
  while (said.length > 0 && (said.at(-1) ?? null) === null) said.pop();
  return [name, said];
};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      heard = [];
      answers = walk?.answers ?? {};
      const { terminal = {}, ...state } = walk?.state ?? {};
      page.terminalPlay = newPlay(terminal as Fields);
      Object.assign(window.electronAPI.popOut, { getDescriptor: () => (state.isPopOutWindow ? { kind: 'monitor', params: {} } : null) });
      fill({ config: {}, ...state });
      for (const row of useMonitorStore.getState().rows) noteReasonStart(row.sessionId, row.activityReason, NOW);
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (text) => flushSync(() => act(JSON.parse(text) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.titleTag ?? null, toast.message, Boolean(toast.onOpen)]);
      return JSON.stringify({ asked: heard.splice(0).map(spoken), toasts, ...whatShows() });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ width: `${shown.walk?.width ?? 400}px`, margin: '24px' }}><Alone><Draw {...shown.walk?.props} /></Alone></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
// The monitor's page loads its body late, and the port has it in the program. It is here before a walk starts.
const early = document.createElement('div');
const first = createRoot(early);
first.render(<I18nProvider i18n={i18n}><LazyMonitor /></I18nProvider>);
while (early.childElementCount === 0 || early.querySelector('[data-testid="monitor-lazy-skeleton"]')) await new Promise((done) => { setTimeout(done, 20); });
first.unmount();
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
