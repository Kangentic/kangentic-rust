/**
 * The original on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's. TypeScript, because
 * the original is. `npx vite --port <port>` serves it at `/crates/ui-stats-accounts/examples/original/walks.html`, and
 * `?theme=light` shows another theme.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../src/renderer/index.css';
import type { Answers, Stage, State, Walk } from '../../../../scripts/port-walk';
import { SettingTextInput } from '../../../../src/renderer/components/settings/shared';
import { StatsDashboardBody } from '../../../../src/renderer/components/stats/StatsDashboardBody';
import { activateLocale } from '../../../../src/renderer/i18n';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { fill as fillDashboard } from '../../fixtures/record/dashboard';
import type { DashboardCase } from '../../fixtures/record/dashboard-cases';

let heard: unknown[] = [];
let answers: Answers = {};
/** What the component on the stage is given, which a walk can change. */
let given: State = {};
let isHidden = false;
Object.defineProperty(document, 'hidden', { configurable: true, get: () => isHidden });

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const [area, method] of [['usage', 'getDashboardStats'], ['config', 'set']]) {
    const name = `${area}.${method}`;
    api[area][method] = async (...asked: unknown[]) => {
      heard.push([name, asked]);
      const answer = answers[name];
      if (!answer) return new Promise(() => {});
      if (answer.after) await new Promise((resolve) => { setTimeout(resolve, answer.after); });
      if ('error' in answer) throw new Error(answer.error);
      return structuredClone(answer.ok);
    };
  }
}

function fill(state: State) {
  given = { ...given, ...state };
  if (state.dashboard) fillDashboard(state.dashboard as DashboardCase);
  if (state.sessions) useSessionStore.setState({ sessions: state.sessions as never });
  if (state.sessionUsage) useSessionStore.setState({ sessionUsage: state.sessionUsage as never });
  if (state.hidden !== undefined) isHidden = state.hidden === true;
}

/** Saves into what it shows, as a tab of the settings does. */
function Field({ value }: { value: string }) {
  const save = (next: string) => {
    heard.push(['told', ['save', next]]);
    // One that is going away has no value to draw.
    if (!given.gone) fill({ value: next });
    redraw();
  };
  return <SettingTextInput value={value} onCommit={save} testId="branch" ariaLabel="Branch" />;
}

let redraw = () => {};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  redraw = () => setShown((now) => ({ ...now }));
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      heard = [];
      answers = walk?.answers ?? {};
      given = {};
      isHidden = false;
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => { fill(JSON.parse(state) as State); redraw(); }),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => JSON.stringify({ asked: heard.splice(0) }),
  };
  Object.assign(window, { stage });
  const { walk, turn } = shown;
  return (
    <main data-walk="true">
      {walk && !given.gone && (
        <div key={turn} style={{ width: `${walk.width ?? 400}px`, margin: '24px' }}>
          {walk.draw === 'dashboard'
            ? <div className="flex flex-col bg-surface" style={{ height: '800px' }}><StatsDashboardBody /></div>
            : <Field value={given.value as string} />}
        </div>
      )}
    </main>
  );
}

// The charts stand from the start. How they move is compared on the page of the charts.
document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'} no-motion`;
holdMain();
await activateLocale('en');
const container = document.getElementById('root');
if (!container) throw new Error('no root');
createRoot(container).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
