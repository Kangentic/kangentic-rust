/** How a drag ends: what slides where, and what is no longer there. Then what comes so fast that the screen has not drawn in between. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { drop, grab, heard, open, press, pull, reach, seen, settled, tell } from './steps';

/** From here on, writes down where each item starts to slide from, and where to. */
const watchSlides = (page: Page) => page.evaluate(() => {
  const slides: Record<string, unknown[]> = {};
  const known = new Set<Animation>();
  Object.assign(window, { slides });
  const look = () => {
    for (const slide of document.getAnimations()) {
      if (!(slide instanceof CSSTransition) || slide.transitionProperty !== 'transform' || known.has(slide)) continue;
      known.add(slide);
      const { target } = slide.effect as KeyframeEffect;
      const id = (target as HTMLElement).dataset.id ?? 'the copy';
      (slides[id] ??= []).push((slide.effect as KeyframeEffect).getKeyframes().map(({ transform }) => transform));
    }
    requestAnimationFrame(look);
  };
  look();
});
const slides = (page: Page) => page.evaluate(() => (window as unknown as { slides: unknown }).slides);

for (const scene of ['rows', 'stays', 'is refused', 'is refused, and the page is read', 'is refused, one is added', 'goes elsewhere', 'goes with the drop']) {
  test(`"${scene}": what slides after a drop`, async ({ page, same }) => {
    await open(page, scene, true);
    await grab(page, 'a');
    await pull(page, 0, 60);
    await watchSlides(page);
    await drop(page);
    same('slid', await slides(page));
    same('dropped', [await seen(page), await heard(page)]);
  });
}

test('what slides after a cancel', async ({ page, same }) => {
  await open(page, 'rows', true);
  await grab(page, 'd');
  await pull(page, 0, -110);
  await watchSlides(page);
  await press(page, 'Escape');
  same('slid', await slides(page));
  same('cancelled', [await seen(page), await heard(page)]);
  await page.mouse.up();
});

test('an item that goes with its drop takes the keyboard along', async ({ page, same }) => {
  await open(page, 'goes with the drop');
  await reach(page, 'a');
  await press(page, 'Space', 'ArrowDown', 'Space');
  same('dropped', [await seen(page), await heard(page)]);
});

test('an item that goes away as soon as it is held', async ({ page, same }) => {
  await open(page, 'goes at start');
  await grab(page, 'b');
  same('held', [await seen(page), await heard(page)]);
  await pull(page, 0, 60);
  same('moved', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a copy with nothing to drop on', async ({ page, same }) => {
  await open(page, 'closed');
  await grab(page, 'a');
  same('held', [await seen(page), await heard(page)]);
  await pull(page, 0, 50);
  same('moved', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

for (const id of ['a', 'b']) {
  test(`the element of ${id === 'a' ? 'the held item' : 'the item it is over'} is taken out of the page by something else`, async ({ page, same }) => {
    await open(page, 'is refused');
    await grab(page, 'a');
    await pull(page, 0, 60);
    await page.evaluate((item) => document.querySelector(`.frame [data-id=${item}]`)?.remove(), id);
    await settled(page);
    same('gone', [await seen(page), await heard(page)]);
    await pull(page, 0, 40);
    same('moved', [await seen(page), await heard(page)]);
    await drop(page);
    same('dropped', [await seen(page), await heard(page)]);
  });
}

test('a list scrolls, the item is dropped and Escape is pressed, all in a moment', async ({ page, same }) => {
  await open(page, 'scrolling');
  await grab(page, 'b');
  await pull(page, 0, 60);
  await page.evaluate(async () => {
    document.querySelector('.list')?.dispatchEvent(new Event('scroll'));
    document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, isPrimary: true, pointerId: 1 }));
    // A browser never sends two events of a person in one task.
    await new Promise((resolve) => setTimeout(resolve));
    document.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, code: 'Escape' }));
  });
  await settled(page);
  same('dropped', [await seen(page), await heard(page)]);
  await page.mouse.up();
});

test('an item changes its height just before the drop', async ({ page, same }) => {
  await open(page, 'rows');
  await grab(page, 'b');
  await pull(page, 0, 60);
  await page.evaluate(async () => {
    const item = document.querySelector<HTMLElement>('.frame [data-id="d"]');
    if (!item) throw new Error('no item');
    const { offsetHeight } = item;
    // It hears of the new height right after the lists do, which read it only 25 ms later.
    const changed = new Promise<void>((resolve) => {
      const watch = new ResizeObserver(() => {
        if (item.offsetHeight === offsetHeight) return;
        watch.disconnect();
        document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, isPrimary: true, pointerId: 1 }));
        resolve();
      });
      watch.observe(item);
    });
    const input = document.getElementById('tell') as HTMLInputElement;
    input.value = 'size d 20';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await changed;
  });
  await settled(page);
  same('dropped', [await seen(page), await heard(page)]);
  await page.mouse.up();
});

test('the next item is picked up in the task of the drop, and then let go', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 60);
  await page.evaluate(() => {
    const next = document.querySelector('.frame [data-id=d]') as HTMLElement;
    const { left, top } = next.getBoundingClientRect();
    const tellAt = (target: EventTarget, name: string, by: number) => target.dispatchEvent(
      new PointerEvent(name, { bubbles: true, cancelable: true, isPrimary: true, pointerId: 1, clientX: left + 5 + by, clientY: top + 5 }),
    );
    tellAt(document, 'pointerup', 0);
    tellAt(next, 'pointerdown', 0);
    tellAt(document, 'pointermove', 6);
  });
  await settled(page);
  await press(page, 'Escape');
  // Which copy the library shows meanwhile depends on what it had drawn. In the end both agree.
  same('let go', await seen(page));
  await page.mouse.up();
});

test('the next item is picked up right after the drop', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 60);
  const at = (y: number) => page.evaluate(async (by) => {
    const tellAt = (target: EventTarget, name: string, move: number) => {
      const { left, top } = (document.querySelector('.frame [data-id=d]') as HTMLElement).getBoundingClientRect();
      target.dispatchEvent(new PointerEvent(name, { bubbles: true, cancelable: true, isPrimary: true, pointerId: 1, clientX: left + 5, clientY: top + 5 + move }));
    };
    tellAt(document, 'pointerup', 0);
    if (by === 0) return;
    // A browser never sends two events of a person in one task.
    await new Promise((resolve) => setTimeout(resolve));
    tellAt(document.querySelector('.frame [data-id=d]') as HTMLElement, 'pointerdown', 0);
    await new Promise((resolve) => setTimeout(resolve));
    tellAt(document, 'pointermove', by);
  }, y);
  await at(-10);
  await settled(page);
  same('the next one is held', await seen(page));
  await at(0);
  await settled(page);
  same('both are dropped', await seen(page));
  await page.mouse.up();
  await tell(page, 'above 10');
  same('a change after it', await seen(page));
});
