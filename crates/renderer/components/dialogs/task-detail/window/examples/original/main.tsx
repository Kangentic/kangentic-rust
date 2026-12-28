/**
 * The recorded scenes of `../../fixtures/record/`, made of the original's components, to compare with those of
 * `../pages/`. TypeScript, because the original is. `vite.config.mts` serves it at
 * `/crates/renderer/components/dialogs/task-detail/window/examples/original/index.html?page=task-detail-body`.
 */
import { forgetCalls, heard, settle } from './page';
import '../../../../../../../../src/renderer/index.css';
import { Component, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import body from '../../fixtures/record/body';
import completed from '../../fixtures/record/completed';
import form from '../../fixtures/record/form';
import git from '../../fixtures/record/git';
import header from '../../fixtures/record/header';
import linear from '../../fixtures/record/linear';
import { HOST } from '../../fixtures/record/scene';
import { forgetPanes, listen } from '../../fixtures/stand-ins/parts';
import { choice } from './draw';

type Step = [string, ...unknown[]];
const recordings = { ...body, ...completed, ...form, ...git, ...header, ...linear } as unknown as Record<string, { call: (steps: Step[]) => Promise<unknown>; inputs: [Step[]][] }>;
const asked = new URLSearchParams(location.search);
const recording = recordings[asked.get('page') ?? 'task-detail-body'];

/** Shows what a component threw, as the window around it does. */
class Boundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? <p>{'failed'}</p> : this.props.children; }
}

const NOW = Date.parse('2026-10-20T18:00:00.000Z');
Date.now = () => NOW;
// A browser refuses the real one in a page that has no focus.
navigator.clipboard.writeText = () => Promise.resolve();
// The port's scenes show their times in this zone.
const Format = Intl.DateTimeFormat;
Object.assign(Intl, { DateTimeFormat: function DateTimeFormat(locale?: string, options?: Intl.DateTimeFormatOptions) { return new Format(locale, { timeZone: 'UTC', ...options }); } });
Object.assign(Date.prototype, { getDate: Date.prototype.getUTCDate, getMonth: Date.prototype.getUTCMonth, getFullYear: Date.prototype.getUTCFullYear });
document.documentElement.className = `theme-${asked.get('theme') ?? 'night'}`;

let root: Root | null = null;
let own: Record<string, (...values: never[]) => unknown> = {};
const drawn = createDrawn();
function createDrawn() {
  const main = document.createElement('main');
  main.dataset.look = '0';
  main.className = 'relative flex flex-col overflow-hidden bg-surface-raised';
  Object.assign(main.style, { width: '900px', height: '640px' });
  document.getElementById('root')?.append(main);
  return main;
}

async function begin(): Promise<void> {
  flushSync(() => root?.unmount());
  forgetCalls();
  forgetPanes();
  useProjectStore.setState({ currentProject: { id: 'p1', path: '/mock/project' } } as never);
  useToastStore.setState({ toasts: [] });
  useSessionStore.setState({ ...useSessionStore.getInitialState() });
  usePopOutStore.setState({ openInstanceKeys: {} } as never);
  useConfigStore.setState({ ...useConfigStore.getInitialState() });
  await recording.call([]);
  own = choice()?.steps?.({ note: () => undefined }) ?? {};
  root = createRoot(drawn);
}

function act(step: string): void {
  const [name, ...values] = JSON.parse(step) as Step;
  const target = values[0] as string;
  if (name === 'show') {
    flushSync(() => root?.render(
      <I18nProvider i18n={i18n}>
        <TaskDetailHostProvider value={HOST as unknown as TaskDetailHostValue}><Boundary>{choice()?.view(values[0] as never)}</Boundary></TaskDetailHostProvider>
      </I18nProvider>,
    ));
  } else if (name === 'gone') {
    flushSync(() => root?.render(null));
  } else if (name === 'answer') {
    settle(target, ({ resolve }) => resolve(values[1]));
  } else if (name === 'fail') {
    settle(target, ({ reject }) => reject(new Error(String(values[1]))));
  } else if (name === 'popOuts') {
    usePopOutStore.setState({ openInstanceKeys: Object.fromEntries((values[0] as string[]).map((key) => [key, true])) } as never);
  } else {
    own[name](...(values as never[]));
  }
}

const scenes = recording.inputs.map(([steps]) => steps);
Object.assign(window, { stage: { begin, act, cases: () => JSON.stringify(scenes), heard: () => JSON.stringify(heard.splice(0)) } });
listen((...line) => { heard.push(line); });

const steps = scenes[Number(asked.get('case') ?? 0)];
const last = Number(asked.get('step') ?? steps.findIndex(([name]) => name === 'show'));
const byHand = ['click', 'type', 'ended', 'press', 'enter', 'key', 'drag', 'wait'];
await begin();
for (const step of steps.slice(0, last + 1)) if (!byHand.includes(step[0])) act(JSON.stringify(step));
