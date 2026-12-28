/**
 * The page the components are drawn on. Import this before React, which keeps what it finds here while it loads.
 *
 * React's own work and its timers run on the clock of `play`, so a step sees all that it leads to.
 */
import { body, PageElement } from '../../../../../../stores/board/fixtures/record/pop-out-page';

// Its build for users. The other one checks more, and says so in the console.
process.env.NODE_ENV = 'production';

const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout };
/** The one a scene put in place of it, or the real one between two scenes. */
const setByScene = (run: () => void, delay?: number): unknown =>
  (globalThis.setTimeout === (setByScene as unknown) ? real.setTimeout : globalThis.setTimeout)(run, delay);
const clearByScene = (timer: NodeJS.Timeout): void =>
  (globalThis.clearTimeout === (clearByScene as unknown) ? real.clearTimeout : globalThis.clearTimeout)(timer);
class StillObserver {
  observe(): void { /* Nothing changes its size here. */ }
  unobserve(): void { /* as above */ }
  disconnect(): void { /* as above */ }
}
Object.assign(globalThis, {
  setTimeout: setByScene,
  clearTimeout: clearByScene,
  setImmediate: (run: () => void) => queueMicrotask(run),
  ResizeObserver: StillObserver,
});

/** What a dialog asks of an element. Nobody has the keyboard here, and nothing has a size. */
Object.assign(PageElement.prototype, {
  contains(this: PageElement, other: unknown): boolean { return other === this || this.elements.some((child) => (child as unknown as Node).contains(other as Node)); },
  querySelector: () => null,
  querySelectorAll: () => [],
  focus: () => undefined,
  scrollIntoView: () => undefined,
  offsetHeight: 0,
  scrollHeight: 0,
  // With no button measured, the header keeps them all.
  children: [],
});

/** What React finds in the page when it loads. A scene has the same. */
export const elements = { ...document, body, nodeType: 9, contains: () => true };
