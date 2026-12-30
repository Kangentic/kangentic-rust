/** What the page tests of the drag do and look at. Both pages draw a scene of `examples/scenes.json`. */
import type { Page } from 'playwright/test';

/**
 * Opens a scene. Nothing slides in it unless the test asks for that, so a place can be read as soon as it is written. The slide home
 * after a drop is an animation, and always runs.
 */
export async function open(page: Page, scene: string, slides = false): Promise<void> {
  if (!slides) await page.addStyleTag({ content: '* { transition: none !important; }' });
  await page.selectOption('#scene', scene);
  await settled(page);
}

/** Tells the page a change, such as `remove b`. A pointer may be down meanwhile. */
export async function tell(page: Page, line: string): Promise<void> {
  await page.evaluate((text) => {
    const input = document.getElementById('tell') as HTMLInputElement;
    input.value = text;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  }, line);
  await settled(page);
}

/** All there is to see of the lists, the copy under the pointer, the scroll, the keyboard and the texts. */
export const seen = (page: Page) => page.evaluate(() => {
  const box = (element: Element) => { const { left, top, width, height } = element.getBoundingClientRect(); return { left, top, width, height }; };
  const isCopy = (element: HTMLElement) => element.style.position === 'fixed' && element.style.touchAction === 'none';
  const copies = [...document.querySelectorAll<HTMLElement>('.frame div')].filter(isCopy);
  const active = document.activeElement;
  return {
    items: [...document.querySelectorAll<HTMLElement>('.frame [data-id]')].filter((item) => !copies.some((copy) => copy.contains(item))).map((item) => ({
      id: item.dataset.id, ...box(item), transform: item.style.transform, opacity: item.style.opacity, isOver: item.dataset.over,
      isPressed: Boolean(item.matches('[aria-pressed=true]') || item.querySelector(':scope > .grip[aria-pressed=true], :scope > .head > .grip[aria-pressed=true]')),
    })),
    lists: [...document.querySelectorAll<HTMLElement>('.frame [data-list]')].map((list) => ({ id: list.dataset.list, isOver: list.dataset.over ?? null, left: list.scrollLeft, top: list.scrollTop })),
    copies: copies.map((copy) => ({ ...box(copy), transform: copy.style.transform, inside: [...copy.children].map((child) => ({ is: child.tagName, text: child.textContent, ...box(child) })) })),
    frame: { left: document.querySelector('.frame')?.scrollLeft ?? null, top: document.querySelector('.frame')?.scrollTop ?? null },
    page: { left: window.scrollX, top: window.scrollY },
    keyboard: active && { is: active.tagName, on: active.closest<HTMLElement>('[data-id]')?.dataset.id ?? null },
    said: document.querySelector('.frame [role=status]')?.textContent ?? null,
  };
});

/** Waits until nothing has moved for some frames. The timers of both sides that change what is seen are 25 ms or an animation. */
export const settled = (page: Page) => page.evaluate(() => new Promise<void>((resolve) => {
  const look = () => [...document.querySelectorAll<HTMLElement>('.frame, .frame *')].map((element) => {
    const { left, top, width, height } = element.getBoundingClientRect();
    return `${left} ${top} ${width} ${height} ${element.scrollTop} ${element.scrollLeft} ${element.getAttribute('style') ?? ''}`;
  }).join('\n');
  let [before, since] = [look(), performance.now()];
  const next = () => {
    const now = look();
    const isMoving = document.getAnimations().some(({ playState }) => playState === 'running');
    if (now !== before || isMoving) [before, since] = [now, performance.now()];
    if (performance.now() - since > 70) resolve();
    else requestAnimationFrame(next);
  };
  requestAnimationFrame(next);
}));

/** The next animation that the page starts stands still from its first moment, until a test ends it. */
export const holdNextSlide = (page: Page) => page.evaluate(() => {
  const { animate } = Element.prototype;
  Element.prototype.animate = function (...given) {
    Element.prototype.animate = animate;
    const slide = animate.apply(this, given);
    slide.pause();
    return slide;
  };
});

/** What the page was told since the last call: each start, change of target and end in full, and the last of each run of moves. */
export const heard = (page: Page) => page.evaluate(() => {
  const { heard: news } = window as unknown as { heard: unknown[] };
  return news.splice(0);
});

/**
 * The last of it. While a list scrolls by itself, the clock decides what is told on the way. It also decides whether the target changes
 * with the last step or with one before, so whether that news is a move or a new target is left out. What the target is stays in.
 */
export const lastHeard = async (page: Page) => {
  const last = (await heard(page)).at(-1) as { news: string } | undefined;
  if (!last) return null;
  return ['move', 'over'].includes(last.news) ? { ...last, news: 'move or over' } : last;
};

/** What the page's modifier was asked last. */
export const asked = (page: Page) => page.evaluate(() => (window as unknown as { asked?: unknown }).asked ?? null);

const itemOf = (page: Page, id: string) => page.locator(`.frame [data-id="${id}"]`).first();

/** The place to press an item at: its grip when it has one. */
export async function pressPoint(page: Page, id: string): Promise<{ x: number; y: number }> {
  const item = itemOf(page, id);
  const grip = item.locator(':scope > .grip, :scope > .head > .grip');
  const box = await ((await grip.count()) > 0 ? grip : item).boundingBox();
  if (!box) throw new Error(`${id} is nowhere`);
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Where the mouse is of each page, because Playwright does not tell. */
const mice = new WeakMap<Page, { x: number; y: number }>();

export async function moveTo(page: Page, x: number, y: number): Promise<void> {
  mice.set(page, { x, y });
  await page.mouse.move(x, y);
}

/** Presses an item and moves so far that it is a drag. That move itself takes the item nowhere. */
export async function grab(page: Page, id: string): Promise<void> {
  const { x, y } = await pressPoint(page, id);
  await moveTo(page, x, y);
  await page.mouse.down();
  await moveTo(page, x + 6, y);
  await settled(page);
}

/** Moves the mouse by so many pixels, and waits for what comes of it. */
export async function pull(page: Page, x: number, y: number): Promise<void> {
  const from = mice.get(page) ?? { x: 0, y: 0 };
  await moveTo(page, from.x + x, from.y + y);
  await settled(page);
}

export async function drop(page: Page): Promise<void> {
  await page.mouse.up();
  await settled(page);
}

/** Goes to an item with the Tab key, as a person without a mouse does. */
export async function reach(page: Page, id: string): Promise<void> {
  await page.locator('#tell').focus();
  for (let press = 0; press < 30; press += 1) {
    await page.keyboard.press('Tab');
    const at = await page.evaluate(() => {
      const active = document.activeElement;
      return active?.getAttribute('role') === 'button' ? (active.closest<HTMLElement>('[data-id]')?.dataset.id ?? null) : null;
    });
    if (at === id) return;
  }
  throw new Error(`the Tab key does not reach ${id}`);
}

export async function press(page: Page, ...keys: string[]): Promise<void> {
  for (const key of keys) {
    await page.keyboard.press(key);
    await settled(page);
  }
}
