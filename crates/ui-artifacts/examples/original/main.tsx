/**
 * The original's artifact views, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `npx vite --port 7371 --strictPort` serves it at
 * `/crates/ui-artifacts/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../src/renderer/index.css';
import { activateLocale } from '../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import type { Answers, Stage, State, Walk } from '../../../../scripts/port-walk';
import { DRAWS, NOW, fill, heard, startOver } from './draws';

Date.now = () => Date.parse(NOW);

let answers: Answers = {};

/**
 * Main says only what a walk makes it say, and what it is asked is written down. Not what the panels of a task's window
 * save on their own a while later: the port's stage never saves them.
 */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['clipboard', 'config', 'localArtifacts', 'sessions', 'shell']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        while (given.length > 0 && given.at(-1) === undefined) given.pop();
        heard.push([name, given]);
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
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.titleTag ?? null, toast.message]);
      const { settingsOpen, lastSettingsTab } = useConfigStore.getState();
      const { artifactsOpenTasks, artifactsSelected, detailTaskId, artifactsViewRequest } = useSessionStore.getState();
      const opened = [[...artifactsOpenTasks], Object.entries(artifactsSelected), detailTaskId, artifactsViewRequest?.taskId ?? null];
      return JSON.stringify({ asked: heard.splice(0), toasts, settings: [settingsOpen, lastSettingsTab], opened });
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
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
