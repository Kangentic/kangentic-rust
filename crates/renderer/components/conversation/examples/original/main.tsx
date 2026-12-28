/**
 * The original's components on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `scripts/port-walk-serve.mjs` serves it, and
 * `?theme=light` shows another theme.
 */
import { useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import type { Answers, Stage, State, Walk } from '../../../../../../scripts/port-walk';
import { CONVERSATION } from './conversation';
import { fill, startOver, type LayoutState } from '../../fixtures/layout-state';
import { LAYOUT, pagesOpen } from './layout';
import type { Props, Told } from './told';

const DRAWS: Record<string, (given: { props: Props; told: Told }) => ReactNode> = { ...CONVERSATION, ...LAYOUT };

let heard: unknown[] = [];
let answers: Answers = {};
const AREAS = ['agents', 'announcements', 'app', 'config', 'dialog', 'git', 'popOut', 'projects', 'sessions', 'shell', 'transcripts', 'updater', 'window'];
const did = (what: string) => { heard.push(['did', [what]]); };

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of AREAS) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        // The port asks for a window with one value, which has its kind in it.
        heard.push([name, area === 'popOut' ? given.slice(0, 1) : given]);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

/** The keys in one order, because a struct of the port has its own. */
const sorted = (_: string, value: unknown) => (value && typeof value === 'object' && !Array.isArray(value)
  ? Object.fromEntries(Object.entries(value).sort(([one], [other]) => (one < other ? -1 : 1)))
  : value);

let change: (props: Props) => void = () => {};
const told: Told = {
  tell: (name, value = null) => { heard.push(['told', [name, value]]); },
  change: (props) => change(props),
};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  change = (props) => setShown(({ walk, turn }) => ({ walk: walk && { ...walk, props: { ...walk.props, ...props } }, turn }));
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      resetRendererFailureReports();
      heard = [];
      answers = walk?.answers ?? {};
      Object.assign(window.electronAPI, { dev: { previewTaskTitle: walk?.props?.previewTaskTitle } });
      if (walk?.state) fill(walk.state as LayoutState, did);
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => {
      const given = JSON.parse(state) as State;
      flushSync(() => {
        fill((given.state ?? {}) as LayoutState, did);
        change((given.props ?? {}) as Props);
      });
    },
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const { written = [] } = window as { written?: string[] };
      return JSON.stringify({ asked: heard.splice(0), written: written.splice(0), toasts, ...(walk?.state && { open: pagesOpen() }) }, sorted);
    },
  };
  Object.assign(window, { stage });
  const { walk, turn } = shown;
  const Draw = walk && DRAWS[walk.draw];
  const props = walk?.props ?? {};
  const height = `${(props.height as number | undefined) ?? 480}px`;
  return (
    <main data-walk="true">
      {Draw && (
        <div key={turn} style={{ width: `${walk.width ?? 640}px`, height, margin: '24px', display: 'flex', flexDirection: 'column' }}>
          <Draw props={props} told={told} />
        </div>
      )}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
