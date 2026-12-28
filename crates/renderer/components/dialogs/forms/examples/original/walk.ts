// Goes through a dialog step by step and writes down what it shows, where that stands, and what it asked for. It
// runs in the page of the original and in the port's, so the two can be compared. TypeScript, because a browser runs
// it. In either page, with the port vite listens on:
//   const { record } = await import('http://localhost:7364/crates/renderer/components/dialogs/forms/examples/original/walk.ts');
//   await record()
import { walks } from './walks';

/**
 * What the user does next. An element is named by its `data-testid`, by its text after `text:`, or by a selector
 * after `css:`.
 */
export type Step =
  /** The mouse goes down, moves the focus unless it is kept from that, goes up and clicks. */
  | { click: string }
  /** The mouse goes down on it, or on nothing for `page`. */
  | { press: string }
  /** Into what has the focus. */
  | { type: string }
  /** On what has the focus, such as `Mod+s`. A key that is held down repeats. */
  | { key: string; repeats?: true }
  /** One key right after the other, while what the first one started still moves. */
  | { keys: string[] }
  | { focus: string }
  | { choose: [select: string, value: string] }
  | { paste: File[] }
  | { drag: 'over' | 'leave' }
  | { drop: File[] }
  /** Something of the app changes meanwhile. */
  | { set: State }
  | { answers: Answers }
  | { wait: number };

interface File { name: string; type: string; base64: string }

/** By the name of the method in `window.electronAPI`, `after` milliseconds. One with no answer waits for good. */
export type Answers = Record<string, ({ ok: unknown } | { error: string }) & { after?: number }>;

/** What the stores hold. */
export interface State {
  project?: object | null; projects?: object[]; groups?: object[]; missingPathProject?: object | null; swimlanes?: object[]; boardProfiles?: object[]; tasks?: object[];
  agentList?: object[]; worktreesEnabled?: boolean; defaultBaseBranch?: string; permissionMode?: string; execution?: object; working?: boolean;
  hosts?: object[]; addProject?: 'closed' | 'chooser' | { hostId: string }; report?: object; openReport?: string | null; boardManagerOpen?: boolean;
  /** The form of a new task, which a walk can open again. */
  open?: boolean;
}

export interface Walk {
  name: string;
  /** Which component. */
  draw: string;
  props?: Record<string, unknown>;
  /** As wide as this. */
  width?: number;
  state?: State;
  answers?: Answers;
  steps?: Step[];
}

/** What a page gives. Everything crosses as JSON, because one of the two pages is not made of JavaScript. */
export interface Stage {
  /** Draws the component of a walk, or nothing for `null`. */
  show(walk: string): void;
  set(state: string): void;
  answers(answers: string): void;
  /** What it asked, told and reported since the last call, and the toasts that show. */
  heard(): string;
}

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&nbsp;': '\u00a0', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|nbsp|amp);/g, (entity) => ENTITIES[entity]);

const cleaned = (key: string, value: string) => {
  if (key === 'class') return value.split(/\s+/).filter(Boolean).join(' ');
  if (key === 'src' && value.startsWith('blob:')) return 'blob:';
  return key === 'style' ? value.replace(/;+$/, '') : value;
};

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

const LAYERS = '[data-dismissable-layer], [data-base-dialog]';
const stageRoot = () => document.querySelector('[data-walk]');
/** What stands on the stage, then the popovers, then the dialogs: where a layer is in the page is no part of its look. */
const drawn = (): Element[] => {
  const rank = (element: Element) => (element.matches('[data-base-dialog]') ? 2 : element.matches(LAYERS) ? 1 : 0);
  const all = [...(stageRoot()?.children ?? []), ...document.querySelectorAll(LAYERS)];
  return [...new Set(all)].sort((one, other) => rank(one) - rank(other));
};
const alone = (element: Element): string => {
  const copy = element.cloneNode(true) as Element;
  for (const layer of copy.querySelectorAll(LAYERS)) layer.remove();
  for (const field of copy.querySelectorAll('textarea')) field.textContent = '';
  return copy.outerHTML;
};
const within = (element: Element): Element[] => [element, ...element.querySelectorAll('*')].filter((inner) => {
  const layer = inner.closest(LAYERS);
  return !layer || layer === element || !element.contains(layer);
});

const find = (name: string): HTMLElement => {
  const all = [...document.querySelectorAll<HTMLElement>(name.startsWith('css:') ? name.slice(4) : name.startsWith('text:') ? 'button, label' : `[data-testid="${name}"]`)];
  const element = name.startsWith('text:') ? all.find((each) => each.textContent?.trim() === name.slice(5)) : all[0];
  if (!element) throw new Error(`there is no ${name}`);
  return element;
};

/** The timers and frames the page waits for. */
const waiting = new Map<number, { at: number; call: () => void }>();
let lastWait = 1_000_000;

/**
 * A page nobody looks at has one frame a second and runs its timers as rarely. Here both pages get theirs while a walk
 * waits, each at its time.
 */
