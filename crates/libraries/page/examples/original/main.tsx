/** React and the browser's own calls in the same page as `examples/page.rs`, to ask them what they do. */
import { useEffect, useRef, useState } from 'react';
import type { SyntheticEvent } from 'react';
import { createRoot } from 'react-dom/client';

const STYLES = `
body { margin: 0; }
#scroller, #other { width: 200px; height: 100px; overflow: auto; }
#scroller > div, #other > div { width: 600px; height: 400px; }
.item { height: 40px; }
#box { box-sizing: content-box; width: 80px; height: 30px; padding: 5px; border: 2px solid; }
#box.tall { height: 70.5px; }
#spins { width: 10px; height: 10px; animation: turn 9s linear infinite, fade 7s linear infinite; }
@keyframes turn { to { transform: rotate(360deg); } }
@keyframes fade { to { opacity: 0.5; } }
@keyframes once { to { opacity: 0.9; } }
#hears.moving { animation: once 1ms; }
textarea { width: 300px; height: 50px; font: 16px monospace; }
`;

const told = (words: string) => {
  const { dataset } = document.documentElement;
  dataset.told = `${dataset.told ?? ''}${words}\n`;
};
const find = (id: string) => document.getElementById(id) as HTMLElement;
const isWithin = (event: Event, element: Element) => event.target instanceof Node && element.contains(event.target);

function useTold(name: string, of: string) {
  useEffect(() => {
    told(`${name} starts ${of}`);
    return () => told(`${name} ends ${of}`);
  }, [name, of]);
}

function Own({ first, second }: { first: number; second: number }) {
  useTold('first', `${first}`);
  useTold('second', `${second}`);
  useTold('both', `${first} ${second}`);
  return null;
}

function Inner({ count }: { count: number }) {
  useTold('inner', `${count}`);
  return null;
}

function Outer({ count }: { count: number }) {
  useTold('outer', `${count}`);
  return <><Inner count={count} /><Inner count={count + 100} /></>;
}

/** Its effect changes what it is drawn with, while the effect of the next one still waits. */
function Echoing({ count }: { count: number }) {
  const [echo, setEcho] = useState(0);
  useTold('echoing', `${count} ${echo}`);
  useEffect(() => setEcho(count), [count]);
  return null;
}

function Leaving() {
  useEffect(() => () => told(`left, and the next one is ${document.getElementById('arriving') ? 'there' : 'missing'}`), []);
  return <i id="leaving" />;
}

function Arriving() {
  useEffect(() => told('arrived'), []);
  return <i id="arriving" />;
}

function useDocument(active: boolean, name: string, isCapture: boolean, call: (event: Event) => void) {
  const latest = useRef(call);
  latest.current = call;
  useEffect(() => {
    if (!active) return undefined;
    const listener = (event: Event) => latest.current(event);
    document.addEventListener(name, listener, isCapture);
    return () => document.removeEventListener(name, listener, isCapture);
  }, [active, name, isCapture]);
}

function Heard() {
  const native = useRef<HTMLButtonElement>(null);
  const [clicks, setClicks] = useState(0);
  useEffect(() => native.current?.addEventListener('mousedown', (event) => event.preventDefault()), []);
  useDocument(true, 'click', true, () => { told('document first'); setClicks((count) => count + 1); });
  useDocument(true, 'click', false, (event) => told(`document, within ${isWithin(event, find('hears'))}`));
  const hear = (event: SyntheticEvent) => told(`${event.type} ${event.nativeEvent.constructor.name}`);
  return (
    <>
      <output id="clicks">{clicks}</output>
      <div id="outer" onClick={() => told('outer')} onMouseDown={(event) => told(`prevented ${event.defaultPrevented}`)}>
        <button type="button" id="stops" onClick={(event) => { event.stopPropagation(); told('stops'); }}>stops</button>
        <button type="button" id="passes" onClick={() => told('passes')}>passes</button>
        <button type="button" id="prevents" onMouseDown={(event) => event.preventDefault()}>prevents</button>
        <button type="button" id="native" ref={native}>native</button>
      </div>
      <div
        id="hears" tabIndex={0} draggable
        onAnimationStart={hear} onPaste={hear} onDragStart={hear} onFocus={hear} onInput={hear} onKeyDown={hear}
        onMouseDown={hear} onPointerDown={hear} onWheel={hear}
      >
        <b id="inside">hears</b><input id="typed" />
      </div>
    </>
  );
}

