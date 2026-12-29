/** What a chart shows of the mouse and the keyboard. `tests/pointed.rs` takes the same steps with no page. */
import type { Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import known from '../../examples/cases.json';
import plays from '../../examples/steps.json';
import { markup, press, settled, shown } from './page';

interface Step { move?: number[]; leave?: boolean; keys?: string[]; next?: boolean }

async function take(page: Page, step: Step): Promise<void> {
  const chart = page.locator('#frame .recharts-wrapper');
  if (step.move) {
    const box = await chart.boundingBox();
    if (!box) throw new Error('the chart has no box');
    await page.mouse.move(box.x + step.move[0], box.y + step.move[1]);
  }
  if (step.leave) await page.mouse.move(5, 5);
  // Out of the keyboard's way: the click on a tool leaves the keyboard there.
  for (const key of step.keys ?? []) {
    if (key === 'Tab') await chart.locator('svg').focus();
    else await page.keyboard.press(key);
  }
  if (step.next) await page.evaluate(() => document.getElementById('next')?.click());
  await settled(page);
}

for (const { chart, steps } of plays as { chart: string; steps: Step[] }[]) {
  test(`${chart}: what is pointed at`, async ({ page, same }) => {
    await press(page, chart);
    for (const [index, step] of steps.entries()) {
      await take(page, step);
      same(`after ${index + 1}: ${JSON.stringify(step)}`, shown(await markup(page)));
      const tip = page.locator('.recharts-tooltip-wrapper');
      // Written out, so that no digit is lost.
      same(`tooltip after ${index + 1}`, await tip.count() > 0 ? await tip.evaluate((box) => [box.getBoundingClientRect().width, box.getBoundingClientRect().height].map(String)) : null);
    }
  });
}

test('how large labels are', async ({ page, same }) => {
  const days = Array.from({ length: 400 }, (_, index) => `Jun ${index + 1}`);
  const two = (value: number) => String(value).padStart(2, '0');
  const times = Array.from({ length: 1440 }, (_, index) => `${two(Math.floor(index / 60))}:${two(index % 60)}`);
  const others = known.flatMap(({ states }) => states.flatMap((state) => ('labels' in state ? state.labels ?? [] : [])));
  const sizes = await page.evaluate((labels) => {
    const span = document.createElement('span');
    Object.assign(span.style, { position: 'absolute', whiteSpace: 'pre', fontSize: '11px' });
    document.body.append(span);
    return Object.fromEntries(labels.map((label) => {
      span.textContent = label;
      const { width, height } = span.getBoundingClientRect();
      return [label, `${width} ${height}`];
    }));
  }, [...days, ...times, ...others]);
  same('width and height', Object.fromEntries([...days, ...others].map((label) => [label, sizes[label]])));
  // Nearly all times are as wide as this one, so the others are named.
  const usual = sizes['00:00'];
  same('width and height of a time', { usual, ...Object.fromEntries(times.filter((time) => sizes[time] !== usual).map((time) => [time, sizes[time]])) });
});
