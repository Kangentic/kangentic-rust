/**
 * The original's Command Terminal, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `vite.config.mts` beside it serves it at
 * `/crates/renderer/components/command-bar/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useEffect, useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../src/renderer/index.css';
import { CommandTerminalBrowserBridge, CommandTerminalBrowserHost } from '../../../../../../src/renderer/components/command-bar/CommandTerminalBrowserHost';
import { CommandTerminalLayer, reconcileCommandTerminalWindows, useCloseCommandWindowOnRemoval } from '../../../../../../src/renderer/components/command-bar/CommandTerminalLayer';
import { CommandTerminalControlMark, useCommandTerminalControl } from '../../../../../../src/renderer/components/command-bar/useCommandTerminalControl';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import { commandWindowManager } from '../../../../../../src/renderer/window-manager/store/window-store';
import type { Answers, Stage, State, Walk } from '../../../../../../scripts/port-walk';
import { pair, terminal, type World } from '../../fixtures/record/rows';
import { change, parts, stores } from '../../fixtures/record/world';
import { hidePills, listen, startOver as startStandInsOver } from '../../fixtures/stand-ins/parts';

/** The time in both pages. */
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

let heard: unknown[] = [];
let answers: Answers = {};
const pushes = new Map<string, Set<(...given: unknown[]) => void>>();

