/** Lists and items that change while something is held, and what is written to the items meanwhile. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { drop, grab, heard, moveTo, open, press, pressPoint, pull, reach, seen, settled, tell } from './steps';

const LINES: [string, string[]][] = [
  ['an item is added before it', ['add rows 0 z:40']],
  ['an item is added after it', ['add rows 4 z:70']],
  ['an item is removed', ['remove c']],
  ['the item it is over is removed', ['remove d']],
  ['an item gets another height', ['size a 90']],
  ['the held item gets another height', ['size b 90']],
  ['the item it is over gets another height', ['size d 20']],
  ['the held item moves in its list', ['move b rows 4']],
  ['another item gets another name', ['rename e y']],
  ['all moves down', ['above 50']],
  ['two changes come one after the other', ['add rows 0 z:40', 'remove a']],
];
for (const [name, lines] of LINES) {
  test(`${name} while one is held`, async ({ page, same }) => {
    await open(page, 'rows');
    await grab(page, 'b');
    await pull(page, 0, 100);
    for (const line of lines) {
      await tell(page, line);
      same(line, [await seen(page), await heard(page)]);
    }
    await pull(page, 0, 12);
    same('moved', [await seen(page), await heard(page)]);
    await drop(page);
    same('dropped', [await seen(page), await heard(page)]);
  });
}

test('the held item is renamed, and its new self is not held', async ({ page, same }) => {
  await open(page, 'rows');
  await grab(page, 'b');
  await pull(page, 0, 60);
  await tell(page, 'rename b y');
  same('renamed', await seen(page));
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('an item of a board goes to another column while it is held', async ({ page, same }) => {
  await open(page, 'board');
  await grab(page, 'a');
  await pull(page, 200, 20);
  await tell(page, 'move a doing 1');
  same('moved', [await seen(page), await heard(page)]);
  await pull(page, 0, 30);
  same('further', [await seen(page), await heard(page)]);
  await tell(page, 'close done');
  same('a column closes', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('an item that was renamed is picked up by its handle', async ({ page, same }) => {
  await open(page, 'rows');
  await tell(page, 'rename b y');
  await reach(page, 'y');
  await press(page, 'Space', 'ArrowDown');
  same('held', [await seen(page), await heard(page)]);
  await press(page, 'Space');
  same('dropped', [await seen(page), await heard(page)]);
});

test('something moves a held item that has a new element in another list', async ({ page, same }) => {
  await open(page, 'covers');
  await grab(page, 'a');
  await pull(page, 200, 20);
  await tell(page, 'move a right 1');
  await heard(page);
  // Not by the framework, so only who watches the page itself hears it.
  await page.evaluate(() => {
    const card = document.querySelector('.frame [data-id="a"]');
    card?.parentElement?.insertBefore(Object.assign(document.createElement('div'), { style: 'height: 30px; flex: none' }), card);
  });
  await settled(page);
  same('pushed down', [await seen(page), await heard(page)]);
  await page.evaluate(() => document.querySelector<HTMLElement>('.frame [data-id="a"]')?.style.setProperty('height', '80px'));
  await settled(page);
  same('taller', [await seen(page), await heard(page)]);
  await pull(page, 0, 30);
  same('moved', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

for (const scene of ['shifts at start', 'shifts in a scroller', 'shifts, and never scrolls', 'grows at start']) {
  test(`"${scene}": a page that changes when the drag begins`, async ({ page, same }) => {
    await open(page, scene);
    await grab(page, 'b');
    same('held', [await seen(page), await heard(page)]);
    await pull(page, 0, 50);
    same('moved', [await seen(page), await heard(page)]);
    await drop(page);
    same('dropped', [await seen(page), await heard(page)]);
  });
}

// Of one list alone. When two lists grow at once, the library forgets some of them, and which ones depends on the computer's speed.
test('two items of a list get another height in one moment', async ({ page, same }) => {
  await open(page, 'board');
  await grab(page, 'a');
  await pull(page, 0, 50);
  await page.evaluate(() => {
    for (const id of ['c', 'b']) document.querySelector<HTMLElement>(`.frame [data-id="${id}"]`)?.style.setProperty('height', '70px');
  });
  await settled(page);
  same('taller', [await seen(page), await heard(page)]);
  await pull(page, 0, 30);
  same('moved', [await seen(page), await heard(page)]);
  await pull(page, 200, 0);
  same('over the other list', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('the page closes the lists while one is held', async ({ page, same }) => {
  await open(page, 'copy');
  await grab(page, 'a');
  await pull(page, 0, 50);
  await page.evaluate(() => {
    const scene = document.getElementById('scene') as HTMLSelectElement;
    scene.value = '';
    scene.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await settled(page);
  await pull(page, 0, 20);
  await page.mouse.up();
  await settled(page);
  same('closed', await page.locator('.frame').count());
  await open(page, 'rows');
  await grab(page, 'b');
  await pull(page, 0, 60);
  same('the next one', await seen(page));
  await drop(page);
});

const transitions = (page: Page) => page.evaluate(() => [...document.querySelectorAll<HTMLElement>('.frame [data-id]')].map(({ dataset, style }) => [dataset.id, style.transition]));

test('the items slide while something is held, and not the one under the pointer', async ({ page, same }) => {
  await open(page, 'rows', true);
  same('at rest', await transitions(page));
  await grab(page, 'b');
  same('held by the mouse', await transitions(page));
  await pull(page, 0, 60);
  same('moved', [await transitions(page), await seen(page)]);
  await press(page, 'Escape');
  await page.mouse.up();
  await page.waitForTimeout(260);
  // The library leaves the transition on until the list is drawn again. Nothing moves meanwhile, so nobody sees it.
  same('cancelled', await seen(page));
  await reach(page, 'b');
  await press(page, 'Space');
  same('held by a key', await transitions(page));
  await press(page, 'ArrowDown', 'Space');
  same('dropped', await seen(page));
});

test('the items of a long list beside get their transition a few at a time, and all have it in the end', async ({ page, same }) => {
  await open(page, 'many', true);
  await grab(page, 'a');
  same('held', await transitions(page));
  await pull(page, 0, 40);
  await drop(page);
  same('dropped', await seen(page));
});

test('the items beside a copy slide with the held one', async ({ page, same }) => {
  await open(page, 'copy', true);
  await grab(page, 'b');
  same('held', await transitions(page));
  await pull(page, 0, 60);
  same('moved', [await transitions(page), await seen(page)]);
  await drop(page);
  same('dropped', await seen(page));
});

test('an item goes away between the press and the first move', async ({ page, same }) => {
  await open(page, 'rows');
  const { x, y } = await pressPoint(page, 'b');
  await moveTo(page, x, y);
  await page.mouse.down();
  await tell(page, 'remove b');
  await pull(page, 6, 0);
  await pull(page, 0, 60);
  same('moved', [await seen(page), await heard(page)]);
  await drop(page);
  same('let go', [await seen(page), await heard(page)]);
  await grab(page, 'c');
  await pull(page, 0, 60);
  same('the next one is held', await seen(page));
  await drop(page);
  same('it is dropped', [await seen(page), await heard(page)]);
});

test('a second pointer on another item takes nothing', async ({ page, same }) => {
  await open(page, 'rows');
  const pen = () => page.evaluate(() => {
    const item = document.querySelector('.frame [data-id=d]') as HTMLElement;
    const { left, top } = item.getBoundingClientRect();
    item.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, isPrimary: true, pointerType: 'pen', pointerId: 9, clientX: left + 5, clientY: top + 5 }));
  });
  const { x, y } = await pressPoint(page, 'a');
  await moveTo(page, x, y);
  await page.mouse.down();
  await pen();
  await pull(page, 6, 0);
  await pen();
  await pull(page, 0, 60);
  same('the first is held', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

/**
 * All but the news. The library tells no end of a drag it has not drawn yet, so its screen hears of a start and then nothing. Ours
 * tells every end, on purpose.
 */
