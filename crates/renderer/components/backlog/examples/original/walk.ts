// Goes through a screen step by step and writes down what it shows and what it asked for. It runs in the page of
// the original and in the port's, so the two can be compared. The recording of the original is
// `../../fixtures/walks.json`, which `../../tests/walks.rs` goes through again without a browser.
//
// TypeScript, because a browser runs it. In either page:
//   const { record } = await import('http://localhost:5199/crates/renderer/components/backlog/examples/original/walk.ts');
//   JSON.stringify(await record())
import { walks } from './walks';

/**
 * What happens next. An element is found by its `data-testid`. One without is found by another attribute, or by its
 * tag, and its place among those: `aria-label=Rename@1` is the second one, and `tag=input` the first field.
 */
export type Step =
  | { click: string }
  | { doubleClick: string }
  /** The right button, on its middle. */
  | { contextMenu: string }
  /** The first button with this text, where it has no test id, and with `@1` the second one. */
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
  /** It gets the keyboard, as the Tab key gives it. */
  | { focus: string }
  /** The mouse goes down on its middle, moves that far from there, and goes up. */
  | { down: string }
  | { moveTo: [x: number, y: number] }
  | { up: true }
  /** Enter in a field of the form: it sends the form, whatever its button says. */
  | { submit: true }
  /** Ctrl and this key, for what has the keyboard, and Shift too with a capital letter. */
  | { ctrl: string }
  | { dragOver: string }
  | { dragLeave: string }
  | { drop: [testId: string, files: GivenFile[]] }
  | { paste: [testId: string, files: GivenFile[]] }
  | { pasteText: [testId: string, text: string] }
  /** The mouse comes onto it, or leaves it. */
  | { hover: string }
  | { leave: string }
  /** The page draws once more. */
  | { frame: true }
  /** The screen that opened it takes it away. */
  | { remove: true };

/** A file from outside the page, with a text in it, or with what a `data:` address holds. */
export interface GivenFile { name: string; type: string; text?: string; data?: string; size?: number }

/** No page can read this one, as when another program holds it. */
const LOCKED = 'locked.txt';
const { arrayBuffer } = Blob.prototype;
Blob.prototype.arrayBuffer = function readUnlessLocked() {
  return (this as File).name === LOCKED ? Promise.reject(new Error('locked')) : arrayBuffer.call(this);
};
const { readAsDataURL } = FileReader.prototype;
FileReader.prototype.readAsDataURL = function readUnlessLocked(blob) {
  if ((blob as File).name === LOCKED) queueMicrotask(() => this.dispatchEvent(new ProgressEvent('error')));
  else readAsDataURL.call(this, blob);
};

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
  // The browser makes up the rest of the address.
  if (value.startsWith('blob:')) return 'blob:';
  // Counted from the first drag area of the page.
  if (/^Dnd\w+-\d+$/.test(value)) return value.replace(/\d+$/, 'N');
  if (key === 'class') return value.split(/\s+/).filter((name) => name && !FADES.has(name)).join(' ');
  if (key !== 'style') return value;
  // A sortable row keeps its transition for a while after a drag. With nothing to move it shows nothing.
  return (/(^|; )transform:/.test(value) ? value : value.replace(/(; )?transition: transform[^;]*/, '')).replace(/;+$/, '');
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
  ...[...(root()?.children ?? [])].filter((element) => rank(element) === 0), ...document.querySelectorAll(`${POPOVER}, ${DIALOG}`),
].filter((element) => !element.closest(LEAVES))
  .sort((one, other) => rank(one) - rank(other));
const rank = (element: Element) => (element.matches(DIALOG) ? 2 : element.matches(POPOVER) ? 1 : 0);
const LAYERS = `${POPOVER}, ${DIALOG}, ${LEAVES}`;

