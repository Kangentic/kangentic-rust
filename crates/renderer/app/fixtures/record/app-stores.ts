/**
 * The app's real stores in a scene, and what a step changed in them.
 *
 * After each step a line `[store, { field: value }]` says which fields hold something else than before it. Only what
 * a field holds counts, not which object it is. Of the settings, only the members that differ are written, and a row
 * of a list that is as it was shows as `=<its id>`.
 */
import { play, type Scene, type Step } from '../../../hooks/fixtures/record/page';
import { deepMergeConfig } from '../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../src/shared/types';
import * as archivedTasks from '../../../../../src/renderer/stores/board-store/archived-tasks-slice';
import * as config from '../../../../../src/renderer/stores/config-store';
import * as monitor from '../../../../../src/renderer/stores/monitor-store';
import * as projects from '../../../../../src/renderer/stores/project-store';
import * as taskPanels from '../../../../../src/renderer/stores/session-store/task-changes-panel-slice';
import * as transientSessions from '../../../../../src/renderer/stores/session-store/transient-session-slice';
import * as usageDashboard from '../../../../../src/renderer/stores/usage-dashboard-store';
import * as workflows from '../../../../../src/renderer/stores/workflow-store';
import { useAccountsStore } from '../../../../../src/renderer/stores/accounts-store';
import { useAnnouncementsStore } from '../../../../../src/renderer/stores/announcements-store';
import { useBacklogStore } from '../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useLeftoverProcessesStore } from '../../../../../src/renderer/stores/leftover-processes-store';
import { useLocalArtifactsStore } from '../../../../../src/renderer/stores/local-artifacts-store';
import { useMonitorStore } from '../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../src/renderer/stores/pop-out-store';
import { dropProject } from '../../../../../src/renderer/stores/project-cache';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { cancelSync, useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowStore } from '../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../src/renderer/stores/workflows-page-store';
import { setTerminalGraphicsSupport } from '../../../../../src/renderer/utils/terminal-webgl';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../src/renderer/utils/renderer-failure';
import { pruneRetainedTasks } from '../../../../../src/renderer/window-manager/bridge/retained-task-snapshots';
import { boardWindowManager, useWindowStore } from '../../../../../src/renderer/window-manager/store/window-store';
import { outside } from './outside';
import { withUnhandled } from './unhandled';

export type Data = Record<string, unknown>;
interface AnyStore {
  getState: () => object;
  getInitialState: () => object;
  setState: (state: never, replace?: never) => void;
}

const stores: Record<string, AnyStore> = {
  accounts: useAccountsStore,
  announcements: useAnnouncementsStore,
  backlog: useBacklogStore,
  board: useBoardStore,
  config: useConfigStore,
  leftoverProcesses: useLeftoverProcessesStore,
  localArtifacts: useLocalArtifactsStore,
  monitor: useMonitorStore,
  popOut: usePopOutStore,
  project: useProjectStore,
  session: useSessionStore,
  updater: useUpdaterStore,
  usageDashboard: useUsageDashboardStore,
  workflow: useWorkflowStore,
  workflowsPage: useWorkflowsPageStore,
};

/** Data as JSON has it, with sorted keys. */
function plain(value: unknown): unknown {
  if (value instanceof Map) return plain(Object.fromEntries(value));
  if (value instanceof Set) return [...value].map(plain);
  if (Array.isArray(value)) return value.map(plain);
  if (typeof value !== 'object' || value === null) return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined && typeof member !== 'function');
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, plain(member)]));
}

const text = (value: unknown): string => JSON.stringify(value ?? null);

function changesIn(now: Data, before: Data): Data {
  const names = [...new Set([...Object.keys(now), ...Object.keys(before)])].sort();
  return Object.fromEntries(names.filter((name) => text(now[name]) !== text(before[name])).map((name) => [name, now[name] ?? null]));
}

function shown(name: string, now: unknown, before: unknown): unknown {
  if ((name === 'config' || name === 'globalConfig') && before) return changesIn(now as Data, before as Data);
  if (!Array.isArray(now) || !Array.isArray(before)) return now;
  const known = new Set(before.map(text));
  return now.map((row) => (typeof row?.id === 'string' && known.has(text(row)) ? `=${row.id}` : row));
}

/** The windows on the board, without where they are. */
function windowsNow(): Data {
  const { windows, order, focusedWindowId } = useWindowStore.getState();
  return {
    windows: Object.values(windows).map((window) => plain({
      id: window.id, kind: window.kind, anchor: window.anchor, title: window.title, retainedProjectId: window.retainedProjectId, parked: window.parked, skipEnterAnimation: window.skipEnterAnimation,
    })),
    order: [...order],
    focusedWindowId,
  };
}

function toastsNow(): Data {
  return {
    toasts: useToastStore.getState().toasts.map((toast) => plain({
      title: toast.title, titleTag: toast.titleTag, message: toast.message, variant: toast.variant, since: toast.since, reported: toast.reported || undefined,
      durationMs: toast.persistent ? undefined : toast.durationMs, action: toast.action && [toast.action.label, toast.action.icon], opens: toast.onOpen !== undefined || undefined,
    })),
  };
}

const allNow = (): Record<string, Data> => ({
  ...Object.fromEntries(Object.entries(stores).map(([name, store]) => [name, plain(store.getState()) as Data])),
  toast: toastsNow(),
  windows: windowsNow(),
});

/** What the main process answers with settings holds only what differs from the defaults. */
export const settingsOf = (patch: Data): Data => deepMergeConfig(structuredClone(DEFAULT_CONFIG), patch) as unknown as Data;

