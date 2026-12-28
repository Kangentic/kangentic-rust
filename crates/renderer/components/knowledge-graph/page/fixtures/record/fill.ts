// Puts the data of a recording or of a walk into the original's stores, by the names that `examples/pages/quiet_app`
// reads: `{ graph, config, agentList, project, computer, settingsOpen }`.
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../../../src/renderer/stores/knowledge-graph-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { DEFAULT_CONFIG } from '../../../../../../../src/shared/types';

export type Data = Record<string, unknown>;

/** Lays one object over another. A list replaces a list. */
function laidOver(under: unknown, over: unknown): unknown {
  const isObject = (value: unknown): value is Data => typeof value === 'object' && value !== null && !Array.isArray(value);
  if (!isObject(under) || !isObject(over)) return over;
  const all = { ...under };
  for (const [name, value] of Object.entries(over)) all[name] = laidOver(all[name], value);
  return all;
}

/** The page's own API has getters for these. */
function become(computer: Data): void {
  for (const [name, value] of Object.entries(computer)) Object.defineProperty(window.electronAPI, name, { value, configurable: true, writable: true });
}

export function fill(data: Data): void {
  if (data.graph) useKnowledgeGraphStore.setState(data.graph as never);
  if (data.config) useConfigStore.setState({ config: laidOver(useConfigStore.getState().config, data.config) as never });
  if (data.agentList) useConfigStore.setState({ agentList: data.agentList as never });
  if (data.settingsOpen !== undefined) useConfigStore.setState({ settingsOpen: data.settingsOpen === true });
  if (data.project !== undefined) useProjectStore.setState({ currentProject: data.project as never });
  become((data.computer ?? {}) as Data);
}

/** As it is before anything was filled. */
export function empty(): void {
  useKnowledgeGraphStore.setState({
    graphOpen: false, snapshot: null, projectId: null, projects: [], scopeProjectIds: null, scopeSnapshots: {}, followsCurrentProject: true, loading: false,
    loaded: false, thread: [], focusedTurnId: null, draftQuestion: '', followUpDraft: '', queuedQuestion: null,
  });
  useConfigStore.setState({ config: structuredClone(DEFAULT_CONFIG), agentList: [], settingsOpen: false });
  useProjectStore.setState({ currentProject: null });
  become({ platform: 'win32', arch: 'x64' });
}
