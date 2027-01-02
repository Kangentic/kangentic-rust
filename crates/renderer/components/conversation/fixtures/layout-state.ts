// What the stores of the app hold in a scene of the layout. The recordings and the example page put it into the
// original's stores, and tests/shared/state.rs into the port's.
import { useAnnouncementsStore } from '../../../../../src/renderer/stores/announcements-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore, type ToastActionIcon, type ToastVariant } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowStore } from '../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../src/renderer/stores/workflows-page-store';
import type { AnnouncementArchiveEntry } from '../../../../../src/shared/release/announcements';
import type {
  ActivityState, AgentDetectionInfo, AppConfig, OnboardingStepKey, Project, Session, Swimlane, Task, UpdateStatus, WorkflowListEntry,
} from '../../../../../src/shared/types';

export interface ToastGiven {
  title: string;
  message: string;
  variant?: ToastVariant;
  titleTag?: string;
  since?: string;
  reported?: boolean;
  /** A click on the card does something. */
  opens?: boolean;
  durationMs?: number;
  persistent?: boolean;
  /** `lock` and `tip` are of the desktop app after 0.74.0. */
  action?: { label: string; icon?: ToastActionIcon | 'lock'; tip?: string };
}

/** Only what is given changes. */
export interface LayoutState {
  project?: Project | null;
  projects?: Project[];
  projectsHydrated?: boolean;
  tasks?: Task[];
  archivedTasks?: Task[];
  swimlanes?: Swimlane[];
  activeView?: 'board' | 'backlog';
  /** The board that is asked for, and the boards of every project: of the desktop app after 0.74.0. */
  openBoardId?: string;
  boardsByProject?: Record<string, unknown>;
  boardManagerOpen?: boolean;
  sessions?: Session[];
  sessionActivity?: Record<string, ActivityState>;
  sessionsHydrated?: boolean;
  commandBarOpening?: boolean;
  pendingDetailWindowsProjectId?: string | null;
  /** Laid over the settings, one level of an object at a time. */
  config?: object;
  settingsOpen?: boolean;
  appVersion?: string | null;
  agentList?: AgentDetectionInfo[];
  agentListLoaded?: boolean;
  gitInfo?: { found: boolean; path: string | null; version: string | null; meetsMinimum: boolean } | null;
  checklistOpen?: boolean;
  walkthroughStep?: OnboardingStepKey | null;
  updateStatus?: UpdateStatus;
  launchChecked?: boolean;
  updatesOpen?: boolean;
  statsOpen?: boolean;
  monitorOpen?: boolean;
  graphOpen?: boolean;
  workflowsOpen?: boolean;
  newsOpen?: boolean;
  news?: AnnouncementArchiveEntry[];
  expandedNews?: string | null;
  workflows?: WorkflowListEntry[];
  /** The keys of the windows that are open. */
  poppedOut?: string[];
  toasts?: ToastGiven[];
}

const stores = [
  useAnnouncementsStore, useBoardStore, useConfigStore, useKnowledgeGraphStore, useMonitorStore, usePopOutStore, useProjectStore,
  useSessionStore, useToastStore, useUpdaterStore, useUsageDashboardStore, useWorkflowStore, useWorkflowsPageStore,
];
interface AnyStore { getInitialState(): object; setState(state: object, replace?: boolean): void }

/** Puts every store at its beginning. */
export function startOver(): void {
  for (const store of stores as unknown as AnyStore[]) store.setState(store.getInitialState(), true);
}

const laidOver = (base: unknown, patch: unknown): unknown => {
  if (typeof patch !== 'object' || patch === null || Array.isArray(patch)) return patch;
  const under = (typeof base === 'object' && base !== null ? base : {}) as Record<string, unknown>;
  return { ...under, ...Object.fromEntries(Object.entries(patch).map(([key, value]) => [key, laidOver(under[key], value)])) };
};

/** `did` hears a click on a toast. */
export function fill(state: LayoutState, did: (what: string) => void = () => {}): void {
  const put = (store: unknown, given: Record<string, unknown>) => {
    const known = Object.fromEntries(Object.entries(given).filter(([, value]) => value !== undefined));
    if (Object.keys(known).length > 0) (store as AnyStore).setState(known);
  };
  put(useProjectStore, { currentProject: state.project, projects: state.projects, hydrated: state.projectsHydrated, boardsByProject: state.boardsByProject });
  put(useBoardStore, { tasks: state.tasks, archivedTasks: state.archivedTasks, swimlanes: state.swimlanes, activeView: state.activeView, openBoardId: state.openBoardId, boardManagerOpen: state.boardManagerOpen });
  put(useSessionStore, {
    sessions: state.sessions, sessionActivity: state.sessionActivity, sessionsHydrated: state.sessionsHydrated,
    commandBarOpening: state.commandBarOpening, pendingDetailWindowsProjectId: state.pendingDetailWindowsProjectId,
  });
  if (state.config) {
    const config = laidOver(useConfigStore.getState().config, state.config) as AppConfig;
    useConfigStore.setState({ config, globalConfig: config });
  }
  put(useConfigStore, {
    settingsOpen: state.settingsOpen, appVersion: state.appVersion, agentList: state.agentList, agentListLoaded: state.agentListLoaded,
    gitInfo: state.gitInfo, onboardingChecklistOpen: state.checklistOpen, walkthroughStep: state.walkthroughStep,
  });
  put(useUpdaterStore, { status: state.updateStatus, launchChecked: state.launchChecked, pageOpen: state.updatesOpen });
  put(useUsageDashboardStore, { statsOpen: state.statsOpen });
  put(useMonitorStore, { monitorOpen: state.monitorOpen });
  put(useKnowledgeGraphStore, { graphOpen: state.graphOpen });
  put(useWorkflowsPageStore, { pageOpen: state.workflowsOpen });
  put(useAnnouncementsStore, { history: state.news, pageOpen: state.newsOpen, expandedId: state.expandedNews });
  put(useWorkflowStore, { entries: state.workflows });
  if (state.poppedOut) usePopOutStore.getState().setOpen(state.poppedOut);
  for (const { opens, persistent, action, durationMs, ...given } of state.toasts ?? []) {
    const { addToast } = useToastStore.getState();
    const card = { ...given, onOpen: opens ? () => did(`open ${given.title}`) : undefined };
    const id = persistent
      ? addToast({ ...card, persistent, action: action && { ...action, onClick: () => did(`press ${action.label}`) }, onDismiss: () => did(`close ${given.title}`) })
      : addToast({ ...card, durationMs });
    // The ids count up, so a page and its port show the same ones.
    useToastStore.setState(({ toasts }) => {
      let number = toasts.findIndex((toast) => toast.id === id) + 1;
      while (toasts.some((toast) => toast.id === `toast-${number}`)) number += 1;
      return { toasts: toasts.map((toast) => (toast.id === id ? { ...toast, id: `toast-${number}` } : toast)) };
    });
  }
}