const tellTime = () => {
  const page = window as unknown as { toldTime?: true } & Record<string, unknown>;
  if (page.toldTime) return;
  page.toldTime = true;
  const wait = (milliseconds: number, call: () => void) => {
    lastWait += 1;
    waiting.set(lastWait, { at: performance.now() + milliseconds, call });
    return lastWait;
  };
  const forget = (native: (id?: number) => void) => (id?: number) => {
    if (id === undefined || !waiting.delete(id)) native.call(window, id);
  };
  page.setTimeout = (call: (...given: unknown[]) => void, milliseconds = 0, ...given: unknown[]) => wait(milliseconds, () => call(...given));
  page.requestAnimationFrame = (call: FrameRequestCallback) => wait(8, () => call(performance.now()));
  page.clearTimeout = forget(window.clearTimeout);
  page.cancelAnimationFrame = forget(window.cancelAnimationFrame as (id?: number) => void);
};
const runDue = () => {
  const due = [...waiting].filter(([, { at }]) => at <= performance.now()).sort(([, one], [, other]) => one.at - other.at);
  for (const [id, { call }] of due) if (waiting.delete(id)) call();
};

/** Until both have drawn. A message comes at once in a page nobody looks at, too. */
const settle = async (milliseconds: number) => {
  const end = performance.now() + milliseconds;
  while (performance.now() < end) {
    await new Promise<void>((resolve) => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = () => { port1.close(); resolve(); };
      port2.postMessage(null);
    });
    runDue();
  }
};

/** A window that is not in front moves its focus and tells nobody. This tells it, at the same moment as a browser. */
const tellFocus = () => {
  const page = HTMLElement.prototype as HTMLElement & { tells?: true };
  if (page.tells) return;
  page.tells = true;
  for (const name of ['focus', 'blur'] as const) {
    const native = page[name];
    page[name] = function (this: HTMLElement, ...given: []) {
      const before = document.activeElement;
      native.apply(this, given);
      const after = document.activeElement;
      if (document.hasFocus() || before === after) return;
      const tell = (element: Element | null, relatedTarget: Element | null, names: [string, string]) => {
        if (!element || element === document.body) return;
        const other = relatedTarget === document.body ? null : relatedTarget;
        element.dispatchEvent(new FocusEvent(names[0], { relatedTarget: other }));
        element.dispatchEvent(new FocusEvent(names[1], { relatedTarget: other, bubbles: true }));
      };
      tell(before, after, ['blur', 'focusout']);
      tell(after, before, ['focus', 'focusin']);
    };
  }
};

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), a[href], [tabindex]';
const press = (target: HTMLElement) => {
  const mouse = { bubbles: true, cancelable: true, button: 0, detail: 1 };
  target.dispatchEvent(new PointerEvent('pointerdown', { ...mouse, pointerType: 'mouse' }));
  if (!target.dispatchEvent(new MouseEvent('mousedown', mouse))) return;
  const focusable = target.closest<HTMLElement>(FOCUSABLE);
  if (focusable) focusable.focus();
  else (document.activeElement as HTMLElement | null)?.blur();
};

const focused = () => (document.activeElement ?? document.body) as HTMLElement;

const pressKey = (combo: string, repeat: boolean) => {
  const names = combo.split('+');
  const key = names.pop() ?? '';
  const target = focused();
  const goesOn = target.dispatchEvent(new KeyboardEvent('keydown', {
    key, code: key.length === 1 ? `Key${key.toUpperCase()}` : key, bubbles: true, cancelable: true, repeat, ctrlKey: names.includes('Mod'), shiftKey: names.includes('Shift'),
  }));
  // What a browser does with a key nothing kept from it.
  if (goesOn && key === 'Enter' && names.length === 0) {
    if (target instanceof HTMLButtonElement) target.click();
    else if (target instanceof HTMLInputElement) target.form?.querySelector<HTMLButtonElement>('button:not([type="button"])')?.click();
  }
};

const act = async (stage: Stage, step: Step) => {
  if ('click' in step) {
    const target = find(step.click);
    press(target);
    target.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, cancelable: true, pointerType: 'mouse' }));
    target.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, cancelable: true }));
    if (target.isConnected && !target.closest('button:disabled')) target.click();
  } else if ('press' in step) press(step.press === 'page' ? document.body : find(step.press));
  else if ('type' in step) {
    const field = focused();
    if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) throw new Error('no field has the focus');
    const kind = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(kind.prototype, 'value')?.set?.call(field, step.type);
    field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  } else if ('key' in step) pressKey(step.key, step.repeats ?? false);
  else if ('keys' in step) {
    for (const key of step.keys) {
      pressKey(key, false);
      await settle(20);
    }
  } else if ('focus' in step) find(step.focus).focus();
  else if ('choose' in step) {
    const select = find(step.choose[0]) as HTMLSelectElement;
    select.value = step.choose[1];
    select.dispatchEvent(new Event('change', { bubbles: true }));
  } else if ('paste' in step) focused().dispatchEvent(new ClipboardEvent('paste', { clipboardData: carrying(step.paste), bubbles: true, cancelable: true }));
  else if ('drop' in step) dragged('drop', carrying(step.drop));
  else if ('drag' in step) dragged(step.drag === 'over' ? 'dragover' : 'dragleave', new DataTransfer());
  else if ('set' in step) stage.set(JSON.stringify(step.set));
  else if ('answers' in step) stage.answers(JSON.stringify(step.answers));
};

