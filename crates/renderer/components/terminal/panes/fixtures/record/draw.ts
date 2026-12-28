// Fills the original's stores from a scenario and draws one of its components. tests/markup.rs does the same to the
// port, from the same scenario, which is why a scenario is plain JSON.
import { drawn } from '../../../../../../../scripts/port-record-page';
import { createElement, createRef } from 'react';
import type { ReactElement } from 'react';
import { MonitorBody } from '../../../../../../../src/renderer/components/monitor/MonitorBody';
import { MonitorCard } from '../../../../../../../src/renderer/components/monitor/MonitorCard';
import { MonitorSummaryCards } from '../../../../../../../src/renderer/components/monitor/MonitorSummaryCards';
import { MonitorTable } from '../../../../../../../src/renderer/components/monitor/MonitorTable';
import { MonitorToolbar } from '../../../../../../../src/renderer/components/monitor/MonitorToolbar';
import { ByToolTable } from '../../../../../../../src/renderer/components/shared/ByToolTable';
import { ShellPane } from '../../../../../../../src/renderer/components/shell-pane/ShellPane';
import { ActivityLog } from '../../../../../../../src/renderer/components/terminal/ActivityLog';
import { ContextBar } from '../../../../../../../src/renderer/components/terminal/ContextBar';
import { ContextBarOverflow } from '../../../../../../../src/renderer/components/terminal/ContextBarOverflow';
import { ContextBarPopover } from '../../../../../../../src/renderer/components/terminal/ContextBarPopover';
import { ElapsedTime } from '../../../../../../../src/renderer/components/terminal/ElapsedTime';
import { FileDropOverlay } from '../../../../../../../src/renderer/components/terminal/FileDropOverlay';
import { ModelEffortPicker } from '../../../../../../../src/renderer/components/terminal/ModelEffortPicker';
import { PreSpawnContextBar } from '../../../../../../../src/renderer/components/terminal/PreSpawnContextBar';
import { ProfilePicker } from '../../../../../../../src/renderer/components/terminal/ProfilePicker';
import { QueuedContextBar } from '../../../../../../../src/renderer/components/terminal/QueuedContextBar';
import { TerminalPanel } from '../../../../../../../src/renderer/components/terminal/TerminalPanel';
import { TerminalTab } from '../../../../../../../src/renderer/components/terminal/TerminalTab';
import { ToolBreakdownPopover } from '../../../../../../../src/renderer/components/terminal/ToolBreakdownPopover';
import { RateLimitTrack } from '../../../../../../../src/renderer/components/terminal/rate-limit-meter';
import { TaskDetailHostProvider } from '../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useAccountsStore } from '../../../../../../../src/renderer/stores/accounts-store';
import { useBoardStore } from '../../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useMonitorStore } from '../../../../../../../src/renderer/stores/monitor-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../src/renderer/stores/session-store';
import { deepMergeConfig } from '../../../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../../../src/shared/types';
import type { MonitorSessionRow, Session } from '../../../../../../../src/shared/types';

