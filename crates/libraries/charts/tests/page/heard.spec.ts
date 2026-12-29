/** What a chart does with clicks, keys, fingers, another size and time. Each answer is the one of Recharts. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import { markup, press, settled, shown } from './page';

const wrapper = (page: Page) => page.locator('#frame .recharts-wrapper');

/** A point of the chart, as a point of the page. */
async function place(page: Page, x: number, y: number): Promise<[number, number]> {
  const box = await wrapper(page).boundingBox();
  if (!box) throw new Error('the chart has no box');
  return [box.x + x, box.y + y];
}

async function look(page: Page): Promise<string[]> {
  await settled(page);
  return shown(await markup(page));
}

const opened = (page: Page) => page.locator('#opened').textContent();

/** A move and a click with no frame between them, as a page that is busy gets them. */
async function clickAtOnce(page: Page, x: number, y: number): Promise<void> {
  const [clientX, clientY] = await place(page, x, y);
  await page.evaluate((at) => {
    const element = document.elementFromPoint(at.clientX, at.clientY);
    for (const name of ['mousemove', 'click']) element?.dispatchEvent(new MouseEvent(name, { ...at, bubbles: true }));
  }, { clientX, clientY });
  await settled(page);
}

/** A click of a mouse that rests there. */
async function click(page: Page, x: number, y: number): Promise<void> {
  await page.mouse.move(...await place(page, x, y));
  await settled(page);
  await page.mouse.down();
  await page.mouse.up();
  await settled(page);
}

/** Changes the box a chart is in. */
async function resize(page: Page, width: number, height: number): Promise<void> {
  await page.locator('#frame').evaluate((frame, [wide, high]) => {
    frame.style.width = `${wide}px`;
    frame.style.height = `${high}px`;
  }, [width, height]);
  await settled(page);
}

for (const chart of ['bars of 7 days in 3 parts', 'a line of 24 hours']) {
  test(`${chart}: a click opens the bucket that is shown`, async ({ page, same }) => {
    await press(page, chart);
    // The bucket shows only a frame after the move, and a click before that opens the one before.
    await clickAtOnce(page, 201, 90);
    same('in the plot at once', await opened(page));
    await clickAtOnce(page, 390, 20);
    same('in the last bucket at once', await opened(page));
    await click(page, 240, 60);
    same('in the plot', await opened(page));
    await click(page, 390, 20);
    same('in the last bucket', await opened(page));
    await click(page, 20, 60);
    same('what shows after a click beside the plot', await look(page));
    same('beside the plot', await opened(page));
  });
}

test('a click takes the tooltip from the keyboard', async ({ page, same }) => {
  await press(page, 'bars of 7 days in 3 parts');
  await page.locator('#frame svg').focus();
  await page.keyboard.press('ArrowRight');
  same('by the keyboard', await look(page));
  await click(page, 20, 60);
  same('a click beside the plot', await look(page));
  await click(page, 240, 60);
  same('a click in the plot', await look(page));
  await page.mouse.move(5, 5);
  same('the mouse is gone', await look(page));
});

test('a click on a part of a ring takes the tooltip from the keyboard', async ({ page, same }) => {
  await press(page, 'a ring of 5');
  await page.locator('#frame svg').focus();
  same('by the keyboard', await look(page));
  await click(page, 125, 60);
  same('a click on a part', await look(page));
  await page.mouse.move(...await place(page, 70, 70));
  same('in the hole', await look(page));
  await click(page, 70, 70);
  same('a click in the hole', await look(page));
});

test('a chart hides its tooltip when the keyboard leaves', async ({ page, same }) => {
  await press(page, 'a line of 24 hours');
  const svg = page.locator('#frame svg');
  await svg.focus();
  await page.keyboard.press('ArrowRight');
  same('focused', await look(page));
  await svg.blur();
  same('left', await look(page));
  await svg.focus();
  same('focused again', await look(page));
  await page.keyboard.press('ArrowRight');
  same('and one on', await look(page));
});

test('a chart leaves alone the keys that are not its own', async ({ page, same }) => {
  await press(page, 'bars of 30 days in 3 parts');
  const svg = page.locator('#frame svg');
  await svg.focus();
  await settled(page);
  // Sent by hand, because a browser goes back a page on some of them.
  const send = (options: KeyboardEventInit) => svg.evaluate((element, given) => {
    const event = new KeyboardEvent('keydown', { ...given, bubbles: true, cancelable: true });
    element.dispatchEvent(event);
    return event.defaultPrevented;
  }, options);
  const keys: KeyboardEventInit[] = [
    { key: 'ArrowRight' }, { key: 'ArrowRight', shiftKey: true }, { key: 'ArrowRight', altKey: true }, { key: 'ArrowRight', ctrlKey: true },
    { key: 'ArrowRight', metaKey: true }, { key: 'ArrowLeft' }, { key: 'ArrowDown' }, { key: 'Enter' }, { key: 'Enter' }, { key: ' ' }, { key: 'a' },
  ];
  for (const [index, key] of keys.entries()) {
    same(`${index + 1}: ${JSON.stringify(key)} is kept from the browser`, await send(key));
    same(`${index + 1}: what shows`, await look(page));
  }
});