function whole([name, ...values]: Step): Step {
  const isSettings = name === 'answer' && ['config.get', 'config.getGlobal'].includes(values[0] as string);
  return isSettings ? [name, values[0], settingsOf(values[1] as Data)] : [name, ...values];
}

/** Lays fields over what a store holds. A list becomes the set or the map the store keeps there. */
function lay(name: string, patch: Data): void {
  const { getState, setState } = stores[name];
  const state = getState() as Data;
  setState(Object.fromEntries(Object.entries(patch).map(([field, value]) => {
    if (field === 'config' || field === 'globalConfig') return [field, deepMergeConfig(structuredClone(state[field]) as never, value as never)];
    return [field, state[field] instanceof Set ? new Set(value as string[]) : value];
  })) as never);
}

/** What the stores keep outside their state, as each of them starts. Reads and saves of the last scene stand there. */
function forgetModules(): void {
  const { archivedTasksModuleState } = archivedTasks as unknown as { archivedTasksModuleState: Data };
  const { configModuleState } = config as unknown as { configModuleState: Data };
  const { monitorModuleState } = monitor as unknown as { monitorModuleState: Data };
  const { projectModuleState } = projects as unknown as { projectModuleState: Data & { deletingProjectIds: Set<string> } };
  const { taskChangesPanelModuleState } = taskPanels as unknown as { taskChangesPanelModuleState: Data & Record<'detailViewPendingSaves' | 'detailViewSaveTimers' | 'detailViewSavesInFlight', Map<string, unknown>> };
  const { transientSessionModuleState } = transientSessions as unknown as { transientSessionModuleState: { headRefreshRerun: Map<string, boolean> } };
  const { usageDashboardModuleState } = usageDashboard as unknown as { usageDashboardModuleState: Data & { inFlightFetches: Map<string, unknown> } };
  const { workflowModuleState } = workflows as unknown as { workflowModuleState: Data & { watchedGenerations: Map<string, number> } };
  Object.assign(archivedTasksModuleState, { archivedFullLoad: null });
  Object.assign(configModuleState, { lastSettingsTab: null, onboardingStepsCompleted: {}, modelRescanInFlight: false, modelRescanLastAtMs: 0, projectOverrideWrites: Promise.resolve() });
  Object.assign(monitorModuleState, { inFlight: null, persistTimer: null });
  Object.assign(projectModuleState, { projectsReady: false, currentReady: false });
  projectModuleState.deletingProjectIds.clear();
  Object.assign(taskChangesPanelModuleState, { lastBrowserNavigateRequestId: 0, saveProjectId: null });
  for (const kept of ['detailViewPendingSaves', 'detailViewSaveTimers', 'detailViewSavesInFlight'] as const) taskChangesPanelModuleState[kept].clear();
  transientSessionModuleState.headRefreshRerun.clear();
  Object.assign(usageDashboardModuleState, { lastPrefetchAtMs: 0 });
  usageDashboardModuleState.inFlightFetches.clear();
  Object.assign(workflowModuleState, { entriesLoad: null, entriesRerun: false, pendingLinks: null });
  workflowModuleState.watchedGenerations.clear();
  setTerminalGraphicsSupport({ softwareRendering: false, webglAvailable: true, webglFeatureStatus: 'unknown' });
}

/** Every store and all the app remembers besides them, as they are when a window opens. */
function reset(): void {
  cancelSync();
  for (const id of ['alpha', 'beta', 'gamma']) dropProject(id);
  pruneRetainedTasks(new Set());
  forgetModules();
  resetRendererFailureReports();
  Object.assign(boardWindowManager.sequences, { window: 0, tile: 0 });
  for (const store of [...Object.values(stores), useToastStore, useWindowStore]) store.setState(store.getInitialState() as never, true as never);
}

/** Plays steps on the real stores. `begin` gives the steps only this kind of scene has. */
export function playStores(steps: Step[], begin: (scene: Scene) => Record<string, (...values: never[]) => unknown>): Promise<unknown[]> {
  return withUnhandled(() => playScene(steps, begin));
}

async function playScene(steps: Step[], begin: (scene: Scene) => Record<string, (...values: never[]) => unknown>): Promise<unknown[]> {
  reset();
  let before = allNow();
  const answers = await play(steps.flatMap((step): Step[] => [whole(step), ['see']]), (scene) => {
    outside.note = scene.note;
    setRendererFailureSink((_error, tags) => { scene.note('failure', tags.area, tags.op); });
    return {
      lay,
      window: (kind: string, anchor: string) => {
        useWindowStore.getState().openWindow({ kind, anchor, title: anchor } as never);
      },
      click: (part: 'card' | 'button') => {
        const toast = useToastStore.getState().toasts.at(-1);
        if (part === 'card') toast?.onOpen?.();
        else toast?.action?.onClick();
      },
      see: () => {
        const now = allNow();
        for (const [name, state] of Object.entries(now)) {
          const changed = changesIn(state, before[name]);
          if (Object.keys(changed).length > 0) scene.note(name, Object.fromEntries(Object.entries(changed).map(([field, value]) => [field, shown(field, value, before[name][field])])));
        }
        before = now;
      },
      ...begin(scene),
    };
  });
  setRendererFailureSink(null);
  // The scenes of the other files run in the same process, and read some of this.
  reset();
  const lines = answers as unknown[][][];
  // What a call leaves out at its end is no argument.
  const call = (line: unknown[]): unknown[] => {
    const kept = line.map((value) => value ?? null);
    while (line[0] === 'call' && kept.at(-1) === null) kept.pop();
    return kept;
  };
  return steps.map((_, index) => [...lines[index * 2], ...lines[index * 2 + 1]].map(call));
}
