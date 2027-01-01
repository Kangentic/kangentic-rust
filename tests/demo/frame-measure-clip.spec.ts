/**
 * The poster gate's measure of a sandboxed board. It measures a page made up here and needs no build of the demo. It is TypeScript
 * because `measureFrame` is, which the capture rig and the gate share.
 */
import { expect, test } from '@playwright/test';
import { measureFrame } from '../captures/helpers/frame-measure';

// The Artifacts viewer is a same-origin frame (#guest) whose boards are sandboxed frames. No script
// can read a board's text, so without its box the poster gate compared the board's glyphs on Windows
// and macOS, where every OS draws them its own way.
test('measureFrame masks the part of a sandboxed board on screen inside a same-origin frame', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 400 });
  await page.setContent('<!doctype html><html><body style="margin:0"><iframe id="guest" style="position:absolute;left:100px;top:50px;width:400px;height:200px;border:0"></iframe></body></html>');
  await page.evaluate(() => {
    const guest = document.querySelector<HTMLIFrameElement>('#guest')?.contentDocument;
    if (!guest) throw new Error('the guest frame has no document');
    const board = (style: string): string => `<iframe sandbox="allow-scripts" srcdoc="<p>board text</p>" style="position:absolute;border:0;${style}"></iframe>`;
    guest.body.style.margin = '0';
    guest.body.innerHTML = [
      board('left:20px;top:30px;width:100px;height:80px'),
      // Panned past the viewer's right and bottom edges.
      board('left:350px;top:150px;width:300px;height:300px'),
      // Wholly out of view.
      board('left:900px;top:0;width:100px;height:100px'),
    ].join('');
  });

  const measure = await measureFrame(page);
  expect(measure.textNodes, 'a board\'s text is never held').toHaveLength(0);
  expect(measure.unmeasuredText).toEqual([
    { x: 120, y: 80, width: 100, height: 80 },
    { x: 450, y: 200, width: 50, height: 50 },
  ]);
});
