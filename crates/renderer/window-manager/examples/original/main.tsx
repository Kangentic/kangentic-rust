/**
 * The original's board windows, on the stage that `scripts/port-walk.ts` plays on. `../pages/walks.rs` is the port's.
 * TypeScript, because the original is. `vite.config.mts` serves it at `/crates/renderer/window-manager/examples/original/index.html`,
 * and `?theme=light` shows another theme.
 */
import { answerWith, heard, write } from './page';
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { invalidateGitBranchesCache } from '../../../../../src/renderer/utils/git-branches';
import { invalidateProjectProbeCache } from '../../../../../src/renderer/utils/project-probe';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../src/renderer/utils/renderer-failure';
import { WindowLayer } from '../../../../../src/renderer/window-manager/components/WindowLayer';
import { boardWindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import type { Swimlane, Task } from '../../../../../src/shared/types';
import type { Answers, Stage, State, Walk } from '../../../../../scripts/port-walk';
import { forgetPanes, listen } from '../../../components/dialogs/task-detail/window/fixtures/stand-ins/parts';
import { changes } from '../../fixtures/record/changes';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:00:00.000Z');
Date.now = () => NOW;
// A browser refuses the real one in a page that has no focus.
navigator.clipboard.writeText = () => Promise.resolve();

type Does = Record<string, (...values: never[]) => unknown>;
/** What a walk can change. Each name has a list of what it is given. `walks.rs` knows the same. */
const does: Does = {
  ...changes,
  tasks: (...tasks: Task[]) => useBoardStore.setState({ tasks }),
  archived: (...archivedTasks: Task[]) => useBoardStore.setState({ archivedTasks }),
  lanes: (...swimlanes: Swimlane[]) => useBoardStore.setState({ swimlanes }),
  view: (activeView: 'board' | 'backlog') => useBoardStore.setState({ activeView }),
  config: (change: object) => useConfigStore.setState(({ config }) => ({ config: { ...config, ...change } })),
  popOuts: (keys: string[]) => usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(keys.map((key) => [key, true])) } as never),
  windows: (...anchors: string[]) => { for (const anchor of anchors) boardWindowManager.store.getState().openWindow({ anchor, title: anchor, sessionId: null }); },
  /** What a click on a card does. */
  detail: (task: string) => useSessionStore.getState().setDetailTaskId(task),
  dock: (dragged: string, target: string, side: 'left' | 'right') => boardWindowManager.store.getState().dockIntoWindow(dragged, target, side),
  /** A text field in the window, as `task-detail-move-column-hotkeys.spec.ts` puts one there. */
  field: () => {
    const field = document.createElement('input');
    field.dataset.testid = 'field';
    document.querySelector('[data-testid="task-detail-dialog"]')?.append(field);
  },
  /** Gives the stand-in of a terminal the field that the keyboard goes to. */
  keyboard: () => {
    const field = document.createElement('textarea');
    field.className = 'xterm-helper-textarea';
    document.querySelector('[data-testid="TerminalTab"]')?.append(field);
  },
};
const fill = (state: State) => { for (const [name, values] of Object.entries(state)) does[name](...(values as never[])); };

function startOver() {
  for (const store of [useBoardStore, useConfigStore, usePopOutStore, useProjectStore, useSessionStore, useToastStore, boardWindowManager.store]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  Object.assign(boardWindowManager.sequences, { window: 0, tile: 0 });
  useProjectStore.setState({ currentProject: { id: 'p1', name: 'p1', path: '/mock/project', default_agent: 'claude' } } as never);
  useBoardStore.setState({ archivedFullyLoaded: true } as never);
  invalidateGitBranchesCache();
  invalidateProjectProbeCache();
  resetRendererFailureReports();
  forgetPanes();
}

/** Calls right after each other in one order: effects of a parent ask after its children in React, and before in Dioxus. */
const inOneOrder = (lines: unknown[][]) => {
  const runs: string[][] = [];
  for (const line of lines) {
    const text = JSON.stringify(line);
    const isCall = line[0] === 'call';
    if (isCall && runs.at(-1)?.[0].startsWith('["call"')) runs.at(-1)?.push(text);
    else runs.push([text]);
  }
  return runs.flatMap((run) => run.sort());
};

function Walked() {
  const [turn, setTurn] = useState(0);
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setTurn((known) => -Math.abs(known)));
      startOver();
      heard.length = 0;
      answerWith(walk?.answers ?? {}, true);
      if (!walk) return;
      fill(walk.state ?? {});
      flushSync(() => setTurn((known) => Math.abs(known) + 1));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => answerWith(JSON.parse(more) as Answers),
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const windows = Object.values(boardWindowManager.store.getState().windows).map((known) => [known.id, known.state, known.parked === true]);
      return JSON.stringify({ asked: inOneOrder(heard.splice(0)), toasts, windows });
    },
  };
  Object.assign(window, { stage });
  return (
    <>
      <div data-testid="board" data-dismiss-layer="board" className="fixed inset-0 left-16"><button type="button">A card</button></div>
      {turn > 0 && <WindowLayer key={turn} />}
    </>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
listen((...line) => { if (line[0] !== 'terminals resize') write(...line); });
setRendererFailureSink((_, { area, op }) => write('reported', area, op));
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