function Menu() {
  const [isOpen, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useDocument(isOpen, 'mousedown', true, (event) => {
    const target = event.target as Node;
    if (!menu.current?.contains(target) && !button.current?.contains(target)) { told('outside'); setOpen(false); }
  });
  useDocument(isOpen, 'keydown', true, (event) => {
    if ((event as KeyboardEvent).key === 'Escape') { told('escape'); setOpen(false); }
  });
  return (
    <>
      <button type="button" id="opens" ref={button} onClick={() => setOpen(true)}><b id="label">opens</b></button>
      {isOpen && <div id="menu" ref={menu}><span id="entry">entry</span></div>}
    </>
  );
}

const TEXT = 'first line\nsecond line\nthe third one';

function Fields() {
  const [text, setText] = useState(TEXT);
  return (
    <>
      <textarea
        id="area" value={text} onChange={(event) => setText(event.target.value)}
        onSelect={({ currentTarget }) => told(`selected ${currentTarget.selectionStart} ${currentTarget.selectionEnd}`)}
      />
      <input id="field" />
    </>
  );
}

let timer = 0;
let frame = 0;
let ticks = 0;
let watch: ResizeObserver | undefined;
let once: ((event: Event) => void) | undefined;
let wheel: ((event: Event) => void) | undefined;

function Page() {
  const [first, setFirst] = useState(1);
  const [second, setSecond] = useState(1);
  const [drawn, setDrawn] = useState(0);
  const [shown, setShown] = useState('');
  const [isTall, setTall] = useState(false);
  const scene = (name: string) => () => setShown(name);
  const controls: Record<string, () => void> = {
    first: () => setFirst(first + 1),
    second: () => setSecond(second + 1),
    'both-of-them': () => { setFirst(first + 1); setSecond(second + 1); },
    'draw-again': () => setDrawn(drawn + 1),
    own: scene('own'),
    family: scene('family'),
    echo: scene('echo'),
    leaving: scene('leaving'),
    arriving: scene('arriving'),
    events: scene('events'),
    'a-menu': scene('menu'),
    fields: scene('fields'),
    things: scene('things'),
    nothing: scene(''),
    size: () => told(`window ${innerWidth} ${innerHeight}`),
    clock: () => told('right true'),
    keep: () => told(`kept ${find('box').id}`),
    focused: () => told(`focused ${document.activeElement?.id || document.activeElement?.tagName}`),
    'focus-field': () => find('field').focus(),
    unselectable: () => { document.body.style.userSelect = 'none'; },
    selectable: () => { document.body.style.userSelect = ''; },
    'is-unselectable': () => told(`unselectable ${document.body.style.userSelect === 'none'}`),
    later: () => { timer = window.setTimeout(() => told('rang'), 30); },
    number: () => told(`a number ${timer > 0}`),
    'by-number': () => clearTimeout(timer),
    'call-off': () => clearTimeout(timer),
    frame: () => { frame = requestAnimationFrame(() => told('frame')); },
    'call-off-frame': () => cancelAnimationFrame(frame),
    'next-frame': () => { requestAnimationFrame(() => told('next frame')); },
    ticks: () => {
      ticks = 0;
      const ticking = setInterval(() => { told(`tick ${ticks += 1}`); if (ticks === 3) clearInterval(ticking); }, 10);
    },
    watch: () => {
      watch?.disconnect();
      watch = new ResizeObserver((entries) => told(`sizes${entries.map((entry) => ` ${entry.target.id}=${entry.borderBoxSize[0].blockSize}`).join('')}`));
      watch.observe(find('box'));
      watch.observe(find('scroller'));
    },
    'watch-any': () => {
      watch?.disconnect();
      watch = new ResizeObserver(() => told('a size changed'));
      watch.observe(find('box'));
    },
    'watch-none': () => { watch?.disconnect(); },
    tall: () => setTall(!isTall),
    once: () => {
      once = (event) => { if (once) window.removeEventListener(event.type, once); told('once'); };
      window.addEventListener('ping', once);
    },
    'hold-wheel': () => { wheel = (event) => event.preventDefault(); window.addEventListener('wheel', wheel, { passive: false }); },
    'free-wheel': () => { if (wheel) window.removeEventListener('wheel', wheel); },
    'hear-window': () => window.addEventListener('ping', (event) => told(`within ${isWithin(event, document.body)}`), true),
    'items': () => told(`items${[...find('scroller').querySelectorAll('.item')].map((item) => ` ${item.id}`).join('')}`),
    'offsets': () => told(`offsets ${find('scroller').scrollTop} ${find('scroller').scrollLeft} ${find('other').scrollTop} ${find('other').scrollLeft}`),
    'scroll-like': () => { find('other').scrollTop = find('scroller').scrollTop; find('other').scrollLeft = find('scroller').scrollLeft; },
    nearest: () => find('item-5').scrollIntoView({ block: 'nearest', inline: 'nearest' }),
    together: () => { for (const animation of find('spins').getAnimations()) if (animation.startTime !== 0) animation.startTime = 0; },
    reload: () => window.location.reload(),
  };
  return (
    <>
      <style>{STYLES}</style>
      <div id="controls" style={{ display: 'none' }}>
        {Object.entries(controls).map(([name, control]) => <button key={name} type="button" id={name} onClick={control} />)}
      </div>
      <div id="stage" data-drawn={drawn}>
        {shown === 'own' && <Own first={first} second={second} />}
        {shown === 'family' && <Outer count={first} />}
        {shown === 'echo' && <><Echoing count={first} /><Inner count={first} /></>}
        {shown === 'leaving' && <Leaving />}
        {shown === 'arriving' && <Arriving />}
        {shown === 'events' && <Heard />}
        {shown === 'menu' && <Menu />}
        {shown === 'fields' && <Fields />}
        {shown === 'things' && (
          <>
            <div id="scroller"><div>{[1, 2, 3, 4, 5].map((item) => <p key={item} className="item" id={`item-${item}`}>{item}</p>)}</div></div>
            <div id="other"><div /></div>
            <div id="box" className={isTall ? 'tall' : ''} />
            <div id="spins" />
          </>
        )}
      </div>
    </>
  );
}

const root = document.getElementById('main');
if (root) createRoot(root).render(<Page />);
document.documentElement.dataset.started = 'yes';
