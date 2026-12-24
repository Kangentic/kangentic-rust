/**
 * The original's workflows, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port>` serves it at
 * `/crates/ui-workflows/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { ReactFlowProvider } from '@xyflow/react';
import '../../../../src/renderer/index.css';
// After the app's, as there: the view brings it when it is first opened, and the later layer wins.
import '@xyflow/react/dist/base.css';
import { NewWorkflowMenu } from '../../../../src/renderer/components/workflows/NewWorkflowMenu';
import { WorkflowCanvas } from '../../../../src/renderer/components/workflows/WorkflowCanvas';
import { WorkflowCardMenu } from '../../../../src/renderer/components/workflows/WorkflowCardMenu';
import { DeleteWorkflowDialog, RemoveTaskDialog, RenameWorkflowDialog, StartWorkflowDialog } from '../../../../src/renderer/components/workflows/WorkflowDialogs';
import { WorkflowHeader } from '../../../../src/renderer/components/workflows/WorkflowHeader';
import { WorkflowInspector } from '../../../../src/renderer/components/workflows/WorkflowInspector';
import { WorkflowProgressPill } from '../../../../src/renderer/components/workflows/WorkflowProgressPill';
import { WorkflowStateChip } from '../../../../src/renderer/components/workflows/WorkflowStateChip';
import { WorkflowsListBody } from '../../../../src/renderer/components/workflows/WorkflowsListBody';
import { activateLocale } from '../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useMonitorStore } from '../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../src/renderer/stores/updater-store';
import { useWorkflowStore } from '../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../src/renderer/stores/workflows-page-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../src/renderer/utils/renderer-failure';
import { deepMergeConfig } from '../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../src/shared/types';
import type {
  Session, Task, Workflow, WorkflowDetail, WorkflowStartedWaiter, WorkflowState, WorkflowSummary, WorkflowViewTask,
} from '../../../../src/shared/types';
import type { FirstCrumb } from '../../../../src/renderer/components/workflows/workflow-breadcrumb';
import type { ProgressCounts } from '../../../../src/renderer/components/workflows/workflow-progress';
import type { Answers, Stage, State, Walk } from '../../../../scripts/port-walk';

/** The time in both pages, which is `NOW` of the board's scenarios. */
const NOW = Date.UTC(2026, 0, 2, 12);
const RealDate = Date;
globalThis.Date = class extends RealDate {
  constructor(...given: unknown[]) {
    super(...((given.length > 0 ? given : [NOW]) as [number]));
  }

  static now() {
    return NOW;
  }
} as DateConstructor;

type Fields = Record<string, unknown>;
interface Kept { getState(): object; getInitialState(): object; setState(state: object, replace?: boolean): void }

let heard: unknown[] = [];
let answers: Answers = {};
const tell = (name: string) => (...given: unknown[]) => { heard.push(['told', [name, ...given]]); };

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['backlog', 'config', 'monitor', 'projects', 'sessions', 'swimlanes', 'taskDetailOwnership', 'tasks', 'updater', 'workflows']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        heard.push([name, given]);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

const stores = {
  board: useBoardStore, projects: useProjectStore, session: useSessionStore, flows: useWorkflowStore, flowsPage: useWorkflowsPageStore, updater: useUpdaterStore,
  monitor: useMonitorStore, popOut: usePopOutStore,
} as unknown as Record<string, Kept>;

function fill(state: State) {
  for (const [name, store] of Object.entries(stores)) if (state[name]) store.setState(state[name] as Fields);
  const { sessions } = (state.session ?? {}) as { sessions?: Session[] };
  if (sessions) stores.session.setState({ _sessionByTaskId: new Map(sessions.map((session) => [session.taskId, session])) });
  if (state.config) {
    const { config: settings = {}, agentList = [] } = state.config as { config?: Fields; agentList?: unknown[] };
    const config = deepMergeConfig(DEFAULT_CONFIG, settings as never);
    useConfigStore.setState({ config, globalConfig: config, configLoaded: true, agentList: agentList as never });
  }
}

function startOver() {
  for (const store of [...Object.values(stores), useConfigStore, useToastStore] as unknown as Kept[]) store.setState(store.getInitialState(), true);
  resetRendererFailureReports();
}

