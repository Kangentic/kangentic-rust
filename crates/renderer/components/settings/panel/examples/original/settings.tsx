/**
 * The original's settings with the data of `fixtures/record/`, to compare them in a browser. TypeScript, because the
 * original is.
 *
 * `node scripts/port-walk-serve.mjs <port>` serves them at `/crates/renderer/components/settings/panel/examples/original/settings.html?page=<name>`:
 * `accounts`, `login` (`&case=<index>`), `pieces` (with `&piece=<name>` one alone), `panel` (`&case=<index>`), `controls`, and `usage` (`&case=<index>`), which is the page
 * around the usage dashboard.
 */
import { useState } from 'react';
import type { ReactElement } from 'react';
import { createRoot } from 'react-dom/client';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import { AccountLoginDialog } from '../../../../../../../src/renderer/components/settings/accounts/AccountLoginDialog';
import { AccountRowSkeleton } from '../../../../../../../src/renderer/components/settings/accounts/AccountRowSkeleton';
import { SettingsPanel } from '../../../../../../../src/renderer/components/settings/SettingsPanel';
import { StatsPage } from '../../../../../../../src/renderer/components/stats/StatsPage';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useUsageDashboardStore } from '../../../../../../../src/renderer/stores/usage-dashboard-store';
import { LOGINS, ROWS, fillLogin, rowInList } from '../../fixtures/record/accounts';
import { fill } from '../../../../stats/fixtures/record/dashboard';
import { DASHBOARDS } from '../../../../stats/fixtures/record/dashboard-cases';
import { PANELS, fillPanel } from '../../fixtures/record/settings-panel';
import { PIECES } from '../../fixtures/record/settings-pieces';
import { LiveSettings } from './settings-live';

const address = new URLSearchParams(location.search);
const index = Number(address.get('case') ?? 0);

function Panel() {
  return useConfigStore((state) => state.settingsOpen) ? <SettingsPanel /> : null;
}

/** The page around the first dashboard. With `&case=1` there is no status bar. */
function Usage() {
  return useUsageDashboardStore((state) => state.statsOpen) ? <StatsPage /> : null;
}

/** What was clicked last shows in `data-acted`. */
function Rows() {
  const [acted, setActed] = useState('');
  return (
    <div className="h-screen overflow-y-auto bg-surface p-4 space-y-4" data-acted={acted}>
      <div style={{ width: 600 }} data-piece="skeleton"><AccountRowSkeleton /></div>
      {Object.entries(ROWS).map(([name, shown]) => <div key={name} style={{ width: 600 }} data-piece={name}>{rowInList(shown, setActed)}</div>)}
    </div>
  );
}

/** The button prints a line more, and with `&backlog=none` nobody can read what was printed before. */
function login(): ReactElement {
  const listeners = new Set<(loginId: string, data: string) => void>();
  Object.assign(window.electronAPI.accounts, {
    loginBacklog: async () => {
      if (address.has('backlog')) throw new Error('nothing answers here');
      return 'Opening your browser to sign in...\r\n';
    },
    loginInput: (_loginId: string, data: string) => {
      document.body.dataset.typed = (document.body.dataset.typed ?? '') + JSON.stringify(data);
    },
    onLoginOutput: (listener: (loginId: string, data: string) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  });
  Object.assign(navigator.clipboard, { readText: async () => 'pasted code' });
  fillLogin(Object.values(LOGINS)[index]);
  return (
    <>
      <button onClick={() => listeners.forEach((listener) => listener('login', 'one line more\r\n'))}>Print</button>
      <AccountLoginDialog />
    </>
  );
}

const pages: Record<string, () => ReactElement> = {
  pieces: () => {
    const alone = address.get('piece');
    const names = alone ? [alone] : Object.keys(PIECES).filter((name) => name !== 'editor');
    return (
      <div className="h-screen overflow-y-auto bg-surface p-4 space-y-4" data-pieces="true">
        {names.map((name) => <div key={name} style={{ width: 600 }} data-piece={name}>{PIECES[name]}</div>)}
      </div>
    );
  },
  panel: () => {
    fillPanel(PANELS[index]);
    return <Panel />;
  },
  controls: () => <LiveSettings />,
  accounts: () => <Rows />,
  login,
  usage: () => {
    Object.assign(window.electronAPI.usage, { __dashboardStatsFixture: () => DASHBOARDS[0].payload });
    fill(DASHBOARDS[0]);
    const { config } = useConfigStore.getState();
    useConfigStore.setState({ config: { ...config, statusBarVisible: index !== 1 } });
    useUsageDashboardStore.setState({ statsOpen: true });
    return <Usage />;
  },
};

// Another program has this one.
Object.assign(window, { __mockProbeGlobal: { 'Mod+Shift+K': 'taken' } });
await activateLocale('en');
const container = document.getElementById('root');
const show = pages[address.get('page') ?? 'pieces'];
if (!container || !show) throw new Error('no such page');
createRoot(container).render(<I18nProvider i18n={i18n}>{show()}</I18nProvider>);
