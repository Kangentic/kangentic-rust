/**
 * useOverlayPhase's exit fallback: every overlay must still unmount when its
 * exit `animationend` never fires. Chromium dropped it on 1 to 3 percent of
 * closes with animation durations forced to 0s, and a hidden window stalls it.
 * Before the fix that left the overlay mounted forever, because `requestClose`
 * is a no-op once the phase is `exiting`, so Escape, the X, and a backdrop
 * click all went dead.
 *
 * The stylesheet `beforeAll` installs reproduces the failure on demand instead
 * of waiting for the rare real drop: `animation: none` never dispatches
 * `animationend` at all, which is the exact condition the fallback covers.
 */
import { test, expect } from '@playwright/test';
import { launchPage, waitForBoard, createProject, createTask } from './helpers';
import type { Browser, Page } from '@playwright/test';

const PROJECT_NAME = `Overlay Exit Fallback Test ${Date.now()}`;
let browser: Browser;
let page: Page;

test.beforeAll(async () => {
  const result = await launchPage();
  browser = result.browser;
  page = result.page;
  await createProject(page, PROJECT_NAME);

  // Installed once for the whole file: a stylesheet rule, not an inline style,
  // so it keeps matching every future element that picks up one of these exit
  // classes across all tests below. `!important` beats index.css's own
  // same-specificity class rule regardless of injection order.
  await page.addStyleTag({
    content:
      '.overlay-content-out, .overlay-backdrop-out, .overlay-panel-out, ' +
      '.overlay-popover-out, .overlay-command-bar-out { animation: none !important; }',
  });
});

test.afterAll(async () => {
  await browser?.close();
});

test.describe('Overlay exit fallback (animationend never fires)', () => {
  test('New Task dialog (BaseDialog, dialog variant) still closes on Escape', async () => {
    const column = page.locator('[data-swimlane-name="To Do"]');
    await column.locator('text=Add task').click();

    const dialog = page.getByTestId('new-task-dialog');
    await expect(dialog).toBeVisible();

    await page.keyboard.press('Escape');

    // EXIT_FALLBACK_MS is 300ms; give real headroom over that for CI/local
    // timing variance. Without the fallback this dialog stays mounted
    // indefinitely, so a generous timeout costs nothing on the passing path.
    await expect(dialog).toHaveCount(0, { timeout: 5000 });
  });

  test('Settings panel (SettingsPanelShell, panel variant) still closes on Escape', async () => {
    await page.locator('[data-testid="settings-button"]').click();

    const panel = page.getByTestId('settings-panel');
    await expect(panel).toBeVisible();

    await page.keyboard.press('Escape');

    await expect(panel).toHaveCount(0, { timeout: 5000 });
  });

  test('Task-detail window (WindowFrame, dialog variant) still closes on Escape', async () => {
    // WindowFrame is the site the fix touched directly: it used to run its OWN
    // private 300ms fallback (removed) and now relies solely on the hook's.
    // This is the regression test for that removal.
    const title = `Overlay Fallback Task ${Date.now()}`;
    await createTask(page, title);

    const card = page.locator('[data-testid="swimlane"]').locator(`text=${title}`).first();
    await card.click();

    const detailDialog = page.getByTestId('task-detail-dialog');
    await expect(detailDialog).toBeVisible();

    await page.keyboard.press('Escape');

    await expect(detailDialog).toHaveCount(0, { timeout: 5000 });
    await waitForBoard(page);
  });

  test('an overlay stays at least as long as the longest closing animation', async () => {
    await page.locator('[data-swimlane-name="To Do"]').locator('text=Add task').click();
    await expect(page.getByTestId('new-task-dialog')).toBeVisible();

    await page.evaluate(() => {
      const target = window as unknown as { __closingTook: number | null };
      target.__closingTook = null;
      let closingSince: number | null = null;
      const observer = new MutationObserver(() => {
        const dialog = document.querySelector('[data-testid="new-task-dialog"]');
        if (closingSince === null && document.querySelector('.overlay-content-out')) closingSince = performance.now();
        if (closingSince !== null && !dialog) {
          target.__closingTook = performance.now() - closingSince;
          observer.disconnect();
        }
      });
      observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['class'] });
    });
    await page.keyboard.press('Escape');

    const closingTook = () => page.evaluate(() => (window as unknown as { __closingTook: number | null }).__closingTook);
    await expect.poll(closingTook, { timeout: 5000 }).not.toBeNull();
    const longest = await page.evaluate(() => {
      const style = getComputedStyle(document.documentElement);
      const times = ['overlay', 'popover', 'panel', 'command-bar'].map((kind) => {
        const written = style.getPropertyValue(`--${kind}-exit-duration`).trim();
        return parseFloat(written) * (written.endsWith('ms') ? 1 : 1000);
      });
      return Math.max(...times);
    });
    expect(longest).toBeGreaterThan(0);
    expect(await closingTook()).toBeGreaterThanOrEqual(longest);
  });

  test('a popover opened again while it closes stays, also after the time of the first close', async () => {
    const outcome = await page.evaluate(async () => {
      const frame = () => new Promise<void>((resolve) => { requestAnimationFrame(() => resolve()); });
      const until = async (isTrue: () => boolean): Promise<boolean> => {
        const deadline = performance.now() + 5000;
        while (!isTrue()) {
          if (performance.now() > deadline) return false;
          await frame();
        }
        return true;
      };
      const button = document.querySelector<HTMLElement>('[data-testid="board-filter-btn"]');
      const isClosing = () => document.querySelector('.overlay-popover-out') !== null;
      const isOpen = () => document.querySelector('[data-testid="filter-priority"]') !== null && !isClosing();
      button?.click();
      if (!await until(isOpen)) return 'did not open';
      button?.click();
      if (!await until(isClosing)) return 'did not start to close';
      button?.click();
      if (!await until(isOpen)) return 'did not open again';
      // Three times the time after which an overlay leaves without its animation.
      const watchedUntil = performance.now() + 900;
      while (performance.now() < watchedUntil) {
        if (!isOpen()) return 'went away again';
        await frame();
      }
      return 'stayed';
    });
    expect(outcome).toBe('stayed');
    await page.locator('[data-testid="board-filter-btn"]').click();
    await expect(page.locator('[data-testid="filter-priority"]')).toHaveCount(0);
  });
});
