/**
 * The Command Terminal over the app's own stores. Only the main process is not there: a call to it is a line, and
 * an `answer` step answers it. After each step, `now` says which parts of the stores changed.
 */
import { endings, play, type Scene, type Step } from '../../../ui-hooks/fixtures/record/page';
import { mount, type Mounted } from '../../../ui-hooks/fixtures/record/hooks';
import { useAnnouncementsStore } from '../../../../src/renderer/stores/announcements-store';
import { useBoardStore } from '../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../src/renderer/stores/workflows-page-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../src/renderer/utils/renderer-failure';
import * as closing from '../../../../src/renderer/utils/window-closing';
import { commandWindowManager } from '../../../../src/renderer/window-manager/store/window-store';
import type { Session } from '../../../../src/shared/types';

type Store = { getState: () => object; setState: (state: object, replace?: boolean) => void };
const stores = [
  useAnnouncementsStore, useBoardStore, useConfigStore, useKnowledgeGraphStore, useMonitorStore, usePopOutStore, useProjectStore, useSessionStore, useToastStore, useUpdaterStore,
  useUsageDashboardStore, useWorkflowsPageStore, commandWindowManager.store,
] as unknown as Store[];
const usual = stores.map((store) => store.getState());

export const terminal = (slot: number, change: Partial<Session> = {}): Session => ({
  id: `s${slot}`, taskId: `tag-${slot}`, projectId: 'p', pid: 100, status: 'running', shell: 'bash', cwd: '/work/p', startedAt: '2026-04-30T00:00:00Z', exitCode: null, resuming: false, agentSessionId: null,
  transient: true, commandTerminalSlot: `slot-${slot}`, commandTerminalBranch: 'main', ...change,
});
export const pair = (slot: number, change: { projectId?: string; sessionId?: string; branch?: string } = {}) => ({ projectId: 'p', slot: `slot-${slot}`, sessionId: `s${slot}`, branch: 'main', ...change });

/** What a scene starts from, and what a `state` step changes. */
export interface World {
  project?: string | null;
  sessions?: Session[];
  pairs?: ReturnType<typeof pair>[];
  open?: string[];
  held?: string[];
  guests?: string[];
  offscreen?: string[];
  crashed?: [string, string][];
  changes?: string[];
  shell?: string[];
  ratio?: Record<string, number>;
  isVisible?: boolean;
  poppedOut?: string[];
  config?: object;
  updates?: { launchChecked?: boolean; landing?: boolean; pageOpen?: boolean };
  usagePage?: boolean;
}

function change(world: World): void {
  const session = useSessionStore as unknown as Store;
  const set = (name: string, value: unknown) => { if (value !== undefined) session.setState({ [name]: value }); };
  const ids = (name: string, value: string[] | undefined) => set(name, value && new Set(value));
  const { project } = world;
  if (project !== undefined) useProjectStore.setState({ currentProject: (project === null ? null : { id: project, name: `Project ${project}`, path: `/work/${project}` }) as never });
  set('sessions', world.sessions);
  set('transientSessions', world.pairs && Object.fromEntries(world.pairs.map((one) => [`${one.projectId}::${one.slot}`, one])));
  ids('browserOpenTasks', world.open);
  ids('browserHeldTasks', world.held);
  set('browserGuestTasks', world.guests && new Map(world.guests.map((id) => [id, 1])));
  ids('browserOffscreenTasks', world.offscreen);
  set('browserCrashedTasks', world.crashed && new Map(world.crashed));
  ids('changesOpenTasks', world.changes);
  ids('shellOpenEntities', world.shell);
  set('dividerRatio', world.ratio);
  set('commandBarVisible', world.isVisible);
  if (world.poppedOut) usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(world.poppedOut.map((id) => [id, true])) } as never);
  if (world.config) {
    const { config, globalConfig } = useConfigStore.getState();
    useConfigStore.setState({ config: { ...config, ...world.config }, globalConfig: { ...globalConfig, ...world.config } });
  }
  if (world.updates) useUpdaterStore.setState(world.updates);
  if (world.usagePage !== undefined) useUsageDashboardStore.setState({ statsOpen: world.usagePage } as never);
}