/** The markup of one of those, without the ones inside it. */
const alone = (element: Element): string => {
  const copy = element.cloneNode(true) as Element;
  for (const layer of copy.querySelectorAll(LAYERS)) layer.remove();
  // React writes the text of one here too, and Dioxus does not.
  for (const field of copy.querySelectorAll('textarea')) field.textContent = '';
  // As the browser writes it, however it was given.
  for (const styled of copy.querySelectorAll<HTMLElement>('[style]')) styled.setAttribute('style', styled.style.cssText);
  // Says where it stands, which the boxes compare.
  if (copy.matches(POPOVER)) copy.removeAttribute('style');
  return copy.outerHTML;
};
/** All of it, without the elements of a layer inside it. */
const within = (element: Element): Element[] => [element, ...element.querySelectorAll('*')].filter((inner) => {
  const layer = inner.closest(LAYERS);
  return !layer || layer === element || !element.contains(layer);
});

const find = (name: string): HTMLElement => {
  const [, attribute = 'data-testid', value = name, place = '0'] = /^([\w-]+)=(.*?)(?:@(\d+))?$/.exec(name) ?? [];
  const all = document.querySelectorAll<HTMLElement>(attribute === 'tag' ? value : `[${attribute}="${value}"]`);
  const element = [...all].filter((one) => !one.closest(LEAVES))[Number(place)];
  if (!element) throw new Error(`there is no ${name}`);
  return element;
};

const KEY_CODES: Record<string, number> = { ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40 };
const keyDown = (key: string) => new KeyboardEvent('keydown', {
  key, code: key === ' ' ? 'Space' : key, keyCode: KEY_CODES[key] ?? 0, bubbles: true, cancelable: true,
});

const given = (files: GivenFile[]) => {
  const transfer = new DataTransfer();
  for (const { name, type, text = '', data, size } of files) {
    const content = data ? Uint8Array.from(atob(data), (letter) => letter.charCodeAt(0)) : size ? new Uint8Array(size) : text;
    transfer.items.add(new File([content], name, { type }));
  }
  return transfer;
};
const drag = (name: string, what: string, files: GivenFile[]) => find(name).dispatchEvent(new DragEvent(what, { dataTransfer: given(files), bubbles: true, cancelable: true }));

/** Where the mouse went down. */
let pressedAt = { x: 0, y: 0 };
const mouse = (target: EventTarget, what: 'down' | 'move' | 'up', x = 0, y = 0) => {
  const at = { clientX: pressedAt.x + x, clientY: pressedAt.y + y, buttons: what === 'up' ? 0 : 1, bubbles: true, cancelable: true };
  target.dispatchEvent(new PointerEvent(`pointer${what}`, { ...at, pointerId: 1, isPrimary: true }));
  target.dispatchEvent(new MouseEvent(`mouse${what}`, at));
};

