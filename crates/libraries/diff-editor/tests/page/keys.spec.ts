/** The keys of a text that cannot be changed: moving, selecting, copying, and what says no to typing. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { open, pointAt } from './helpers';
import { still, told } from './widgets';

const lines = Array.from({ length: 80 }, (_, index) => `  const item_${index} = call(${index}, [a, { b: '${index}' }]);`);
lines[2] = 'let größe = "שלום";';
lines[3] = '';
lines[5] = `const long = '${'x'.repeat(300)}';`;
const original = lines.join('\n');
const modified = lines.map((line, index) => (index === 8 ? 'const changed = (1);' : line)).join('\n');

test('keys move and select', async ({ page, same }) => {
  await open(page, { original, modified, language: 'typescript' });
  const at = await pointAt(page, 'modified', 2, 6);
  await page.mouse.click(at.x, at.y);
  let step = 0;
  for (const key of [
    'ArrowDown', 'End', 'Home', 'Control+ArrowRight', 'Shift+ArrowDown', 'Shift+End', 'Control+Shift+ArrowLeft',
    'Escape', 'PageDown', 'Shift+PageUp', 'Control+ArrowDown', 'Control+ArrowUp', 'Alt+PageDown', 'Alt+PageUp',
    'Control+End', 'Control+Home', 'Control+l', 'Control+l', 'Escape', 'Control+a', 'ArrowRight', 'Control+u', 'Control+u',
    'Control+Shift+\\', 'Control+Home', 'Control+Shift+Alt+ArrowDown', 'Control+Shift+Alt+ArrowRight',
    'Control+Shift+Alt+PageDown', 'Control+Shift+Alt+PageUp', 'Escape', 'Control+Alt+ArrowDown', 'Control+Alt+ArrowDown',
    'Escape', 'Control+a', 'Shift+Alt+i', 'Escape', 'ArrowUp',
  ]) {
    await page.keyboard.press(key);
    step += 1;
    same(`${step} ${key}`, await told(page));
  }
});

test('what would change the text is refused', async ({ page, same }) => {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { original, modified, language: 'typescript' });
  const at = await pointAt(page, 'modified', 2, 6);
  const click = async () => page.mouse.click(at.x, at.y);
  await click();
  for (const key of ['a', 'Enter', 'Shift+Enter', 'Backspace', 'Delete', 'Space']) {
    await page.keyboard.press(key);
    same(key, await told(page));
    await page.keyboard.press('Escape');
    same(`${key}, closed`, await told(page));
  }
  await page.evaluate(() => navigator.clipboard.writeText('pasted'));
  await page.keyboard.press('Control+v');
  same('pasted', await told(page));
  await page.keyboard.press('ArrowDown');
  same('the cursor leaves the line', await told(page));
  await page.keyboard.press('a');
  await still(page);
  await page.mouse.move(at.x + 500, at.y + 300);
  same('the pointer goes far off', await told(page));
  await page.keyboard.press('a');
  await still(page);
  await page.evaluate(() => window.stage.focus('original'));
  same('the other text gets the focus', await told(page));
  await click();
  await page.keyboard.press('a');
  await page.keyboard.press('a');
  same('twice', await told(page));
  await page.keyboard.press('Control+End');
  await page.mouse.wheel(0, -2000);
  await page.keyboard.press('a');
  same('at the end of the text', await told(page));
  expect(await page.evaluate(() => [window.stage.text('original'), window.stage.text('modified')])).toEqual([original, modified]);
});

test('what is selected is copied', async ({ page, same }) => {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await open(page, { original, modified, language: 'typescript' });
  const read = () => page.evaluate(async () => {
    const [item] = await navigator.clipboard.read();
    const text = async (kind: string) => (item?.types.includes(kind) ? (await item.getType(kind)).text() : null);
    return { text: await text('text/plain'), html: await text('text/html') };
  });
  const at = await pointAt(page, 'modified', 2, 6);
  await page.mouse.click(at.x, at.y);
  let step = 0;
  for (const keys of [['Control+c'], ['Shift+ArrowDown', 'Control+c'], ['Escape', 'Control+Alt+ArrowDown', 'Control+c'], ['Escape', 'Control+x']]) {
    await page.evaluate(() => navigator.clipboard.writeText('nothing'));
    for (const key of keys) await page.keyboard.press(key);
    await still(page);
    step += 1;
    same(`${step} ${keys.at(-1)}`, { copied: await read(), shown: await told(page) });
  }
});

test('the Tab key can be taken from the text', async ({ page, same }) => {
  await open(page, { original, modified });
  const at = await pointAt(page, 'modified', 2, 6);
  await page.mouse.click(at.x, at.y);
  await page.keyboard.press('Tab');
  same('Tab goes on', await told(page));
  await page.mouse.click(at.x, at.y);
  await page.keyboard.press('Control+m');
  same('switched', await told(page));
  await page.keyboard.press('Control+m');
  same('switched back', await told(page));
});