test('a key on something in the chart is left to it too', async ({ page, same }) => {
  await press(page, 'a ring of 5');
  const ring = page.locator('#frame .recharts-pie');
  await ring.focus();
  same('focused', await look(page));
  same('kept from the browser', await ring.evaluate((element) => {
    const event = new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true });
    element.dispatchEvent(event);
    return event.defaultPrevented;
  }));
  same('one on', await look(page));
});

test('a chart in a page that is drawn smaller', async ({ page, same }) => {
  await press(page, 'bars of 7 days in 3 parts');
  await page.locator('#frame').evaluate((frame) => { frame.style.transform = 'scale(0.5, 0.75)'; });
  for (const [x, y] of [[40, 30], [120, 60], [194, 100], [10, 30]]) {
    await page.mouse.move(...await place(page, x, y));
    same(`at ${x} ${y}`, await look(page));
  }
});

test('a chart follows the size of its place', async ({ page, same }) => {
  await press(page, 'a line of 24 hours');
  await page.mouse.move(...await place(page, 240, 60));
  same('before', await look(page));
  for (const [width, height] of [[300, 120], [300.4, 120.6], [60, 36], [0, 120], [300, 0], [0, 0], [500, 200]]) {
    await resize(page, width, height);
    same(`${width} by ${height}`, await markup(page));
  }
});

for (const [name, style] of [
  ['with room and an edge', 'box-sizing: content-box; padding: 3px 5px 7px 11px; border: 2px solid gray;'],
  ['with room and an edge in its size', 'box-sizing: border-box; padding: 3px 5px 7px 11px; border: 2px solid gray;'],
  ['that is not drawn', 'display: none;'],
  ['that is not drawn and has a size', 'display: none; width: 90px; height: 40px;'],
  ['whose box is only its content', 'display: contents;'],
  ['that is a part of the text', 'display: inline; position: static !important;'],
]) {
  test(`a tooltip ${name} stands where it does with Recharts`, async ({ page, same }) => {
    await page.addStyleTag({ content: `.recharts-tooltip-wrapper { ${style} }` });
    await press(page, 'bars of 7 days in 3 parts');
    for (const [x, y] of [[70, 40], [380, 140], [20, 60]]) {
      await page.mouse.move(...await place(page, x, y));
      same(`at ${x} ${y}`, await look(page));
    }
  });
}

/** `tests/layouts.rs` gives a tooltip the same sizes with no page. */
test('a tooltip that changes its size stands where it does with Recharts', async ({ page, same }) => {
  await press(page, 'bars of 7 days in 3 parts');
  await page.mouse.move(...await place(page, 380, 140));
  same('at first', await look(page));
  for (const [width, height] of [[100, 50], [101, 50], [102.5, 50], [102.5, 51], [102.5, 52.5], [99, 52.5], [99, 0], [0, 52.5], [0, 0], [60, 40]]) {
    // By a sheet, because both pages write the style of the element.
    await page.evaluate(([wide, high]) => {
      const sheet = document.getElementById('sizes') ?? document.head.appendChild(Object.assign(document.createElement('style'), { id: 'sizes' }));
      sheet.textContent = `.recharts-tooltip-wrapper { width: ${wide}px; height: ${high}px; overflow: hidden; }`;
    }, [width, height]);
    same(`${width} by ${height}`, await look(page));
  }
});

test('a chart that gets other values before the next frame', async ({ page, same }) => {
  await press(page, 'it does not move');
  await press(page, 'bars that come and go');
  const [x, y] = await place(page, 240, 60);
  await wrapper(page).evaluate((chart, [clientX, clientY]) => {
    chart.dispatchEvent(new MouseEvent('mousemove', { clientX, clientY, bubbles: true }));
    [...document.querySelectorAll<HTMLElement>('#tools button')].find((button) => button.textContent === 'next values')?.click();
  }, [x, y]);
  same('what shows', await look(page));
});

