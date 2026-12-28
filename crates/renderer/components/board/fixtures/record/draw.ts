// Fills the original's stores from a scenario and draws one of its components. tests/markup.rs does the same to the
// port, from the same scenario, which is why a scenario is plain JSON.
import { drawn } from '../../../../../../scripts/port-record-page';
import { createElement, createRef } from 'react';
import type { ComponentType, ReactElement } from 'react';
import { ActivityCellContent } from '../../../../../../src/renderer/components/board/ActivityCellContent';
import { activityReasonIcon, ActivityReasonTooltip } from '../../../../../../src/renderer/components/board/ActivityReasonTooltip';
import { ArchivedTaskContextMenu } from '../../../../../../src/renderer/components/board/ArchivedTaskContextMenu';
import { AutomationsDisabledCardStrip, AutomationsDisabledGlyph, AutomationsDisabledStrip } from '../../../../../../src/renderer/components/board/AutomationsDisabledStrip';
import { BoardDialogs } from '../../../../../../src/renderer/components/board/BoardDialogs';
import { CardMessageTrail } from '../../../../../../src/renderer/components/board/CardMessageTrail';
import { CollapsedLane } from '../../../../../../src/renderer/components/board/CollapsedLane';
import { ColumnHeaderMenu } from '../../../../../../src/renderer/components/board/ColumnHeaderMenu';
import { CommandTerminalButton } from '../../../../../../src/renderer/components/board/CommandTerminalButton';
import { ContextUsageFooter } from '../../../../../../src/renderer/components/board/ContextUsageFooter';
import { DeleteTaskDialog } from '../../../../../../src/renderer/components/board/DeleteTaskDialog';
import { DoneSwimlane } from '../../../../../../src/renderer/components/board/DoneSwimlane';
import { HostDegradedStrip } from '../../../../../../src/renderer/components/board/HostDegradedStrip';
import { KanbanBoard } from '../../../../../../src/renderer/components/board/KanbanBoard';
import { PromptsFlyout, PromptsPopover } from '../../../../../../src/renderer/components/board/PromptsMenu';
import { SendToBacklogDialog } from '../../../../../../src/renderer/components/board/SendToBacklogDialog';
import { Swimlane } from '../../../../../../src/renderer/components/board/Swimlane';
import { TaskCard } from '../../../../../../src/renderer/components/board/TaskCard';
import { TaskContextMenu } from '../../../../../../src/renderer/components/board/TaskContextMenu';
import { ViewToggle } from '../../../../../../src/renderer/components/board/ViewToggle';
import { WorkflowTaskCardBody } from '../../../../../../src/renderer/components/board/WorkflowTaskCardBody';
import { OpenWorkflowMenuItem } from '../../../../../../src/renderer/components/board/workflow-menu-items';
import {
  BrowserAliveGlobe, CardStatusBar, NoModelFooter, PendingFooter, TicketNumber, WorkflowWaitingBar, useTaskCardViewModel,
} from '../../../../../../src/renderer/components/board/task-card-view';
import { ActivityDebugOverlay, SnapshotRow } from '../../../../../../src/renderer/components/debug/ActivityDebugOverlay';
import { ActivityTimeline } from '../../../../../../src/renderer/components/debug/ActivityTimeline';
import { useBacklogStore } from '../../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../../src/renderer/stores/ssh-store';
import { useWorkflowStore } from '../../../../../../src/renderer/stores/workflow-store';
import { deepMergeConfig } from '../../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../../src/shared/types';
import type { Session, Task } from '../../../../../../src/shared/types';

// The board asks the page whether motion is off.
Object.assign(document.documentElement.classList, { contains: () => false });
// The lines between cards look a card up by its id, and no id of a scenario needs escaping.
Object.assign(globalThis, { CSS: { escape: (text: string) => text } });