const dragged = (name: string, dataTransfer: DataTransfer) => {
  const over = find('css:[data-testid="new-task-dialog"] .space-y-3.relative');
  over.dispatchEvent(new DragEvent(name, { dataTransfer, bubbles: true, cancelable: true }));
};
const carrying = (files: File[]) => {
  const carried = new DataTransfer();
  for (const { name, type, base64 } of files) carried.items.add(new window.File([Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0))], name, { type }));
  return carried;
};

/** Takes every fade to its end and says so, as the next frame would. A wheel that turns goes to its start. */
const still = () => {
  for (const animation of document.getAnimations()) {
    if (animation.effect?.getComputedTiming().endTime === Infinity) {
      animation.pause();
      animation.currentTime = 0;
      continue;
    }
    const target = animation.effect instanceof KeyframeEffect ? animation.effect.target : null;
    animation.finish();
    if (animation instanceof CSSAnimation) target?.dispatchEvent(new AnimationEvent('animationend', { animationName: animation.animationName, bubbles: true }));
  }
};

const STYLES = [
  'color', 'backgroundColor', 'borderTopColor', 'borderTopWidth', 'borderTopLeftRadius', 'boxShadow', 'fontSize', 'fontWeight', 'fontFamily', 'lineHeight', 'opacity', 'cursor',
  'display', 'visibility', 'overflowX', 'overflowY', 'pointerEvents', 'zIndex', 'textOverflow', 'whiteSpace', 'transform', 'rotate', 'outlineStyle',
] as const;

/** Which element has the focus: its place among what is drawn, and its name. */
const whereFocus = (all: Element[]) => {
  const active = document.activeElement;
  if (!active || active === document.body) return null;
  return [all.indexOf(active), active.tagName.toLowerCase(), active.getAttribute('data-testid') ?? active.getAttribute('aria-label')];
};

const look = (stage: Stage) => {
  still();
  const layers = drawn();
  const all = layers.flatMap(within);
  const markup = layers.flatMap((element) => {
    // React keeps the attribute in step with what is typed. The property is what shows in both.
    for (const field of element.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')) {
      if (field.type !== 'checkbox' && field.type !== 'radio') field.setAttribute('value', field.value);
    }
    // An option of React's has no attribute for what is chosen. The property is what shows here too.
    for (const option of element.querySelectorAll('option')) option.removeAttribute('selected');
    return pieces(alone(element));
  });
  const boxes = all.map((element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    const style = getComputedStyle(element);
    const chosen = element instanceof HTMLSelectElement ? `chosen=${element.value} ` : '';
    const scrolled = `${element.scrollTop},${element.scrollHeight}`;
    return [element.tagName.toLowerCase(), chosen, ...[x, y, width, height].map((side) => side.toFixed(1)), scrolled, ...STYLES.map((name) => style[name])].join(' ');
  });
  return { heard: JSON.parse(stage.heard()), focus: whereFocus(all), markup, boxes };
};

export async function record(named = '') {
  const { stage } = window as unknown as { stage: Stage };
  tellFocus();
  tellTime();
  const places = new Map<string, number>();
  const place = (piece: string) => {
    if (!places.has(piece)) places.set(piece, places.size);
    return places.get(piece);
  };
  const recorded = [];
  for (const walk of walks.filter(({ name }) => name.includes(named))) {
    const steps: unknown[] = [];
    const see = async (milliseconds: number) => {
      await settle(milliseconds);
      still();
      await settle(20);
      const { markup, boxes, ...seen } = look(stage);
      steps.push({ ...seen, markup: markup.map(place), boxes: boxes.map(place) });
    };
    try {
      focused().blur();
      stage.show(JSON.stringify(walk));
      await see(60);
      for (const step of walk.steps ?? []) {
        await act(stage, step);
        await see('wait' in step ? step.wait : 60);
      }
    } catch (error) {
      steps.push({ failed: String(error) });
    }
    recorded.push({ name: walk.name, did: walk.steps ?? [], steps });
    stage.show('null');
    await settle(20);
  }
  return { window: [innerWidth, innerHeight], pieces: [...places.keys()], walks: recorded };
}

/** Leaves a walk standing after its first steps, for a picture of it. */
export async function pose(name: string, steps = Infinity) {
  const { stage } = window as unknown as { stage: Stage };
  tellFocus();
  tellTime();
  const walk = walks.find((each) => each.name === name);
  if (!walk) throw new Error(`there is no walk ${name}`);
  stage.show(JSON.stringify(walk));
  await settle(60);
  for (const step of (walk.steps ?? []).slice(0, steps)) {
    await act(stage, step);
    await settle('wait' in step ? step.wait : 60);
  }
  still();
}
