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
}

export interface FakePage {
  nodes: FakeNode[];
  active?: string | null;
  viewport?: [number, number];
  noSelection?: boolean;
  refusesText?: boolean;
}

export type Log = unknown[][];

class FakeBase {
  constructor(readonly node: FakeNode, readonly page: OpenPage) {}
  get tagName() { return this.node.tag; }
  get type() { return this.node.type ?? ''; }
  get disabled() { return this.node.disabled ?? false; }
  get readOnly() { return this.node.readOnly ?? false; }
  get isContentEditable() { return this.node.editable; }
  get isConnected() { return this.node.connected ?? true; }
  get classList() { return { contains: (token: string) => (this.node.classes ?? []).includes(token) }; }
  get parentElement(): FakeBase | null { return this.node.parent ? this.page.find(this.node.parent) : null; }
  getBoundingClientRect() {
    const [left, top, width, height] = this.node.rect ?? [0, 0, 0, 0];
    return { left, top, width, height, right: left + width, bottom: top + height };
  }
  matches(selector: string) { return (this.node.matches ?? []).includes(selector); }
  closest(selector: string): FakeBase | null {
    return this.matches(selector) ? this : this.parentElement?.closest(selector) ?? null;
  }
  contains(other: unknown): boolean {
    for (let element = other as FakeBase | null; element; element = element.parentElement) if (element === this) return true;
    return false;
  }
  querySelectorAll(selector: string) { return this.page.elements.filter((element) => element !== this && this.contains(element) && element.matches(selector)); }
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
    document: {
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
