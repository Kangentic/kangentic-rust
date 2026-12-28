// What the original registers with `ipcMain`, so a recording can send a message as a page does.

type Listener = (event: object, ...values: unknown[]) => unknown;

/** A page that sends. */
export interface Page { id: number; gone?: boolean }

/** Something that waits for an event of a page. */
interface Wait { then: (details?: object) => void; isOnce: boolean }

/** Puts these in the place of Electron's own. Each file of the bundle has an object of its own for the module, and the
 *  recorder's stand-in refuses what is on it. */
export function provideElectron(parts: Record<string, unknown>): void {
  (globalThis as Record<string, unknown>).portElectron = parts;
  for (let number = 1; number < 400; number += 1) {
    const name = `import_electron${number === 1 ? '' : number}`;
    eval(`if (typeof ${name} !== 'undefined') for (const part of Object.keys(globalThis.portElectron)) Object.defineProperty(${name}, part, { value: globalThis.portElectron[part], configurable: true })`);
  }
}

export class Messages {
  private readonly listeners = new Map<string, Listener>();
  /** What the original waits for on a page, by the page's id. */
  private readonly waits = new Map<number, Map<string, Wait[]>>();
  private readonly pages = new Map<number, Record<string, unknown>>();
  private readonly gone = new Set<number>();

  /** Has the original register its handlers here. */
  constructor(register: () => void) {
    const listen = (channel: string, listener: Listener) => { this.listeners.set(channel, listener); };
    provideElectron({ ipcMain: { handle: listen, on: listen } });
    register();
  }

  /** The page itself, which stays the same one. */
  page(id: number): Record<string, unknown> {
    const known = this.pages.get(id);
    if (known) return known;
    const waits = new Map<string, Wait[]>();
    this.waits.set(id, waits);
    const wait = (isOnce: boolean) => (event: string, then: Wait['then']) => { waits.set(event, [...(waits.get(event) ?? []), { then, isOnce }]); };
    const page = { id, isDestroyed: () => this.gone.has(id), once: wait(true), on: wait(false) };
    this.pages.set(id, page);
    return page;
  }

  send(page: Page, channel: string, ...values: unknown[]): unknown {
    const listener = this.listeners.get(channel);
    if (!listener) throw new ReferenceError(`nothing listens to ${channel}`);
    if (page.gone) this.gone.add(page.id);
    else this.gone.delete(page.id);
    return listener({ sender: this.page(page.id) }, ...values);
  }

  /** The page closes (`destroyed`), or loads another document (`did-navigate`). */
  leave(pageId: number, event: string, details?: object): void {
    const waits = this.waits.get(pageId);
    const waiting = waits?.get(event) ?? [];
    waits?.set(event, waiting.filter(({ isOnce }) => !isOnce));
    for (const { then } of waiting) then(details);
  }
}
