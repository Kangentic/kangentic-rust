/** What is around the board on the stage. `../pages/layout.rs` is the port's. */
import type { ReactNode } from 'react';
import { AnnouncementsPage } from '../../../../../../src/renderer/components/announcements/AnnouncementsPage';
import { AppRail } from '../../../../../../src/renderer/components/layout/AppRail';
import { DevRestartController } from '../../../../../../src/renderer/components/layout/DevRestartController';
import { StatusBar } from '../../../../../../src/renderer/components/layout/StatusBar';
import { SurfaceBoundary, type SurfaceName } from '../../../../../../src/renderer/components/layout/SurfaceBoundary';
import { TitleBar } from '../../../../../../src/renderer/components/layout/TitleBar';
import { ToastContainer } from '../../../../../../src/renderer/components/layout/ToastContainer';
import { WelcomeScreen } from '../../../../../../src/renderer/components/layout/WelcomeScreen';
import { useAnnouncementsStore } from '../../../../../../src/renderer/stores/announcements-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../../src/renderer/stores/monitor-store';
import { useUpdaterStore } from '../../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import { useRegisterOpenOverlay } from '../../../../../../src/renderer/utils/overlay-gate';
import type { Props, Told } from './told';

/** The settings and the pages that are open: `pages_open` of the port's stage. */
export const pagesOpen = (): string[] => Object.entries({
  settings: useConfigStore.getState().settingsOpen,
  usage: useUsageDashboardStore.getState().statsOpen,
  monitor: useMonitorStore.getState().monitorOpen,
  graph: useKnowledgeGraphStore.getState().graphOpen,
  workflows: useWorkflowsPageStore.getState().pageOpen,
  news: useAnnouncementsStore.getState().pageOpen,
  updates: useUpdaterStore.getState().pageOpen,
}).filter(([, isOpen]) => isOpen).map(([name]) => name);

function Overlay() {
  useRegisterOpenOverlay();
  return null;
}

function Part({ breaks }: { breaks: boolean }) {
  if (breaks) throw new Error('It broke');
  return <span data-testid="part">Here</span>;
}

export const LAYOUT: Record<string, (given: { props: Props; told: Told }) => ReactNode> = {
  rail: ({ props, told }) => (
    <AppRail
      projectsOpen={props.projectsOpen === true}
      projectsAvailable={props.projectsAvailable !== false}
      searchOpen={props.searchOpen === true}
      commandTerminalOpen={props.commandTerminalOpen === true}
      onToggleProjects={() => told.tell('projects')}
      onOpenSearch={() => told.tell('search')}
      onToggleCommandTerminal={() => told.tell('terminal')}
    />
  ),
  title: ({ props }) => <TitleBar showProjectContext={props.showProjectContext !== false} />,
  status: () => <StatusBar />,
  /** With something under the toasts to click. */
  toasts: ({ props, told }) => (
    <>
      <button data-testid="under" onClick={() => told.tell('under')}>Under</button>
      {props.overlay === true && <Overlay />}
      {props.gone !== true && <ToastContainer bottomOffsetPx={props.bottomOffsetPx as number | undefined} />}
    </>
  ),
  news: () => <AnnouncementsPage />,
  welcome: () => <WelcomeScreen />,
  restart: ({ props }) => (props.gone === true ? null : <DevRestartController />),
  surface: ({ props, told }) => (
    <SurfaceBoundary surface={props.surface as SurfaceName} onDismiss={() => told.tell('dismissed')}>
      <Part breaks={props.breaks === true} />
    </SurfaceBoundary>
  ),
};
