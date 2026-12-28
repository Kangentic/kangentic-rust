/** The walks of this crate. `scripts/port-walk.ts` says how to play them. */
import { CONVERSATION_WALKS } from './conversation-walks';
import { LAYOUT_WALKS } from './layout-walks';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

/** What was put in the clipboard, and what was asked of the line of a toast. Both stages tell of it. */
const written: string[] = [];
Object.assign(window, { written });
/** A page that is not in front may not write to the clipboard. */
navigator.clipboard.writeText = (text) => {
  written.push(text);
  return Promise.resolve();
};

/** The line of a toast grows by the clock and not by a step, so here it only says what it was told. */
const animate = Element.prototype.animate;
Element.prototype.animate = function (this: Element, ...given: Parameters<typeof animate>) {
  if (this.parentElement?.dataset.testid !== 'toast-countdown') return animate.apply(this, given);
  const line = `the line of ${this.closest<HTMLElement>('[data-toast-id]')?.dataset.toastId}: `;
  // Toasts that come together start in no order that matters, so what one was told stays together.
  const says = (what: string, value?: unknown) => {
    const after = written.findIndex((other) => other.slice(0, line.length) > line);
    written.splice(after < 0 ? written.length : after, 0, `${line}${what} ${JSON.stringify(value) ?? ''}`);
  };
  says('animate', given);
  return {
    play: () => says('play'), pause: () => says('pause'), cancel: () => says('cancel'), set currentTime(milliseconds: number) { says('at', milliseconds); },
  } as unknown as Animation;
};

/**
 * A toast fades by the clock as well, and is taken away when its fade ends, or that of the outline of a button in it.
 * Without them it goes by its timer. The mascot and the tag of a version are other crates', and the port's styles do not
 * have them yet, so both pages get them from here, the mascot standing still.
 */
const styles = document.createElement('style');
styles.textContent = `
  [data-testid="toast"], [data-testid="toast"] * { transition: none !important; }
  [data-testid="toast-title-tag"] { background: none !important; }
  .overseer { position: relative; display: inline-block; aspect-ratio: 18 / 12; }
  .overseer-frame { position: absolute; inset: 0; visibility: hidden; }
  .overseer-frame--rest { visibility: visible; }
  .overseer, .overseer-frame { animation: none !important; }
`;
document.head.append(styles);

export const walks = [...CONVERSATION_WALKS, ...LAYOUT_WALKS];
