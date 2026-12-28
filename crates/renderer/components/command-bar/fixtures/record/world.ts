/** The app's own stores: what a world puts in them, and the parts of them that are compared. */
import { useAnnouncementsStore } from '../../../../../../src/renderer/stores/announcements-store';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import { commandWindowManager } from '../../../../../../src/renderer/window-manager/store/window-store';
import type { Session } from '../../../../../../src/shared/types';
import type { World } from './rows';

export type Store = { getState: () => object; setState: (state: object, replace?: boolean) => void };
export const stores = [
  useAnnouncementsStore, useBoardStore, useConfigStore, useKnowledgeGraphStore, useMonitorStore, usePopOutStore, useProjectStore, useSessionStore, useToastStore, useUpdaterStore,
  useUsageDashboardStore, useWorkflowsPageStore, commandWindowManager.store,
] as unknown as Store[];

export function change(world: World): void {
  const session = useSessionStore as unknown as Store;
  const set = (name: string, value: unknown) => { if (value !== undefined) session.setState({ [name]: value }); };
  const ids = (name: string, value: string[] | undefined) => set(name, value && new Set(value));
  const { project } = world;
  if (project !== undefined) useProjectStore.setState({ currentProject: (project === null ? null : { id: project, name: `Project ${project}`, path: `/work/${project}`, default_agent: 'claude' }) as never });
  set('sessions', world.sessions);
  set('transientSessions', world.pairs && Object.fromEntries(world.pairs.map((one) => [`${one.projectId}::${one.slot}`, one])));
  ids('browserOpenTasks', world.open);
  ids('browserHeldTasks', world.held);
  set('browserGuestTasks', world.guests && new Map(world.guests.map((id) => [id, 1])));
  ids('browserOffscreenTasks', world.offscreen);
  ids('browserOffscreenDrivenTasks', world.driven);
  set('browserCrashedTasks', world.crashed && new Map(world.crashed));
  ids('changesOpenTasks', world.changes);
  ids('shellOpenEntities', world.shell);
  set('dividerRatio', world.ratio);
  set('commandBarVisible', world.isVisible);
  set('commandBarOpening', world.opening);
  set('sessionActivity', world.activity);
  set('sessionFirstOutput', world.firstOutput && Object.fromEntries(world.firstOutput.map((id) => [id, true])));
  set('commandTerminalReveal', world.reveal && { projectId: 'p', sessionId: world.reveal });
  for (const promptId of world.launches ?? []) useSessionStore.getState().requestCommandTerminalPromptLaunch('p', promptId);
  if (world.shortcuts) useBoardStore.setState({ shortcuts: world.shortcuts } as never);
  if (world.agents) useConfigStore.setState({ agentList: world.agents } as never);
  if (world.poppedOut) usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(world.poppedOut.map((id) => [id, true])) } as never);
  if (world.config) {
    const { config, globalConfig } = useConfigStore.getState();
    useConfigStore.setState({ config: { ...config, ...world.config }, globalConfig: { ...globalConfig, ...world.config } });
  }
  if (world.updates) useUpdaterStore.setState(world.updates);
  if (world.usagePage !== undefined) useUsageDashboardStore.setState({ statsOpen: world.usagePage } as never);
}

/** The parts a scene shows. */
export const parts = (): Record<string, unknown> => {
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
