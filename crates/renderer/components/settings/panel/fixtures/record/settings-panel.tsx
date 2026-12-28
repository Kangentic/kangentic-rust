// The settings panel around its tabs, which are stand-ins. `examples/original/settings.tsx` shows it in a browser.
import type { ReactElement } from 'react';
import { APP_TABS, GLOBAL_ONLY_TABS, SettingsContent } from '../../../../../../../src/renderer/components/settings/AppSettingsPanel';
import { SettingsPanel } from '../../../../../../../src/renderer/components/settings/SettingsPanel';
import { SettingsSearchProvider, computeSearchResults } from '../../../../../../../src/renderer/components/settings/settings-search';
import { SETTINGS_REGISTRY } from '../../../../../../../src/renderer/components/settings/settings-registry';
import { SearchTabGroupHeader, SettingsPanelShell } from '../../../../../../../src/renderer/components/settings/shared';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import type { Project } from '../../../../../../../src/shared/types';

const nothing = () => {};
const project = (id: string, name: string): Project => ({
  id, name, path: `C:\\Users\\dev\\${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: '2026-06-09T12:00:00.000Z', created_at: '2026-01-05T12:00:00.000Z',
});
const projects = [project('one', 'Alpha'), project('two', 'Beta')];

/** What the stores hold when the panel opens. */
export interface PanelCase {
  projects: Project[];
  currentProjectId: string | null;
  settingsPath: string | null;
  initialTab: string | null;
  lastTab: string | null;
  statusBarVisible: boolean;
}

const base: PanelCase = { projects, currentProjectId: 'one', settingsPath: null, initialTab: null, lastTab: null, statusBarVisible: true };
export const PANELS: PanelCase[] = [
  base,
  { ...base, projects: [], currentProjectId: null },
  { ...base, currentProjectId: null },
  { ...base, settingsPath: projects[1].path, initialTab: 'git' },
  { ...base, settingsPath: projects[1].path, initialTab: 'boardPrompts', lastTab: 'theme' },
  { ...base, settingsPath: 'C:\\Users\\dev\\gone', lastTab: 'boardPrompts' },
  { ...base, lastTab: 'developer', statusBarVisible: false },
  { ...base, projects: [], currentProjectId: null, lastTab: 'git' },
  { ...base, initialTab: 'gone' },
];

export const fillPanel = (shown: PanelCase): void => {
  const { config, globalConfig } = useConfigStore.getState();
  useConfigStore.setState({
    config: { ...config, statusBarVisible: shown.statusBarVisible }, globalConfig, settingsOpen: true,
    projectSettingsPath: shown.settingsPath, projectSettingsInitialTab: shown.initialTab, lastSettingsTab: shown.lastTab,
  });
  useProjectStore.setState({ projects: shown.projects, currentProject: shown.projects.find((row) => row.id === shown.currentProjectId) ?? null, hydrated: true });
};

/** The panel while somebody searches, put together as `SettingsPanel` does. */
const searched = (query: string, hasProject: boolean): ReactElement => {
  fillPanel(hasProject ? base : PANELS[1]);
  const tabs = hasProject ? APP_TABS : GLOBAL_ONLY_TABS;
  const listed = new Set(tabs.map((tab) => tab.id));
  const { matchingIds, tabMatchCounts } = computeSearchResults(query, SETTINGS_REGISTRY.filter((setting) => listed.has(setting.tabId)));
  return (
    <SettingsPanelShell onClose={nothing} tabs={tabs} activeTab={tabs[0].id} onTabChange={nothing} searchQuery={query} onSearchChange={nothing} tabMatchCounts={tabMatchCounts} isSearching>
      <SettingsSearchProvider query={query} matchingIds={matchingIds}>
        <SettingsContent activeTab={tabs[0].id} isSearching searchQuery={query} matchingTabs={tabs.filter((tab) => (tabMatchCounts.get(tab.id) ?? 0) > 0)} navigateToTab={nothing} shells={[]} fonts={[]} />
      </SettingsSearchProvider>
    </SettingsPanelShell>
  );
};

export const settingsPanel = (drawn: (element: ReactElement) => string) => ({
  'settings-panel': {
    call: (shown: PanelCase) => {
      fillPanel(shown);
      return drawn(<SettingsPanel />);
    },
    inputs: PANELS.map((shown): [PanelCase] => [shown]),
  },
  'settings-panel-search': {
    call: (query: string, hasProject: boolean) => drawn(searched(query, hasProject)),
    inputs: [['font', true], ['worktree', true], ['worktree', false], ['theme', true], ['zzz', true], ['<b>', false]] as [string, boolean][],
  },
  'settings-group-heading': {
    call: (tab: string, first: boolean) => {
      const definition = APP_TABS.find((entry) => entry.id === tab);
      if (!definition) throw new Error(`no such tab: ${tab}`);
      return drawn(<SearchTabGroupHeader tab={definition} first={first} />);
    },
    inputs: APP_TABS.map((tab, index): [string, boolean] => [tab.id, index === 0]),
  },
});
