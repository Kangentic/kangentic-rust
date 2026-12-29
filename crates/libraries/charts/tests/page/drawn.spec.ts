/** Every chart of the example at rest, element by element. `tests/drawn.rs` reads the same answers and draws the charts with no page. */
import { expect, test } from '../../../../../scripts/port-page/test';
import known from '../../examples/cases.json';
import { digest, markup, press, settled } from './page';

for (const { name, states } of known) {
  test(`${name}: every element`, async ({ page, same }) => {
    await press(page, name);
    await expect(page.locator('#frame .recharts-responsive-container')).toBeAttached();
    for (const at of states.keys()) {
      if (at > 0) await press(page, 'next values');
      await settled(page);
      const lines = await markup(page);
      same(`values ${at}`, lines.length > 700 ? digest(lines) : lines);
    }
  });
}
