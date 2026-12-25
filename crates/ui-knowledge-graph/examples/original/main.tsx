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
import { activateLocale } from '../../../../src/renderer/i18n';
import type { Stage, Walk } from '../../../../scripts/port-walk';

type Props = Record<string, unknown>;
type CanvasProps = ComponentProps<typeof KnowledgeGraphCanvas>;

let heard: unknown[] = [];
let change: (props: Props) => void = () => {};
const tell = (name: string, value: unknown = null) => { heard.push(['told', [name, value]]); };

const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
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
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1, changed: {} })));
    },
    set: (state) => flushSync(() => change(JSON.parse(state) as Props)),
    answers: () => {},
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
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