test('a mouse that leaves before the next frame shows nothing', async ({ page, same }) => {
  await press(page, 'bars of 7 days in 3 parts');
  const [x, y] = await place(page, 240, 60);
  await wrapper(page).evaluate((chart, [clientX, clientY]) => {
    chart.dispatchEvent(new MouseEvent('mousemove', { clientX, clientY, bubbles: true }));
    // React hears the first of the two, and Dioxus the second.
    chart.dispatchEvent(new MouseEvent('mouseout', { relatedTarget: document.body, bubbles: true }));
    chart.dispatchEvent(new MouseEvent('mouseleave', { relatedTarget: document.body }));
  }, [x, y]);
  same('nothing', await look(page));
});

test('a chart that is gone hears nothing more', async ({ page, same }) => {
  await press(page, 'bars of 7 days in 3 parts');
  const [x, y] = await place(page, 240, 60);
  // The move waits for a frame, and the chart is gone before it comes.
  await wrapper(page).evaluate((chart, [clientX, clientY]) => {
    chart.dispatchEvent(new MouseEvent('mousemove', { clientX, clientY, bubbles: true }));
    document.getElementById('none')?.click();
  }, [x, y]);
  same('no chart', await look(page));
  await page.keyboard.press('Escape');
  await press(page, 'a line of 24 hours');
  same('another one', await look(page));
});

test.describe('by finger', () => {
  test.use({ hasTouch: true });

  /** Moves one finger over the chart. */
  async function slide(page: Page, points: number[][], each: (point: number[]) => Promise<void>): Promise<void> {
    const browser = await page.context().newCDPSession(page);
    const send = async (type: 'touchStart' | 'touchMove' | 'touchEnd', at?: number[]) => {
      const [x, y] = at ? await place(page, at[0], at[1]) : [0, 0];
      await browser.send('Input.dispatchTouchEvent', { type, touchPoints: at ? [{ x, y }] : [] });
    };
    await send('touchStart', points[0]);
    for (const point of points.slice(1)) {
      await send('touchMove', point);
      await each(point);
    }
    await send('touchEnd');
  }

  test('a tap keeps the tooltip until something else is touched', async ({ page, same }) => {
    await press(page, 'bars of 7 days in 3 parts');
    await page.touchscreen.tap(...await place(page, 201, 90));
    same('tapped', await look(page));
    same('opened', await opened(page));
    await wrapper(page).dispatchEvent('mouseout', { bubbles: true });
    same('the mouse is said to be gone', await look(page));
    await page.touchscreen.tap(...await place(page, 340, 90));
    same('tapped again', await look(page));
    await wrapper(page).dispatchEvent('pointermove', { bubbles: true });
    same('something moves on the chart', await look(page));
    await page.touchscreen.tap(700, 300);
    same('tapped beside the chart', await look(page));
    await page.mouse.move(...await place(page, 100, 60));
    same('the mouse comes', await look(page));
    await page.mouse.move(5, 5);
    same('and goes', await look(page));
  });

  test('a mouse that moves elsewhere ends a tap', async ({ page, same }) => {
    await press(page, 'a line of 24 hours');
    await page.touchscreen.tap(...await place(page, 201, 90));
    same('tapped', await look(page));
    await page.mouse.move(700, 300);
    same('moved elsewhere', await look(page));
  });

  test('a tap on a ring is not kept', async ({ page, same }) => {
    await page.addStyleTag({ content: '#frame { touch-action: none; }' });
    await press(page, 'a ring of 5');
    await page.touchscreen.tap(...await place(page, 125, 60));
    same('tapped', await look(page));
    await slide(page, [[125, 60], [90, 125]], async (point) => { same(`at ${point.join(' ')}`, await look(page)); });
    await wrapper(page).evaluate((chart) => {
      chart.dispatchEvent(new MouseEvent('mouseout', { relatedTarget: document.body, bubbles: true }));
      chart.dispatchEvent(new MouseEvent('mouseleave', { relatedTarget: document.body }));
    });
    same('the mouse is said to be gone', await look(page));
    await page.touchscreen.tap(700, 300);
    same('tapped beside the ring', await look(page));
  });

  test('a chart with a held tap can go', async ({ page, same }) => {
    await press(page, 'bars of 7 days in 3 parts');
    await page.touchscreen.tap(...await place(page, 201, 90));
    await press(page, 'no chart');
    await page.touchscreen.tap(700, 300);
    same('no chart', await look(page));
  });

  for (const [chart, points] of [
    ['bars of 7 days in 3 parts', [[100, 60], [201, 90], [380, 100], [20, 60], [240, 60]]],
    ['a ring of 5', [[125, 60], [90, 125], [70, 70], [20, 40], [300, 40]]],
  ] as [string, number[][]][]) {
    test(`${chart}: a finger takes the tooltip along`, async ({ page, same }) => {
      await page.addStyleTag({ content: '#frame { touch-action: none; }' });
      await press(page, chart);
      await slide(page, points, async (point) => { same(`at ${point.join(' ')}`, await look(page)); });
      same('lifted', await look(page));
    });
  }

  test('a chart that goes under a finger hears nothing more', async ({ page, same }) => {
    await press(page, 'bars of 7 days in 3 parts');
    const [x, y] = await place(page, 240, 60);
    await wrapper(page).evaluate((chart, [clientX, clientY]) => {
      const finger = new Touch({ identifier: 1, target: chart, clientX, clientY });
      chart.dispatchEvent(new TouchEvent('touchmove', { bubbles: true, touches: [finger] }));
      document.getElementById('none')?.click();
    }, [x, y]);
    same('no chart', await look(page));
    await press(page, 'a line of 24 hours');
    same('another one', await look(page));
  });

  test('a touch with no finger changes nothing', async ({ page, same }) => {
    await press(page, 'bars of 7 days in 3 parts');
    await wrapper(page).evaluate((chart) => { chart.dispatchEvent(new TouchEvent('touchmove', { bubbles: true, touches: [] })); });
    same('nothing shows', await look(page));
  });
});

