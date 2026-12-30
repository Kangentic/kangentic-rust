/** What the canvas says of a card that lost its name, and that it goes on with the others. The library has no such words. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { settle, told } from './steps';

test.skip(Boolean(process.env.PORT_PAGE_RECORDS), 'React Flow says nothing of this');
test.use({ expected: [/^fault flow_canvas card_without_name$/] });

test('a card without a name is told, and the other cards are still measured', async ({ page }) => {
  const heard = new Set<string>();
  page.on('console', (message) => { if (message.text().startsWith('fault ')) heard.add(message.text()); });
  await page.locator('#stage[data-ready=true]').waitFor();
  await settle(page);
  await told(page);
  // Two cards get higher, and one of them has no name any more.
  await page.evaluate(() => {
    const cards = ['one', 'two'].map((id) => document.querySelector<HTMLElement>(`.react-flow__node[data-id="${id}"]`));
    cards[0]?.removeAttribute('data-id');
    for (const card of cards) {
      const drawn = card?.querySelector<HTMLElement>('.card');
      if (drawn) drawn.style.paddingBottom = '60px';
    }
  });
  await expect.poll(() => [...heard]).toEqual(['fault flow_canvas card_without_name']);
  await settle(page);
  const measured = (await told(page)).filter(([word]) => word === 'measured').flatMap((line) => line.slice(1));
  expect(measured.map((part) => String(part).split('=')[0])).toEqual(['two']);
});
