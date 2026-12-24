// What the original registers with `ipcMain`, so a recording can send a message as a page does.

type Listener = (event: object, ...values: unknown[]) => unknown;

/** A page that sends. */
export interface Page { id: number; gone?: boolean }

export class Messages {
  private readonly listeners = new Map<string, Listener>();
  /** What the original waits for on a page, by the page's id. */
  private readonly pages = new Map<number, Map<string, () => void>>();

  /** Has the original register its handlers here. */
  constructor(register: () => void) {
    const listen = (channel: string, listener: Listener) => { this.listeners.set(channel, listener); };
    (globalThis as Record<string, unknown>).portIpcMain = { handle: listen, on: listen };
    // Each file of the bundle has an object of its own for the module, and the recorder's stand-in refuses `ipcMain`.
    for (let number = 1; number < 400; number += 1) {
      const name = `import_electron${number === 1 ? '' : number}`;
      eval(`if (typeof ${name} !== 'undefined') Object.defineProperty(${name}, 'ipcMain', { value: globalThis.portIpcMain, configurable: true })`);
    }
    register();
  }

  send(page: Page, channel: string, ...values: unknown[]): unknown {
    const listener = this.listeners.get(channel);
    if (!listener) throw new ReferenceError(`nothing listens to ${channel}`);
    const waits = this.pages.get(page.id) ?? new Map<string, () => void>();
    this.pages.set(page.id, waits);
    const wait = (event: string, then: () => void) => { waits.set(event, then); };
    return listener({ sender: { id: page.id, isDestroyed: () => page.gone ?? false, once: wait, on: wait } }, ...values);
  }

  /** The page closes (`destroyed`), or loads another document (`did-navigate`). */
  leave(pageId: number, event: string): void {
    this.pages.get(pageId)?.get(event)?.();
  }
}
