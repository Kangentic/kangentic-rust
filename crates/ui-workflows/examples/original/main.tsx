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
import { WorkflowCanvas } from '../../../../src/renderer/components/workflows/WorkflowCanvas';
import { activateLocale } from '../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../src/renderer/utils/renderer-failure';
import { deepMergeConfig } from '../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../src/shared/types';
import type { Session, WorkflowDetail } from '../../../../src/shared/types';
import type { Stage, State, Walk } from '../../../../scripts/port-walk';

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
const tell = (name: string) => (...given: unknown[]) => { heard.push(['told', [name, ...given]]); };

const stores = { board: useBoardStore, projects: useProjectStore, session: useSessionStore } as unknown as Record<string, Kept>;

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

const DRAWS: Record<string, (given: { props: Fields }) => ReactNode> = {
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
    answers: () => {},
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      return JSON.stringify({ asked: heard.splice(0), toasts });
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
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