/** A walk's `set` with `props` in it lays them over those of the component that shows. */
let changeProps: (more: Fields) => void = () => {};

/** The page around the canvas: it keeps the selection, as `WorkflowsView` does. */
function Canvas({ props: given }: { props: Fields }) {
  const [props, setProps] = useState(given);
  changeProps = (more) => setProps((before) => ({ ...before, ...more }));
  const [visibleKeys, setVisibleKeys] = useState<{ from: unknown; keys: Set<string> | null }>({ from: null, keys: null });
  if (visibleKeys.from !== (props.visibleKeys ?? null)) {
    setVisibleKeys({ from: props.visibleKeys ?? null, keys: props.visibleKeys ? new Set(props.visibleKeys as string[]) : null });
  }
  return (
    <div style={{ height: `${(props.height as number | undefined) ?? 520}px` }}>
      <WorkflowCanvas
        detail={props.detail as WorkflowDetail}
        selectedTaskKey={(props.selectedTaskKey as string | undefined) ?? null}
        editable={props.editable !== false}
        planHeld={props.planHeld === true}
        onSelectTask={(key) => {
          tell('select')(key);
          changeProps({ selectedTaskKey: key });
        }}
        onOpenTask={tell('open')}
        onMoveCards={tell('move')}
        onLink={tell('link')}
        visibleKeys={visibleKeys.keys}
        addTaskRefusal={(props.addTaskRefusal as string | undefined) ?? null}
        onAddTask={() => tell('add')()}
        onAutoLayout={() => tell('auto-layout')()}
        onCardContextMenu={(key, { x, y }) => tell('menu')(key, Math.round(x), Math.round(y))}
        doneColumnColor="#10b981"
      />
    </div>
  );
}

/** The page around the panel beside the canvas: it keeps the picked task, as `WorkflowsView` does. */
function Inspector({ props: given }: { props: Fields }) {
  const [props, setProps] = useState(given);
  changeProps = (more) => setProps((before) => ({ ...before, ...more }));
  const inTask = props.variant === 'taskDetail';
  return (
    <div className="flex" style={{ height: `${(props.height as number | undefined) ?? 620}px` }}>
      <WorkflowInspector
        detail={props.detail as WorkflowDetail}
        selectedTaskKey={(props.selectedTaskKey as string | undefined) ?? null}
        planHeld={props.planHeld === true}
        doneColumnColor="#10b981"
        visibleKeys={props.visibleKeys ? new Set(props.visibleKeys as string[]) : null}
        variant={inTask ? 'taskDetail' : 'canvas'}
        onSelectTask={(key) => {
          tell('select')(key);
          changeProps({ selectedTaskKey: key });
        }}
        onOpenTask={(key) => tell('open')(key)}
        onRequestRemove={(key) => tell('remove')(key)}
        onSetRoute={(key, columns) => tell('route')(key, columns)}
        onSetWait={(key, columns) => tell('wait')(key, columns)}
        onSetLink={(blocker, blocked, linked) => tell('link')(blocker, blocked, linked)}
        onRefuse={(why) => tell('refuse')(why)}
        onOpenWorkflow={inTask ? () => tell('open-workflow')() : undefined}
        onSetTaskPlanApproval={props.fixedPlanApproval === true ? undefined : (key, approval) => tell('plan-approval')(key, approval)}
      />
    </div>
  );
}

function Header({ props: given }: { props: Fields }) {
  const [props, setProps] = useState(given);
  changeProps = (more) => setProps((before) => ({ ...before, ...more }));
  const says = (what: string) => () => tell(what)();
  return (
    <WorkflowHeader
      summary={(props.summary as WorkflowSummary | undefined) ?? null}
      detail={(props.detail as WorkflowDetail | undefined) ?? null}
      planHeld={props.planHeld === true}
      homeProjectId={(props.homeProjectId as string | undefined) ?? null}
      workflowId={(props.workflowId as string | undefined) ?? null}
      findQuery={(props.findQuery as string | undefined) ?? ''}
      onFindChange={(findQuery) => {
        tell('find')(findQuery);
        changeProps({ findQuery });
      }}
      firstCrumb={(props.firstCrumb as FirstCrumb | undefined) ?? null}
      onFirstCrumb={says('first-crumb')}
      onWorkflows={says('workflows')}
      onRename={says('rename')}
      onStart={says('start')}
      onPause={says('pause')}
      onResume={says('resume')}
      onDelete={says('delete')}
    />
  );
}

