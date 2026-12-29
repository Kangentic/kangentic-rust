/** The size of an element, as exact as the browser has it. */
import { test } from '../../../../../scripts/port-page/test';

test('each new size is told, until nobody asks any more', async ({ page, same }) => {
  const told = await page.evaluate(async () => {
    const box = document.createElement('div');
    box.style.cssText = 'width: 300.5px; height: 120.25px; padding: 7px; border: 2px solid; box-sizing: content-box;';
    document.body.append(box);
    let tell = () => {};
    const next = () => new Promise<void>((done) => { tell = done; });
    let heard = next();
    const sizes = new window.part.Sizes(box, () => tell());
    await heard;
    for (const [name, value] of [['width', '80.25px'], ['height', '0px'], ['display', 'none'], ['display', 'block']]) {
      heard = next();
      box.style.setProperty(name, value);
      await heard;
    }
    const all = Array.from(sizes.heard());
    let isTold = false;
    tell = () => { isTold = true; };
    sizes.free();
    box.style.width = '500px';
    await new Promise((done) => { requestAnimationFrame(() => requestAnimationFrame(done)); });
    return { all, isTold };
  });
  same('the sizes', told);
});