type Fields = Record<string, unknown>;
export interface Scenario {
  component: string;
  props?: Fields;
  board?: Fields;
  session?: Fields & { sessions?: Session[] };
  config?: { config?: Fields; agentList?: unknown[] };
  projects?: Fields;
  workflows?: Fields;
  backlog?: Fields;
  ssh?: Fields;
  popOut?: Fields;
  prompts?: unknown[];
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- the names in a scenario pick the component and its props
type Any = any;
const nothing = () => {};
const menu = { onClose: nothing, onDelete: nothing, onShowChanges: nothing };
const View = ({ task, interactive }: { task: Task; interactive: boolean }) => {
  const view = useTaskCardViewModel(task);
  return createElement(WorkflowTaskCardBody, { task, view, density: view.cardDensity, interactive });
};
const word = (text: unknown) => createElement('span', null, text as string);

const components: Record<string, (props: Any) => ReactElement> = {
  ActivityCellContent: (props) => createElement(ActivityCellContent, props),
  ActivityDebugOverlay: () => createElement(ActivityDebugOverlay as ComponentType),
  ActivityReasonTooltip: (props) => createElement(ActivityReasonTooltip, props),
  ActivityReasonIcon: ({ reason }) => createElement('div', null, activityReasonIcon(reason)),
  ActivityTimeline: (props) => createElement(ActivityTimeline, props),
  ArchivedTaskContextMenu: (props) => createElement(ArchivedTaskContextMenu, { ...menu, onOpen: nothing, onViewConversation: nothing, onRestoreTo: nothing, ...props }),
  AutomationsDisabledCardStrip: (props) => createElement(AutomationsDisabledCardStrip, props),
  AutomationsDisabledGlyph: () => createElement(AutomationsDisabledGlyph),
  AutomationsDisabledStrip: (props) => createElement(AutomationsDisabledStrip, props),
  BoardDialogs: () => createElement(BoardDialogs as ComponentType),
  BrowserAliveGlobe: (props) => createElement(BrowserAliveGlobe, props),
  CardMessageTrail: (props) => createElement(CardMessageTrail, props),
  CardStatusBar: ({ text, ...props }) => createElement(CardStatusBar, props, word(text)),
  CollapsedLane: (props) => createElement(CollapsedLane, props),
  ColumnHeaderMenu: (props) => createElement(ColumnHeaderMenu, props),
  CommandTerminalButton: (props) => createElement(CommandTerminalButton, { onToggle: nothing, ...props }),
  ContextUsageFooter: (props) => createElement(ContextUsageFooter, props),
  DeleteTaskDialog: (props) => createElement(DeleteTaskDialog, { onConfirm: nothing, onCancel: nothing, ...props }),
  DoneSwimlane: (props) => createElement(DoneSwimlane, props),
  HostDegradedStrip: (props) => createElement(HostDegradedStrip, props),
  KanbanBoard: () => createElement(KanbanBoard as ComponentType),
  NoModelFooter: (props) => createElement(NoModelFooter, props),
  OpenWorkflowMenuItem: (props) => createElement(OpenWorkflowMenuItem, { onOpen: nothing, onClose: nothing, ...props }),
  PendingFooter: (props) => createElement(PendingFooter, props),
  PromptsFlyout: (props) => createElement(PromptsFlyout, { onPick: nothing, onClose: nothing, ...props }),
  PromptsPopover: (props) => createElement(PromptsPopover, { onPick: nothing, onClose: nothing, triggerRef: createRef<HTMLElement>(), ...props }),
  SendToBacklogDialog: (props) => createElement(SendToBacklogDialog, { onConfirm: nothing, onCancel: nothing, ...props }),
  SnapshotRow: (props) => createElement(SnapshotRow as ComponentType<Any>, props),
  Swimlane: (props) => createElement(Swimlane, props),
  TaskCard: (props) => createElement(TaskCard, props),
  TaskContextMenu: ({ offers = [], refuses, toggles, ...props }) => createElement(TaskContextMenu, {
    ...menu, onEdit: nothing, onMoveTo: nothing, onSendToBacklog: nothing, onArchive: nothing, ...props,
    onNewWorkflow: offers.includes('workflow') ? nothing : undefined,
    onToggleAutomations: offers.includes('automations') ? nothing : undefined,
    moveRefusal: refuses ? (laneId: string) => refuses[laneId] ?? null : undefined,
    sessionToggle: toggles ? { ...toggles, onToggle: nothing } : undefined,
  }),
  TicketNumber: (props) => createElement(TicketNumber, props),
  ViewToggle: (props) => createElement(ViewToggle, { onLaunchPrompt: nothing, onToggleCommandTerminal: nothing, ...props }),
  WorkflowTaskCardBody: (props) => createElement(View, props),
  WorkflowWaitingBar: (props) => createElement(WorkflowWaitingBar, props),
};

const first = {
  backlog: useBacklogStore.getState(), board: useBoardStore.getState(), popOut: usePopOutStore.getState(), projects: useProjectStore.getState(),
  session: useSessionStore.getState(), ssh: useSshStore.getState(), workflows: useWorkflowStore.getState(),
};
/** The fields a store keeps in a Set or a Map, from the list or the object a scenario writes. */
const asKept = (fields: Fields, kept: object): Fields => Object.fromEntries(Object.entries(fields).map(([name, value]) => {
  const now = (kept as Fields)[name];
  if (now === undefined && !(name in kept)) throw new Error(`the store has no ${name}`);
  if (now instanceof Set) return [name, new Set(value as unknown[])];
  if (now instanceof Map) return [name, new Map(Object.entries(value as object))];
  return [name, value];
}));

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

export function draw(scenario: Scenario): string[] {
  const config = deepMergeConfig(DEFAULT_CONFIG, (scenario.config?.config ?? {}) as never);
  useConfigStore.setState({ config, globalConfig: config, configLoaded: true, agentList: (scenario.config?.agentList ?? []) as never });
  useBoardStore.setState({ ...first.board, ...asKept(scenario.board ?? {}, first.board) }, true);
  useBacklogStore.setState({ ...first.backlog, ...asKept(scenario.backlog ?? {}, first.backlog) }, true);
  usePopOutStore.setState({ ...first.popOut, ...asKept(scenario.popOut ?? {}, first.popOut) }, true);
  useProjectStore.setState({ ...first.projects, ...asKept(scenario.projects ?? {}, first.projects) }, true);
  useSshStore.setState({ ...first.ssh, ...asKept(scenario.ssh ?? {}, first.ssh) }, true);
  useWorkflowStore.setState({ ...first.workflows, ...asKept(scenario.workflows ?? {}, first.workflows) }, true);
  useSessionStore.setState({
    ...first.session, ...asKept(scenario.session ?? {}, first.session),
    _sessionByTaskId: new Map((scenario.session?.sessions ?? []).map((session) => [session.taskId, session])),
  }, true);
  (globalThis as { boardPrompts?: unknown[] }).boardPrompts = scenario.prompts;
  const component = components[scenario.component];
  if (!component) throw new Error(`nothing draws ${scenario.component}`);
  return pieces(drawn(component(scenario.props ?? {})));
}
