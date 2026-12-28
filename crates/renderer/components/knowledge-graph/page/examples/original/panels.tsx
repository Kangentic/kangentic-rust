/** The original's panels, each with what the map around it would hold. `../pages/cases.rs` has the port's. */
import { useState } from 'react';
import { KnowledgeGraphControls } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import type { KnowledgeGraphControlsProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import { KnowledgeGraphNodeDetail } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNodeDetail';
import type { KnowledgeGraphNodeDetailProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNodeDetail';
import { KnowledgeGraphProjectsPicker } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphProjectsPicker';
import type { KnowledgeGraphProjectsPickerProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphProjectsPicker';
import { KnowledgeGraphChat } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphChat';
import type { KnowledgeGraphChatTurn } from '../../../../../../../src/renderer/stores/knowledge-graph-store';
import type { ControlsCase } from '../../fixtures/record/panel-cases';

type Tell = (name: string, value?: unknown) => void;

export function ShownControls({ given, tell }: { given: Required<ControlsCase>; tell: Tell }) {
  const { hidden, since, outcome, hasPicker, hasSettings, colorMode, showLabels, showTitles, showEdges, granularity, ...plain } = given;
  const [color, setColor] = useState(colorMode);
  const [labels, setLabels] = useState(showLabels);
  const [titles, setTitles] = useState(showTitles);
  const [edges, setEdges] = useState(showEdges);
  const [detail, setDetail] = useState(granularity);
  const [facets, setFacets] = useState({ hiddenRegions: new Set(hidden), since, outcome } as KnowledgeGraphControlsProps['facets']);
  return (
    <KnowledgeGraphControls
      {...(plain as Pick<KnowledgeGraphControlsProps, 'availableColorModes' | 'facetAvailability' | 'regions' | 'availableGranularities' | 'coverage' | 'index' | 'semanticAvailable' | 'edgeCount'>)}
      colorMode={color}
      onColorModeChange={(mode) => { tell('color', mode); setColor(mode); }}
      showLabels={labels}
      onShowLabelsChange={(isOn) => { tell('labels', isOn); setLabels(isOn); }}
      showTitles={titles}
      onShowTitlesChange={(isOn) => { tell('titles', isOn); setTitles(isOn); }}
      showEdges={edges}
      onShowEdgesChange={(isOn) => { tell('edges', isOn); setEdges(isOn); }}
      facets={facets}
      onFacetsChange={(next) => { tell('facets', [[...next.hiddenRegions].sort((a, b) => a - b), next.since, next.outcome]); setFacets(next); }}
      granularity={detail}
      onGranularityChange={(next) => { tell('detail', next); setDetail(next); }}
      projectsPicker={hasPicker ? <p>picker</p> : undefined}
      onOpenSettings={hasSettings ? () => tell('settings') : undefined}
    />
  );
}

export function ShownDetail({ given, has, tell }: { given: KnowledgeGraphNodeDetailProps; has: string[]; tell: Tell }) {
  return (
    <KnowledgeGraphNodeDetail
      {...given}
      onSelectNeighbor={(index) => tell('neighbor', index)}
      onExploreFrom={has.includes('explore') ? () => tell('explore') : undefined}
      onBack={has.includes('back') ? () => tell('back') : undefined}
    />
  );
}

export function ShownPicker({ selectedIds, tell, ...plain }: Omit<KnowledgeGraphProjectsPickerProps, 'onChange'> & { tell: Tell }) {
  const [selected, setSelected] = useState(selectedIds);
  return <KnowledgeGraphProjectsPicker {...plain} selectedIds={selected} onChange={(ids) => { tell('projects', ids); setSelected(ids); }} />;
}

/** `closed` names the tasks that cannot be opened, and `asks` is whether a question goes out. */
export function ShownChat({ thread, closed = [], asks = true, tell }: { thread: KnowledgeGraphChatTurn[]; closed?: string[]; asks?: boolean; tell: Tell }) {
  const [draft, setDraft] = useState('');
  return (
    <KnowledgeGraphChat
      thread={thread}
      agentName="Agent claude"
      onAsk={(question) => { tell('ask', question); return asks; }}
      onRetry={(turnId) => tell('retry', turnId)}
      onEnd={() => tell('end')}
      onOpenTask={(task) => tell('open', task.key)}
      canOpenTask={(task) => !closed.includes(task.key)}
      onFocusTurn={(turnId) => tell('focus', turnId)}
      homeProjectId="p1"
      draft={draft}
      onDraftChange={(text) => { tell('draft', text); setDraft(text); }}
    />
  );
}
