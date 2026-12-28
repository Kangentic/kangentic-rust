// The usage dashboard as a whole. `examples/original/dashboard.tsx` shows the same cases in a browser.
import { createElement } from 'react';
import type { ReactElement } from 'react';
import { StatsDashboardSkeleton } from '../../../../../../../src/renderer/components/stats/LazyStatsDashboard';
import { StatsDashboardBody } from '../../../../../../../src/renderer/components/stats/StatsDashboardBody';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../src/renderer/stores/session-store';
import { useUsageDashboardStore } from '../../../../../../../src/renderer/stores/usage-dashboard-store';
import { DASHBOARDS } from './dashboard-cases';
import type { DashboardCase } from './dashboard-cases';
import { NOW } from './usage-data';

/** Puts a case into the stores. The first state of a store is under what a case does not name. */
export const fill = (shown: DashboardCase): void => {
  const { name: _, payload, projects: rows, currentProjectId, sessions, sessionUsage, ...page } = shown;
  useUsageDashboardStore.setState({
    ...page, statsOpen: true, loading: false, refreshing: false, userTouched: true, activeKey: payload ? 'shown' : null, cache: payload ? { shown: { payload, fetchedAt: 0 } } : {},
  });
  useProjectStore.setState({ projects: rows, currentProject: rows.find((row) => row.id === currentProjectId) ?? null });
  useSessionStore.setState({ sessions, sessionUsage });
};

export const dashboard = (drawn: (element: ReactElement) => string) => ({
  'dashboard-body': {
    call: (shown: DashboardCase) => {
      // With its motion off, as the port draws it where there is no page. The browser comparison has it on.
      Object.assign(document.documentElement.classList, { contains: (name: string) => name === 'no-motion' });
      fill(shown);
      return drawn(createElement(StatsDashboardBody));
    },
    // The table says how long ago each project was used.
    now: new Date(NOW).toISOString(),
    inputs: DASHBOARDS.map((shown): [DashboardCase] => [shown]),
  },
  'dashboard-skeleton': { call: () => drawn(createElement(StatsDashboardSkeleton)), inputs: [[]] },
});
