/** Lists, frames and pages that scroll while something is held, and what a screen's modifier is asked. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { asked, drop, grab, lastHeard, moveTo, open, press, pull, reach, seen, settled } from './steps';

const wheel = async (page: Page, x: number, y: number) => {
  await page.mouse.wheel(x, y);
  await settled(page);
};
const scrollOf = async (page: Page) => { const { lists, frame, page: window } = await seen(page); return { lists, frame, window }; };

/**
 * Where all is after a list scrolled as far as it goes. With no copy, and nothing that holds it back, the item makes its list longer the
 * further it is scrolled, so that never ends.
 */
for (const scene of ['edges', 'edges, held back', 'scrolling with copy', 'no scroll']) {
  test(`"${scene}": a held item at the edge of its list`, async ({ page, same }) => {
    await open(page, scene);
    await grab(page, 'b');
    await pull(page, 0, 105);
    same('at the lower edge', [await seen(page), await lastHeard(page)]);
    await pull(page, 0, -140);
    same('at the upper edge', [await seen(page), await lastHeard(page)]);
    await pull(page, 0, 70);
    same('in the middle', await seen(page));
    await drop(page);
    same('dropped', [await seen(page), await lastHeard(page)]);
  });
}

test('a list that runs across scrolls at its sides', async ({ page, same }) => {
  await open(page, 'wide scroller');
  await grab(page, 'b');
  await pull(page, 140, 0);
  same('at the right', await seen(page));
  await pull(page, -250, 0);
  same('at the left', await seen(page));
  await drop(page);
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('a held item goes on over its list when the wheel scrolls', async ({ page, same }) => {
  await open(page, 'scrolling');
  await grab(page, 'b');
  await pull(page, 0, 20);
  await wheel(page, 0, 30);
  same('once', [await seen(page), await lastHeard(page)]);
  await wheel(page, 0, 60);
  same('twice', [await seen(page), await lastHeard(page)]);
  await pull(page, 0, 5);
  same('moved', [await seen(page), await lastHeard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('a scroller in a scroller', async ({ page, same }) => {
  await open(page, 'scroller in scroller');
  await grab(page, 'c');
  await pull(page, 0, 130);
  same('the outer one goes first', await scrollOf(page));
  await pull(page, 180, -60);
  same('over the other list', [await seen(page), await lastHeard(page)]);
  await pull(page, -180, 0);
  same('and back', [await seen(page), await lastHeard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('the page itself scrolls', async ({ page, same }) => {
  await open(page, 'long page');
  await grab(page, 'c');
  await pull(page, 0, 70);
  same('to its end', [await seen(page), await lastHeard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('a fixed frame is where scrolling ends', async ({ page, same }) => {
  await open(page, 'fixed frame');
  await grab(page, 'a');
  await pull(page, 0, 160);
  same('its edge', [await seen(page), await lastHeard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('a page behind a fixed frame does not scroll with it', async ({ page, same }) => {
  await page.addStyleTag({ content: 'body { height: 3000px; }' });
  await open(page, 'fixed frame asks');
  await grab(page, 'a');
  same('at the start', await asked(page));
  await pull(page, 0, 150);
  same('at the edge of the window', [await seen(page), await asked(page)]);
  await drop(page);
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('the arrow keys scroll a list with its item', async ({ page, same }) => {
  await open(page, 'scrolling');
  await reach(page, 'b');
  await press(page, 'Space');
  for (let step = 1; step < 10; step += 1) {
    await press(page, 'ArrowDown');
    same(`down ${step}`, await seen(page));
  }
  for (let step = 1; step < 5; step += 1) {
    await press(page, 'ArrowUp');
    same(`up ${step}`, await seen(page));
  }
  await press(page, 'Space');
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('the arrow keys scroll a list of unlike items to its very end', async ({ page, same }) => {
  await open(page, 'uneven');
  await reach(page, 'b');
  await press(page, 'Space');
  for (const [step, key] of [...Array<string>(9).fill('ArrowDown'), ...Array<string>(9).fill('ArrowUp')].entries()) {
    await press(page, key);
    same(`${step} ${key}`, await seen(page));
  }
  await press(page, 'Space');
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('the arrow keys go to a list that scrolls by itself', async ({ page, same }) => {
  await open(page, 'scroller in scroller');
  await reach(page, 'k');
  await press(page, 'Space');
  for (const [step, key] of ['ArrowDown', 'ArrowLeft', 'ArrowDown', 'ArrowDown', 'ArrowRight'].entries()) {
    await press(page, key);
    same(`${step} ${key}`, await seen(page));
  }
  await press(page, 'Space');
  same('dropped', [await seen(page), await lastHeard(page)]);
});

test('an item that is out of sight is shown before the keys pick it up', async ({ page, same }) => {
  await open(page, 'long page');
  await reach(page, 'j');
  await page.evaluate(() => window.scrollTo(0, 0));
  await settled(page);
  await press(page, 'Space');
  same('held', [await seen(page), await lastHeard(page)]);
  await press(page, 'ArrowDown', 'ArrowDown');
  same('moved', await seen(page));
  await press(page, 'Escape');
  same('cancelled', [await seen(page), await lastHeard(page)]);
});

const HELD_BACK = { upright: 200, 'in its group': 960, 'in its scroller': 960, 'in the window': 960 };
for (const [scene, far] of Object.entries(HELD_BACK)) {
  test(`"${scene}": what holds an item back`, async ({ page, same }) => {
    await open(page, scene);
    await grab(page, 'b');
    for (const [step, [x, y]] of [[20, 30], [0, far], [0, -far - 100]].entries()) {
      await pull(page, x, y);
      same(`after step ${step}`, [await seen(page), await asked(page)]);
    }
    await drop(page);
    same('dropped', [await seen(page), await lastHeard(page)]);
  });
}

test('a modifier is told where the scrollers and the item around are now', async ({ page, same }) => {
  await open(page, 'long page asks');
  await grab(page, 'b');
  same('at the start', await asked(page));
  await wheel(page, 0, 120);
  await pull(page, 0, 10);
  same('after a scroll of the page', [await asked(page), await seen(page)]);
  await drop(page);
});

test('a modifier is told of the item around when that changes', async ({ page, same }) => {
  await open(page, 'long page asks');
  await grab(page, 'b');
  await pull(page, 0, 10);
  same('before', await asked(page));
  const change = async (name: string, how: (list: HTMLElement) => void) => {
    await page.evaluate(`(${how.toString()})(document.querySelector('[data-id=b]').parentElement)`);
    await settled(page);
    await pull(page, 0, 10);
    same(name, await asked(page));
  };
  await change('another padding, which nobody hears of', (list) => { list.style.paddingBottom = '50px'; });
  await change('another height', (list) => { list.style.height = '900px'; });
  await change('something came above it', (list) => {
    const above = document.createElement('div');
    above.style.height = '30px';
    document.body.prepend(above);
  });
  await wheel(page, 0, 60);
  await pull(page, 0, 10);
  same('and then a scroll', await asked(page));
  await drop(page);
});

test('a pointer that rests at an edge scrolls again when it moves', async ({ page, same }) => {
  await open(page, 'edges');
  await grab(page, 'b');
  await pull(page, 0, 105);
  await wheel(page, 0, -400);
  await moveTo(page, 121, 190);
  await settled(page);
  same('scrolled again', await seen(page));
  await drop(page);
});
