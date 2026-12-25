// What the stores of the original hold when a tab is drawn. `examples/pages/shown_tabs.rs` fills the port's the same way.
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { deepMergeConfig } from '../../../../src/shared/config/object-utils';
import type { AgentDetectionInfo, AppConfig, DeepPartial, Project } from '../../../../src/shared/types';

/** One thing left out stays as it is. */
export interface TabState {
  /** Over the settings of the person, which start as the defaults. */
  global?: Record<string, unknown>;
  /** The whole of what the project whose settings show has of its own. */
  overrides?: Record<string, unknown> | null;
  projects?: Project[];
  /** The project whose board is open. */
  openProject?: string | null;
  /** The project whose settings show. */
  settingsPath?: string | null;
  agents?: AgentDetectionInfo[];
  shells?: unknown[];
  fonts?: string[];
  systemPrefersDark?: boolean;
}

export const project = (id: string, name: string, more: Partial<Project> = {}): Project => ({
  id, name, path: `C:\\Users\\dev\\${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: '2026-06-09T12:00:00.000Z', created_at: '2026-01-05T12:00:00.000Z', ...more,
});
export const PROJECTS = [project('one', 'Alpha'), project('two', 'Beta')];
/** The settings of the open project. */
export const OPEN: TabState = { projects: PROJECTS, openProject: 'one', settingsPath: PROJECTS[0].path };

const merged = (config: AppConfig, over: Record<string, unknown> | null) => (over ? deepMergeConfig(config, over as DeepPartial<AppConfig>) as AppConfig : config);

export function fill(state: TabState): void {
  if (state.projects) useProjectStore.setState({ projects: state.projects, hydrated: true });
  if (state.openProject !== undefined) {
    useProjectStore.setState(({ projects }) => ({ currentProject: projects.find((row) => row.id === state.openProject) ?? null }));
  }
  if (state.systemPrefersDark !== undefined) useConfigStore.setState({ systemPrefersDark: state.systemPrefersDark });
  if (state.settingsPath !== undefined) useConfigStore.setState({ projectSettingsPath: state.settingsPath });
  if (state.overrides !== undefined) useConfigStore.setState({ projectOverrides: state.overrides as DeepPartial<AppConfig> | null });
  useConfigStore.setState(({ globalConfig, projectOverrides }) => {
    const global = merged(globalConfig, state.global ?? null);
    return { globalConfig: global, config: merged(global, projectOverrides as Record<string, unknown> | null) };
  });
  if (state.agents) useConfigStore.setState({ agentList: state.agents, agentListLoaded: true });
}

/** Every store as it is when the app starts, with the settings open. */
export function startOver(): void {
  for (const store of [useConfigStore, useProjectStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  useConfigStore.setState({ settingsOpen: true, systemPrefersDark: false });
}
