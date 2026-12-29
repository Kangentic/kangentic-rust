/** What the tests of the canvas do and ask, on the library's page and on ours. */
import type { Page } from 'playwright/test';

/** Two frames, so that all of what was asked for is drawn. While the time is held there are none, and a moment is enough. */
export async function settle(page: Page) {
  const isHeld = await page.evaluate(() => {
    if (document.documentElement.dataset.held) return true;
    return new Promise<boolean>((done) => { requestAnimationFrame(() => requestAnimationFrame(() => done(false))); });
  });
  if (isHeld) await page.waitForTimeout(50);
}

/** Stops the time of the page. From now on only `pass` moves it, so a glide has the same frames on both pages. */
export async function holdTime(page: Page) {
  await page.clock.install({ time: 0 });
  await page.reload();
  await page.locator('html[data-started=yes]').waitFor();
  await page.locator('#stage[data-ready=true]').waitFor();
  await page.waitForTimeout(100);
  await page.clock.pauseAt(60_000);
  await page.evaluate(() => { document.documentElement.dataset.held = 'yes'; });
}

/** Lets so many frames go by, and what each of them draws be drawn. */
export async function pass(page: Page, frames = 1) {
  for (let frame = 0; frame < frames; frame += 1) {
    await page.clock.runFor(16);
    await page.evaluate(() => new Promise<void>((done) => { const { port1, port2 } = new MessageChannel(); port1.onmessage = () => done(); port2.postMessage(0); }));
  }
}

/** Presses hidden buttons by script, which works while the mouse is held. */
export async function press(page: Page, ...names: string[]) {
  await settle(page);
  for (const name of names) {
    await page.evaluate((id) => document.getElementById(id)?.click(), name);
    await settle(page);
  }
}

/** What the canvas told the page since the last time, in words and numbers. */
export const told = (page: Page) => page.evaluate(() => {
  const { dataset } = document.documentElement;
  const lines = (dataset.told ?? '').split('\n').filter(Boolean);
  dataset.told = '';
  return lines.map((line) => line.split(' ').map((word) => (word !== '' && Number.isFinite(Number(word)) ? Number(word) : word)));
});

/** Where the canvas, its cards, its lines and its dots are, what they look like, and what it told. */
export async function seen(page: Page) {
  await settle(page);
  return { ...await drawn(page), told: await told(page) };
}

export const drawn = (page: Page) => page.evaluate(() => {
  const numbers = (text: string | null | undefined) => text?.match(/-?\d+(\.\d+)?(e[-+]?\d+)?/g)?.map(Number) ?? null;
  const find = (selector: string) => document.querySelector(selector);
  const look = (element: Element | null | undefined) => element && [...element.classList].filter((name) => !name.startsWith('react-flow__') && !name.startsWith('xyflow__')).join(' ');
  const dots = find('.react-flow__background pattern');
  const link = find('#link')?.getAttribute('data-link');
  return {
    // As the browser understood it, which has six digits on both pages.
    view: numbers((find('.react-flow__viewport') as HTMLElement | null)?.style.transform),
    pane: look(find('.react-flow__pane')) ?? null,
    cards: [...document.querySelectorAll<HTMLElement>('.react-flow__node')].map((card) => [
      card.dataset.id, look(card), ...numbers(card.style.transform) ?? [], card.offsetWidth, card.offsetHeight, card.style.zIndex, card.style.visibility,
    ]),
    lines: [...document.querySelectorAll('.react-flow__edge')].map((line) => [line.getAttribute('data-id'), look(line), numbers(line.querySelector('path')?.getAttribute('d'))]),
    dots: dots && ['x', 'y', 'width', 'height', 'patternTransform'].map((name) => numbers(dots.getAttribute(name))).concat([numbers(dots.firstElementChild?.getAttribute('r'))]),
    link: link ? JSON.parse(link) as unknown : null,
    drawing: [...document.querySelectorAll('.react-flow__connection, .react-flow__connection *')].map((part) => [part.tagName, look(part), numbers(part.getAttribute('d')), numbers(part.getAttribute('cx')), numbers(part.getAttribute('cy'))]),
    ports: [...document.querySelectorAll<HTMLElement>('.react-flow__handle')].filter((port) => /connecting|valid/.test(port.className)).map((port) => [port.dataset.id, look(port)]),
    linking: (find('#stage') as HTMLElement | null)?.dataset.linking ?? null,
    ready: (find('#stage') as HTMLElement | null)?.dataset.ready ?? null,
    said: find('#react-flow__aria-live-1')?.textContent ?? null,
    focus: document.activeElement?.getAttribute('data-id') ?? document.activeElement?.tagName ?? null,
  };
});

/** All elements of the canvas with their attributes and texts. The order of the attributes does not count, nor does that of the styles. */
export const markup = (page: Page) => page.evaluate(() => {
  const read = (element: Element): unknown => ({
    tag: element.tagName,
    ...Object.fromEntries([...element.attributes].filter(({ name }) => name !== 'data-dioxus-id').map(({ name, value }): [string, unknown] => [name, name === 'style'
      ? Object.fromEntries([...(element as HTMLElement).style].map((property) => [property, (element as HTMLElement).style.getPropertyValue(property)]).sort())
      : name === 'class' ? value.split(/\s+/).filter(Boolean).join(' ') : value]).sort(([one], [other]) => (one < other ? -1 : 1))),
    inside: [...element.childNodes].filter((node) => node.nodeType === 1 || (node.nodeType === 3 && node.textContent)).map((node) => (node.nodeType === 1 ? read(node as Element) : node.textContent)),
  });
  const canvas = document.querySelector('.react-flow');
  return canvas && read(canvas);
});

export async function placeOf(page: Page, selector: string, [right, down]: [number, number] = [0.5, 0.5]) {
  const box = await page.locator(selector).first().boundingBox();
  if (!box) throw new Error(`${selector} has no box`);
  return { x: box.x + box.width * right, y: box.y + box.height * down };
}

export const CARD = (id: string) => `.react-flow__node[data-id="${id}"]`;
export const WAY_OUT = (id: string) => `${CARD(id)} .way-out`;
/** Empty canvas, whatever the three cards do. */
export const EMPTY = { x: 500, y: 620 };

/** Puts the mouse so many pixels from the corner of a card and holds it down there. */
export async function hold(page: Page, id: string, options?: { button?: 'left' | 'middle' | 'right' }) {
  const { x, y } = await placeOf(page, CARD(id), [0, 0]);
  await page.mouse.move(x + 40, y + 12);
  await page.mouse.down(options);
  return { x: x + 40, y: y + 12 };
}