/** React listens to the first of these, and Dioxus to the second on each element around it. */
const cross = (target: HTMLElement, over: string, enter: string) => {
  target.dispatchEvent(new MouseEvent(over, { bubbles: true, cancelable: true }));
  for (let around: HTMLElement | null = target; around; around = around.parentElement) around.dispatchEvent(new MouseEvent(enter));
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
  if ('click' in step) {
    const clicked = find(step.click);
    // 0.74.0 closes a picture on the click, and the port on a press and a release, as the desktop app does since.
    if (step.click === 'attachment-preview-overlay') {
      for (const what of ['mousedown', 'mouseup']) clicked.dispatchEvent(new MouseEvent(what, { bubbles: true, cancelable: true }));
    }
    clicked.click();
  }
  else if ('doubleClick' in step) find(step.doubleClick).dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
  else if ('contextMenu' in step) {
    const { x, y, width, height } = find(step.contextMenu).getBoundingClientRect();
    find(step.contextMenu).dispatchEvent(new MouseEvent('contextmenu', { clientX: Math.round(x + width / 2), clientY: Math.round(y + height / 2), bubbles: true, cancelable: true }));
  }
  else if ('clickText' in step) {
    // A menu that fades out still has its buttons, and nobody clicks those.
    const [text, place = '0'] = step.clickText.split('@');
    const button = [...document.querySelectorAll('button')].filter((one) => one.textContent === text && !one.closest(LEAVES))[Number(place)];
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
    find(step.key[0]).dispatchEvent(keyDown(step.key[1]));
  } else if ('blur' in step) {
    // A window that is not in front moves its focus and tells nobody.
    find(step.blur).dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  } else if ('answer' in step) stage.answer(step.answer[0], JSON.stringify(step.answer[1]));
  else if ('refuse' in step) stage.refuse(step.refuse[0], step.refuse[1]);
  else if ('press' in step) (step.press === 'page' ? document.body : find(step.press)).dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }));
  else if ('keyOnPage' in step) (document.activeElement ?? document.body).dispatchEvent(keyDown(step.keyOnPage));
  else if ('focus' in step) {
    window.dispatchEvent(keyDown('Tab'));
    find(step.focus).focus();
  } else if ('down' in step) {
    const { x, y, width, height } = find(step.down).getBoundingClientRect();
    pressedAt = { x: x + width / 2, y: y + height / 2 };
    mouse(find(step.down), 'down');
  } else if ('submit' in step) document.querySelector('form')?.requestSubmit();
  else if ('ctrl' in step) {
    const letter = step.ctrl.toUpperCase();
    (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', {
      key: step.ctrl, code: `Key${letter}`, ctrlKey: true, shiftKey: step.ctrl === letter, bubbles: true, cancelable: true,
    }));
  } else if ('dragOver' in step) drag(step.dragOver, 'dragover', []);
  else if ('dragLeave' in step) drag(step.dragLeave, 'dragleave', []);
  else if ('drop' in step) drag(step.drop[0], 'drop', step.drop[1]);
  else if ('paste' in step) find(step.paste[0]).dispatchEvent(new ClipboardEvent('paste', { clipboardData: given(step.paste[1]), bubbles: true, cancelable: true }));
  else if ('pasteText' in step) {
    const transfer = new DataTransfer();
    transfer.setData('text', step.pasteText[1]);
    find(step.pasteText[0]).dispatchEvent(new ClipboardEvent('paste', { clipboardData: transfer, bubbles: true, cancelable: true }));
  } else if ('hover' in step) cross(find(step.hover), 'mouseover', 'mouseenter');
  else if ('leave' in step) cross(find(step.leave), 'mouseout', 'mouseleave');
  else if ('moveTo' in step) mouse(document.body, 'move', ...step.moveTo);
  else if ('up' in step) mouse(document.body, 'up');
  else if ('remove' in step) stage.show('null');
};

/** Takes every fade to its end, and a wheel that turns to its start. */
const still = async () => {
  let fades = false;
  for (const animation of document.getAnimations()) {
    if (animation.effect?.getComputedTiming().endTime === Infinity) {
      animation.pause();
      animation.currentTime = 0;
    } else {
      fades ||= animation instanceof CSSAnimation;
      animation.finish();
    }
  }
  // The page hears that a fade has ended when it draws next. Until then what is fixed in it stands elsewhere.
  if (fades) {
    await new Promise((resolve) => { requestAnimationFrame(resolve); });
    await settle();
  }
};

const STYLES = ['color', 'backgroundColor', 'borderTopColor', 'borderTopWidth', 'fontSize', 'fontWeight', 'fontFamily', 'lineHeight', 'opacity', 'cursor', 'display', 'overflowX'] as const;

const look = async (stage: Stage, withBoxes: boolean): Promise<Seen> => {
  if (withBoxes) await still();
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
  const focused = document.activeElement === document.body ? null : document.activeElement;
  const focus = focused?.getAttribute('data-testid') ?? focused?.getAttribute('aria-label') ?? focused?.tagName.toLowerCase() ?? null;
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
      const steps = [await look(stage, withBoxes)];
      for (const step of walk.steps) {
        act(stage, step);
        if ('frame' in step) await new Promise((resolve) => { requestAnimationFrame(resolve); });
        await settle();
        steps.push(await look(stage, withBoxes));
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
