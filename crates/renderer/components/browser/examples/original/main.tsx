/**
 * The original's Browser pane, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port>` serves it at
 * `/crates/renderer/components/browser/examples/original/index.html`, and `?theme=light` shows another theme.
 *
 * The page inside the pane is made up. It writes down what it is told to do, and `guest` in a walk's state says what
 * it does by itself.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../src/renderer/index.css';
import { BrowserPane } from '../../../../../../src/renderer/components/browser/BrowserPane';
import { activateLocale } from '../../../../../../src/renderer/i18n';
import { useAgentDriveStore } from '../../../../../../src/renderer/stores/agent-drive-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import type { Answers, Stage, State, Walk } from '../../../../../../scripts/port-walk';
import type { GuestState, Push } from './walks';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

let heard: unknown[] = [];
let answers: Answers = {};
let listeners: Record<string, Array<(...given: unknown[]) => void>> = {};
let lastId = 0;
crypto.randomUUID = () => { lastId += 1; return `id-${lastId}` as ReturnType<typeof crypto.randomUUID>; };

/** `undefined` and `null` are one in a message of the port. */
const written = (given: unknown[]): unknown[] => given.map((value) => value ?? null);

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['browser', 'config']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function') continue;
      const name = `${area}.${method}`;
      if (method.startsWith('on')) {
        if (area !== 'browser') continue;
        api[area][method] = (listener: (...given: unknown[]) => void) => {
          (listeners[method] ??= []).push(listener);
          return () => { listeners[method] = (listeners[method] ?? []).filter((each) => each !== listener); };
        };
        continue;
      }
      api[area][method] = (...given: unknown[]) => {
        // It is read by its names. The type of the port says this one last.
        if (name === 'browser.registerPane') given = given.map((input) => { const { visibility, ...rest } = input as { visibility?: string }; return { ...rest, visibility }; });
        heard.push([name, written(given)]);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

const FIRST_GUEST = { isReady: false, isGone: false, id: 7, back: false, forward: false, noPixels: 0, picks: [] as Array<Record<string, unknown> | null>, pickError: null as string | null, onPage: {} as Record<string, unknown> };
let guest = { ...FIRST_GUEST, url: '' };
const PIXEL = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

const tellGuest = (name: string, ...given: unknown[]) => heard.push([`guest.${name}`, given]);
/** Electron's methods throw until the page is there. */
const ready = () => { if (!guest.isReady || guest.isGone) throw new Error('The WebView must be attached to the DOM and the dom-ready event emitted before this method can be called.'); };

const guestMethods = {
  getURL: () => { ready(); return guest.url; },
  getWebContentsId: () => { ready(); return guest.id; },
  canGoBack: () => { ready(); return guest.back; },
  canGoForward: () => { ready(); return guest.forward; },
  goBack: () => { ready(); tellGuest('goBack'); },
  goForward: () => { ready(); tellGuest('goForward'); },
  reload: () => { ready(); tellGuest('reload'); },
  setZoomFactor: (factor: number) => { ready(); tellGuest('setZoomFactor', factor); },
  loadURL: (url: string) => {
    ready();
    tellGuest('loadURL', url);
    const answer = answers['guest.loadURL'];
    return answer && 'error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve();
  },
  sendInputEvent: ({ x, y, deltaX, deltaY, modifiers }: { x: number; y: number; deltaX: number; deltaY: number; modifiers?: string[] }) => {
    ready();
    // `-0` is written as `0`, as JSON does.
    tellGuest('wheel', x, y, deltaX, deltaY, modifiers?.includes('shift') ?? false);
    return Promise.resolve();
  },
  capturePage: async () => {
    ready();
    tellGuest('capturePage');
    if (guest.noPixels > 0) {
      guest.noPixels -= 1;
      return { toDataURL: () => 'data:image/png;base64,', getSize: () => ({ width: 0, height: 0 }) };
    }
    return { toDataURL: () => PIXEL, getSize: () => ({ width: 1, height: 1 }) };
  },
  executeJavaScript: async (code: string) => {
    ready();
    // The scripts are the same in both, so the last line, the point and the length tell which one it is and with what.
    tellGuest('run', code.trim().split('\n').at(-1)?.trim(), /var el = elementAtPoint\(([^)]*)\)/.exec(code)?.[1] ?? null, code.length);
    if (code.includes('captureFingerprint(el) : null')) {
      if (guest.pickError) throw new Error(guest.pickError);
      return guest.picks.shift() ?? null;
    }
    if (code.includes('.nextBadgeClick()')) return new Promise(() => undefined);
    if (code.includes('.render(')) return { scrollX: 0, scrollY: 0, width: 800, height: 600, url: guest.url, items: guest.onPage };
    if (code.includes('.scroll()')) return { x: 0, y: 0 };
    const selected = code.includes('window.getSelection()') && answers['guest.selection'];
    if (selected) {
      if (selected.after) await new Promise((resolve) => { setTimeout(resolve, selected.after); });
      if ('error' in selected) throw new Error(selected.error);
      return selected.ok;
    }
    return '';
  },
};
const createElement = document.createElement.bind(document);
document.createElement = ((name: string, options?: ElementCreationOptions) => {
  const element = createElement(name, options);
  return name === 'webview' ? Object.assign(element, guestMethods) : element;
}) as typeof document.createElement;