/** The page around the menu: it goes when the menu closes. */
function CardMenu({ props }: { props: Fields }) {
  const [isOpen, setIsOpen] = useState(true);
  if (!isOpen) return null;
  return (
    <WorkflowCardMenu
      viewTask={props.viewTask as WorkflowViewTask & { task: Task }}
      position={props.position as { x: number; y: number }}
      onClose={() => {
        tell('close')();
        setIsOpen(false);
      }}
      onOpenOnBoard={props.detached === true ? undefined : (task) => tell('on-board')(task.key)}
      onDelete={(task, projectId) => tell('delete')(task.id, projectId)}
    />
  );
}

const DRAWS: Record<string, (given: { props: Fields }) => ReactNode> = {
  WorkflowStateChip: ({ props }) => <WorkflowStateChip state={props.state as WorkflowState} />,
  WorkflowProgressPill: ({ props }) => <div className="@container"><WorkflowProgressPill counts={props.counts as ProgressCounts} stretch={props.stretch === true} /></div>,
  NewWorkflowMenu: ({ props }) => <NewWorkflowMenu variant={props.variant === 'empty' ? 'empty' : 'toolbar'} />,
  StartWorkflowDialog: ({ props }) => (
    <StartWorkflowDialog
      summary={props.summary as WorkflowSummary}
      startedWaiters={props.startedWaiters as WorkflowStartedWaiter[]}
      boardNameOf={(projectId) => (props.boardNames as Record<string, string>)[projectId] ?? null}
      sourceTaskLabel={(props.sourceTaskLabel as string | undefined) ?? null}
      onConfirm={() => tell('confirm')()}
      onCancel={() => tell('cancel')()}
    />
  ),
  DeleteWorkflowDialog: ({ props }) => <DeleteWorkflowDialog summary={props.summary as WorkflowSummary} onConfirm={(neverStarted) => tell('confirm')(neverStarted)} onCancel={() => tell('cancel')()} />,
  RemoveTaskDialog: ({ props }) => (
    <RemoveTaskDialog workflow={props.workflow as Workflow} task={props.task as WorkflowViewTask} onConfirm={() => tell('confirm')()} onCancel={() => tell('cancel')()} />
  ),
  RenameWorkflowDialog: ({ props }) => <RenameWorkflowDialog name={props.name as string} onRename={(name) => tell('rename')(name)} onCancel={() => tell('cancel')()} />,
  WorkflowHeader: Header,
  WorkflowsListBody: ({ props }) => <div style={{ height: `${(props.height as number | undefined) ?? 560}px` }}><WorkflowsListBody /></div>,
  WorkflowInspector: Inspector,
  WorkflowCardMenu: CardMenu,
  // The view above it gives it the library's store.
  WorkflowCanvas: ({ props }) => <ReactFlowProvider><Canvas props={props} /></ReactFlowProvider>,
};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      heard = [];
      answers = walk?.answers ?? {};
      changeProps = () => {};
      fill({ config: {}, ...walk?.state });
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (text) => {
      const state = JSON.parse(text) as State;
      flushSync(() => {
        fill(state);
        if (state.props) changeProps(state.props as Fields);
      });
    },
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const [flows, page, settings] = [useWorkflowStore.getState(), useWorkflowsPageStore.getState(), useConfigStore.getState()];
      return JSON.stringify({
        asked: heard.splice(0), toasts, page: [page.pageOpen, page.view, page.origin], picked: [flows.selectedWorkflowId, flows.selectedTaskKey],
        settings: [settings.settingsOpen, settings.projectSettingsInitialTab],
      });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ width: `${shown.walk?.width ?? 400}px`, margin: '24px' }}><Draw props={shown.walk?.props ?? {}} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
