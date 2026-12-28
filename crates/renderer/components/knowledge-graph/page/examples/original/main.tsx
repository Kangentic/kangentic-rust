/**
 * The original's knowledge graph, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `node scripts/port-walk-serve.mjs <port>` serves it at
 * `/crates/renderer/components/knowledge-graph/page/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useEffect, useMemo, useRef, useState, type ComponentProps, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../src/renderer/index.css';
import { KnowledgeGraphCanvas } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphCanvas';
import { KnowledgeGraphBody } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphBody';
import { KnowledgeGraphPage } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphPage';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../../../src/renderer/stores/knowledge-graph-store';
import { usePopOutStore } from '../../../../../../../src/renderer/stores/pop-out-store';
import { useSessionStore } from '../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../src/renderer/stores/toast-store';
import { knowledgeGraphWindowManager } from '../../../../../../../src/renderer/window-manager';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import type { Answers, Stage, State, Walk } from '../../../../../../../scripts/port-walk';
import { empty, fill } from '../../fixtures/record/fill';
import { ShownChat, ShownControls, ShownDetail, ShownPicker } from './panels';

type Props = Record<string, unknown>;
type CanvasProps = ComponentProps<typeof KnowledgeGraphCanvas>;

let heard: unknown[] = [];
let answers: Answers = {};
/** The last ones may not be given, and then the port asks with nothing. */
const given = (asked: unknown[]) => { const all = asked.map((one) => one ?? null); while (all.length > 0 && all.at(-1) === null) all.pop(); return all; };

/** Who hears what main tells of itself, by the names a walk says it with. */
const HEARS: Record<string, Set<(...told: unknown[]) => void>> = { configChanged: new Set(), answerStream: new Set(), graphBuildProgress: new Set(), graphChanged: new Set() };

/** What the rest of the app and main do in a step: `[name, ...given]`, with a name of the graph's store or of `HEARS`. */
function doAll(does: unknown) {
  for (const [name, ...given] of (does ?? []) as [string, ...unknown[]][]) {
    if (HEARS[name]) for (const hear of [...HEARS[name]]) hear(...given);
    else (useKnowledgeGraphStore.getState() as unknown as Record<string, (...given: unknown[]) => void>)[name](...given);
  }
}

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  const { knowledgeGraph } = api;
  for (const method of ['prewarm', 'endChat']) knowledgeGraph[method] = (...asked: unknown[]) => { if (asked.length > 0) heard.push([`knowledgeGraph.${method}`, given(asked)]); };
  for (const [area, method] of [
    ['knowledgeGraph', 'taskSummary'], ['knowledgeGraph', 'graphSnapshot'], ['knowledgeGraph', 'refreshGraph'], ['knowledgeGraph', 'graphProjects'],
    ['knowledgeGraph', 'answerFromGraph'], ['projects', 'open'], ['popOut', 'open'], ['popOut', 'focus'],
    ['transcripts', 'get'], ['sessions', 'getTaskRoute'],
  ]) {
    const name = `${area}.${method}`;
    api[area][method] = async (...asked: unknown[]) => {
      heard.push([name, given(asked)]);
      const answer = answers[name];
      if (!answer) return new Promise(() => {});
      if (answer.after) await new Promise((resolve) => { setTimeout(resolve, answer.after); });
      if ('error' in answer) throw new Error(answer.error);
      return structuredClone(answer.ok);
    };
  }
  const hearsIn = (area: string, method: string, name: string) => {
    api[area][method] = (hear: () => void) => { HEARS[name].add(hear); return () => HEARS[name].delete(hear); };
  };
  hearsIn('config', 'onChanged', 'configChanged');
  hearsIn('knowledgeGraph', 'onAnswerStream', 'answerStream');
  hearsIn('knowledgeGraph', 'onGraphBuildProgress', 'graphBuildProgress');
  hearsIn('knowledgeGraph', 'onGraphChanged', 'graphChanged');
  // The port's page has it in a window of its own too, and the header offers to go there.
  usePopOutStore.setState({ openInstanceKeys: { 'knowledge-graph': true } });
  useSessionStore.subscribe((now, before) => {
    if (now.detailTaskId !== before.detailTaskId) tell('detailTaskId', now.detailTaskId);
    if (now._pendingOpenTaskId !== before._pendingOpenTaskId) tell('pendingOpenTaskId', now._pendingOpenTaskId);
  });
  useConfigStore.subscribe((now, before) => {
    for (const name of ['settingsOpen', 'lastSettingsTab'] as const) if (now[name] !== before[name]) tell(name, now[name]);
  });
  let windows = '[]';
  knowledgeGraphWindowManager.store.subscribe((now) => {
    const open = now.order.map((id) => now.windows[id]).filter(Boolean).map(({ anchor, projectId = null, scrollToTurnUuid = null }) => [anchor, projectId, scrollToTurnUuid]);
    if (JSON.stringify(open) !== windows) tell('windows', open);
    windows = JSON.stringify(open);
  });
  useToastStore.subscribe((now, before) => {
    for (const { id, title, message, variant } of now.toasts) {
      if (!before.toasts.some((toast) => toast.id === id)) heard.push(['toast', [title, message, variant]]);
    }
  });
}
let change: (props: Props) => void = () => {};
const tell = (name: string, value: unknown = null) => { heard.push(['told', [name, value]]); };