let setProps: (props: Record<string, unknown>) => void = () => {};

function fill(state: State) {
  if (state.sessions) useSessionStore.setState({ sessions: state.sessions as never });
  if (state.activity) useSessionStore.setState({ sessionActivity: state.activity as never });
  if (state.link) useSessionStore.setState({ browserNavigateRequests: state.link as never });
  if (state.refreshTokens) useSessionStore.setState({ browserUrlRefreshTokens: state.refreshTokens as never });
  if (state.props) setProps(state.props as Record<string, unknown>);
  if (state.interrupted) useAgentDriveStore.getState().noteUserInterrupt(state.interrupted as string);
  if (state.guest) {
    const { event, reason, ...facts } = state.guest as GuestState;
    guest = { ...guest, ...facts };
    if (event === 'dom-ready') guest.isReady = true;
    if (event === 'destroyed') guest.isGone = true;
    if (event) document.querySelector('webview')?.dispatchEvent(Object.assign(new Event(event), { details: { reason } }));
  }
  if (state.push) {
    const { name, given } = state.push as Push;
    for (const listener of [...(listeners[name] ?? [])]) {
      listener(...Object.values(given));
      // The preload answers this one by itself, once for each listener that has run.
      if (name === 'onAgentInput' && given.active) heard.push(['own.agentInputArmed', [given.webContentsId]]);
    }
  }
}

function startOver() {
  for (const store of [useAgentDriveStore, useConfigStore, useSessionStore, useToastStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  resetRendererFailureReports();
  localStorage.clear();
  listeners = {};
  lastId = 0;
}

interface Shown { walk: Walk | null; props: Record<string, unknown>; turn: number }

function Walked() {
  const [{ walk, props, turn }, setShown] = useState<Shown>({ walk: null, props: {}, turn: 0 });
  setProps = (more) => setShown((shown) => ({ ...shown, props: { ...shown.props, ...more } }));
  const stage: Stage = {
    show: (text) => {
      const next = JSON.parse(text) as Walk | null;
      flushSync(() => setShown((shown) => ({ ...shown, walk: null })));
      startOver();
      heard = [];
      answers = next?.answers ?? {};
      guest = { ...FIRST_GUEST, picks: [], url: '' };
      const { corner, ...state } = next?.state ?? {};
      if (corner) localStorage.setItem((corner as [string, string])[0], (corner as [string, string])[1]);
      flushSync(() => fill(state));
      flushSync(() => setShown((shown) => ({ walk: next, props: next?.props ?? {}, turn: shown.turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const { browserOpenTasks, browserGuestTasks, browserNavigateRequests } = useSessionStore.getState();
      const panes = { open: [...browserOpenTasks], guests: Object.fromEntries(browserGuestTasks), links: Object.keys(browserNavigateRequests) };
      return JSON.stringify({ asked: heard.splice(0), toasts, panes });
    },
  };
  Object.assign(window, { stage });
  const height = (props.height as number | undefined) ?? 600;
  return (
    <main data-walk="true">
      {walk && (
        <div key={turn} style={{ width: `${(props.width as number | undefined) ?? walk.width ?? 640}px`, height: `${height}px`, margin: '24px' }}>
          <BrowserPane
            sessionId={(props.sessionId as string | undefined) ?? 's1'}
            taskId={(props.taskId as string | undefined) ?? 't1'}
            cwd={(props.cwd as string | undefined) ?? 'C:\\Users\\dev\\shop'}
            projectId={props.projectId === undefined ? 'p1' : (props.projectId as string | null)}
            visibility={(props.visibility as 'showing' | undefined) ?? 'showing'}
          />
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
