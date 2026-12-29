/**
 * React Flow with the cards, the styles and the options of our example page, to ask it what it does.
 *
 * Both pages write down what the canvas tells them in `data-told` of the page. Both have the same hidden buttons, which a test presses
 * by script, so that it can change something while the mouse is held.
 */
import { useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Background, BackgroundVariant, ConnectionMode, getBezierPath, Handle, NodeChangeset, Position, ReactFlow, ReactFlowProvider, useConnection,
  useNodesInitialized, useReactFlow, useViewport, type ConnectionLineComponentProps, type Edge, type EdgeProps, type Node, type NodeProps,
} from '@xyflow/react';
import '@xyflow/react/dist/base.css';

const STYLES = `
html, body, #main, #stage { height: 100%; margin: 0; font: 14px sans-serif; }
#stage.small { width: 420px; height: 300px; }
#stage.flat { width: 0; height: 0; }
#stage.gone { display: none; }
.card { position: relative; padding: 16px 24px; border: 1px solid gray; border-radius: 6px; background: Canvas; }
.selected .card { border-color: royalblue; }
.react-flow__handle.whole { inset: 0; width: 100%; height: 100%; border: none; border-radius: 0; opacity: 0; transform: none; pointer-events: none !important; }
[data-linking] .react-flow__handle.whole { pointer-events: all !important; }
path { fill: none; stroke: gray; stroke-width: 2; }
`;

const told = (...words: (string | number | boolean | null)[]) => {
  const { dataset } = document.documentElement;
  dataset.told = `${dataset.told ?? ''}${words.join(' ')}\n`;
};

type Card = Node<{ text: string }, 'text'>;

/** What a card can have in it that keeps the mouse or the keys for itself. */
const Fields = () => (
  <>
    <input /><button type="button" className="inner">press</button>
    <span className="nokey" tabIndex={0}>nokey</span><span className="nowheel">nowheel</span><span className="nodrag">nodrag</span>
    <span className="nodrag nopan">nopan</span>
  </>
);

const TextCard = ({ data: { text } }: NodeProps<Card>) => (
  <div className="card">
    <Handle type="target" position={Position.Left} isConnectable={text !== 'Closed'} isConnectableStart={false} style={{ top: 20 }} className="way-in" />
    {text}
    {text === 'Fields' && <Fields />}
    <Handle type="source" position={Position.Right} isConnectable={text !== 'Closed'} style={{ top: 20 }} className="way-out" />
    <Handle id="card" type="target" position={Position.Left} isConnectable={text !== 'Closed'} isConnectableStart={false} className="whole" />
  </div>
);
const PlainLine = ({ sourceX, sourceY, targetX, targetY }: EdgeProps) => <path d={getBezierPath({ sourceX, sourceY, targetX, targetY, sourcePosition: Position.Right, targetPosition: Position.Left })[0]} />;
const NewLine = ({ fromX, fromY, toX, toY, fromPosition, toPosition, toNode, connectionStatus }: ConnectionLineComponentProps) => (
  <>
    <path d={getBezierPath({ sourceX: fromX, sourceY: fromY, targetX: toX, targetY: toY, sourcePosition: fromPosition, targetPosition: toPosition })[0]} />
    {toNode && connectionStatus === 'valid' && <circle cx={toNode.position.x} cy={toNode.position.y} r={3} />}
  </>
);

const card = (id: string, text: string, x: number, y: number): Card => ({ id, type: 'text', position: { x, y }, data: { text }, draggable: true });
const line = (source: string, target: string, more: Partial<Edge> = {}): Edge => ({ id: `${source}-${target}`, type: 'plain', source, target, selectable: false, focusable: false, ...more });

const THREE = [card('one', 'First', 0, 0), card('two', 'Second', 220, 80), card('three', 'Third', 440, 0)];
const LINES = [line('one', 'two', { ariaLabel: 'Second waits for First', className: 'own' }), line('two', 'three')];
const HUNDRED = Array.from({ length: 100 }, (_, at) => card(`n${at}`, `Card ${at}`, (at % 10) * 200, Math.floor(at / 10) * 100));
const OTHERS = [card('fields', 'Fields', 0, 0), card('closed', 'Closed', 0, 120), card('\u65e5\u672c \u05d0', '\u05e9\u05dc\u05d5\u05dd \ud83d\ude00', 300, 120)];

const NODE_TYPES = { text: TextCard };
const EDGE_TYPES = { plain: PlainLine };
const FIT = { padding: '6.5%', maxZoom: 1 } as const;
const IS_MAC = navigator.platform.toLowerCase().includes('mac');

/** What the canvas says of the link that is being drawn. */
function Link() {
  const connection = useConnection();
  const { x, y, zoom } = useViewport();
  if (!connection.inProgress) return null;
  const { fromNode, fromHandle, from, fromPosition, pointer, to, toPosition, toNode, toHandle, isValid } = connection;
  return <i id="link" data-link={JSON.stringify([fromNode.id, fromHandle.id ?? null, from.x, from.y, fromPosition, pointer.x, pointer.y, to.x * zoom + x, to.y * zoom + y, toPosition, toNode?.id ?? null, toHandle?.id ?? null, toHandle?.type ?? null, isValid])} />;
}

