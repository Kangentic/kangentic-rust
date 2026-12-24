/**
 * Plays the same clicks and keys in the page of an original and in the port's, and writes down after each step what
 * shows, where it stands and what was asked for. `scripts/port-walk-compare.mjs` compares the two. TypeScript, because
 * a browser runs it. Never copy it into a crate: a step it lacks goes in here.
 *
 * A crate has three files of its own:
 * - `examples/original/walks.ts` exports `walks: Walk[]`.
 * - `examples/original/index.html` and `main.tsx` draw the originals and put a `Stage` in `window.stage`.
 *   `npx vite --port <free port> --strictPort` in the root serves them.
 * - `examples/pages/stage.rs` does the same with the port's components.
 * Each draws a walk inside one element with `data-walk`. `crates/ui-dialogs/examples` is the one to look at.
 *
 * In either page, at the same size:
 * 1. `kangentic_browser_eval` of this. It answers at once, because the tool gives up on a call after 20 seconds.
 *      (async () => {
 *        const { start } = await import('http://localhost:<port>/scripts/port-walk.ts');
 *        const { walks } = await import('http://localhost:<port>/crates/<crate>/examples/original/walks.ts');
 *        return start(walks);
 *      })()
 * 2. `kangentic_browser_wait` for `html[data-walked=yes]`. It takes about a second for seven steps.
 * 3. `kangentic_browser_eval` of `window.recording`, with `saveToFile`.
 * Load the page again before the next recording: an original keeps answers between walks, in caches of its modules.
 */

/**
 * What the user does next. An element is named by its `data-testid`, by its text after `text:`, or by a selector
 * after `css:`. `@1` at the end is the second one of that name.
 */
export type Step =
  /** The mouse goes down, moves the focus unless it is kept from that, goes up and clicks. */
  | { click: string }
  /** The mouse goes down on it, or on nothing for `page`. */
  | { press: string }
  | { hover: string }
  /** The mouse goes down on its middle, moves that far from there, and goes up. */
  | { down: string }
  | { moveTo: [x: number, y: number] }
  | { up: true }
  /** Into what has the focus. */
  | { type: string }
  /** On what has the focus, such as `Mod+s`. A key that is held down repeats. */
  | { key: string; repeats?: true }
  /** One key right after the other, while what the first one started still moves. */
  | { keys: string[] }
  | { focus: string }
  | { choose: [select: string, value: string] }
  /** This list goes to this place. */
  | { scroll: [list: string, top: number] }
  | { paste: File[] }
  | { drag: 'over' | 'leave'; on: string }
  | { drop: File[]; on: string }
  /** Something of the app changes meanwhile. The stage knows what. */
  | { set: State }
  | { answers: Answers }
  | { wait: number };

interface File { name: string; type: string; base64: string }

/** By the name of the method in `window.electronAPI`, `after` milliseconds. One with no answer waits for good. */
export type Answers = Record<string, ({ ok: unknown } | { error: string }) & { after?: number }>;

/** What the stores hold, by names the two stages of a crate agree on. */
export type State = Record<string, unknown>;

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
  /** Draws the component of a walk from fresh stores, or nothing for `null`. */
  show(walk: string): void;
  set(state: string): void;
  answers(answers: string): void;
  /** What it asked, told and reported since the last call, and the toasts that show. */
  heard(): string;
}

const stageOf = () => (window as unknown as { stage: Stage }).stage;

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&nbsp;': '\u00a0', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|nbsp|amp);/g, (entity) => ENTITIES[entity]);

/** On a layer that is still fading in, which ends by the clock and not by a step. The recorded markup has them. */
const FADES = new Set(['overlay-backdrop-in', 'overlay-content-in', 'overlay-popover-in']);

const cleaned = (key: string, value: string) => {
  // Counted from the first drag area of the page.
  if (/^Dnd\w+-\d+$/.test(value)) return value.replace(/\d+$/, 'N');
  if (key === 'class') return value.split(/\s+/).filter((name) => name && !FADES.has(name)).join(' ');
  if (key === 'src' && value.startsWith('blob:')) return 'blob:';
  if (key !== 'style') return value;
  // A sortable row keeps its transition for a while after a drag. With nothing to move it shows nothing.
  return (/(^|; )transform:/.test(value) ? value : value.replace(/(; )?transition: transform[^;]*/, '')).replace(/;+$/, '')
    // Measured in the page, so the last digits differ from one run to the next.
    .replace(/\d+\.\d{3,}/g, (measured) => Number(measured).toFixed(2));
};

/** Each tag with its attributes in one order, and each text. */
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

