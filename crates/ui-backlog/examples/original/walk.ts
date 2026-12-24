// Goes through a screen step by step and writes down what it shows and what it asked for. It runs in the page of
// the original and in the port's, so the two can be compared. The recording of the original is
// `../../fixtures/walks.json`, which `../../tests/walks.rs` goes through again without a browser.
//
// TypeScript, because a browser runs it. In either page:
//   const { record } = await import('http://localhost:5199/crates/ui-backlog/examples/original/walk.ts');
//   JSON.stringify(await record())
import { walks } from './walks';

/** What happens next. A screen is found by its `data-testid`. */
export type Step =
  | { click: string }
  /** The first button with this text, where it has no test id. */
  | { clickText: string }
  /** The list with rows in view goes to this place. */
  | { scroll: number }
  | { type: [testId: string, text: string] }
  | { key: [testId: string, key: string] }
  | { blur: string }
  /** Main answers the oldest call that waits on this channel. */
  | { answer: [channel: string, value: unknown] }
  | { refuse: [channel: string, message: string] }
  /** A mouse button goes down on it, or on nothing for `page`. Only the document listens. */
  | { press: string }
  /** A key that only the document listens to. */
  | { keyOnPage: string }
  /** The screen that opened it takes it away. */
  | { remove: true };

export interface Walk {
  name: string;
  /** Which component. */
  draw: string;
  props?: Record<string, unknown>;
  steps: Step[];
  /** It needs a browser: something of the document, or where something stands. The recording leaves it out. */
  inBrowser?: true;
}

/** What a page gives. Everything crosses as JSON, because one of the two pages is not made of JavaScript. */
export interface Stage {
  /** Draws the component of a walk, or nothing. */
  show(walk: string): void;
  answer(channel: string, value: string): void;
  refuse(channel: string, message: string): void;
  /** What it asked, told and reported since the last call. */
  heard(): string;
}

interface Seen {
  heard: unknown;
  focus: string | null;
  markup: string[];
  boxes?: string[];
}

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&nbsp;': '\u00a0', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|nbsp|amp);/g, (entity) => ENTITIES[entity]);

/** On a dialog that is still fading in, which ends by the clock and not by a step. */
const FADES = new Set(['overlay-backdrop-in', 'overlay-content-in', 'overlay-popover-in']);

const cleaned = (key: string, value: string) => {
  if (key === 'class') return value.split(/\s+/).filter((name) => name && !FADES.has(name)).join(' ');
  return key === 'style' ? value.replace(/;+$/, '') : value;
};

