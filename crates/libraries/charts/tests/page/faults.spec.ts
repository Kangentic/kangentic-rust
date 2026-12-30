/** What a chart says when the browser refuses what it asks of it, and that it draws all the same. Recharts has no such words. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { press } from './page';

test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'Recharts says nothing of this');
test.use({ expected: [/^fault charts text_not_measured$/] });

test('a label that cannot be measured is told, and the chart is drawn without its size', async ({ page }) => {
  const heard = new Set<string>();
  page.on('console', (message) => { if (message.text().startsWith('fault ')) heard.add(message.text()); });
  // The element all charts measure their labels in refuses what it is given.
  await page.evaluate(() => {
    const real = Element.prototype.setAttribute;
    Element.prototype.setAttribute = function (this: Element, name: string, value: string) {
      if (this.id === 'recharts_measurement_span') throw new Error('refused');
      real.call(this, name, value);
    };
  });
  await press(page, 'bars of 7 days in 3 parts');
  await expect.poll(() => [...heard]).toEqual(['fault charts text_not_measured']);
  await expect(page.locator('#frame .recharts-bar-rectangle').first()).toBeVisible();
});