function Page() {
  const flow = useReactFlow<Card>();
  const [nodes, setNodes] = useState(THREE);
  const [edges, setEdges] = useState(LINES);
  const [look, setLook] = useState({ hasDots: true, connectable: true, isShown: true, stage: '' });
  const linkingFrom = useConnection((connection) => (connection.inProgress ? connection.fromNode.id : null));
  const isInitialized = useNodesInitialized();
  const choose = (id: string | null) => setNodes((known) => known.map((one) => ({ ...one, selected: one.id === id })));
  const change = (id: string, to: (one: Card) => Card) => setNodes((known) => known.map((one) => (one.id === id ? to(one) : one)));
  // The app chooses the card itself, on a click, and lets no change of the library do it.
  const onNodesChange = (changes: NodeChangeset<Card>) => {
    const all = changes.toArray();
    const taken = new NodeChangeset<Card>(all.filter(({ type }) => type !== 'select' && type !== 'remove'));
    if (!taken.isEmpty()) setNodes((known) => taken.applyTo(known));
    const measured = all.flatMap((one) => (one.type === 'dimensions' && one.dimensions ? [`${one.id}=${one.dimensions.height}`] : []));
    if (measured.length > 0) told('measured', ...measured);
  };
  const controls: Record<string, () => void> = {
    many: () => { setNodes(HUNDRED); setEdges(HUNDRED.slice(1).map(({ id }, at) => line(`n${at}`, id))); },
    others: () => { setNodes(OTHERS); setEdges([]); },
    none: () => { setNodes([]); setEdges([]); },
    choose: () => choose('one'),
    fix: () => change('one', (one) => ({ ...one, draggable: false })),
    loosen: () => change('one', (one) => ({ ...one, draggable: true })),
    hide: () => { change('one', (one) => ({ ...one, hidden: true })); setEdges((known) => known.map((one) => ({ ...one, hidden: one.source === 'one' }))); },
    show: () => { change('one', (one) => ({ ...one, hidden: false })); setEdges((known) => known.map((one) => ({ ...one, hidden: false }))); },
    remove: () => setNodes((known) => known.filter(({ id }) => id !== 'one')),
    // The cards are read again: one has another text, one another place, and each keeps what it measured.
    reread: () => setNodes((known) => [card('one', 'First', 0, 0), card('two', 'Second and longer\u2026', 220, 80), card('three', 'Third', 440, 60)]
      .map((one) => ({ ...one, measured: known.find(({ id }) => id === one.id)?.measured }))),
    dots: () => setLook((known) => ({ ...known, hasDots: !known.hasDots })),
    connectable: () => setLook((known) => ({ ...known, connectable: !known.connectable })),
    away: () => setLook((known) => ({ ...known, isShown: !known.isShown })),
    small: () => setLook((known) => ({ ...known, stage: 'small' })),
    flat: () => setLook((known) => ({ ...known, stage: 'flat' })),
    gone: () => setLook((known) => ({ ...known, stage: 'gone' })),
    whole: () => setLook((known) => ({ ...known, stage: '' })),
    fit: () => void flow.fitView(FIT),
    glide: () => void flow.fitView({ ...FIT, duration: 300 }),
    blink: () => void flow.fitView({ ...FIT, duration: 10 }),
    tell: () => { for (const { id, position } of flow.getNodes()) told('node', id, position.x, position.y); },
  };
  return (
    <>
      <div id="controls" style={{ display: 'none' }}>
        {Object.entries(controls).map(([name, does]) => <button key={name} type="button" id={name} onClick={does} />)}
      </div>
      <div id="stage" className={look.stage} data-linking={linkingFrom ?? undefined} data-ready={isInitialized}>
        {look.isShown && (
          <ReactFlow
            nodes={nodes} edges={edges} nodeTypes={NODE_TYPES} edgeTypes={EDGE_TYPES} connectionLineComponent={NewLine}
            onNodesChange={onNodesChange} onPaneClick={() => { told('pane'); choose(null); }}
            onNodeClick={(_event, { id }) => { told('click', id); choose(id); }} onNodeDoubleClick={(_event, { id }) => told('double', id)}
            onNodeContextMenu={(event, { id }) => { event.preventDefault(); told('menu', id, event.clientX, event.clientY); }}
            onNodeDragStart={() => told('start')} onNodeDragStop={(_event, { id, position }) => told('stop', id, position.x, position.y)}
            onConnect={({ source, target }) => { told('connect', source, target); setEdges((known) => [...known, line(source, target)]); }}
            isValidConnection={({ source, target }) => source !== target && !edges.some((known) => known.source === source && known.target === target)}
            nodesConnectable={look.connectable}
            elementsSelectable deleteKeyCode={null} selectionKeyCode={null} multiSelectionKeyCode={null} zoomOnDoubleClick={false} connectOnClick={false}
            connectionMode={ConnectionMode.Strict} snapToGrid={false} panOnScroll zoomOnScroll={false} zoomActivationKeyCode={IS_MAC ? 'Meta' : 'Control'} minZoom={0.5} maxZoom={2}
            ariaLabelConfig={{
              'node.a11yDescription.default': 'Use the arrow keys to move the selected card.',
              'node.a11yDescription.ariaLiveMessage': ({ direction, x, y }) => `Moved ${direction} to ${x}, ${y}.`,
            }}
            fitView fitViewOptions={FIT} proOptions={{ hideAttribution: true }} nodeDragThreshold={4} paneDragThreshold={4}
          >
            {look.hasDots && <Background variant={BackgroundVariant.Dots} gap={20} size={1.2} color="gray" />}
            <Started />
          </ReactFlow>
        )}
        <Link />
      </div>
    </>
  );
}

/** Says that the page can be used: once the library has measured its cards and shown them. */
function Started() {
  const isInitialized = useNodesInitialized();
  const wasSaid = useRef(false);
  useEffect(() => {
    if (!isInitialized || wasSaid.current) return;
    wasSaid.current = true;
    requestAnimationFrame(() => requestAnimationFrame(() => { document.documentElement.dataset.started = 'yes'; }));
  }, [isInitialized]);
  return null;
}

const main = document.getElementById('main');
if (!main) throw new Error('the page has no #main');
createRoot(main).render(<><style>{STYLES}</style><ReactFlowProvider><Page /></ReactFlowProvider></>);
