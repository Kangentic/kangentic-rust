/**
 * A page written as plain data, for originals that read the DOM. `tests/recorded/fake_page.rs` reads the same
 * data and has to do the same.
 *
 * A node says which selectors it matches, so a selector the port spells differently finds nothing. Everything
 * done to the page goes into `log`.
 */
export interface FakeNode {
  id: string;
  tag: string;
  parent?: string;
  matches?: string[];
  classes?: string[];
  type?: string;
  disabled?: boolean;
  readOnly?: boolean;
  editable?: boolean;
  value?: string;
  /** Null for a field type that has no selection. */
  selection?: [number, number] | null;
  /** Left, top, width, height. */
  rect?: [number, number, number, number];
  /** False for an element that left the page. */
  connected?: boolean;
  /** An element that is not HTML. */
  svg?: boolean;
  /** Null for a guest that is not ready. */
  zoom?: number | null;
  /** What a script in the guest answers. Left out, the guest refuses. */
  answer?: unknown;
  /** A selector made of attributes finds these. */
  attributes?: Record<string, string>;
  styles?: Record<string, string>;
  /** `offsetTop` and `offsetHeight`. */
  offset?: [number, number];
  paddingTop?: string;
}

export interface FakePage {
  nodes: FakeNode[];
  active?: string | null;
  viewport?: [number, number];
  noSelection?: boolean;
  refusesText?: boolean;
}

export type Log = unknown[][];

const ATTRIBUTES = /\[([a-z-]+)(?:="((?:[^"\\]|\\.)*)")?\]/g;
/** Whether an element has the attributes a selector names, such as `[a][b="c"], [d]`. */
function hasAttributes(attributes: Record<string, string>, selector: string): boolean {
  return selector.split(', ').some((part) => {
    const wanted = [...part.matchAll(ATTRIBUTES)];
    return wanted.map(([text]) => text).join('') === part
      && wanted.every(([, name, value]) => name in attributes && (value === undefined || attributes[name] === value.replace(/\\(.)/g, '$1')));
  });
}

class FakeBase {
  constructor(readonly node: FakeNode, readonly page: OpenPage) {}
  get tagName() { return this.node.tag; }
  get type() { return this.node.type ?? ''; }
  get disabled() { return this.node.disabled ?? false; }
  get readOnly() { return this.node.readOnly ?? false; }
  get isContentEditable() { return this.node.editable; }
  get isConnected(): boolean { return (this.node.connected ?? true) && (this.parentElement?.isConnected ?? true); }
  get classList() {
    return {
      contains: (token: string) => (this.node.classes ?? []).includes(token),
      remove: (token: string) => { this.page.log.push(['class', this.node.id, token]); this.node.classes = (this.node.classes ?? []).filter((own) => own !== token); },
    };
  }
  private get attributes() { return this.node.attributes ??= {}; }
  get dataset() { return { taskId: this.attributes['data-task-id'] }; }
  hasAttribute(name: string) { return name in this.attributes; }
  setAttribute(name: string, value: string) { this.attributes[name] = value; this.page.log.push(['set', this.node.id, name, value]); }
  // Taking off what is not there does nothing.
  removeAttribute(name: string) { if (name in this.attributes) { delete this.attributes[name]; this.page.log.push(['unset', this.node.id, name]); } }
  get style() {
    const { id } = this.node;
    const styles = this.node.styles ??= {};
    const { log } = this.page;
    const setProperty = (name: string, value: string) => { styles[name] = value; log.push(['style', id, name, value]); };
    return {
      getPropertyValue: (name: string) => styles[name] ?? '',
      setProperty,
      removeProperty: (name: string) => { if (name in styles) { delete styles[name]; log.push(['unstyle', id, name]); } },
      set height(value: string) { setProperty('height', value); },
      set transform(value: string) { setProperty('transform', value); },
    };
  }
  get offsetTop() { return this.node.offset?.[0] ?? 0; }
  get offsetHeight() { return this.node.offset?.[1] ?? 0; }
  cloneNode(deep: boolean): FakeBase {
    if (!deep) throw new Error('a copy the port does not make');
    this.page.copies += 1;
    const suffix = `~${this.page.copies}`;
    const originals = [this as FakeBase, ...this.querySelectorAll('*')];
    this.page.elements.push(...originals.map((element) => {
      const node = structuredClone(element.node);
      node.id += suffix;
      if (element === this) { node.connected = false; node.parent = undefined; } else node.parent += suffix;
      return new (element.constructor as typeof FakeBase)(node, this.page);
    }));
    return this.page.find(this.node.id + suffix);
  }
  replaceChildren(...children: FakeBase[]) {
    for (const { node } of this.page.elements) if (node.parent === this.node.id) { node.parent = undefined; node.connected = false; }
    for (const { node } of children) { node.parent = this.node.id; node.connected = true; }
    this.page.log.push(['children', this.node.id, children.map(({ node }) => node.id)]);
  }
  get parentElement(): FakeBase | null { return this.node.parent ? this.page.find(this.node.parent) : null; }
  getBoundingClientRect() {
    const [left, top, width, height] = this.node.rect ?? [0, 0, 0, 0];
    return { left, top, width, height, right: left + width, bottom: top + height };
  }
  // The room inside is 10 pixels narrower, for a scroll bar.
  get clientWidth() { return this.offsetWidth - 10; }
  get offsetWidth() { return this.node.rect?.[2] ?? 0; }
  matches(selector: string) { return selector === '*' || (this.node.matches ?? []).includes(selector) || hasAttributes(this.node.attributes ?? {}, selector); }
  closest(selector: string): FakeBase | null {
    return this.matches(selector) ? this : this.parentElement?.closest(selector) ?? null;
  }
  contains(other: unknown): boolean {
    for (let element = other as FakeBase | null; element; element = element.parentElement) if (element === this) return true;
    return false;
  }
  querySelectorAll(selector: string) {
    const child = selector.startsWith(':scope > ') ? selector.slice(9) : null;
    return this.page.elements.filter((element) => element !== this && this.contains(element) && (child === null ? element.matches(selector) : element.parentElement === this && element.matches(child)));
  }
  querySelector(selector: string) { return this.querySelectorAll(selector)[0] ?? null; }
  focus() { this.page.active = this; this.page.log.push(['focus', this.node.id]); }
  get selectionStart() { return this.node.selection === undefined ? 0 : this.node.selection?.[0] ?? null; }
  get selectionEnd() { return this.node.selection === undefined ? 0 : this.node.selection?.[1] ?? null; }
  setSelectionRange(start: number, end: number) {
    if (this.node.selection === null) throw new Error('this type has no selection');
    this.node.selection = [start, end];
    this.page.log.push(['cursor', this.node.id, start, end]);
  }
  dispatchEvent(event: { type: string; bubbles: boolean; cancelable: boolean; key?: string; code?: string }) {
    if (event.type === 'input' && event.bubbles) this.page.log.push(['input', this.node.id]);
    else if (event.type === 'keydown' && event.key === 'Enter' && event.code === 'Enter' && event.bubbles && event.cancelable) this.page.log.push(['enter', this.node.id]);
    else throw new Error(`an event the port does not send: ${event.type}`);
  }
  getZoomFactor() {
    if (this.node.zoom === null) throw new Error('the guest is not ready');
    return this.node.zoom ?? 1;
  }
  async executeJavaScript(script: string) {
    this.page.log.push(['script', this.node.id, script]);
    if (this.node.answer === undefined) throw new Error('the guest is gone');
    return this.node.answer;
  }
}
class FakeHtml extends FakeBase {}
const field = () => class extends FakeHtml {
  get value() { return this.node.value ?? ''; }
  set value(value: string) { this.node.value = value; this.page.log.push(['value', this.node.id, value]); }
};
const FakeInput = field();
const FakeTextArea = field();
class FakeKeyboardEvent {
  constructor(readonly type: string, readonly init: { key: string; code: string; bubbles: boolean; cancelable: boolean }) { Object.assign(this, init); }
}

