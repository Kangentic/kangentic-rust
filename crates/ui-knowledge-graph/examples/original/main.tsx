/**
 * The original's knowledge graph, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `node scripts/port-walk-serve.mjs <port>` serves it at
 * `/crates/ui-knowledge-graph/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useEffect, useMemo, useRef, useState, type ComponentProps, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../src/renderer/index.css';
import { KnowledgeGraphCanvas } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphCanvas';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { activateLocale } from '../../../../src/renderer/i18n';
import type { Answers, Stage, State, Walk } from '../../../../scripts/port-walk';
import { empty, fill } from '../../fixtures/record/fill';
import { ShownControls, ShownDetail, ShownPicker } from './panels';

type Props = Record<string, unknown>;
type CanvasProps = ComponentProps<typeof KnowledgeGraphCanvas>;

let heard: unknown[] = [];
let answers: Answers = {};
/** The last ones may not be given, and then the port asks with nothing. */
const given = (asked: unknown[]) => { const all = asked.map((one) => one ?? null); while (all.length > 0 && all.at(-1) === null) all.pop(); return all; };

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  const { knowledgeGraph } = api;
  for (const method of ['prewarm', 'endChat']) knowledgeGraph[method] = (...asked: unknown[]) => { if (asked.length > 0) heard.push([`knowledgeGraph.${method}`, given(asked)]); };
  for (const [area, method] of [
    ['knowledgeGraph', 'taskSummary'], ['knowledgeGraph', 'graphSnapshot'], ['knowledgeGraph', 'refreshGraph'], ['knowledgeGraph', 'graphProjects'],
    ['knowledgeGraph', 'answerFromGraph'], ['projects', 'open'],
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
  useToastStore.subscribe((now, before) => {
    for (const { id, title, message, variant } of now.toasts) {
      if (!before.toasts.some((toast) => toast.id === id)) heard.push(['toast', [title, message, variant]]);
    }
  });
}
let change: (props: Props) => void = () => {};
const tell = (name: string, value: unknown = null) => { heard.push(['told', [name, value]]); };

const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
  controls: ({ props }) => <div style={{ height: '620px' }}><ShownControls {...(props as Omit<ComponentProps<typeof ShownControls>, 'tell'>)} tell={tell} /></div>,
  detail: ({ props }) => <ShownDetail {...(props as Omit<ComponentProps<typeof ShownDetail>, 'tell'>)} tell={tell} />,
  picker: ({ props }) => <ShownPicker {...(props as Omit<ComponentProps<typeof ShownPicker>, 'tell'>)} tell={tell} />,
  canvas: function Shown({ props }) {
    const { projection, highlighted, strengths, ringed, height = 600, isGone, selectedIndex = null, ...rest } = props as Props & {
      highlighted?: number[]; strengths?: [number, number][]; ringed?: number[]; height?: number; selectedIndex?: number | null;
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
      <div style={{ position: 'relative', height: `${height}px` }}>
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
      heard = [];
      answers = walk?.answers ?? {};
      empty();
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1, changed: {} })));
    },
    set: (text) => flushSync(() => { const state = JSON.parse(text) as State; fill(state); change(state); }),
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
