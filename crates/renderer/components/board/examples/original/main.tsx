/**
 * The original's board, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's. TypeScript,
 * because the original is. `npx vite --port <free port> --strictPort` serves it at
 * `/crates/renderer/components/board/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../src/renderer/index.css';
import { KanbanBoard } from '../../../../../../src/renderer/components/board/KanbanBoard';
import { PromptsFlyout } from '../../../../../../src/renderer/components/board/PromptsMenu';
import { ViewToggle } from '../../../../../../src/renderer/components/board/ViewToggle';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import { useBacklogStore } from '../../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import { deepMergeConfig } from '../../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../../src/shared/types';
import type { Session } from '../../../../../../src/shared/types';
import type { Answers, Stage, State, Walk } from '../../../../../../scripts/port-walk';

/** The time in both pages, which is `NOW` of the scenarios. */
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
let promptFiles: unknown;
const tell = (name: string) => (...given: unknown[]) => { heard.push(['told', [name, ...given]]); };

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['automations', 'backlog', 'boardConfig', 'config', 'git', 'projects', 'sessions', 'ssh', 'swimlanes', 'tasks', 'workflows']) {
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
  // The port's board gets its prompts from another crate, so asking for them is no part of a walk.
  api.boardConfig.getPrompts = () => Promise.resolve(structuredClone(promptFiles ?? { team: [], local: [] }));
}

const stores = {
  backlog: useBacklogStore, board: useBoardStore, popOut: usePopOutStore, projects: useProjectStore, session: useSessionStore, ssh: useSshStore, workflows: useWorkflowStore,
} as unknown as Record<string, Kept>;

/** The fields a store keeps in a Set or a Map, from the list or the object a walk writes. */
const asKept = (fields: Fields, kept: object): Fields => Object.fromEntries(Object.entries(fields).map(([name, value]) => {
  const now = (kept as Fields)[name];
  if (now instanceof Set) return [name, new Set(value as unknown[])];
  if (now instanceof Map) return [name, new Map(Object.entries(value as object))];
  return [name, value];
}));

function fill(state: State) {
  for (const [name, store] of Object.entries(stores)) {
    if (state[name]) store.setState(asKept(state[name] as Fields, store.getInitialState()));
  }
  const { sessions } = (state.session ?? {}) as { sessions?: Session[] };
  if (sessions) stores.session.setState({ _sessionByTaskId: new Map(sessions.map((session) => [session.taskId, session])) });
  if (state.config) {
    const { config: settings = {}, agentList = [] } = state.config as { config?: Fields; agentList?: unknown[] };
    const config = deepMergeConfig(DEFAULT_CONFIG, settings as never);
    useConfigStore.setState({ config, globalConfig: config, configLoaded: true, agentList: agentList as never });
  }
}

function startOver() {
  for (const store of [...Object.values(stores), useConfigStore, useToastStore, useWorkflowsPageStore] as unknown as Kept[]) store.setState(store.getInitialState(), true);
  resetRendererFailureReports();
}

/** What a mouse does that `port-walk.ts` has no step for, and a click on a toast, which another crate draws. */
function poke(state: State) {
  if (state.contextMenu) {
    const [taskId, clientX, clientY] = state.contextMenu as [string, number, number];
    document.querySelector(`[data-task-id="${taskId}"]`)?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX, clientY }));
  }
  if (state.leave) {
    const left = document.querySelector(state.leave as string);
    for (const name of ['pointerout', 'mouseout']) left?.dispatchEvent(new PointerEvent(name, { bubbles: true, pointerType: 'mouse', relatedTarget: document.body }));
    for (const name of ['pointerleave', 'mouseleave']) left?.dispatchEvent(new PointerEvent(name, { pointerType: 'mouse', relatedTarget: document.body }));
  }
  if (state.openToast !== undefined) useToastStore.getState().toasts[state.openToast as number]?.onOpen?.();
}

function whatShows() {
  const session = useSessionStore.getState();
  const board = useBoardStore.getState();
  const settings = useConfigStore.getState();
  const workflows = useWorkflowStore.getState();
  const page = useWorkflowsPageStore.getState();
  return {
    detail: [session.detailTaskId, session.detailTaskInitialEdit, session.completedViewRequest],
    manager: [board.boardManagerOpen, board.boardManagerInitialId],
    settings: [settings.settingsOpen, settings.projectSettingsPath, settings.projectSettingsProjectName, settings.projectSettingsInitialTab],
    kept: [settings.config.skipDeleteConfirm, settings.config.skipBoardConfigConfirm, settings.config.collapsedColumnsByProject],
    workflows: [page.pageOpen, page.view, page.origin, workflows.selectedWorkflowId, workflows.selectedTaskKey, workflows.linkFocus && [workflows.linkFocus.taskId, workflows.linkFocus.kept]],
  };
}

const DRAWS: Record<string, (given: { props: Fields }) => ReactNode> = {
  KanbanBoard: () => <div style={{ height: '600px' }}><KanbanBoard /></div>,
  // Low in a menu, where its list has no room below its row.
  PromptsFlyout: ({ props }) => (
    <div style={{ position: 'relative', width: '220px', height: '300px' }}>
      <div style={{ height: '250px' }} />
      <PromptsFlyout projectPath={props.projectPath as string} onPick={tell('pick')} onClose={() => tell('close')()} testIdPrefix="task" />
    </div>
  ),
  ViewToggle: ({ props }) => (
    <ViewToggle onLaunchPrompt={tell('prompt')} onToggleCommandTerminal={() => tell('terminal')()} commandTerminalOpen={props.commandTerminalOpen as boolean} />
  ),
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
      promptFiles = walk?.state?.promptFiles;
      fill({ config: {}, ...walk?.state });
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (text) => {
      const state = JSON.parse(text) as State;
      poke(state);
      flushSync(() => fill(state));
    },
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.titleTag ?? null, toast.message, Boolean(toast.onOpen)]);
      return JSON.stringify({ asked: heard.splice(0), toasts, ...whatShows() });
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