const kinds: Record<string, typeof FakeHtml> = { INPUT: FakeInput, TEXTAREA: FakeTextArea };

export class OpenPage {
  readonly log: Log = [];
  copies = 0;
  readonly elements: FakeBase[];
  readonly listeners = new Map<string, (event: unknown) => void>();
  active: FakeBase | null;
  constructor(readonly data: FakePage) {
    this.elements = data.nodes.map((node) => new (node.svg ? FakeBase : kinds[node.tag] ?? FakeHtml)(node, this));
    this.active = data.active ? this.find(data.active) : null;
  }
  find(id: string): FakeBase {
    const found = this.elements.find((element) => element.node.id === id);
    if (!found) throw new Error(`no node ${id}`);
    return found;
  }
  /** Every element, as the port's fake page writes it down. */
  dump() { return this.elements.map(({ node, isConnected }) => [node.id, node.parent ?? null, isConnected, Object.entries(node.attributes ?? {}).sort(), Object.entries(node.styles ?? {}).sort(), node.classes ?? []]); }
  maybe(id: string | null | undefined): never { return (id ? this.find(id) : null) as never; }
}

/** Runs `body` with this page as the document. The page is copied, so a case leaves its input as it was. */
export function onPage<Result>(data: FakePage, body: (page: OpenPage) => Result): Result {
  const page = new OpenPage(structuredClone(data));
  const connected = () => page.elements.filter((element) => element.isConnected);
  Object.assign(globalThis, {
    Node: FakeBase, Element: FakeBase, HTMLElement: FakeHtml, HTMLInputElement: FakeInput, HTMLTextAreaElement: FakeTextArea, KeyboardEvent: FakeKeyboardEvent,
    innerWidth: data.viewport?.[0] ?? 1000,
    innerHeight: data.viewport?.[1] ?? 800,
    getSelection: () => (data.noSelection ? null : {
      modify: (...values: string[]) => {
        if (values.join() !== 'extend,backward,character') throw new Error(`a selection the port does not make: ${values.join()}`);
        page.log.push(['extend']);
      },
    }),
    CSS: { escape: (text: string) => text.replace(/["\\]/g, '\\$&') },
    getComputedStyle: (element: FakeBase) => ({ paddingTop: element.node.paddingTop ?? '' }),
    document: {
      querySelectorAll: (selector: string) => connected().filter((element) => element.matches(selector)),
      get activeElement() { return page.active; },
      get body() { return page.elements.find((element) => element.node.tag === 'BODY') ?? null; },
      contains: (element: FakeBase | null) => element !== null && element.isConnected,
      querySelector: (selector: string) => connected().find((element) => element.matches(selector)) ?? null,
      elementFromPoint: (x: number, y: number) => connected().findLast((element) => {
        const { left, top, right, bottom } = element.getBoundingClientRect();
        return x >= left && x < right && y >= top && y < bottom;
      }) ?? null,
      execCommand: (command: string, _showUi: boolean, text: string) => {
        page.log.push(command === 'delete' ? ['delete'] : ['insert', text]);
        return !data.refusesText;
      },
      addEventListener: (type: string, listener: (event: unknown) => void) => page.listeners.set(type, listener),
      removeEventListener: (type: string) => page.listeners.delete(type),
    },
  });
  return body(page);
}
