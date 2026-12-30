/**
 * A frame draws no focus outline for its own clicks until a visitor presses something.
 */
import { expect } from '@playwright/test';
import { test, gotoScene } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('a frame draws no focus outline for its own clicks, and a visitor\'s first key brings it back', async ({ page }) => {
  // The language scene's pose opens the restart prompt with synthesized clicks, and BaseDialog's
  // focus trap focuses its close button. Chromium counts only trusted input, so it matches
  // :focus-visible there, where a desktop mouse pick does not (demo/README.md, Focus rings).
  await gotoScene(page, { view: 'settings-language', embed: '1', still: '1' });
  const readFocus = () => page.evaluate(() => {
    const active = document.activeElement;
    return {
      inPrompt: Boolean(active?.closest('[data-testid="language-restart-confirm"]')),
      focusVisible: Boolean(active?.matches(':focus-visible')),
      outline: active ? getComputedStyle(active).outlineStyle : '',
    };
  });
  expect(await readFocus()).toEqual({ inPrompt: true, focusVisible: true, outline: 'none' });
  // A text field keeps its outline, since Chromium draws one after a mouse click too: a field and
  // a button styled alike, each focused by script, before and after the visitor's key.
  const probeOutlines = () => page.evaluate(() => {
    if (!document.getElementById('outline-probe-field')) {
      const style = document.createElement('style');
      style.textContent = '#outline-probe-field:focus-visible, #outline-probe-button:focus-visible { outline: 2px solid rgb(255, 0, 0); }';
      document.head.appendChild(style);
      const field = document.createElement('input');
      field.id = 'outline-probe-field';
      const button = document.createElement('button');
      button.id = 'outline-probe-button';
      button.textContent = 'probe';
      document.body.append(field, button);
    }
    const outlineOf = (id: string): string => {
      const element = document.getElementById(id) as HTMLElement;
      element.focus({ preventScroll: true });
      return getComputedStyle(element).outlineStyle;
    };
    return { field: outlineOf('outline-probe-field'), button: outlineOf('outline-probe-button') };
  });
  expect(await probeOutlines()).toEqual({ field: 'solid', button: 'none' });
  await page.keyboard.press('Shift');
  await expect.poll(probeOutlines).toEqual({ field: 'solid', button: 'solid' });
});

test('a synthesized pointer or key does not lift the focus outline suppression, a real mouse press does', async ({ page }) => {
  // The mark comes off on the first TRUSTED pointerdown or keydown (demo/boot.js, Focus rings).
  // The key half is the test above; this holds the pointer half and the isTrusted guard that keeps
  // a scene's own synthesized events (its boot click, a choreography) from lifting it. It reads the
  // mark itself rather than an outline, because after a mouse input Chromium stops matching :focus-visible
  // for a script focus, so an outline read would pass with or without the suppression.
  await gotoScene(page, { view: 'settings-language', embed: '1', still: '1' });
  const html = page.locator('html');
  await expect(html).toHaveAttribute('data-demo-untouched', '');

  // The listeners are synchronous, so the read in the same evaluate is the answer.
  const untouchedAfterSynthesizedInput = await page.evaluate(() => {
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, composed: true }));
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift', bubbles: true, composed: true }));
    return document.documentElement.hasAttribute('data-demo-untouched');
  });
  expect(untouchedAfterSynthesizedInput).toBe(true);

  // A press on the prompt's heading does nothing: it is neither a control nor the backdrop.
  const heading = await page.locator('[data-testid="language-restart-confirm"] h3').boundingBox();
  if (!heading) throw new Error('the restart prompt has no heading to press');
  await page.mouse.move(heading.x + heading.width / 2, heading.y + heading.height / 2);
  await page.mouse.down();
  await page.mouse.up();
  await expect(html).not.toHaveAttribute('data-demo-untouched');
});
