/** What changes around a task window, by the names its scenes and its walks have for it. */
import { putSessions } from '../../../components/dialogs/task-detail/window/fixtures/record/hooks';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';

export const TASK = 'task-1';
export const OPEN = { browser: 'browserOpenTasks', changes: 'changesOpenTasks', shell: 'shellOpenEntities', artifacts: 'artifactsOpenTasks' } as const;
export type PanelName = keyof typeof OPEN;

export const changes = {
  sessions: putSessions,
  /** What the task has open now, and nothing else. */
  opens: (...names: PanelName[]) => useSessionStore.setState(Object.fromEntries(Object.entries(OPEN).map(([name, member]) => [member, new Set(names.includes(name as PanelName) ? [TASK] : [])]))),
  /** The Browser pane has a page, or none any more. */
  guest: (has: boolean) => useSessionStore.setState({ browserGuestTasks: new Map(has ? [[TASK, 7]] : []) } as never),
  edit: () => useSessionStore.getState().requestTaskEdit(TASK),
  /** The artifacts of the card were clicked. */
  'asks for artifacts': () => useSessionStore.setState({ artifactsViewRequest: { taskId: TASK } }),
  label: (label: string | null) => useSessionStore.setState({ pendingCommandLabel: label === null ? {} : { [TASK]: label } }),
  skipDeleteConfirm: (skipDeleteConfirm: boolean) => useConfigStore.setState(({ config }) => ({ config: { ...config, skipDeleteConfirm } })),
};