/** `pieces` of `../../fixtures/record/markup.ts`, for the markup of a page. */
const pieces = (html: string): string[] => (html.replace(/<!--.*?-->/g, '').match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .filter(([, key]) => key !== 'data-dioxus-id')
    .map(([, key, value]) => `${key.toLowerCase()}=${cleaned(key, plain(value))}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});

const root = () => document.querySelector('[data-walk]');
const POPOVER = '[data-dismissable-layer]';
const DIALOG = '[data-base-dialog]';
/** Fades out, for as long as the clock takes. */
const LEAVES = '.overlay-popover-out';
/**
 * What stands on the stage, then the popovers, then the dialogs. Where one of those is in the page differs: at the
 * end of it, or, with no browser and for a dialog of the port, where it was written.
 */
const drawn = (): Element[] => [
  ...(root()?.children ?? []), ...document.querySelectorAll(`${POPOVER}, ${DIALOG}`),
].filter((element, index, all) => all.indexOf(element) === index && !element.closest(LEAVES))
  .sort((one, other) => rank(one) - rank(other));
const rank = (element: Element) => (element.matches(DIALOG) ? 2 : element.matches(POPOVER) ? 1 : 0);
const LAYERS = `${POPOVER}, ${DIALOG}, ${LEAVES}`;

/** The markup of one of those, without the ones inside it. */
const alone = (element: Element): string => {
  const copy = element.cloneNode(true) as Element;
  for (const layer of copy.querySelectorAll(LAYERS)) layer.remove();
  // React writes the text of one here too, and Dioxus does not.
  for (const field of copy.querySelectorAll('textarea')) field.textContent = '';
  // Says where it stands, which the boxes compare.
  if (copy.matches(POPOVER)) copy.removeAttribute('style');
  return copy.outerHTML;
};
/** All of it, without the elements of a layer inside it. */
const within = (element: Element): Element[] => [element, ...element.querySelectorAll('*')].filter((inner) => {
  const layer = inner.closest(LAYERS);
  return !layer || layer === element || !element.contains(layer);
});

const find = (testId: string): HTMLElement => {
  const element = document.querySelector<HTMLElement>(`[data-testid="${testId}"]`);
  if (!element) throw new Error(`there is no ${testId}`);
  return element;
};

/** Until both have drawn. A page nobody looks at runs its timers once a second, and a message at once. */
const settle = async () => {
  const end = performance.now() + 40;
  while (performance.now() < end) {
    await new Promise<void>((resolve) => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = () => { port1.close(); resolve(); };
      port2.postMessage(null);
    });
  }
};

const act = (stage: Stage, step: Step) => {
  if ('click' in step) find(step.click).click();
  else if ('clickText' in step) {
    // A menu that fades out still has its buttons, and nobody clicks those.
    const button = [...document.querySelectorAll('button')].find((one) => one.textContent === step.clickText && !one.closest(LEAVES));
    if (!button) throw new Error(`there is no button ${step.clickText}`);
    button.click();
  } else if ('scroll' in step) {
    const list = document.querySelector('[data-index]')?.parentElement?.parentElement;
    if (!list) throw new Error('there is no list');
    list.scrollTop = step.scroll;
    // The page tells of it when it draws next, which can be a second from now.
    list.dispatchEvent(new Event('scroll'));
  } else if ('type' in step) {
    const field = find(step.type[0]) as HTMLInputElement;
    const kind = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(kind.prototype, 'value')?.set?.call(field, step.type[1]);
    field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  } else if ('key' in step) {
    find(step.key[0]).dispatchEvent(new KeyboardEvent('keydown', { key: step.key[1], bubbles: true, cancelable: true }));
  } else if ('blur' in step) {
    // A window that is not in front moves its focus and tells nobody.
    find(step.blur).dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  } else if ('answer' in step) stage.answer(step.answer[0], JSON.stringify(step.answer[1]));
  else if ('refuse' in step) stage.refuse(step.refuse[0], step.refuse[1]);
  else if ('press' in step) (step.press === 'page' ? document.body : find(step.press)).dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }));
  else if ('keyOnPage' in step) (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: step.keyOnPage, bubbles: true, cancelable: true }));
  else stage.show('null');
};

/** Takes every fade to its end, and a wheel that turns to its start. */
const still = () => {
  for (const animation of document.getAnimations()) {
    if (animation.effect?.getComputedTiming().endTime === Infinity) {
      animation.pause();
      animation.currentTime = 0;
    } else animation.finish();
  }
};

const STYLES = ['color', 'backgroundColor', 'borderTopColor', 'borderTopWidth', 'fontSize', 'fontWeight', 'fontFamily', 'lineHeight', 'opacity', 'cursor', 'display', 'overflowX'] as const;

const look = (stage: Stage, withBoxes: boolean): Seen => {
  if (withBoxes) still();
  // The browser takes the focus away from what is inert when it draws next, and that can be a second from now.
  if (document.activeElement?.closest('[inert]')) (document.activeElement as HTMLElement).blur();
  const markup = drawn().flatMap((element) => {
    // React keeps the attribute in step with what is typed. The property is what shows in both.
    for (const field of element.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')) {
      if (field instanceof HTMLInputElement && field.type === 'checkbox') field.toggleAttribute('checked', field.checked);
      else if (field.type !== 'radio') field.setAttribute('value', field.value);
    }
    return pieces(alone(element));
  });
  const focus = document.activeElement?.getAttribute('data-testid') ?? null;
  const seen: Seen = { heard: JSON.parse(stage.heard()), focus, markup };
  if (withBoxes) {
    seen.boxes = drawn().flatMap(within).map((element) => {
      const { x, y, width, height } = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return [element.tagName.toLowerCase(), ...[x, y, width, height].map((side) => side.toFixed(1)), ...STYLES.map((name) => style[name])].join(' ');
    });
  }
  return seen;
};

export async function record(withBoxes = false, named?: string) {
  const { stage } = window as unknown as { stage: Stage };
  const cases = [];
  for (const walk of walks.filter(({ name, inBrowser }) => (named === undefined ? withBoxes || !inBrowser : name.includes(named)))) {
    try {
      stage.heard();
      stage.show(JSON.stringify(walk));
      await settle();
      const steps = [look(stage, withBoxes)];
      for (const step of walk.steps) {
        act(stage, step);
        await settle();
        steps.push(look(stage, withBoxes));
      }
      cases.push({ input: [walk], output: together(steps) });
    } catch (error) {
      cases.push({ input: [walk], output: String(error) });
    }
    stage.show('null');
    await settle();
  }
  return cases;
}

/** Each piece of the markup once, and a step as the places of its pieces. */
function together(steps: Seen[]) {
  const all: string[] = [];
  const places = new Map<string, number>();
  const place = (piece: string) => {
    const known = places.get(piece);
    if (known !== undefined) return known;
    places.set(piece, all.length);
    return all.push(piece) - 1;
  };
  const numbered = steps.map(({ markup, ...step }) => ({ ...step, markup: markup.map(place) }));
  return { pieces: all, steps: numbered };
}
