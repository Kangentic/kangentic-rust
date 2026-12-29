/** Sorting with the keyboard, where the keyboard goes after it, and all that lets go of a held item. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { drop, grab, heard, open, press, pull, reach, seen, settled, tell } from './steps';

test('a row goes down and up with the arrow keys', async ({ page, same }) => {
  await open(page, 'rows');
  await reach(page, 'b');
  await press(page, 'Space');
  same('held', await seen(page));
  for (const [step, key] of ['ArrowDown', 'ArrowDown', 'ArrowUp', 'ArrowRight', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'x'].entries()) {
    await press(page, key);
    same(`${step} ${key}`, await seen(page));
  }
  await press(page, 'Space');
  same('dropped', [await seen(page), await heard(page)]);
});

test('an item of a list that runs across goes left and right', async ({ page, same }) => {
  await open(page, 'across');
  await reach(page, 'b');
  await press(page, 'Enter', 'ArrowRight');
  same('to the right', await seen(page));
  await press(page, 'ArrowLeft', 'ArrowLeft');
  same('to the left', await seen(page));
  await press(page, 'Enter');
  same('dropped', [await seen(page), await heard(page)]);
});

test('a card goes to another column and a column to another place', async ({ page, same }) => {
  await open(page, 'board');
  await reach(page, 'b');
  await press(page, 'Space', 'ArrowRight');
  same('the card is in the next column', await seen(page));
  await press(page, 'ArrowDown');
  same('further down', await seen(page));
  await press(page, 'Tab');
  same('Tab drops it', [await seen(page), await heard(page)]);
  await reach(page, 'column:todo');
  await press(page, 'Space', 'ArrowRight');
  same('the column', await seen(page));
  await press(page, 'Space');
  same('it is dropped', [await seen(page), await heard(page)]);
});

test('only an item the Tab key went to is picked up', async ({ page, same }) => {
  await open(page, 'inner buttons');
  await page.locator('[data-id=c]').click();
  await press(page, 'Space', 'Enter');
  same('after a click', [await seen(page), await heard(page)]);
  await reach(page, 'a');
  await page.keyboard.press('Tab');
  await press(page, 'Space');
  same('on a button in it', [await seen(page), await heard(page)]);
  await reach(page, 'a');
  await press(page, 'KeyA');
  same('with another key', [await seen(page), await heard(page)]);
});

test('Space after a click does not scroll the list', async ({ page, same }) => {
  await open(page, 'scrolling');
  await page.locator('[data-id=c]').click();
  const stopped = (key: string) => page.evaluate((code) => {
    const event = new KeyboardEvent('keydown', { code, key: code, bubbles: true, cancelable: true });
    return !document.activeElement?.dispatchEvent(event);
  }, key);
  same('stopped', [await stopped('Space'), await stopped('Enter')]);
});

test('a list for the mouse alone is not picked up by a key', async ({ page, same }) => {
  await open(page, 'mouse only');
  await reach(page, 'a');
  await press(page, 'Space');
  same('after Space', [await seen(page), await heard(page)]);
  await grab(page, 'a');
  await pull(page, 0, 50);
  same('with the mouse', await seen(page));
  await drop(page);
});

test('the keyboard comes back to the row, or to the first thing in it that takes it', async ({ page, same }) => {
  await open(page, 'grips');
  await reach(page, 'a');
  // The button is before the grip in the row.
  await page.keyboard.press('Tab');
  same('on', await page.evaluate(() => document.activeElement?.className));
  await press(page, 'Space', 'ArrowDown', 'Space');
  await settled(page);
  same('after the drop', [await seen(page), await page.evaluate(() => document.activeElement?.outerHTML.slice(0, 30)), await heard(page)]);
});

const LETS_GO: Record<string, (page: Page) => Promise<unknown>> = {
  Escape: (page) => page.keyboard.press('Escape'),
  'a window of another size': (page) => page.setViewportSize({ width: 900, height: 650 }),
  'a page nobody sees': (page) => page.evaluate(() => document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))),
};
for (const [name, letGo] of Object.entries(LETS_GO)) {
  test(`${name} cancels a drag with the mouse and one with the keyboard`, async ({ page, same }) => {
    await open(page, 'rows');
    await grab(page, 'b');
    await pull(page, 0, 60);
    await letGo(page);
    await settled(page);
    same('the mouse let go', [await seen(page), await heard(page)]);
    await pull(page, 0, 60);
    same('a move after it', [await seen(page), await heard(page)]);
    await page.mouse.up();
    await page.setViewportSize({ width: 1000, height: 700 });
    await settled(page);
    await reach(page, 'b');
    await press(page, 'Space', 'ArrowDown');
    await letGo(page);
    await settled(page);
    same('the keyboard let go', [await seen(page), await heard(page)]);
  });
}

test('a pointer that is taken away cancels', async ({ page, same }) => {
  await open(page, 'rows');
  await grab(page, 'b');
  await pull(page, 0, 60);
  await page.evaluate(() => document.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true })));
  await settled(page);
  same('cancelled', [await seen(page), await heard(page)]);
  await page.mouse.up();
});

test('a press anywhere, or the keyboard elsewhere, cancels a drag with the keyboard', async ({ page, same }) => {
  await open(page, 'inner buttons');
  await reach(page, 'a');
  await press(page, 'Space', 'ArrowDown');
  await page.mouse.move(700, 500);
  await page.mouse.down();
  await settled(page);
  same('a press', [await seen(page), await heard(page)]);
  await page.mouse.up();
  await reach(page, 'a');
  await press(page, 'Space', 'ArrowDown');
  await page.evaluate(() => (document.querySelector('[data-id=a] button') as HTMLElement).focus());
  await settled(page);
  same('the keyboard on a button in it', [await seen(page), await heard(page)]);
  await page.evaluate(() => document.getElementById('tell')?.focus());
  await settled(page);
  same('the keyboard elsewhere', [await seen(page), await heard(page)]);
});

test('Escape with the keyboard nowhere cancels too, and closes nothing else while the item is there', async ({ page, same }) => {
  await open(page, 'rows');
  await page.evaluate(() => {
    document.addEventListener('keydown', ({ code }) => { document.body.dataset.keys = `${document.body.dataset.keys ?? ''}${code} `; });
  });
  const keys = () => page.evaluate(() => document.body.dataset.keys);
  await reach(page, 'b');
  await press(page, 'Space', 'ArrowDown', 'Escape');
  same('on the item', [await seen(page), await heard(page), await keys()]);
  await reach(page, 'b');
  await press(page, 'Space', 'ArrowDown');
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await press(page, 'Escape');
  same('nowhere', [await seen(page), await heard(page), await keys()]);
  await reach(page, 'b');
  await press(page, 'Space', 'ArrowDown');
  await tell(page, 'remove b');
  same('its row is gone', [await seen(page), await heard(page)]);
  await press(page, 'Escape');
  same('Escape without it', [await seen(page), await heard(page), await keys()]);
  await press(page, 'Escape');
  same('one more', await keys());
});

test('a second press and a second key take nothing while something is held', async ({ page, same }) => {
  await open(page, 'rows');
  await reach(page, 'd');
  await grab(page, 'a');
  await pull(page, 0, 50);
  const again = (type: string, id: string) => page.evaluate(([name, item]) => {
    const element = document.querySelector(`[data-id=${item}]`) as HTMLElement;
    element.dispatchEvent(name === 'keydown'
      ? new KeyboardEvent('keydown', { code: 'Space', bubbles: true, cancelable: true })
      : new PointerEvent('pointerdown', { isPrimary: true, button: 0, bubbles: true, cancelable: true, clientX: 60, clientY: 300 }));
  }, [type, id]);
  await again('keydown', 'd');
  await again('pointerdown', 'e');
  await pull(page, 0, 20);
  same('still the first', [await seen(page), await heard(page)]);
  await drop(page);
  same('dropped', [await seen(page), await heard(page)]);
});

test('a screen reader hears what each item is and what happens', async ({ page, same }) => {
  await open(page, 'corners');
  const names = ['role', 'tabindex', 'aria-disabled', 'aria-roledescription', 'aria-pressed'];
  const read = () => page.evaluate((attributes) => [...document.querySelectorAll('.item')].map((item) => [
    ...attributes.map((name) => item.getAttribute(name)),
    document.getElementById(item.getAttribute('aria-describedby') ?? '')?.textContent ?? null,
  ]), names);
  same('at rest', await read());
  await reach(page, 'a');
  await press(page, 'Space');
  same('held', await read());
  const said = [];
  for (const key of ['ArrowDown', 'ArrowRight', 'ArrowRight', 'Space']) {
    await press(page, key);
    said.push((await seen(page)).said);
  }
  same('said', said);
});