/** Without the keys that have no value, and in one order: the port writes its own. */
function plain(value: unknown): unknown {
  if (Array.isArray(value)) return value.map((one) => plain(one) ?? null);
  if (typeof value !== 'object' || value === null) return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined);
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, plain(member)]));
}
const hear = (...line: unknown[]) => { heard.push(plain(line)); };
/** React and Dioxus run the effects of components beside each other in another order, so only a terminal's own lines keep theirs. */
const sorted = (lines: unknown[]) => {
  const named = lines.map((line) => {
    const [what, id] = line as [string, unknown];
    return { line, name: what === 'terminal' ? `${what} ${String(id)}` : JSON.stringify(line) };
  });
  return named.sort((left, right) => (left.name < right.name ? -1 : Number(left.name > right.name))).map(({ line }) => line);
};

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['boardConfig', 'browser', 'config', 'git', 'popOut', 'projects', 'sessions', 'shell', 'tasks', 'window']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function') continue;
      const name = `${area}.${method}`;
      if (/^on[A-Z]/.test(method)) {
        api[area][method] = (listener: (...given: unknown[]) => void) => {
          const listeners = pushes.get(name) ?? new Set();
          pushes.set(name, listeners.add(listener));
          return () => { listeners.delete(listener); };
        };
        continue;
      }
      api[area][method] = (...given: unknown[]) => {
        // Asked by `useProjectBoardPrompts`, which is still open. What stands in for it in the port asks nothing.
        if (name !== 'boardConfig.getPrompts') hear(name, given);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

/** The browser takes the pointer away from a drag, in one of two ways. */
function give(what: string) {
  if (what === 'blur') window.dispatchEvent(new Event('blur'));
  else document.body.dispatchEvent(new PointerEvent(what, { pointerId: 1, bubbles: true }));
}

/**
 * What a walk changes: a `World`, the buttons a header has no room for, and what main says by itself. `reconciles` is
 * what the app does before it shows the panel again, and `gives` what the browser says in the middle of a drag.
 */
function fill({ hidePills: hidden, push, reconciles, gives, ...world }: State) {
  if (hidden) hidePills(hidden as string[]);
  change(world as World);
  if (world.sessions) {
    const { sessions } = useSessionStore.getState();
    useSessionStore.setState({ _sessionByTaskId: new Map(sessions.map((session) => [session.taskId, session])) } as never);
  }
  if (reconciles) reconcileCommandTerminalWindows({ skipWhenEmpty: true });
  if (gives) queueMicrotask(() => give(gives as string));
  if (push) {
    const [name, ...values] = push as [string, ...unknown[]];
    for (const listener of [...(pushes.get(name) ?? [])]) listener(...values);
  }
}

const usual = stores.map((store) => store.getState());
function startOver() {
  stores.forEach((store, index) => store.setState(usual[index], true));
  Object.assign(commandWindowManager.sequences ?? {}, { window: 0, tile: 0 });
  resetRendererFailureReports();
  startStandInsOver();
}

/** The browsers of the terminals. They stand beside the walk, straight in the page's body. */
const browsers = () => [...document.querySelectorAll<HTMLElement>('[data-testid="command-terminal-browser-pane"]')].map((pane) => {
  const { left, top, width, height, opacity, pointerEvents } = pane.style;
  const round = (side: string) => Math.round(parseFloat(side) * 10) / 10;
  const attributes = [...pane.attributes].filter(({ name }) => name.startsWith('data-') || name === 'class' || name === 'inert' || name === 'aria-hidden').map(({ name, value }) => [name, value]);
  return [
    Object.fromEntries(attributes.sort(([one], [other]) => (one < other ? -1 : 1))),
    [round(left), round(top), round(width), round(height)], opacity, pointerEvents,
    pane.querySelector('other-part')?.getAttribute('given') ?? null,
    [pane.parentElement?.className ?? null, pane.parentElement?.dataset.testid ?? null],
  ];
});

function Panel() {
  const isOpen = useSessionStore((state) => state.commandBarVisible);
  useCloseCommandWindowOnRemoval();
  const hide = () => {
    hear('told', ['hide']);
    useSessionStore.setState({ commandBarVisible: false });
  };
  return (
    <>
      {isOpen && <CommandTerminalLayer onHide={hide} />}
      <CommandTerminalBrowserBridge />
      <CommandTerminalBrowserHost />
    </>
  );
}

function Detached() {
  useCloseCommandWindowOnRemoval();
  return (
    <div style={{ display: 'flex', height: '700px' }}>
      <CommandTerminalBrowserBridge scopeProjectId="p" />
      <CommandTerminalLayer onHide={() => hear('told', ['hide'])} host="window" />
      <CommandTerminalBrowserHost scopeProjectId="p" />
    </div>
  );
}

function Control() {
  const control = useCommandTerminalControl(useSessionStore((state) => state.commandBarVisible));
  return (
    <div>
      <CommandTerminalControlMark control={control} size={20} testIdPrefix="walk" />
      <p>{JSON.stringify([control.tone ?? null, control.count, control.opening, control.tip, control.keys ?? null])}</p>
    </div>
  );
}

const DRAWS: Record<string, () => ReactNode> = { Panel: () => <Panel />, Detached: () => <Detached />, Control: () => <Control /> };

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const [isWarm, setIsWarm] = useState(false);
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      heard = [];
      answers = walk?.answers ?? {};
      fill({ project: 'p', isVisible: true, ...walk?.state });
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (text) => { flushSync(() => fill(JSON.parse(text) as State)); },
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message, toast.action?.label ?? null]);
      return JSON.stringify({ asked: sorted(heard.splice(0)), toasts, browsers: browsers(), kept: plain(parts()) });
    },
  };
  Object.assign(window, { stage });
  // The first window, and the first Changes panel, take React longer than a step has, so both are drawn before the walks.
  useEffect(() => {
    if (isWarm) return;
    const state = { project: 'warm', sessions: [terminal(1, { projectId: 'warm' })], pairs: [pair(1, { projectId: 'warm' })], changes: ['command-terminal::warm::slot-1'] };
    const warm = () => stage.show(JSON.stringify({ name: 'warm', draw: 'Panel', state }));
    const ready = () => {
      stage.show('null');
      setIsWarm(true);
    };
    const timers = [setTimeout(warm), setTimeout(ready, 1000)];
    return () => timers.forEach(clearTimeout);
  // eslint-disable-next-line react-hooks/exhaustive-deps -- once
  }, []);
  const draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk={isWarm || undefined}>
      {/* Where the panel goes. Without one the panel makes its own, beside the walk. */}
      <div id="command-terminal-layer-root" />
      {draw && <div key={shown.turn}>{draw()}</div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
listen(hear);
setRendererFailureSink((_, { area, op }) => { hear('report', [area, op]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
