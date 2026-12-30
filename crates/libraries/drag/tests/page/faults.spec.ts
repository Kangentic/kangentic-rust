/** What a drag says when the browser refuses what it asks of it, and that the item moves all the same. dnd-kit has no such words. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { drop, grab, open, pull } from './steps';

test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'dnd-kit says nothing of this');
test.use({ expected: [/^fault drag transform_unreadable$/] });

test('a transform that cannot be read is told, and the item still moves', async ({ page }) => {
  const heard = new Set<string>();
  page.on('console', (message) => { if (message.text().startsWith('fault ')) heard.add(message.text()); });
  await open(page, 'rows');
  await page.evaluate(() => {
    const real = CSSStyleDeclaration.prototype.getPropertyValue;
    CSSStyleDeclaration.prototype.getPropertyValue = function (this: CSSStyleDeclaration, name: string) {
      return name === 'transform' ? 'no(1px)' : real.call(this, name);
    };
  });
  await grab(page, 'a');
  await pull(page, 0, 60);
  await drop(page);
  const order = () => page.locator('.frame [data-id]').evaluateAll((items) => items.map((item) => (item as HTMLElement).dataset.id));
  await expect.poll(order).toEqual(['b', 'a', 'c', 'd', 'e']);
  expect([...heard]).toEqual(['fault drag transform_unreadable']);
});