const seenAlone = async (page: Page) => {
  await heard(page);
  const { said: _said, ...rest } = await seen(page);
  return rest;
};

for (const scene of ['rows', 'copy']) {
  test(`"${scene}": all of a drag comes before the screen has drawn once`, async ({ page, same }) => {
    await open(page, scene);
    await page.evaluate(() => {
      const item = document.querySelector('.frame [data-id=b]') as HTMLElement;
      const { left, top } = item.getBoundingClientRect();
      const tell = (target: EventTarget, name: string, by: number) => target.dispatchEvent(
        new PointerEvent(name, { bubbles: true, cancelable: true, isPrimary: true, pointerId: 1, clientX: left + 5, clientY: top + 5 + by }),
      );
      tell(item, 'pointerdown', 0);
      tell(document, 'pointermove', 10);
      tell(document, 'pointerup', 10);
    });
    await settled(page);
    same('settled', await seenAlone(page));
    await grab(page, 'c');
    await pull(page, 0, 60);
    same('the next one is held', await seen(page));
    await drop(page);
    same('it is dropped', [await seen(page), await heard(page)]);
  });
}

test('a key lets go of an item before the screen has drawn once', async ({ page, same }) => {
  await open(page, 'rows');
  await reach(page, 'b');
  await page.evaluate(() => {
    const item = document.activeElement as HTMLElement;
    const tell = (code: string) => item.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, code }));
    tell('Space');
    window.dispatchEvent(new Event('resize'));
  });
  await settled(page);
  // The library forgets a listener here that drops the next item at once. Ours does not, so nothing more is compared.
  same('settled', await seenAlone(page));
});
