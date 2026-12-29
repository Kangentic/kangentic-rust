/** The picker under a mouse, fingers and keys, beside `react-colorful`. */
import type { Page } from 'playwright/test';
import { markupOf, press, settle, told } from '../../../../../scripts/port-page/read';
import { test } from '../../../../../scripts/port-page/test';

const SQUARE = '.react-colorful__saturation .react-colorful__interactive';
const BAR = '.react-colorful__hue .react-colorful__interactive';

async function placeIn(page: Page, control: string, right: number, down: number) {
  const box = await page.locator(control).first().boundingBox();
  if (!box) throw new Error(`${control} has no box`);
  return { x: box.x + box.width * right, y: box.y + box.height * down };
}

/** What it told, what it shows and who has the keyboard. */
const seen = async (page: Page) => ({
  told: await told(page),
  shown: await page.evaluate(() => [...document.querySelectorAll<HTMLElement>('.react-colorful')].map((picker) => ({
    values: [...picker.querySelectorAll('[role=slider]')].map((control) => [control.getAttribute('aria-valuetext'), control.getAttribute('aria-valuenow')]),
    pointers: [...picker.querySelectorAll<HTMLElement>('.react-colorful__pointer')].map(({ style }) => [Number.parseFloat(style.left), Number.parseFloat(style.top)]),
    colors: [...picker.querySelectorAll<HTMLElement>('.react-colorful__saturation, .react-colorful__pointer-fill')].map(({ style }) => style.backgroundColor),
  }))),
  focus: await page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? null),
});

type Finger = [identifier: number, right: number, down: number];

/** Sends what a touch screen sends, and says whether the page took it from the browser. */
const touch = (page: Page, control: string, name: string, fingers: Finger[], changed: Finger[] = fingers) => page.evaluate(({ control, name, fingers, changed }) => {
  const target = document.querySelector(control);
  if (!target) throw new Error(`${control} is not there`);
  const box = target.getBoundingClientRect();
  const touches = (list: [number, number, number][]) => list.map(([identifier, right, down]) => new Touch({
    identifier, target, clientX: box.left + box.width * right, clientY: box.top + box.height * down,
    pageX: scrollX + box.left + box.width * right, pageY: scrollY + box.top + box.height * down,
  }));
  const event = new TouchEvent(name, { bubbles: true, cancelable: true, touches: touches(fingers), changedTouches: touches(changed) });
  target.dispatchEvent(event);
  return event.defaultPrevented;
}, { control, name, fingers, changed });

test('it is drawn in the markup and the styles of the library', async ({ page, same }) => {
  same('markup', await markupOf(page, '.react-colorful'));
  const looks = () => page.evaluate(() => [...document.querySelectorAll<HTMLElement>('.react-colorful, .react-colorful *')].map((element) => {
    const style = getComputedStyle(element);
    const box = element.getBoundingClientRect();
    return [box.x, box.y, box.width, box.height, ...['position', 'display', 'zIndex', 'borderRadius', 'borderBottom', 'boxShadow', 'backgroundColor', 'backgroundImage', 'transform',
      'outlineStyle', 'touchAction', 'userSelect', 'cursor', 'pointerEvents'].map((name) => style[name as 'position'])];
  }));
  same('look', await looks());
  await page.locator(BAR).focus();
  same('look with the keyboard', await looks());
  await press(page, 'two');
  same('two of them', await looks());
  same('style elements', await page.evaluate(() => [...document.querySelectorAll('style')].filter((style) => style.textContent?.includes('.react-colorful{')).length));
});

test('a press and a drag on the square pick a color', async ({ page, same }) => {
  const from = await placeIn(page, SQUARE, 0.25, 0.5);
  await page.mouse.move(from.x, from.y);
  same('over it', await seen(page));
  await page.mouse.down();
  same('pressed', await seen(page));
  await page.mouse.move(from.x + 30, from.y - 20, { steps: 3 });
  same('moved', await seen(page));
  await page.mouse.move(from.x + 30, from.y - 20);
  same('not moved', await seen(page));
  await page.mouse.move(900, 650);
  same('outside, right and down', await seen(page));
  await page.mouse.move(2, 2);
  same('outside, left and up', await seen(page));
  await page.mouse.move(from.x, from.y);
  await page.mouse.up();
  same('let go', await seen(page));
  await page.mouse.move(from.x + 50, from.y);
  same('after it', await seen(page));
});

test('a press and a drag on the bar pick a hue', async ({ page, same }) => {
  for (const [name, right] of [['red', 0], ['yellow', 0.17], ['blue', 0.66], ['the end', 0.999]] as const) {
    const { x, y } = await placeIn(page, BAR, right, 0.5);
    await page.mouse.click(x, y);
    same(name, await seen(page));
  }
  const { x, y } = await placeIn(page, BAR, 0.5, 0.5);
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 900, y);
  same('past the end', await seen(page));
  await page.mouse.up();
});

test('other buttons, and a button that was let go elsewhere', async ({ page, same }) => {
  const { x, y } = await placeIn(page, SQUARE, 0.75, 0.25);
  await page.mouse.click(x, y, { button: 'right' });
  same('right', await seen(page));
  await page.mouse.click(x, y, { button: 'middle' });
  same('middle', await seen(page));
  await page.mouse.move(x, y);
  await page.mouse.down();
  // A page hears nothing of a button that was let go outside the browser. The next move says that none is held.
  await page.evaluate(() => { window.dispatchEvent(new MouseEvent('mousemove', { buttons: 0 })); });
  await page.mouse.move(x - 40, y);
  same('no button', await seen(page));
  await page.mouse.up();
});

