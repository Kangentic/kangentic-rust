/**
 * Plays recorded scenes in the page that imports it, the original's or the port's, and says how each step looks. In
 * the page: `(await import('http://localhost:5248/crates/renderer/components/dialogs/task-detail/window/examples/original/compare.ts')).playAll()`.
 *
 * `playAll` leaves one short sum for each step in `window.looks`, because all the looks together are too large.
 * `lookAt` gives one step whole, as `scripts/port-trials/board-layout.js` writes it.
 */
interface Stage { begin: (index: number) => unknown; act: (step: string) => void; cases: () => string }
type Step = [string, ...unknown[]];
type Styles = Record<string, string>;
type Look = { size: number[]; body: Styles; elements: { tag: string; class: string; box: number[]; style: Styles }[] };
const page = window as unknown as Window & { stage: Stage; layoutRoot: string; looks: { sums: string[][]; done: boolean; errors: string[] } };

import layout from '../../../../../../../../scripts/port-trials/board-layout.js?raw';
let readLayout = layout;
for (const line of [
  // A page nobody looks at draws once a second. A box is right without a drawing.
  /^ *await new Promise.*requestAnimationFrame.*$/m,
  // It takes the web demo's fonts away by their text, and here that is all of the original's `index.css`.
  /^.*style\.remove\(\);$/m,
]) {
  const without = readLayout.replace(line, '');
  if (without === readLayout) throw new Error(`board-layout.js has no ${line.source}`);
  readLayout = without;
}

const still = document.createElement('style');
still.textContent = '*, *::before, *::after { animation: none !important; transition: none !important; }';
document.head.append(still);

// A page nobody looks at gets one frame a second, and a step that waits for one would be looked at too early.
window.requestAnimationFrame = (run) => window.setTimeout(() => { run(performance.now()); }, 16);
window.cancelAnimationFrame = (frame) => { window.clearTimeout(frame); };

const pause = (milliseconds: number) => new Promise((resolve) => { setTimeout(resolve, milliseconds); });

/** As `draw.tsx` of the recorder names an element. */
function find(name: string, at = 0): HTMLElement {
  const isCalled = (element: HTMLElement) => element.dataset.testid === name || element.getAttribute('aria-label') === name || (name.startsWith('data-') && element.hasAttribute(name)) || `<${element.localName}` === name
    || (name.startsWith('"') && [...element.childNodes].some((child) => child.nodeType === Node.TEXT_NODE && child.nodeValue === name.slice(1)));
  const element = [...document.body.querySelectorAll<HTMLElement>('*')].filter(isCalled)[at];
  if (!element) throw new Error(`nothing is called ${name}`);
  return element;
}

async function play([name, ...values]: Step): Promise<void> {
  const target = values[0] as string;
  const mouse = { bubbles: true, cancelable: true, button: 0 };
  if (name === 'wait') {
    await pause(values[0] as unknown as number);
  } else if (name === 'click') {
    const { at, ...keys } = (values[1] ?? {}) as { at?: number };
    find(target, at).dispatchEvent(new MouseEvent('click', { ...mouse, ...keys }));
  } else if (name === 'press') {
    find(target).dispatchEvent(new MouseEvent('mousedown', mouse));
  } else if (name === 'enter') {
    const element = find(target, values[1] as number | undefined);
    // React makes its `mouseenter` of the first one.
    element.dispatchEvent(new MouseEvent('mouseover', mouse));
    element.dispatchEvent(new MouseEvent('mouseenter', { ...mouse, bubbles: false }));
  } else if (name === 'key') {
    find(target).dispatchEvent(new KeyboardEvent('keydown', { key: values[1] as string, bubbles: true, cancelable: true }));
  } else if (name === 'drag') {
    const kind = { over: 'dragover', leave: 'dragleave', drop: 'drop' }[values[1] as string] as string;
    find(target).dispatchEvent(new DragEvent(kind, { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() }));
  } else if (name === 'ended') {
    find(target).dispatchEvent(new AnimationEvent('animationend', { bubbles: true }));
  } else if (name === 'type') {
    const field = find(target) as HTMLInputElement;
    const kind = field.localName === 'textarea' ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(kind.prototype, 'value')?.set?.call(field, values[1]);
    field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  } else {
    page.stage.act(JSON.stringify([name, ...values]));
  }
}

