// The least of a page monaco-editor needs to load outside a browser. Import it before monaco. Nothing drawn here can be
// read back: an element answers every question with another element that is as empty.
type Run = (...values: unknown[]) => void;
const nothing = () => {};

// A timer of monaco's own housekeeping must not keep the recorder running.
const [realInterval, realTimeout] = [setInterval, setTimeout];
Object.assign(globalThis, {
  setInterval: (run: Run, wait?: number, ...rest: unknown[]) => realInterval(run, wait, ...rest).unref(),
  setTimeout: (run: Run, wait = 0, ...rest: unknown[]) => {
    const timer = realTimeout(run, wait, ...rest);
    return wait > 500 ? timer.unref() : timer;
  },
});

const RELATIVES = /^(first|last|parent|next|previous|host|owner|shadow)/;
const anything = (): unknown => new Proxy(function empty() {}, {
  get: (_, name) => {
    if (name === Symbol.toPrimitive) return () => '';
    if (name === 'length') return 0;
    if (name === 'nodeType') return 1;
    if (name === 'textContent') return '';
    return RELATIVES.test(String(name)) ? null : anything();
  },
  set: () => true,
  apply: () => anything(),
});

const media = { matches: false, addEventListener: nothing, removeEventListener: nothing, addListener: nothing };
class HTMLElement {}
const page = {
  matchMedia: () => media,
  addEventListener: nothing,
  removeEventListener: nothing,
  devicePixelRatio: 1,
  location: { search: '', hash: '', href: 'http://localhost/' },
  setTimeout, clearTimeout, setInterval, clearInterval, HTMLElement,
  document: {
    addEventListener: nothing,
    removeEventListener: nothing,
    createElement: anything,
    createTextNode: anything,
    documentElement: anything(),
    body: anything(),
    head: anything(),
    hasFocus: () => true,
    queryCommandSupported: () => false,
    getElementsByTagName: () => [],
    activeElement: null,
  },
};
Object.assign(page.document, { defaultView: page });
Object.assign(globalThis, {
  window: page,
  document: page.document,
  self: globalThis,
  matchMedia: page.matchMedia,
  HTMLElement,
  Element: class {},
  Node: class {},
  UIEvent: class {},
  MouseEvent: class {},
  KeyboardEvent: class {},
  customElements: { define: nothing, get: nothing },
  DOMException: Error,
  CSS: { escape: (text: string) => text },
  getComputedStyle: anything,
});
