/** What is clicked and typed on the knowledge graph, from the cases of `tests/ui/knowledge-graph.spec.ts`. */
import type { Step, Walk } from '../../../../../../../scripts/port-walk';
import { scattered } from '../../fixtures/record/graph-data';
import { chatWalks } from './chat-walks';
import { panelWalks } from './panel-walks';

const MAP = 'css:canvas';
const projection = scattered(60, 5);
const other = { ...scattered(24, 3), signature: 'other' };
/** The same map built again: another order, and one conversation less. */
const rebuilt = { ...projection, signature: 'rebuilt', nodes: projection.nodes.slice(1).reverse(), edges: projection.edges.slice(0, 20) };
const renamed = { ...projection, signature: 'renamed', nodes: projection.nodes.map((node, at) => ({ ...node, title: `Renamed ${at}` })) };
/** Each conversation keeps its number and takes the place of the one seven further. */
const moved = { ...projection, signature: 'moved', nodes: projection.nodes.map((node, at) => { const { x, y, z } = projection.nodes[(at + 7) % 60]; return { ...node, x, y, z }; }) };

/** The pointer goes over the whole map, so it meets nodes, titles, regions' names and nothing. */
const overAll: Step[] = [-1, 0, 1].flatMap((row) => [-3, -2, -1, 0, 1, 2, 3].map((column): Step => ({ moveTo: [column * 110 + 7, row * 130 + 5], on: MAP, isFree: true })));
const pressAt = (x: number, y: number): Step[] => [
  { moveTo: [x, y], on: MAP, isFree: true }, { down: MAP, button: 0 }, { up: true, on: MAP },
];
const drag = (x: number, y: number, button = 0): Step[] => [
  { down: MAP, button }, { moveTo: [x / 2, y / 2], on: MAP }, { moveTo: [x, y], on: MAP }, { up: true, on: MAP }, { wait: 900 },
];
const REST: Step = { wait: 1500 };

const canvas = (name: string, props: Record<string, unknown>, steps: Step[], width = 900): Walk =>
  ({ name: `canvas ${name}`, draw: 'canvas', width, moves: true, props: { projection, ...props }, steps: [REST, ...steps] });

export const walks: Walk[] = [
  canvas('hover', {}, overAll),
  canvas('click', {}, [{ down: MAP, button: 0 }, { up: true, on: MAP }, { wait: 400 }, ...pressAt(0, 0), { doubleClick: MAP }, { wait: 400 }]),
  canvas('drags', {}, [...drag(160, 40), ...drag(-60, 90, 1), ...drag(2, 2)]),
  canvas('wheel', {}, [{ wheel: [0, -240], on: MAP }, { wait: 900 }, { wheel: [0, 700], on: MAP }, { wait: 900 }]),
  canvas('keys', {}, [
    { focus: MAP }, { key: 'w' }, { wait: 400 }, { keyUp: 'w' }, REST, { key: 'a' }, { key: 'q' }, { wait: 300 }, { keyUp: 'a' }, { keyUp: 'q' }, REST,
    { key: 'Mod+d' }, { wait: 300 }, { key: 'd' }, { wait: 200 }, { press: 'page' }, REST, { click: 'knowledge-graph-reset-view' }, REST,
  ]),
  canvas('legend', {}, [
    { moveOn: 'knowledge-graph-camera-toggle' }, { wait: 500 }, { click: 'knowledge-graph-camera-toggle' }, { key: 'Escape' },
    { click: 'knowledge-graph-camera-toggle' }, { press: 'page' }, { click: 'knowledge-graph-camera-toggle' }, { click: 'knowledge-graph-camera-toggle' },
  ]),
  canvas('what each key does', {}, [
    { click: 'knowledge-graph-camera-toggle' }, ...['move', 'up-and-down', 'orbit', 'pan', 'zoom'].flatMap((id): Step[] => [{ moveOn: `css:[data-binding="${id}"]` }, { wait: 500 }]), { key: 'Escape' }, { key: 'Escape' },
  ]),
  canvas('scoped and back', {}, [
    { set: { highlighted: [1, 5, 9, 14, 22] } }, REST, { set: { highlighted: [1, 5, 9, 14, 22], focusIndices: [5, 9], strengths: [[1, 0.3], [5, 1], [9, 0.8]], ringed: [9] } }, REST,
    ...overAll.slice(7, 14), { set: { highlighted: [], focusIndices: null } }, REST,
  ]),
  canvas('selected', { selectedIndex: 12 }, [
    ...drag(120, 0), { set: { selectedIndex: null } }, { wait: 400 }, { set: { selectedIndex: 3 } }, { wait: 400 }, { click: 'knowledge-graph-reset-view' }, REST,
  ]),
  canvas('reset keeps', { selectedIndex: 12, resetKeepsSelection: true }, [...drag(120, 0), { click: 'knowledge-graph-reset-view' }, REST]),
  canvas('rebuilt', { cameraMemoryKey: 'one' }, [
    ...drag(160, 40), ...overAll.slice(8, 11), { set: { projection: rebuilt } }, { wait: 60 }, REST, ...overAll.slice(8, 11), { set: { projection: other, cameraMemoryKey: 'two' } }, REST,
  ]),
  canvas('in other words', {}, [...overAll.slice(8, 11), { set: { projection: renamed } }, { wait: 60 }, REST, ...overAll.slice(8, 11)]),
  canvas('in other places', { selectedIndex: 12 }, [...drag(60, 0), { set: { projection: moved } }, { wait: 60 }, REST, ...drag(60, 0)]),
  canvas('a fly in a fly', {}, [
    { set: { highlighted: [1, 2, 3, 4, 5], focusIndices: [1, 2, 3, 4, 5] } }, { wait: 60 }, { set: { selectedIndex: 30 } }, { wait: 60 }, { set: { highlighted: [50, 51, 52], focusIndices: [50, 51, 52] } }, REST, REST, ...drag(120, 30),
  ]),
  canvas('resized', {}, [{ set: { height: 380 } }, REST, ...drag(60, 20), { set: { height: 600 } }, REST]),
  canvas('gone and back', { cameraMemoryKey: 'one' }, [...drag(160, 40), { set: { isGone: true } }, { set: { isGone: false } }, REST]),
  canvas('islands', { worldExtent: 1.6, granularity: 'fine', islands: [{ projectId: 'a', name: 'Alpha', start: 0, end: 30 }, { projectId: 'b', name: 'Beta', start: 30, end: 60 }] }, overAll.slice(0, 7)),
  canvas('looks', { colorMode: 'cost' }, [
    { set: { colorMode: 'recency' } }, { wait: 500 }, { set: { granularity: 'coarse' } }, { wait: 500 }, { set: { showTitles: false } }, { wait: 900 },
    { set: { showLabels: false, showEdges: false } }, { wait: 900 }, { set: { chromeInsets: { left: 232, right: 300, top: 60, bottom: 0 } } }, { wait: 900 },
  ]),
  canvas('scope of the filters', { framingIndices: [2, 7, 12], highlighted: [2, 7, 12] }, [{ click: 'knowledge-graph-reset-view' }, REST]),
  canvas('narrow', { chromeInsets: { left: 200, right: 180, top: 0, bottom: 0 }, height: 300 }, [{ click: 'knowledge-graph-camera-toggle' }], 480),
  canvas('wide', {}, [{ set: { width: 1000 } }, REST, { set: { width: 1160 } }, REST], 1160),
  canvas('empty', { projection: scattered(0, 0) }, overAll.slice(0, 2)),
  ...panelWalks,
  ...chatWalks,
];
