/**
 * The original's artifact views, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `npx vite --port 7371 --strictPort` serves it at
 * `/crates/renderer/components/artifacts/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../src/renderer/index.css';
import { activateLocale, createLocaleI18n } from '../../../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import type { Answers, Stage, State, Walk } from '../../../../../../scripts/port-walk';
import { Terminal } from '@xterm/xterm';
import { DRAWS, NOW, fill, heard, paths, startOver } from './draws';
import { guestStage } from './guest';

Date.now = () => Date.parse(NOW);

// The terminal is another crate's, so its box stays empty here as in the port's page.
Terminal.prototype.open = () => {};

/** The ids that were made since the walk began, which the port's stage counts too. */
let ids = 0;
crypto.randomUUID = () => `id-${ids += 1}` as ReturnType<typeof crypto.randomUUID>;

let answers: Answers = {};

// The app sends one of a kind in a run. That is the reporter's, which is another crate's, so all are heard here.
setRendererFailureSink((_error, { area, op }) => {
  heard.push(['report', [area, op]]);
  resetRendererFailureReports();
});

/**
 * Main says only what a walk makes it say, and what it is asked is written down. Not what the panels of a task's window
 * save on their own a while later: the port's stage never saves them.
 */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  api.webUtils.getPathForFile = (file: File) => paths[file.name] ?? '';
  for (const area of ['browser', 'clipboard', 'config', 'language', 'localArtifacts', 'sessions', 'shell']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      // The boot locale is no question: the page has it when it starts.
      if (typeof does !== 'function' || method.startsWith('on') || method === 'getBootLocale') continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        while (given.length > 0 && given.at(-1) === undefined) given.pop();
        // The terminal is another crate's, and so is what it asks for itself.
        // Bytes are written as the port's messages carry them.
        if (area !== 'sessions') heard.push([name, given.map((value) => (value instanceof Uint8Array ? btoa(String.fromCharCode(...value)) : value))]);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      answers = walk?.answers ?? {};
      ids = 0;
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.titleTag ?? null, toast.message]);
      const { settingsOpen, lastSettingsTab, ...configs } = useConfigStore.getState();
      const board = useBoardStore.getState();
      const firstSteps = [
        configs.walkthroughStep, configs.onboardingChecklistOpen, configs.onboardingStepsCompleted, configs.config.onboardedProjectIds ?? null,
        configs.projectSettingsPath, configs.projectSettingsInitialTab,
        board.boardManagerOpen, board.boardManagerInitialId, board.newTaskRequestNonce, board.newTaskDismissNonce,
      ];
      const { artifactsOpenTasks, artifactsSelected, detailTaskId, artifactsViewRequest } = useSessionStore.getState();
      const opened = [[...artifactsOpenTasks], Object.entries(artifactsSelected), detailTaskId, artifactsViewRequest?.taskId ?? null];
      const guest = JSON.parse(guestStage()?.heard() ?? '[]') as unknown;
      return JSON.stringify({ asked: heard.splice(0), guest, toasts, settings: [settingsOpen, lastSettingsTab], opened, firstSteps });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ margin: '24px', width: `${shown.walk?.width ?? 400}px` }}><Draw props={shown.walk?.props ?? {}} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
await activateLocale('en');
// The port has every language in its program, so these are here before the first look too.
await Promise.all((['de', 'ja'] as const).map(createLocaleI18n));
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