/** The parts a scene shows. */
const parts = (): Record<string, unknown> => {
  const state = useSessionStore.getState() as unknown as Record<string, unknown>;
  const ids = (name: string) => [...state[name] as Set<string>];
  const { config, globalConfig } = useConfigStore.getState();
  const plain = (value: unknown) => (value instanceof Map ? Object.fromEntries(value) : value);
  const { windows, focusedWindowId, expandedWindowId } = commandWindowManager.store.getState();
  return {
    open: ids('browserOpenTasks'), held: ids('browserHeldTasks'), changes: ids('changesOpenTasks'), shell: ids('shellOpenEntities'), ratio: plain(state.dividerRatio), refreshes: plain(state.browserUrlRefreshTokens),
    pairs: Object.values(state.transientSessions as Record<string, { slot: string; sessionId: string; branch: string }>).map(({ slot, sessionId, branch }) => [slot, sessionId, branch]),
    sessions: (state.sessions as Session[]).map(({ id }) => id),
    opening: state.commandBarOpening, isVisible: state.commandBarVisible, opens: state._pendingOpenCommandTerminal, hides: state.commandBarHideNonce,
    rail: config.commandTerminalRail, openProject: globalConfig.commandTerminalOpenProjectId ?? null,
    windows: Object.values(windows).map(({ id, anchor }) => [id, anchor]), focused: focusedWindowId, expanded: expandedWindowId,
    resumes: Object.fromEntries(Object.entries(state.pendingCommandTerminalResumes as Record<string, { agentSessionId: string }>).map(([key, { agentSessionId }]) => [key, agentSessionId])),
    prompts: state.pendingCommandTerminalPrompts,
  };
};

type Actions = Record<string, (...values: never[]) => unknown>;
type Hook = (...values: never[]) => unknown;

/** Plays steps in a world. A hook is mounted by its name, and what it gives is a line when it changed. */
export const inWorld = (hooks: Record<string, Hook>, more: (scene: Scene) => Actions) => (start: World, steps: Step[]) => {
  const looks = steps.flatMap((step): Step[] => [step, ['look']]);
  const left = play([['look'], ...looks], (scene) => {
    const { note, push } = scene;
    stores.forEach((store, index) => store.setState(usual[index], true));
    Object.assign(commandWindowManager.sequences, { window: 0, tile: 0 });
    resetRendererFailureReports();
    setRendererFailureSink((_error, tags) => note('report', tags.area, tags.op));
    endings.push(() => setRendererFailureSink(null));
    const { windowClosingState } = closing as unknown as { windowClosingState: { closing: boolean } };
    windowClosingState.closing = false;
    endings.push(() => { windowClosingState.closing = false; });
    useToastStore.setState({ addToast: (({ title, message, variant, reported }: Record<string, unknown>) => { note('toast', variant ?? 'info', title, message, reported === true); return 'toast'; }) as never });
    change(start);
    const mounted = new Map<string, Mounted<unknown[], unknown>>();
    const last = new Map<string, string>();
    const say = (name: string, value: unknown) => {
      const text = JSON.stringify(value) ?? 'undefined';
      if (last.get(name) === text) return;
      last.set(name, text);
      // Without what a hook gives to call.
      note(name, JSON.parse(text === 'undefined' ? 'null' : text));
    };
    return {
      state: change,
      push,
      closing: () => { windowClosingState.closing = true; },
      mount: (name: string, ...values: unknown[]) => { mounted.set(name, mount((given: unknown[]) => hooks[name](...(given as never[])), values)); },
      update: (name: string, ...values: unknown[]) => { mounted.get(name)?.update(values); },
      unmount: (name: string) => { mounted.get(name)?.unmount(); mounted.delete(name); },
      /** Calls a function that the hook gave. */
      use: (name: string, action: string, ...values: unknown[]) => { (mounted.get(name)?.result() as Record<string, (...given: unknown[]) => void>)[action](...values); },
      look: () => {
        for (const [name, value] of Object.entries(parts())) say(name, value);
        for (const [name, { result }] of mounted) say(`gives ${name}`, result());
      },
      ...more(scene),
    };
  });
  // The port writes nothing to a console.
  return left.then((moments) => (moments as unknown[][][]).map((lines) => lines.filter(([name]) => name !== 'warning')));
};
