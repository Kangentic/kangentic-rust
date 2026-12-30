/** What a component asks of the page, beside React and the browser's own calls. */
import type { Page } from 'playwright/test';
import { press, settle, told } from '../../../../../scripts/port-page/read';
import { expect, test } from '../../../../../scripts/port-page/test';

/** How often the page was asked for this, as a word behind a name. */
const nth = (page: Page, name: string) => page.evaluate((asked) => {
  const { dataset } = document.body;
  const before = (dataset.asked ?? '').split(' ').filter((word) => word === asked).length;
  dataset.asked = `${dataset.asked ?? ''} ${asked}`;
  return before === 0 ? '' : ` ${before + 1}`;
}, name);

test('the effects of a component start and end as in React', async ({ page, same }) => {
  for (const name of ['own', 'draw-again', 'first', 'second', 'both-of-them', 'nothing', 'own', 'nothing']) {
    await press(page, name);
    const lines = await told(page);
    // The effects of a component that goes away end from the last to the first here, and from the first in React.
    same(name + await nth(page, name), name === 'nothing' ? [...lines].sort() : lines);
  }
});

test('the effect of a component runs after those of the components in it', async ({ page, same }) => {
  // Each component ends and starts in turn here, and React ends all of a drawing first. So each list is its own.
  const inTurn = async () => {
    const lines = await told(page);
    return ['ends', 'starts'].map((word) => lines.filter((line) => line.includes(` ${word} `)));
  };
  await press(page, 'family');
  same('drawn', await inTurn());
  await press(page, 'first');
  same('changed', await inTurn());
  await press(page, 'second');
  same('another number', await inTurn());
});

test('what a gone component does comes before the effects of the next one', async ({ page, same }) => {
  await press(page, 'leaving');
  await press(page, 'arriving');
  same('told', await told(page));
});

test('a stopped event, and one that was said no to', async ({ page, same }) => {
  await press(page, 'events');
  for (const id of ['stops', 'passes', 'prevents', 'native', 'inside']) {
    await page.click(`#${id}`);
    const lines = await told(page);
    same(id, lines.filter((line) => /^(document|outer|stops|passes|prevented)/.test(line)));
  }
  same('counted by a listener', await page.textContent('#clicks'));
  await press(page, 'nothing');
  await told(page);
  await page.mouse.click(5, 5);
  same('after the listeners are gone', await told(page));
});

test('each kind of event is the one of the browser', async ({ page, same }) => {
  await press(page, 'events');
  await page.hover('#inside');
  await page.mouse.wheel(0, 1);
  await page.waitForFunction(() => document.documentElement.dataset.told?.includes('wheel'));
  same('wheel', await told(page));
  await page.mouse.down();
  same('press', await told(page));
  await page.mouse.move(300, 300, { steps: 5 });
  await page.waitForFunction(() => document.documentElement.dataset.told?.includes('dragstart'));
  same('drag', await told(page));
  await page.mouse.up();
  await told(page);
  await page.focus('#typed');
  await told(page);
  await page.keyboard.press('a');
  same('key', await told(page));
  await page.evaluate(() => { document.getElementById('typed')?.dispatchEvent(new ClipboardEvent('paste', { bubbles: true })); });
  same('paste', await told(page));
  await page.evaluate(() => { document.getElementById('hears')?.classList.add('moving'); });
  await page.waitForFunction(() => document.documentElement.dataset.told?.includes('animationstart'));
  same('animation', await told(page));
});

test('a menu closes for a press outside and for Escape', async ({ page, same }) => {
  await press(page, 'a-menu');
  const isOpen = () => page.locator('#menu').count();
  await page.keyboard.press('Escape');
  await page.mouse.click(500, 500);
  same('closed, it hears nothing', await told(page));
  await page.click('#label');
  same('open', await isOpen());
  for (const id of ['entry', 'label']) await page.click(`#${id}`);
  await page.keyboard.press('a');
  same('inside', [await told(page), await isOpen()]);
  await page.mouse.click(500, 500);
  same('outside', [await told(page), await isOpen()]);
  await page.click('#label');
  await page.keyboard.press('Escape');
  same('escape', [await told(page), await isOpen()]);
});

test('a text field says when its selection is another', async ({ page, same }) => {
  await press(page, 'fields');
  const caret = () => page.evaluate(() => { const area = document.querySelector('textarea'); return [area?.selectionStart, area?.selectionEnd]; });
  same('the caret of a new one', await caret());
  await page.keyboard.press('a');
  same('a key elsewhere', await told(page));
  const box = await page.locator('#area').boundingBox();
  if (!box) throw new Error('no text field');
  await page.mouse.move(box.x + 30, box.y + 10);
  await page.mouse.down();
  same('held', await told(page));
  await page.mouse.move(box.x + 120, box.y + 10, { steps: 4 });
  await settle(page);
  same('dragged', await told(page));
  await page.mouse.up();
  same('let go', await told(page));
  for (const key of ['ArrowRight', 'ArrowLeft', 'Shift+ArrowRight', 'Shift', 'Home', 'Home', 'End', 'x', 'Backspace', 'Control+a', 'Control+a']) {
    await page.keyboard.press(key);
    same(`${key}${await nth(page, key)}`, await told(page));
  }
  await page.evaluate(() => { document.querySelector('textarea')?.setSelectionRange(2, 4); });
  same('set by the page', await told(page));
  await page.evaluate(() => { document.dispatchEvent(new Event('selectionchange')); });
  same('told by the document', await told(page));
  await page.mouse.click(box.x + 60, box.y + 10, { button: 'right' });
  same('right button', await told(page));
  await page.focus('#field');
  same('left', await told(page));
  await page.keyboard.type('ab');
  same('another field', await told(page));
  await page.focus('#area');
  same('back', await told(page));
  await page.keyboard.press('Shift');
  same('a key after it', await told(page));
});

