/**
 * The original's sidebar and board dialogs, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is
 * the port's. TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port>` serves it at
 * `/crates/renderer/components/sidebar/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import type { Answers, Stage, State, Walk } from '../../../../../../scripts/port-walk';
import { DRAWS, fill, startOver, type Tell } from './draws';

let heard: unknown[] = [];
let answers: Answers = {};
const tell: Tell = (name) => (value = null) => { heard.push(['told', [name, value]]); };

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  const areas = [
    'agents', 'app', 'automations', 'boardConfig', 'config', 'dialog', 'git', 'projectGroups', 'projects', 'sessions', 'shell', 'ssh', 'swimlanes', 'tasks',
  ];
  for (const area of areas) {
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

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      resetRendererFailureReports();
      heard = [];
      answers = walk?.answers ?? {};
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const config = useConfigStore.getState();
      const opened = {
        settings: [config.settingsOpen, config.projectSettingsPath, config.projectSettingsProjectName],
        addProject: useSshStore.getState().addProjectDialog,
        commandTerminal: useSessionStore.getState()._pendingOpenCommandTerminal,
        detail: [useSessionStore.getState().detailTaskId, useSessionStore.getState().completedViewRequest],
        missing: useProjectStore.getState().missingPathProject?.id ?? null,
      };
      return JSON.stringify({ asked: heard.splice(0), toasts, opened });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ width: `${shown.walk?.width ?? 400}px`, height: '560px', margin: '24px' }}><Draw props={shown.walk?.props ?? {}} tell={tell} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