/** The outlines of what moves. */
const outlines = (lines: string[]) => lines.filter((line) => /recharts-(rectangle|sector|curve)/.test(line)).map((line) => / d=([^|]*)/.exec(line)?.[1].trim());

/** Lets the page work through all it has to do now, with the clock at rest. */
async function drawn(page: Page): Promise<void> {
  await page.evaluate(async () => {
    for (let count = 0; count < 30; count += 1) {
      await new Promise<void>((done) => {
        const { port1, port2 } = new MessageChannel();
        port1.onmessage = () => { port1.close(); done(); };
        port2.postMessage(0);
      });
    }
  });
}

/** Presses a tool with the clock at rest. */
async function choose(page: Page, tool: string): Promise<void> {
  await page.locator('#tools').getByRole('button', { name: tool, exact: true }).evaluate((button: HTMLElement) => button.click());
  await drawn(page);
}

test.describe('in motion', () => {
  for (const [chart, wait] of [['bars that come and go', 0], ['a line that comes and goes', 0], ['a ring that comes and goes', 400]] as [string, number][]) {
    test(`${chart}: each picture on the way`, async ({ page, same }) => {
      await page.clock.install({ time: 0 });
      await page.clock.pauseAt(1000);
      await choose(page, 'it does not move');
      await choose(page, chart);
      await page.clock.runFor(1000);
      await drawn(page);
      same('there', outlines(await markup(page)));
      await choose(page, 'next values');
      same('the start', outlines(await markup(page)));
      if (wait > 0) await page.clock.runFor(wait);
      for (let at = 0; at < 20; at += 1) {
        await page.clock.runFor(16);
        await drawn(page);
        same(`picture ${at + 1}`, outlines(await markup(page)));
      }
      // Another change in the middle of one, and the end of it.
      await choose(page, 'next values');
      await page.clock.runFor(wait + 100);
      await drawn(page);
      same('halfway', outlines(await markup(page)));
      await choose(page, 'next values');
      same('another change halfway', outlines(await markup(page)));
      await page.clock.runFor(wait);
      for (let at = 0; at < 4; at += 1) {
        await page.clock.runFor(48);
        await drawn(page);
        same(`picture ${at + 1} from halfway`, outlines(await markup(page)));
      }
      await page.clock.runFor(1000);
      await drawn(page);
      same('the end', outlines(await markup(page)));
    });
  }

  test('a ring starts again when it looks different', async ({ page, same }) => {
    await page.clock.install({ time: 0 });
    await page.clock.pauseAt(1000);
    await choose(page, 'it does not move');
    await choose(page, 'a ring that comes and goes');
    await page.clock.runFor(520);
    await drawn(page);
    await choose(page, 'none is lit');
    same('lit on the way', outlines(await markup(page)));
    await page.clock.runFor(1000);
    await drawn(page);
    same('the end', outlines(await markup(page)));
  });

  test('a chart can go while it moves', async ({ page, same }) => {
    await page.clock.install({ time: 0 });
    await page.clock.pauseAt(1000);
    await choose(page, 'it does not move');
    await choose(page, 'bars that come and go');
    await page.clock.runFor(100);
    await choose(page, 'no chart');
    await page.clock.runFor(1000);
    await drawn(page);
    same('no chart', await markup(page));
  });
});