test('the arrow keys go a twentieth', async ({ page, same }) => {
  for (const control of [SQUARE, BAR]) {
    await page.locator(control).focus();
    for (const key of ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'a']) {
      await page.keyboard.press(key);
      same(`${control} ${key}`, await seen(page));
    }
    for (let count = 0; count < 25; count += 1) await page.keyboard.press('ArrowRight');
    same(`${control} at the end`, await seen(page));
  }
  // An arrow would scroll the page if the picker let it.
  same('scrolled', await page.evaluate(() => [scrollX, scrollY]));
});

test('a page that is scrolled', async ({ page, same }) => {
  await page.evaluate(() => { scrollTo(50, 30); });
  const { x, y } = await placeIn(page, SQUARE, 0.5, 0.25);
  await page.mouse.move(x, y);
  await page.mouse.down();
  same('pressed', await seen(page));
  await page.mouse.wheel(20, 10);
  await page.waitForFunction(() => scrollY === 40 && scrollX === 70);
  await page.mouse.move(x + 1, y);
  same('and further while it is held', await seen(page));
  await page.mouse.up();
});

test('fingers, and the mouse that a browser plays after them', async ({ page, same }) => {
  same('down is taken', await touch(page, SQUARE, 'touchstart', [[7, 0.5, 0.5]]));
  same('down', await seen(page));
  same('move is taken', await touch(page, SQUARE, 'touchmove', [[3, 0.1, 0.1], [7, 0.75, 0.25]]));
  same('the finger that began', await seen(page));
  await touch(page, SQUARE, 'touchmove', [[3, 0.1, 0.1]]);
  same('another finger alone', await seen(page));
  await touch(page, SQUARE, 'touchend', [], [[7, 0.75, 0.25]]);
  await touch(page, SQUARE, 'touchmove', [[7, 0.9, 0.9]]);
  same('after it', await seen(page));
  const { x, y } = await placeIn(page, SQUARE, 0.2, 0.8);
  await page.mouse.click(x, y);
  same('a mouse at once', await seen(page));
  await page.waitForTimeout(900);
  await page.mouse.click(x, y);
  same('a mouse later', await seen(page));
  await touch(page, BAR, 'touchstart', [[1, 0.5, 0.5]], []);
  same('nobody says which finger', await seen(page));
  await touch(page, BAR, 'touchcancel', []);
  await touch(page, BAR, 'touchmove', [[1, 0.1, 0.5]]);
  same('called off', await seen(page));
  await touch(page, BAR, 'touchstart', [[1, 0.5, 0.5]]);
  await touch(page, BAR, 'touchmove', []);
  await touch(page, BAR, 'touchmove', [[1, 0.2, 0.5]]);
  same('a move with no finger ends it', await seen(page));
  await touch(page, BAR, 'touchstart', [[1, 0.5, 0.5]]);
  await touch(page, BAR, 'touchstart', [[1, 0.5, 0.5], [2, 0.8, 0.5]], [[2, 0.8, 0.5]]);
  same('a second finger takes over', await seen(page));
});

test('colors it is given', async ({ page, same }) => {
  for (const [what, name] of [['red', 'red'], ['the same in other words', 'short'], ['green', 'green'], ['no hue', 'grey'], ['no color', 'none'], ['below zero', 'below'], ['a color again', 'red']]) {
    await press(page, name);
    same(what, await seen(page));
  }
  const { x, y } = await placeIn(page, SQUARE, 0.5, 0.5);
  await press(page, 'none');
  await page.mouse.click(x, y);
  same('a click after a text that is no color', await seen(page));
});

test('a page that refuses its color', async ({ page, same }) => {
  await press(page, 'refuse');
  const { x, y } = await placeIn(page, SQUARE, 0.5, 0.5);
  await page.mouse.move(x, y);
  await page.mouse.down();
  same('pressed', await seen(page));
  await page.mouse.move(x + 20, y);
  same('moved', await seen(page));
  await page.mouse.up();
  await press(page, 'refuse', 'red');
  same('given another', await seen(page));
});

test('two of one color, one hidden, and one that goes away while it is held', async ({ page, same }) => {
  await press(page, 'two');
  const { x, y } = await placeIn(page, SQUARE, 0.3, 0.3);
  await page.mouse.move(x, y);
  await page.mouse.down();
  same('both', await seen(page));
  await page.mouse.up();
  await press(page, 'one', 'gone');
  await page.evaluate((control) => { document.querySelector(control)?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })); }, SQUARE);
  await page.evaluate(() => { window.dispatchEvent(new MouseEvent('mouseup')); });
  same('hidden', await seen(page));
  await press(page, 'shown', 'green');
  await page.mouse.move(x, y);
  await page.mouse.down();
  await told(page);
  await press(page, 'away');
  await page.mouse.move(x + 20, y);
  await settle(page);
  same('gone', await seen(page));
  await page.mouse.up();
  await press(page, 'one');
  same('another one', await seen(page));
});