const POPOVER = '[data-dismissable-layer]';
const DIALOG = '[data-base-dialog]';
const LAYERS = `${POPOVER}, ${DIALOG}`;
const rank = (element: Element) => (element.matches(DIALOG) ? 2 : element.matches(POPOVER) ? 1 : 0);
/** What stands on the stage, then the popovers, then the dialogs: where a layer is in the page is no part of its look. */
const drawn = (): Element[] => {
  const all = [...(document.querySelector('[data-walk]')?.children ?? []), ...document.querySelectorAll(LAYERS)];
  return [...new Set(all)].sort((one, other) => rank(one) - rank(other));
};
/** The markup of one of those, without the ones inside it. */
const alone = (element: Element): string => {
  const copy = element.cloneNode(true) as Element;
  for (const layer of copy.querySelectorAll(LAYERS)) layer.remove();
  // React writes the text of one here too, and Dioxus does not.
  for (const field of copy.querySelectorAll('textarea')) field.textContent = '';
  // As the browser writes it, however it was given.
  for (const styled of [copy, ...copy.querySelectorAll('[style]')]) {
    if (styled instanceof HTMLElement && styled.hasAttribute('style')) styled.setAttribute('style', styled.style.cssText);
  }
  return copy.outerHTML;
};
const within = (element: Element): Element[] => [element, ...element.querySelectorAll('*')].filter((inner) => {
  const layer = inner.closest(LAYERS);
  return !layer || layer === element || !element.contains(layer);
});

const find = (name: string): HTMLElement => {
  const [, called = name, place = '0'] = /^(.*?)(?:@(\d+))?$/s.exec(name) ?? [];
  const selector = called.startsWith('css:') ? called.slice(4) : called.startsWith('text:') ? 'button, label, a, [role]' : `[data-testid="${called}"]`;
  const all = [...document.querySelectorAll<HTMLElement>(selector)]
    .filter((element) => !called.startsWith('text:') || element.textContent?.trim() === called.slice(5));
  const element = all[Number(place)];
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

const focused = () => (document.activeElement ?? document.body) as HTMLElement;

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), a[href], [tabindex]';
const press = (target: HTMLElement) => {
  const mouse = { bubbles: true, cancelable: true, button: 0, detail: 1 };
  target.dispatchEvent(new PointerEvent('pointerdown', { ...mouse, pointerType: 'mouse' }));
  if (!target.dispatchEvent(new MouseEvent('mousedown', mouse))) return;
  const focusable = target.closest<HTMLElement>(FOCUSABLE);
  if (focusable) focusable.focus();
  else focused().blur();
};

/** Where the mouse went down. */
let pressedAt = { x: 0, y: 0 };
const mouse = (target: EventTarget, what: 'down' | 'move' | 'up', x = 0, y = 0) => {
  const at = { clientX: pressedAt.x + x, clientY: pressedAt.y + y, buttons: what === 'up' ? 0 : 1, bubbles: true, cancelable: true };
  target.dispatchEvent(new PointerEvent(`pointer${what}`, { ...at, pointerId: 1, isPrimary: true, pointerType: 'mouse' }));
  target.dispatchEvent(new MouseEvent(`mouse${what}`, at));
};

const pressKey = (combo: string, repeat: boolean) => {
  const names = combo.split('+');
  const key = names.pop() ?? '';
  const target = focused();
  const code = key === ' ' ? 'Space' : /^[a-z]$/i.test(key) ? `Key${key.toUpperCase()}` : key;
  const goesOn = target.dispatchEvent(new KeyboardEvent('keydown', {
    key, code, bubbles: true, cancelable: true, repeat, ctrlKey: names.includes('Mod'), shiftKey: names.includes('Shift'), altKey: names.includes('Alt'),
  }));
  // What a browser does with a key nothing kept from it.
  if (goesOn && key === 'Enter' && names.length === 0) {
    if (target instanceof HTMLButtonElement) target.click();
    else if (target instanceof HTMLInputElement) target.form?.querySelector<HTMLButtonElement>('button:not([type="button"])')?.click();
  }
};

const carrying = (files: File[]) => {
  const carried = new DataTransfer();
  for (const { name, type, base64 } of files) carried.items.add(new window.File([Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0))], name, { type }));
  return carried;
};
const dragged = (over: string, name: string, dataTransfer: DataTransfer) => find(over).dispatchEvent(new DragEvent(name, { dataTransfer, bubbles: true, cancelable: true }));