/** Everything a walk left: what was asked never ends in the next one, and the names main gives count from one. */
function forget() {
  const graph = useKnowledgeGraphStore.getState();
  if (graph.graphOpen) graph.close();
  for (const id of Object.keys(knowledgeGraphWindowManager.store.getState().windows)) knowledgeGraphWindowManager.store.getState().closeWindow(id);
  useSessionStore.setState({ detailTaskId: null, _pendingOpenTaskId: null });
  useConfigStore.setState({ lastSettingsTab: null });
  let ids = 0;
  crypto.randomUUID = () => { ids += 1; return `id-${ids}` as ReturnType<Crypto['randomUUID']>; };
  empty();
  // Its session has the first name, as the port's has.
  graph.endChat();
}

const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
  controls: ({ props }) => <div style={{ height: '620px' }}><ShownControls {...(props as Omit<ComponentProps<typeof ShownControls>, 'tell'>)} tell={tell} /></div>,
  detail: ({ props }) => <ShownDetail {...(props as Omit<ComponentProps<typeof ShownDetail>, 'tell'>)} tell={tell} />,
  picker: ({ props }) => <ShownPicker {...(props as Omit<ComponentProps<typeof ShownPicker>, 'tell'>)} tell={tell} />,
  chat: ({ props }) => <div style={{ height: '600px' }}><ShownChat {...(props as Omit<ComponentProps<typeof ShownChat>, 'tell'>)} tell={tell} /></div>,
  body: ({ props: { has = [], height = 700 } }) => {
    const offers = has as string[];
    return (
      <div style={{ display: 'flex', flexDirection: 'column', height: `${height as number}px` }}>
        <KnowledgeGraphBody
          onChooseAnswerAgent={offers.includes('choose') ? () => tell('choose') : undefined}
          onRevealTask={offers.includes('reveal') ? (taskId, projectId) => tell('reveal', [taskId, projectId ?? null]) : undefined}
          onOpenSettings={offers.includes('settings') ? () => tell('settings') : undefined}
        />
      </div>
    );
  },
  // The app draws it while the graph is open. The windows are inside what is compared.
  page: function Shown() {
    const isOpen = useKnowledgeGraphStore((state) => state.graphOpen);
    const [isReady, setReady] = useState(false);
    useEffect(() => setReady(true), []);
    return <><div id="knowledge-graph-detail-layer-root" />{isReady && isOpen && <KnowledgeGraphPage />}</>;
  },
  canvas: function Shown({ props }) {
    const { projection, highlighted, strengths, ringed, height = 600, width, isGone, selectedIndex = null, ...rest } = props as Props & {
      highlighted?: number[]; strengths?: [number, number][]; ringed?: number[]; height?: number; width?: number; selectedIndex?: number | null;
    };
    const lists = useMemo(() => ({
      ...(highlighted && { highlighted: new Set(highlighted) }),
      ...(strengths && { strengths: new Map(strengths) }),
      ...(ringed && { ringed: new Set(ringed) }),
    }), [highlighted, strengths, ringed]);
    const [selected, setSelected] = useState<number | null>(null);
    useEffect(() => setSelected(selectedIndex), [selectedIndex]);
    const memory = useRef(null);
    return (
      <div style={{ position: 'relative', height: `${height}px`, width: width ? `${width}px` : 'auto' }}>
        {!isGone && (
          <KnowledgeGraphCanvas
            {...(rest as unknown as Partial<CanvasProps>)}
            {...lists}
            projection={projection as CanvasProps['projection']}
            selectedIndex={selected}
            onSelect={(index) => { tell('select', index); setSelected(index); }}
            onActivate={(index) => tell('activate', index)}
            cameraMemory={memory}
          />
        )}
      </div>
    );
  },
};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number; changed: Props }>({ walk: null, turn: 0, changed: {} });
  change = (props) => setShown((now) => ({ ...now, changed: { ...now.changed, ...props } }));
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn, changed: {} })));
      answers = walk?.answers ?? {};
      forget();
      fill(walk?.state ?? {});
      heard = [];
      doAll(walk?.state?.does);
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1, changed: {} })));
    },
    set: (text) => flushSync(() => { const state = JSON.parse(text) as State; fill(state); doAll(state.does); change(state); }),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => JSON.stringify({ asked: heard.splice(0) }),
  };
  Object.assign(window, { stage });
  const { walk, turn, changed } = shown;
  const props = useMemo(() => ({ ...walk?.props, ...changed }), [walk, changed]);
  const Draw = walk && DRAWS[walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={turn} style={{ position: 'relative', width: `${walk.width ?? 400}px` }}><Draw props={props} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