/** Without what draws nothing: the variables behind the styles, of which each page declares others, and its language. */
function shown(styles: Styles): Styles {
  return Object.fromEntries(Object.entries(styles).filter(([name]) => !name.startsWith('--') && name !== '-webkit-locale'));
}

/** The scene, and then each thing a portal put at the end of the page. */
async function look(): Promise<Look[]> {
  const isPart = (element: Element) => !['script', 'style', 'link'].includes(element.localName) && !/^(root|main|__dx-toast)$/.test(element.id);
  const main = document.querySelector('main') as HTMLElement;
  // The port's portals stand beside the scene, and it has an element with no box around a dialog.
  const beside = [...(main.parentElement as HTMLElement).children].filter((element) => element !== main);
  const outer = [...document.body.children, ...beside].filter(isPart).flatMap((element) => (element.className === 'contents' ? [...element.children] : [element]));
  const parts = [main, ...outer];
  const looks: Look[] = [];
  for (const [index, part] of parts.entries()) {
    part.dataset.look = String(index);
    page.layoutRoot = `[data-look="${index}"]`;
    const seen = JSON.parse(await (0, eval)(readLayout) as string) as Look;
    for (const element of seen.elements) {
      element.class = element.class.split(/\s+/).filter(Boolean).join(' ');
      element.style = shown(element.style);
    }
    // Boxes are measured from the part, so where it is itself is said apart.
    const { left, top } = part.getBoundingClientRect();
    looks.push({ ...seen, body: shown(seen.body), size: [...seen.size, Math.round(left * 100) / 100, Math.round(top * 100) / 100] });
  }
  return looks;
}

const settled = async () => { for (let turn = 0; turn < 6; turn += 1) await pause(4); };

function sum(text: string): string {
  let hash = 0xcbf29ce484222325n;
  for (let index = 0; index < text.length; index += 1) hash = BigInt.asUintN(64, (hash ^ BigInt(text.charCodeAt(index))) * 0x100000001b3n);
  return hash.toString(16);
}

const cases = () => JSON.parse(page.stage.cases()) as Step[][];

/** With a rest of over a second after each step, a page nobody looks at has drawn before each look. */
export async function playAll(from = 0, to = cases().length, rest = 0): Promise<void> {
  page.looks = { sums: [], done: false, errors: [] };
  for (const [index, steps] of cases().entries()) {
    if (index < from || index >= to) continue;
    const sums: string[] = [];
    page.looks.sums[index] = sums;
    try {
      await page.stage.begin(index);
      await settled();
      for (const step of steps) {
        await play(step);
        await settled();
        if (rest) await pause(rest);
        const looks = await look();
        sums.push(`${looks.map(({ elements }) => elements.length).join('+')} ${sum(JSON.stringify(looks))}`);
      }
    } catch (error) {
      page.looks.errors.push(`case ${index}, step ${sums.length} ${JSON.stringify(steps[sums.length])?.slice(0, 80)}: ${String(error)}`);
    }
  }
  page.looks.done = true;
}

/** How a scene looks after one of its steps. */
export async function lookAt(index: number, step: number): Promise<Look[]> {
  await page.stage.begin(index);
  await settled();
  let looks: Look[] = [];
  // Looks after each step, as `playAll` does: reading a box makes the browser lay out what it would have put off.
  for (const one of cases()[index].slice(0, step + 1)) {
    await play(one);
    await settled();
    looks = await look();
  }
  return looks;
}