const act = async (step: Step) => {
  if ('click' in step) {
    const target = find(step.click);
    press(target);
    target.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, cancelable: true, pointerType: 'mouse' }));
    target.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, cancelable: true }));
    if (target.isConnected && !target.closest('button:disabled')) target.click();
  } else if ('press' in step) press(step.press === 'page' ? document.body : find(step.press));
  else if ('hover' in step) {
    const target = find(step.hover);
    // React makes its `onMouseEnter` of the first one.
    for (const name of ['pointerover', 'mouseover']) target.dispatchEvent(new PointerEvent(name, { bubbles: true, cancelable: true, pointerType: 'mouse' }));
    for (const name of ['pointerenter', 'mouseenter']) target.dispatchEvent(new PointerEvent(name, { pointerType: 'mouse' }));
  } else if ('down' in step) {
    const { x, y, width, height } = find(step.down).getBoundingClientRect();
    pressedAt = { x: x + width / 2, y: y + height / 2 };
    mouse(find(step.down), 'down');
  } else if ('moveTo' in step) mouse(document.body, 'move', ...step.moveTo);
  else if ('up' in step) mouse(document.body, 'up');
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
  } else if ('scroll' in step) {
    const list = find(step.scroll[0]);
    list.scrollTop = step.scroll[1];
    // The page tells of it when it draws next, which can be a second from now.
    list.dispatchEvent(new Event('scroll'));
  } else if ('paste' in step) focused().dispatchEvent(new ClipboardEvent('paste', { clipboardData: carrying(step.paste), bubbles: true, cancelable: true }));
  else if ('drop' in step) dragged(step.on, 'drop', carrying(step.drop));
  else if ('drag' in step) dragged(step.on, step.drag === 'over' ? 'dragover' : 'dragleave', new DataTransfer());
  else if ('set' in step) stageOf().set(JSON.stringify(step.set));
  else if ('answers' in step) stageOf().answers(JSON.stringify(step.answers));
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
  // The browser takes the focus away from what is inert when it draws next, and that can be a second from now.
  if (focused().closest('[inert]')) focused().blur();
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

const look = () => {
  still();
  const layers = drawn();
  const all = layers.flatMap(within);
  const markup = layers.flatMap((element) => {
    // React keeps the attribute in step with what is typed. The property is what shows in both.
    for (const field of element.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')) {
      if (field instanceof HTMLInputElement && field.type === 'checkbox') field.toggleAttribute('checked', field.checked);
      else if (field.type !== 'radio') field.setAttribute('value', field.value);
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
    return [element.tagName.toLowerCase(), chosen, ...[x, y, width, height].map((side) => side.toFixed(1)), scrolled, ...STYLES.map((name) => style[name])].join(' ').replace('matrix(1, 0, 0, 1, 0, 0)', 'none');
  });
  return { heard: JSON.parse(stageOf().heard()) as unknown, focus: whereFocus(all), markup, boxes };
};

/** Every walk with `named` in its name. Each piece of markup and each box is written once, and a step has their places. */
export async function record(walks: Walk[], named = '') {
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
      const { markup, boxes, ...seen } = look();
      steps.push({ ...seen, markup: markup.map(place), boxes: boxes.map(place) });
    };
    try {
      focused().blur();
      stageOf().show(JSON.stringify(walk));
      await see(60);
      for (const step of walk.steps ?? []) {
        await act(step);
        await see('wait' in step ? step.wait : 60);
      }
    } catch (error) {
      steps.push({ failed: String(error) });
    }
    recorded.push({ name: walk.name, did: walk.steps ?? [], steps });
    stageOf().show('null');
    await settle(20);
  }
  return { window: [innerWidth, innerHeight], pieces: [...places.keys()], walks: recorded };
}

/** Records on its own, puts the text of it in `window.recording`, and marks the page when it is there. */
export function start(walks: Walk[], named = ''): string {
  const page = document.documentElement;
  if (page.dataset.walked) throw new Error('this page has played walks already, so load it again first');
  page.dataset.walked = 'no';
  const keep = (text: string) => {
    Object.assign(window, { recording: text });
    page.dataset.walked = 'yes';
  };
  record(walks, named).then((recording) => keep(JSON.stringify(recording)), (error: unknown) => keep(String(error)));
  return `${walks.filter(({ name }) => name.includes(named)).length} walks started`;
}

/** Leaves a walk standing after its first steps, for a picture of it. */
export async function pose(walks: Walk[], name: string, steps = Infinity) {
  tellFocus();
  tellTime();
  const walk = walks.find((each) => each.name === name);
  if (!walk) throw new Error(`there is no walk ${name}`);
  stageOf().show(JSON.stringify(walk));
  await settle(60);
  for (const step of (walk.steps ?? []).slice(0, steps)) {
    await act(step);
    await settle('wait' in step ? step.wait : 60);
  }
  still();
}
