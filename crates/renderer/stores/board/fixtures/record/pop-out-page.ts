/**
 * The little of a page that React and the pop-out windows use. Import this before React. A browser would draw
 * the same elements, but none may be started here, and a recording needs no layout.
 */
type Listener = (event: unknown) => void;

class PageNode {
  parentNode: PageElement | null = null;
  constructor(readonly nodeType: number, readonly nodeName: string) {}
  get ownerDocument(): unknown { return page; }
  get nextSibling(): PageNode | null {
    const siblings = this.parentNode?.childNodes ?? [];
    return siblings[siblings.indexOf(this) + 1] ?? null;
  }
  remove(): void { this.parentNode?.removeChild(this); }
}

class PageText extends PageNode {
  constructor(public nodeValue: string) { super(3, '#text'); }
  get textContent(): string { return this.nodeValue; }
}

export class PageElement extends PageNode {
  readonly childNodes: PageNode[] = [];
  readonly attributes = new Map<string, string>();
  readonly style = { cssText: '' };
  readonly localName: string;
  constructor(readonly tagName: string, readonly namespaceURI = 'http://www.w3.org/1999/xhtml') {
    super(1, tagName.toUpperCase());
    this.localName = tagName;
  }
  get firstChild(): PageNode | null { return this.childNodes[0] ?? null; }
  get lastChild(): PageNode | null { return this.childNodes.at(-1) ?? null; }
  get elements(): PageElement[] { return this.childNodes.filter((child) => child instanceof PageElement); }
  set textContent(text: string) {
    for (const child of [...this.childNodes]) child.remove();
    if (text) this.appendChild(new PageText(text));
  }
  appendChild(child: PageNode): PageNode { return this.insertBefore(child, null); }
  insertBefore(child: PageNode, before: PageNode | null): PageNode {
    child.remove();
    this.childNodes.splice(before ? this.childNodes.indexOf(before) : this.childNodes.length, 0, child);
    child.parentNode = this;
    return child;
  }
  removeChild(child: PageNode): PageNode {
    this.childNodes.splice(this.childNodes.indexOf(child), 1);
    child.parentNode = null;
    return child;
  }
  setAttribute(name: string, value: unknown): void { this.attributes.set(name, String(value)); }
  removeAttribute(name: string): void { this.attributes.delete(name); }
  addEventListener(): void { /* React's own. A click goes to the element's `onClick` instead. */ }
  removeEventListener(): void { /* as above */ }
}

const listeners = new Map<string, Set<Listener>>();
/** What the page shows beside its elements, and what happens to it. */
export const pageFacts = { title: '', hasWindowInALayer: false };
export const body = new PageElement('body');

const page = {
  nodeType: 9,
  nodeName: '#document',
  body,
  activeElement: body,
  documentElement: new PageElement('html'),
  defaultView: globalThis,
  get title(): string { return pageFacts.title; },
  set title(title: string) { pageFacts.title = title; },
  createElement: (tag: string) => new PageElement(tag),
  createElementNS: (namespace: string, tag: string) => new PageElement(tag, namespace),
  createTextNode: (text: string) => new PageText(text),
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
  querySelectorAll: () => [{ childElementCount: pageFacts.hasWindowInALayer ? 1 : 0 }],
};
Object.assign(globalThis, {
  document: page,
  HTMLIFrameElement: class {},
  addEventListener: (type: string, listener: Listener) => {
    if (!listeners.has(type)) listeners.set(type, new Set());
    listeners.get(type)?.add(listener);
  },
  removeEventListener: (type: string, listener: Listener) => listeners.get(type)?.delete(listener),
});

export function dispatch(type: string, event: unknown = {}): void {
  for (const listener of [...(listeners.get(type) ?? [])]) listener(event);
}

const escaped = (text: string): string => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;');

/** An element as text, with its attributes by name. An icon is known by its class, so its lines are left out. */
export function written(node: PageNode): string {
  if (!(node instanceof PageElement)) return escaped((node as PageText).nodeValue);
  const attributes = [...node.attributes];
  if (node.style.cssText) attributes.push(['style', node.style.cssText]);
  attributes.sort(([left], [right]) => (left < right ? -1 : 1));
  const inside = node.tagName === 'svg' ? '' : node.childNodes.map(written).join('');
  return `<${node.tagName}${attributes.map(([name, value]) => ` ${name}="${escaped(value)}"`).join('')}>${inside}</${node.tagName}>`;
}

/** Runs the `onClick` of the element with this test id or label. */
export function click(name: string): void {
  const find = (element: PageElement): PageElement | undefined =>
    (element.attributes.get('data-testid') === name || element.attributes.get('aria-label') === name
      ? element
      : element.elements.map(find).find(Boolean));
  const element = find(body);
  if (!element) throw new Error(`nothing to click is called ${name}`);
  const key = Object.keys(element).find((name) => name.startsWith('__reactProps'));
  ((element as unknown as Record<string, { onClick: (event: object) => void }>)[key as string]).onClick({});
}