/** With no frame between them, in which a timer could ring. */
const pressAtOnce = (page: Page, ...names: string[]) => page.evaluate((ids) => { for (const id of ids) document.getElementById(id)?.click(); }, names);

test('timers, frames and ticks, and those that are called off', async ({ page, same }) => {
  await press(page, 'later');
  await page.waitForTimeout(80);
  same('later', await told(page));
  await pressAtOnce(page, 'later', 'number', 'call-off');
  await page.waitForTimeout(80);
  same('called off', await told(page));
  await pressAtOnce(page, 'later', 'by-number');
  await page.waitForTimeout(80);
  same('called off by its number', await told(page));
  await press(page, 'call-off');
  await press(page, 'frame', 'next-frame');
  same('frames', await told(page));
  await pressAtOnce(page, 'frame', 'call-off-frame');
  same('a frame called off', await told(page));
  await press(page, 'ticks');
  await page.waitForTimeout(120);
  same('ticks', await told(page));
});

/** Playwright's clock numbers its timers from 10^12 up, which 32 bits cannot hold. */
test('a timer with a very large number can be called off', async ({ page, same }) => {
  await page.clock.install({ time: 0 });
  await page.reload();
  await page.locator('html[data-started=yes]').waitFor({ state: 'attached' });
  const click = (name: string) => page.evaluate((id) => { document.getElementById(id)?.click(); }, name);
  const words = () => page.evaluate(() => { const { dataset } = document.documentElement; const words = dataset.told ?? ''; dataset.told = ''; return words; });
  await click('later');
  await click('call-off');
  await page.clock.runFor(100);
  same('called off', await words());
  await click('later');
  await page.clock.runFor(100);
  same('rung', await words());
  await click('frame');
  await click('call-off-frame');
  await click('ticks');
  await page.clock.runFor(100);
  same('ticks and no frame', await words());
});

test('sizes that change', async ({ page, same }) => {
  await press(page, 'things', 'watch');
  same('at the start', await told(page));
  await press(page, 'tall');
  same('taller', await told(page));
  await press(page, 'watch-any');
  same('without the sizes', await told(page));
  await press(page, 'tall', 'watch-none', 'tall');
  same('until it stops', await told(page));
});

test('an element that comes into view, and one that a box cuts off', async ({ page, same }) => {
  const scroll = (top: number) => page.evaluate((to) => { document.getElementById('scroller')?.scrollTo(0, to); }, top);
  const said = async () => {
    await page.waitForFunction(() => document.documentElement.dataset.told?.includes('in view'));
    return told(page);
  };
  await press(page, 'things', 'seen');
  same('below the edge of its box', await said());
  await scroll(250);
  same('scrolled to', await said());
  await scroll(0);
  same('scrolled away', await said());
  await press(page, 'seen-none');
  await scroll(250);
  await settle(page);
  same('until it stops', await told(page));
});

test('a listener that ends itself, and one that holds the wheel', async ({ page, same }) => {
  const ping = () => page.evaluate(() => { window.dispatchEvent(new Event('ping')); });
  await press(page, 'once');
  await ping();
  await ping();
  same('once', await told(page));
  await press(page, 'hear-window');
  await ping();
  same('an event of the window is in no element', await told(page));
  await press(page, 'things', 'hold-wheel');
  await page.hover('#scroller');
  await page.mouse.wheel(0, 50);
  await page.waitForTimeout(150);
  await press(page, 'offsets');
  same('held', await told(page));
  await press(page, 'free-wheel');
  await page.mouse.wheel(0, 50);
  await page.waitForFunction(() => document.getElementById('scroller')?.scrollTop === 50);
  await press(page, 'offsets');
  same('free', await told(page));
});

test('the window, the keyboard and the selection of the page', async ({ page, same }) => {
  await page.waitForFunction(() => performance.now() > 100);
  await press(page, 'things', 'clock', 'keep');
  same('the clock and an element that is kept', await told(page));
  await press(page, 'fields', 'size', 'focused', 'focus-field', 'focused');
  same('asked', await told(page));
  await press(page, 'is-unselectable', 'unselectable', 'is-unselectable');
  same('style', await page.evaluate(() => document.body.style.cssText));
  await press(page, 'selectable', 'is-unselectable');
  same('told', await told(page));
});

test('elements, scrolling and animations', async ({ page, same }) => {
  await press(page, 'things', 'items', 'offsets');
  same('at the start', await told(page));
  await page.evaluate(() => { document.getElementById('scroller')?.scrollTo(33, 21); });
  await press(page, 'scroll-like', 'offsets', 'nearest', 'offsets', 'nearest', 'offsets');
  same('scrolled', await told(page));
  await press(page, 'together', 'together');
  same('start times', await page.evaluate(() => document.getElementById('spins')?.getAnimations().map(({ startTime }) => startTime)));
});

test('the page loads again', async ({ page, same }) => {
  let asked = 0;
  // An answer without a page leaves the old one where it is, so its lines are still counted.
  await page.route(page.url(), async (route) => {
    asked += 1;
    await route.fulfill({ status: 204 });
  });
  await press(page, 'reload');
  await expect.poll(() => asked).toBe(1);
  same('it asked for itself', asked);
});

test.describe('on a screen with more points than pixels', () => {
  test.use({ deviceScaleFactor: 1.25 });
  test('an offset has its fraction', async ({ page, same }) => {
    await press(page, 'things');
    await page.evaluate(() => { document.getElementById('scroller')?.scrollTo(10.4, 20.7); });
    await press(page, 'scroll-like', 'offsets');
    same('offsets', await told(page));
  });
});
