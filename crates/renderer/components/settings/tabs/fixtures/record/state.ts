// What the stores of the original hold when a tab is drawn. `examples/pages/shown_tabs.rs` fills the port's the same way.
import { useAccountsStore } from '../../../../../../../src/renderer/stores/accounts-store';
import { useBoardStore } from '../../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useDictationStore } from '../../../../../../../src/renderer/stores/dictation-store';
import { useMobileStore } from '../../../../../../../src/renderer/stores/mobile-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useSshStore } from '../../../../../../../src/renderer/stores/ssh-store';
import { deepMergeConfig } from '../../../../../../../src/shared/config/object-utils';
import type { BoardPromptFiles } from '../../../../../../../src/shared/board/board-prompts';
import type { AgentAccountsCard } from '../../../../../../../src/shared/agent/agent-accounts';
import type { AgentDetectionInfo, AppConfig, DeepPartial, DictationModelProgress, MobileBridgeStatus, MobilePairedDevice, MobilePairingConfirmedPayload, MobilePairingSasPayload, Project, ShortcutConfig, SshClientStatus, SshHostStatus } from '../../../../../../../src/shared/types';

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
  /** Those of both board files. A hand-written one may lack its id. */
  shortcuts?: (ShortcutConfig & { source: 'team' | 'local' })[];
  /** What the board files hold. */
  prompts?: BoardPromptFiles;
  /** The first drawing has the prompts already. Only a recording does that, through a stand-in for the hook. */
  promptsRead?: boolean;
  accounts?: { cards: AgentAccountsCard[]; loaded: boolean; checked: boolean; usageReads?: number; checkingAccountIds?: string[] };
  /** How far the download of a dictation model is. */
  modelProgress?: DictationModelProgress | null;
  phones?: {
    status?: MobileBridgeStatus | null; devices?: MobilePairedDevice[]; loading?: boolean;
    pairingSas?: MobilePairingSasPayload | null; pairingConfirmed?: MobilePairingConfirmedPayload | null; pairingEndedReason?: string | null;
  };
  ssh?: { hosts?: SshHostStatus[]; hostsLoaded?: boolean; hostsError?: string | null; client?: SshClientStatus | null };
  /** The computer: Windows on x64, unless a state says another. */
  platform?: string;
  arch?: string;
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
  if (state.shortcuts) useBoardStore.setState({ shortcuts: state.shortcuts });
  if (state.accounts) useAccountsStore.setState(state.accounts);
  if (state.modelProgress !== undefined) useDictationStore.setState({ modelProgress: state.modelProgress });
  if (state.phones) useMobileStore.setState(state.phones);
  if (state.ssh) useSshStore.setState(state.ssh);
  if (state.platform) runOn(state.platform, state.arch);
  if (state.agents) useConfigStore.setState({ agentList: state.agents, agentListLoaded: true });
}

/** The walks' stand-in for the bridge has getters here, which an assignment does not reach. */
function runOn(platform: string, arch?: string): void {
  for (const [name, value] of Object.entries({ platform, arch })) Object.defineProperty(window.electronAPI, name, { value, configurable: true, writable: true, enumerable: true });
}

/** Every store as it is when the app starts, with the settings open. */
export function startOver(): void {
  for (const store of [useAccountsStore, useBoardStore, useConfigStore, useDictationStore, useMobileStore, useProjectStore, useSshStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  runOn('win32', 'x64');
  useConfigStore.setState({ settingsOpen: true, systemPrefersDark: false });
}
