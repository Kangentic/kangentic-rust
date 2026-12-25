/** The original's panels, each with what the map around it would hold. `../pages/cases.rs` has the port's. */
import { useState } from 'react';
import { KnowledgeGraphControls } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import type { KnowledgeGraphControlsProps } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphControls';
import { KnowledgeGraphNodeDetail } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNodeDetail';
import type { KnowledgeGraphNodeDetailProps } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphNodeDetail';
import { KnowledgeGraphProjectsPicker } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphProjectsPicker';
import type { KnowledgeGraphProjectsPickerProps } from '../../../../src/renderer/components/knowledge-graph/KnowledgeGraphProjectsPicker';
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
