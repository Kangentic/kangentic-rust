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
  | { type: [testId: string, text: string] }
  | { key: [testId: string, key: string] }
  | { blur: string }
  /** Main answers the oldest call that waits on this channel. */
  | { answer: [channel: string, value: unknown] }
  | { refuse: [channel: string, message: string] }
  /** The screen that opened it takes it away. */
  | { remove: true };

export interface Walk {
  name: string;
  /** Which component. */
  draw: string;
  props?: Record<string, unknown>;
  steps: Step[];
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
const FADES = new Set(['overlay-backdrop-in', 'overlay-content-in']);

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
/** A dialog of the original stands beside the page, and one of the port in it. */
const drawn = (): Element[] => {
  const dialogs = [...document.querySelectorAll('[data-base-dialog]')];
  return dialogs.length > 0 ? dialogs : [...(root()?.children ?? [])];
};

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
  else if ('type' in step) {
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
  const markup = drawn().flatMap((element) => {
    // React keeps the attribute in step with what is typed. The property is what shows in both.
    for (const field of element.querySelectorAll('input')) {
      if (field.type !== 'checkbox' && field.type !== 'radio') field.setAttribute('value', field.value);
    }
    return pieces(element.outerHTML);
  });
  const focus = document.activeElement?.getAttribute('data-testid') ?? null;
  const seen: Seen = { heard: JSON.parse(stage.heard()), focus, markup };
  if (withBoxes) {
    seen.boxes = drawn().flatMap((element) => [element, ...element.querySelectorAll('*')]).map((element) => {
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
  for (const walk of walks.filter(({ name }) => named === undefined || name === named)) {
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
