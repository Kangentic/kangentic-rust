/** dnd-kit with the lists, the styles and the options of our example page, to ask it what it does. */
import { useCallback, useMemo, useState, type CSSProperties, type FormEvent } from 'react';
import { createRoot } from 'react-dom/client';
import {
  closestCenter, closestCorners, DndContext, DragOverlay, PointerSensor, pointerWithin, rectIntersection, useDroppable, useSensor, useSensors,
  type Active, type Announcements, type ClientRect, type Collision, type Modifier, type Over,
} from '@dnd-kit/core';
import { arrayMove, horizontalListSortingStrategy, SortableContext, sortableKeyboardCoordinates, useSortable, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { IntentKeyboardSensor } from '../../../../../src/renderer/utils/intent-keyboard-sensor';
import scenes from '../scenes.json';
import styles from '../styles.css?raw';

interface Item { key: string; id: string; size: number; traits: string[] }
interface List { id: string; isAcross: boolean; style: string; items: Item[] }
type MoveStyle = 'plain' | 'rests-transformed' | 'exact' | 'rests-still';
interface Scene {
  frame?: string; above?: number; columns?: 'grip' | 'whole'; targets?: boolean; collision?: string; distance?: number; mouseOnly?: boolean;
  modifier?: string; scroll?: { on?: boolean; edge?: [number, number]; speed?: number }; overlay?: string; hides?: boolean; moveStyle?: MoveStyle;
  grips?: boolean; stays?: boolean; onStart?: string; onEnd?: string; lists: { id: string; across?: boolean; style?: string; items: string[] }[];
}
interface State { frame: string; above: number; copy: { width: string; height: string }; lists: List[] }

declare global {
  interface Window {
    /** What the page was told, the last one of each run of moves alone. */
    heard: Record<string, unknown>[];
    /** What the modifier was asked last. */
    asked: unknown;
  }
}
window.heard = [];

const itemOf = (text: string): Item => {
  const [id, size, ...traits] = text.split(':');
  return { key: id, id, size: Number(size), traits };
};
const stateOf = (scene: Scene): State => ({
  frame: scene.frame ?? '',
  above: scene.above ?? 0,
  copy: { width: '100%', height: '100%' },
  lists: scene.lists.map(({ id, across, style, items }) => ({ id, isAcross: across ?? false, style: style ?? '', items: items.map(itemOf) })),
});

/** `property: value; property: value` as React wants it. */
const styleOf = (text: string): CSSProperties =>
  Object.fromEntries(text.split(';').filter((part) => part.includes(':')).map((part) => {
    const [name, ...value] = part.split(':');
    return [name.trim().replace(/-(\w)/g, (_, letter: string) => letter.toUpperCase()), value.join(':').trim()];
  }));

/** Does what a line says, such as `remove b` or `move b right 0`. `examples/pages/main.rs` knows the same words. */
function changed(state: State, line: string): State {
  const [word, name, ...rest] = line.split(' ');
  const inLists = (change: (list: List) => List) => ({ ...state, lists: state.lists.map(change) });
  const inItems = (change: (item: Item) => Item) => inLists((list) => ({ ...list, items: list.items.map((item) => (item.id === name ? change(item) : item)) }));
  const without = (list: List) => ({ ...list, items: list.items.filter(({ id }) => id !== name) });
  const into = (list: List, to: string, at: string, item: Item | undefined) =>
    (list.id === to && item ? { ...list, items: [...list.items.slice(0, Number(at)), item, ...list.items.slice(Number(at))] } : list);
  const known = state.lists.flatMap(({ items }) => items).find(({ id }) => id === name);
  switch (word) {
    case 'above': return { ...state, above: Number(name) };
    case 'frame': return { ...state, frame: [name, ...rest].join(' ') };
    case 'copy': return { ...state, copy: { width: name, height: rest[0] } };
    case 'add': return inLists((list) => into(list, name, rest[0], itemOf(rest[1])));
    case 'remove': return inLists(without);
    case 'move': return inLists((list) => into(without(list), rest[0], rest[1], known));
    case 'rename': return inItems((item) => ({ ...item, id: rest[0] }));
    case 'size': return inItems((item) => ({ ...item, size: Number(rest[0]) }));
    case 'traits': return inItems((item) => ({ ...item, traits: rest }));
    case 'close': return { ...state, lists: state.lists.filter(({ id }) => id !== name) };
    default: throw new Error(`nobody knows ${line}`);
  }
}

/** The list that has the item, or is it, and the place in it. */
function placeOf(lists: List[], id: string): [string, number] | undefined {
  for (const list of lists) {
    if (list.id === id) return [list.id, list.items.length];
    const at = list.items.findIndex((item) => item.id === id);
    if (at >= 0) return [list.id, at];
  }
  return undefined;
}

function dropped(state: State, active: string, over: string): State {
  const isColumn = active.startsWith('column:');
  if (isColumn) {
    const at = (id: string) => state.lists.findIndex((list) => `column:${list.id}` === id);
    return at(over) < 0 ? state : { ...state, lists: arrayMove(state.lists, at(active), at(over)) };
  }
  const [from, to] = [placeOf(state.lists, active), placeOf(state.lists, over.replace(/^column:/, ''))];
  if (!from || !to || active === over) return state;
  if (from[0] === to[0]) return { ...state, lists: state.lists.map((list) => (list.id === to[0] ? { ...list, items: arrayMove(list.items, from[1], Math.min(to[1], list.items.length - 1)) } : list)) };
  return changed(state, `move ${active} ${to[0]} ${to[1]}`);
}

const box = (rect: ClientRect | null | undefined) => (rect ? { left: rect.left, top: rect.top, width: rect.width, height: rect.height } : null);
const place = (over: Over | null) => {
  const sorted = over?.data.current?.sortable as { index: number; items: string[] } | undefined;
  return sorted ? { index: sorted.index, total: sorted.items.length } : null;
};
const kindOf = (data: Active['data'] | Over['data'] | undefined) => (data?.current as { kind?: string } | undefined)?.kind ?? null;
const hear = (news: string, active: Active, { over, delta, collisions }: { over: Over | null; delta: { x: number; y: number }; collisions: Collision[] | null }) => {
  if (news === 'move' && window.heard.at(-1)?.news === 'move') window.heard.pop();
  window.heard.push({
    news, id: active.id, kind: kindOf(active.data), pickedUp: box(active.rect.current.initial), now: box(active.rect.current.translated),
    over: over && { id: over.id, kind: kindOf(over.data), rect: box(over.rect), place: place(over) },
    collisions: (collisions ?? []).map(({ id }) => id), by: { x: delta.x, y: delta.y },
  });
};

const spot = (over: Over | null) => {
  const at = place(over);
  if (!over) return 'over nothing';
  return at ? `at ${at.index + 1} of ${at.total}` : 'over an area';
};
const announcements: Announcements = {
  onDragStart: () => 'Picked up.',
  onDragOver: ({ over }) => `Moved ${spot(over)}.`,
  onDragEnd: ({ over }) => `Dropped ${spot(over)}.`,
  onDragCancel: () => 'Cancelled.',
};
const accessibility = { announcements, screenReaderInstructions: { draggable: 'Press space to pick up.' } };
const ATTRIBUTES = { roleDescription: 'sortable' };

const COLLISIONS = { center: closestCenter, corners: closestCorners, pointer: pointerWithin, covers: rectIntersection };
const clamped = (value: number, low: number, high: number) => Math.min(Math.max(value, low), high);
const modifierOf = (name: string): Modifier => (input) => {
  const { transform, active, draggingNodeRect: dragged, containerNodeRect: container, scrollableAncestorRects: scrollers, windowRect } = input;
  // The library also asks while nothing is held, or not all is known.
  if (!active || !dragged) return transform;
  window.asked = { id: active.id, by: { x: transform.x, y: transform.y }, dragged: box(dragged), container: box(container), scrollers: scrollers.map(box), window: box(windowRect) };
  const edge = { container, scroller: scrollers[0], window: windowRect }[name];
  if (!edge) return name === 'upright' ? { ...transform, x: 0 } : transform;
  return { ...transform, x: 0, y: clamped(transform.y, edge.top - dragged.top, edge.top + edge.height - dragged.top - dragged.height) };
};

const MOVES: Record<MoveStyle, (transform: { x: number; y: number; scaleX: number; scaleY: number } | null) => string | undefined> = {
  plain: (transform) => CSS.Transform.toString(transform),
  'rests-transformed': (transform) => CSS.Transform.toString(transform ?? { x: 0, y: 0, scaleX: 1, scaleY: 1 }),
  exact: (transform) => (transform ? `translate3d(${transform.x}px, ${transform.y}px, 0)` : undefined),
  'rests-still': (transform) => CSS.Transform.toString(transform),
};

const INNER_POINTER = { activationConstraint: { distance: 5 } };
const INNER_KEYBOARD = { coordinateGetter: sortableKeyboardCoordinates };

function Row({ item, isAcross, moveStyle, hasGrip }: { item: Item; isAcross: boolean; moveStyle: MoveStyle; hasGrip: boolean }) {
  const { id, size, traits } = item;
  const { attributes, listeners, setNodeRef, transform, transition, isDragging, isOver } = useSortable({
    id, data: { kind: 'item' }, attributes: ATTRIBUTES,
    disabled: { draggable: traits.includes('locked') || traits.includes('fixed'), droppable: traits.includes('locked') || traits.includes('closed') },
  });
  const handle = { ...attributes, ...listeners };
  return (
    <div
      ref={setNodeRef} className="item" data-id={id} data-over={isOver} {...(hasGrip ? {} : handle)}
      style={{ [isAcross ? 'width' : 'height']: size, opacity: isDragging ? '0.4' : '1', transform: MOVES[moveStyle](transform), transition }}
    >
      {traits.includes('button') && <button type="button" tabIndex={0}>b</button>}
      {traits.includes('refuses') && <button type="button" className="refuses" onPointerDown={(event) => event.preventDefault()}>r</button>}
      {hasGrip && <div className="grip" {...handle}>::</div>}
      {id}
      {traits.includes('area') && <InnerArea />}
    </div>
  );
}

/** An area of its own in an item of another one. Only the outer one tells what it hears. */
function InnerArea() {
  const [items, setItems] = useState(['x', 'y']);
  const pointer = useSensor(PointerSensor, INNER_POINTER);
  const keyboard = useSensor(IntentKeyboardSensor, INNER_KEYBOARD);
  return (
    <DndContext
      accessibility={accessibility} sensors={useSensors(pointer, keyboard)} collisionDetection={closestCenter}
      onDragEnd={({ active, over }) => { if (over) setItems((known) => arrayMove(known, known.indexOf(String(active.id)), known.indexOf(String(over.id)))); }}
    >
      <SortableContext items={items} strategy={verticalListSortingStrategy}>
        {items.map((id) => <Row key={id} item={{ key: id, id, size: 40, traits: [] }} isAcross={false} moveStyle="plain" hasGrip={false} />)}
      </SortableContext>
    </DndContext>
  );
}

function Rows({ list, scene }: { list: List; scene: Scene }) {
  return (
    <SortableContext items={list.items.map(({ id }) => id)} strategy={list.isAcross ? horizontalListSortingStrategy : verticalListSortingStrategy}>
      {list.items.map((item) => <Row key={item.key} item={item} isAcross={list.isAcross} moveStyle={scene.moveStyle ?? 'plain'} hasGrip={scene.grips ?? false} />)}
    </SortableContext>
  );
}

const listProps = (list: List) => ({ className: list.isAcross ? 'list across' : 'list', 'data-list': list.id, style: styleOf(list.style) });
function TargetList({ list, scene }: { list: List; scene: Scene }) {
  const { setNodeRef, isOver } = useDroppable({ id: list.id, data: { kind: 'list' } });
  return <div ref={setNodeRef} data-over={isOver} {...listProps(list)}><Rows list={list} scene={scene} /></div>;
}
const AnyList = ({ list, scene }: { list: List; scene: Scene }) =>
  (scene.targets ? <TargetList list={list} scene={scene} /> : <div {...listProps(list)}><Rows list={list} scene={scene} /></div>);

function Column({ list, scene }: { list: List; scene: Scene }) {
  const id = `column:${list.id}`;
  const { attributes, listeners, setNodeRef, transform, transition, isDragging, isOver } = useSortable({ id, data: { kind: 'column' }, attributes: ATTRIBUTES });
  const handle = { ...attributes, ...listeners };
  return (
    <div
      ref={setNodeRef} className="column" data-id={id} data-over={isOver} {...(scene.columns === 'whole' ? handle : {})}
      style={{ opacity: isDragging ? '0.5' : '1', transform: MOVES.exact(transform), transition }}
    >
      <div className="head">{scene.columns === 'grip' && <div className="grip" {...handle}>::</div>}</div>
      <AnyList list={list} scene={scene} />
    </div>
  );
}

const Copy = ({ id, size }: { id: string; size: State['copy'] }) => <div className="copy" style={size}>{id}</div>;
function overlayContent(kind: string, id: string, size: State['copy']) {
  if (kind === 'two') return <><Copy id={id} size={{ width: '50%', height: '50%' }} /><Copy id={id} size={{ width: '50%', height: '50%' }} /></>;
  if (kind === 'drawing') return <svg width="30" height="30"><rect width="30" height="30" /></svg>;
  if (kind === 'item') return <Row item={{ key: id, id, size: 30, traits: [] }} isAcross={false} moveStyle="plain" hasGrip={false} />;
  return <Copy id={id} size={size} />;
}
const HIDES = { keyframes: () => [{ opacity: 0 }, { opacity: 0 }] };

function Stage({ scene }: { scene: Scene }) {
  const [state, setState] = useState(() => stateOf(scene));
  const [active, setActive] = useState<string | null>(null);
  const pointerOptions = useMemo(() => ({ activationConstraint: { distance: scene.distance ?? 5 } }), [scene]);
  const keyboardOptions = useMemo(() => ({ coordinateGetter: sortableKeyboardCoordinates }), []);
  const pointer = useSensor(PointerSensor, pointerOptions);
  const keyboard = useSensor(IntentKeyboardSensor, keyboardOptions);
  const sensors = useSensors(pointer, scene.mouseOnly ? null : keyboard);
  const modifiers = useMemo(() => (scene.modifier ? [modifierOf(scene.modifier)] : undefined), [scene]);
  const tell = useCallback((event: FormEvent<HTMLInputElement>) => {
    const line = event.currentTarget.value;
    setState((known) => changed(known, line));
  }, []);
  const { on = true, edge, speed } = scene.scroll ?? {};
  const autoScroll = scene.scroll ? { enabled: on, ...(edge ? { threshold: { x: edge[0], y: edge[1] } } : {}), ...(speed ? { acceleration: speed } : {}) } : undefined;
  const lists = scene.columns
    ? (
      <SortableContext items={state.lists.map(({ id }) => `column:${id}`)} strategy={horizontalListSortingStrategy}>
        <div className="columns">{state.lists.map((list) => <Column key={list.id} list={list} scene={scene} />)}</div>
      </SortableContext>
    )
    : <div className="columns">{state.lists.map((list) => <AnyList key={list.id} list={list} scene={scene} />)}</div>;
  return (
    <>
      <input id="tell" onInput={tell} />
      <div className="frame" style={styleOf(state.frame)}>
        <div style={{ height: state.above }} />
        <DndContext
          accessibility={accessibility} sensors={sensors} modifiers={modifiers} autoScroll={autoScroll}
          collisionDetection={COLLISIONS[(scene.collision ?? 'center') as keyof typeof COLLISIONS]}
          onDragStart={(event) => {
            window.heard.push({ news: 'start', id: event.active.id, kind: kindOf(event.active.data) });
            setActive(String(event.active.id));
            const line = scene.onStart;
            if (line) setState((known) => changed(known, line));
          }}
          onDragMove={(event) => hear('move', event.active, event)}
          onDragOver={(event) => hear('over', event.active, event)}
          onDragCancel={(event) => { hear('cancel', event.active, event); setActive(null); }}
          onDragEnd={(event) => {
            hear('end', event.active, event);
            setActive(null);
            const over = event.over?.id;
            if (over !== undefined && !scene.stays) setState((known) => dropped(known, String(event.active.id), String(over)));
            const line = scene.onEnd;
            if (line === 'read') document.body.getBoundingClientRect();
            else if (line) setState((known) => changed(known, line));
          }}
        >
          {lists}
          {scene.overlay && (
            <DragOverlay style={{ pointerEvents: 'none', willChange: 'transform' }} dropAnimation={scene.hides ? HIDES : undefined}>
              {active ? overlayContent(scene.overlay, active, state.copy) : null}
            </DragOverlay>
          )}
        </DndContext>
      </div>
    </>
  );
}

const SCENES = scenes as unknown as Record<string, Scene>;
function Page() {
  const [name, setName] = useState('');
  return (
    <>
      <div id="controls">
        <select id="scene" value={name} onChange={(event) => setName(event.target.value)}>
          <option value="">none</option>
          {Object.keys(SCENES).map((known) => <option key={known} value={known}>{known}</option>)}
        </select>
      </div>
      {SCENES[name] && <Stage key={name} scene={SCENES[name]} />}
    </>
  );
}

const main = document.getElementById('main');
if (!main) throw new Error('the page has no #main');
createRoot(main).render(<><style>{styles}</style><Page /></>);
document.documentElement.dataset.started = 'yes';
