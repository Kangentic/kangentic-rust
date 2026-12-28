/**
 * The original on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's. TypeScript, because
 * the original is. `node scripts/port-walk-serve.mjs <port>` serves it at
 * `/crates/devtools/screens/examples/original/walks.html`, and `?theme=light` shows another theme.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../src/renderer/index.css';
import type { Answers, Stage, State, Walk } from '../../../../../scripts/port-walk';
import { DevToolsSections } from '../../../../../src/devtools/renderer/DevToolsSections';
import { TestHarness } from '../../../../../src/devtools/renderer/TestHarness';
import { SettingsPanelProvider } from '../../../../../src/renderer/components/settings/shared';
import { activateLocale } from '../../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { DEFAULT_CONFIG } from '../../../../../src/shared/types';

const COLLAPSED = 'kangentic.devTestHarness.collapsed';
let said: unknown[][] = [];
let answers: Answers = {};
/** What the screen on the stage is given, which a walk can change. */
let given: State = {};

/** Does nothing but write down that it was called, and answers what a walk says. */
const call = (name: string, value: unknown = undefined) => async (...asked: unknown[]) => {
  said.push([name, ...asked]);
  const answer = answers[name];
  if (!answer) return value;
  if (answer.after) await new Promise((resolve) => { setTimeout(resolve, answer.after); });
  if ('error' in answer) throw new Error(answer.error);
  return answer.ok ?? value;
};

const DEV = ['createEphemeralProject', 'seedGitChanges', 'seedLargeConversation', 'seedUsageData', 'seedArtifacts', 'simulateLowMemory', 'seedKnowledgeGraph', 'seedKnowledgeGraphReal'];

function holdApp() {
  useBoardStore.setState({
    swimlanes: [{ id: 'lane-plan', role: null }, { id: 'lane-todo', role: 'todo' }, { id: 'lane-second', role: 'todo' }],
    tasks: [],
    createTask: call('createTask', { id: 'task-9', display_id: 41 }),
    loadBoard: call('loadBoard'),
  } as never);
  useProjectStore.setState({ loadProjects: call('loadProjects'), openProject: call('openProject') } as never);
  useToastStore.setState({ addToast: ({ title, message, variant }: Record<string, string>) => void said.push(['toast', variant, title, message]) } as never);
  useSessionStore.setState({
    setConversationSessionId: (id: string) => void said.push(['showConversation', id]),
    // What `openArtifactsView` does.
    toggleArtifactsOpen: () => {},
    setDetailTaskId: (id: string) => void said.push(['openArtifactsView', id]),
  } as never);
  useUsageDashboardStore.setState({ loadDashboardStats: call('reloadUsage') } as never);
  useConfigStore.setState({
    updateConfig: call('updateConfig'),
    resetOnboarding: call('resetOnboarding'),
    setOnboardingChecklistOpen: (open: boolean) => void said.push(['openChecklist', open]),
  } as never);
  // Only a store gets the status, so the order of its keys says nothing.
  const sorted = (status: object) => Object.fromEntries(Object.entries(status).sort(([one], [other]) => (one < other ? -1 : 1)));
  useUpdaterStore.setState({ receiveStatus: (status: object) => void said.push(['updateStatus', sorted(status)]), openPage: () => void said.push(['openUpdates']) } as never);
}

/** The page's `Math.random` from here on, the same one as the port's page has. */
function throwDice(seed: number) {
  let state = seed;
  Math.random = () => {
    state = (state * 16807) % 2147483647;
    return state / 2147483647;
  };
}

function fill(state: State) {
  given = { ...given, ...state };
  if (state.project !== undefined) useProjectStore.setState({ currentProject: state.project as never });
}

function Sections() {
  const updateSetting = (partial: { developer?: Record<string, boolean> }, scope: string) => {
    said.push(['setting', partial, scope]);
    fill({ developer: { ...(given.developer as object), ...partial.developer } });
    redraw();
  };
  return (
    <SettingsPanelProvider value={{ updateSetting } as never}>
      <DevToolsSections globalConfig={{ ...DEFAULT_CONFIG, developer: given.developer } as never} />
    </SettingsPanelProvider>
  );
}

let redraw = () => {};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  redraw = () => setShown((now) => ({ ...now }));
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      said = [];
      answers = walk?.answers ?? {};
      given = {};
      const state = walk?.state ?? {};
      fill({ project: { id: 'project-1', path: '/work/app' }, ...state });
      Object.assign(window.electronAPI, { dev: state.noDev ? undefined : Object.fromEntries(DEV.map((name) => [name, call(name)])) });
      localStorage.removeItem(COLLAPSED);
      if (state.collapsed) localStorage.setItem(COLLAPSED, 'true');
      throwDice((state.seed as number | undefined) ?? 1);
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => { fill(JSON.parse(state) as State); redraw(); }),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => JSON.stringify({ said: said.splice(0), collapsed: localStorage.getItem(COLLAPSED) }),
  };
  Object.assign(window, { stage });
  const { walk, turn } = shown;
  return (
    <main data-walk="true">
      {walk && (
        <div key={turn} style={{ width: `${walk.width ?? 400}px`, margin: '24px' }}>
          {walk.draw === 'harness' ? <TestHarness /> : <Sections />}
        </div>
      )}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'} no-motion`;
holdApp();
await activateLocale('en');
const container = document.getElementById('root');
if (!container) throw new Error('no root');
createRoot(container).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