type Fields = Record<string, unknown>;
export interface Scenario {
  component: string;
  props?: Fields;
  accounts?: Fields;
  board?: Fields;
  session?: Fields & { sessions?: Session[] };
  config?: { config?: Fields; agentList?: unknown[] };
  projects?: Fields;
  monitor?: Fields & { rows?: MonitorSessionRow[] };
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- the names in a scenario pick the component and its props
type Any = any;
const nothing = () => {};
const trigger = () => ({ triggerRef: createRef<HTMLElement>(), onClose: nothing });

const components: Record<string, (props: Any) => ReactElement> = {
  ActivityLog: ({ taskLabels, ...props }) => createElement(ActivityLog, { ...props, taskLabelMap: new Map(Object.entries(taskLabels)) }),
  ByToolTable: (props) => createElement(ByToolTable, props),
  ContextBar: (props) => createElement(ContextBar, props),
  ContextBarOverflow: ({ items, open }) => createElement(ContextBarOverflow, {
    buttonRef: createRef<HTMLButtonElement>(), open, onOpenChange: nothing,
    items: items.map((id: string) => ({ id, node: createElement('span', null, id) })),
  }),
  ContextBarPopover: (props) => createElement(ContextBarPopover, { ...trigger(), onSelect: nothing, ...props }),
  ElapsedTime: (props) => createElement(ElapsedTime, props),
  FileDropOverlay: (props) => createElement(FileDropOverlay, {
    handleOverlayDragEnter: nothing, handleOverlayDragLeave: nothing, handleOverlayDragOver: nothing, handleOverlayDrop: nothing, ...props,
  }),
  ModelEffortPicker: ({ target, ...props }) => createElement(ModelEffortPicker, { ...props, target: { ...target, onInject: nothing } }),
  MonitorBody: () => createElement(MonitorBody),
  MonitorCard: (props) => createElement(MonitorCard, { ...props, onOpen: nothing }),
  MonitorSummaryCards: (props) => createElement(MonitorSummaryCards, props),
  MonitorTable: (props) => createElement(MonitorTable, { ...props, onOpen: nothing }),
  MonitorToolbar: (props) => createElement(MonitorToolbar, { ...props, setView: nothing }),
  PreSpawnContextBar: (props) => createElement(PreSpawnContextBar, props),
  ProfilePicker: (props) => createElement(ProfilePicker, props),
  QueuedContextBar: ({ task, host }) => createElement(TaskDetailHostProvider, { value: host, children: createElement(QueuedContextBar, { task }) }),
  RateLimitTrack: (props) => createElement(RateLimitTrack, props),
  ShellPane: ({ canExpand, canCollapse, ...props }) => createElement(ShellPane, {
    ...props, onExpand: canExpand ? nothing : undefined, onCollapse: canCollapse ? nothing : undefined,
  }),
  TerminalPanel: ({ canToggle, ...props }) => createElement(TerminalPanel, { ...props, onToggleCollapse: canToggle ? nothing : undefined }),
  TerminalTab: (props) => createElement(TerminalTab, props),
  ToolBreakdownPopover: (props) => createElement(ToolBreakdownPopover, { ...trigger(), ...props }),
};

const first = {
  accounts: useAccountsStore.getState(), board: useBoardStore.getState(), projects: useProjectStore.getState(), session: useSessionStore.getState(),
  monitor: useMonitorStore.getState(),
};
/** Refuses a field the store has not, which would change nothing in the original. */
const asKept = (fields: Fields = {}, kept: object): Fields => {
  for (const name of Object.keys(fields)) if (!(name in kept)) throw new Error(`the store has no ${name}`);
  // JSON has no Map.
  return Object.fromEntries(Object.entries(fields).map(([name, value]) => (
    [name, (kept as Fields)[name] instanceof Map ? new Map(Object.entries(value as object)) : value]
  )));
};

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);
/** Tags and texts one by one, the attributes in order, so React's and Dioxus's way of writing HTML compare. */
const pieces = (html: string): string[] => (html.match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .map(([, key, value]) => `${key}=${key === 'class' ? plain(value).split(/\s+/).filter(Boolean).join(' ') : plain(value)}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});

export const asPieces = (element: ReactElement): string[] => pieces(drawn(element));

export function draw(scenario: Scenario): string[] {
  const config = deepMergeConfig(DEFAULT_CONFIG, (scenario.config?.config ?? {}) as never);
  useConfigStore.setState({ config, globalConfig: config, configLoaded: true, agentList: (scenario.config?.agentList ?? []) as never });
  useAccountsStore.setState({ ...first.accounts, ...asKept(scenario.accounts, first.accounts) }, true);
  useBoardStore.setState({ ...first.board, ...asKept(scenario.board, first.board) }, true);
  useProjectStore.setState({ ...first.projects, ...asKept(scenario.projects, first.projects) }, true);
  useSessionStore.setState({
    ...first.session, ...asKept(scenario.session, first.session),
    _sessionByTaskId: new Map((scenario.session?.sessions ?? []).map((session) => [session.taskId, session])),
  }, true);
  useMonitorStore.setState({ ...first.monitor, ...asKept(scenario.monitor, first.monitor) }, true);
  const component = components[scenario.component];
  if (!component) throw new Error(`nothing draws ${scenario.component}`);
  return pieces(drawn(component(scenario.props ?? {})));
}
