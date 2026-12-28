/**
 * The original's usage dashboard with the data of `fixtures/record/dashboard.ts`, to compare it in a browser.
 * TypeScript, because the original is.
 *
 * `node scripts/port-walk-serve.mjs <port>` serves it at `/crates/renderer/components/settings/panel/examples/original/dashboard.html?case=<index>`.
 */
import { createRoot } from 'react-dom/client';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import { StatsDashboardBody } from '../../../../../../../src/renderer/components/stats/StatsDashboardBody';
import { fill } from '../../fixtures/record/dashboard';
import { DASHBOARDS } from '../../fixtures/record/dashboard-cases';

const shown = DASHBOARDS[Number(new URLSearchParams(location.search).get('case') ?? 0)];
if (!shown) throw new Error('no such case');
// The mock of the original's own tests answers this for every range and scope.
Object.assign(window.electronAPI.usage, {
  __dashboardStatsFixture: () => {
    if (!shown.payload) throw new Error('nothing answers here');
    // An answer with the flag is never kept, and the page would stay a placeholder.
    return { ...shown.payload, indexRestarting: undefined };
  },
});
await activateLocale('en');
fill(shown);
const container = document.getElementById('root');
if (!container) throw new Error('no root');
createRoot(container).render(
  <I18nProvider i18n={i18n}>
    <div className="h-screen flex flex-col bg-surface" data-dashboard={shown.name}><StatsDashboardBody /></div>
  </I18nProvider>,
);
