/**
 * Regression test: Done animation survives a null dnd-kit rect when a
 * worktree exists and checkPendingChanges fires.
 *
 * The original bug (v0.19.0): in useBoardDragDrop.handleDragEnd, when
 * `active.rect.current.initial` was null (cleared by structural-sharing
 * re-renders triggered mid-drag by a checkPendingChanges IPC round-trip),
 * the code bypassed setCompletingTask entirely and called moveTask directly.
 * Both the FlyingCard fly-into-dropzone animation and the grow-in intro were
 * silently skipped even though the move still landed.
 *
 * The fix: dragStartRectRef snapshots getBoundingClientRect() in handleDragStart
 * and is used as a fallback when dnd-kit's initial rect is null. The direct-
 * bypass branch now only fires when BOTH sources are unavailable.
 *
 * This spec covers the gap left by move-to-done-no-snapback.spec.ts, which
 * uses worktree_path: null. With no worktree, checkPendingChanges is never
 * called, so the structural-sharing reshuffle that cleared dnd-kit's rect
 * (the original trigger) cannot happen. This spec uses worktree_path: non-null
 * so the IPC round-trip does fire, matching the real failure mode.
 *
 * Test strategy:
 *   - Task has worktree_path so checkPendingChanges IS called
 *   - checkPendingChanges returns clean (hasPendingChanges: false) so the
 *     animated path fires without a dialog (clean drops never show the dialog)
 *   - A MutationObserver installed before the drag records whether a flying card
 *     was ever drawn. It is gone again by the time the Done column shows the task.
 *   - The spec cannot force dnd-kit's rect to null, so it covers the drop with a
 *     worktree, not the fallback itself.
 */
import { test, expect } from '@playwright/test';
import { chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite } from './helpers';

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-done-wt-rect-fallback';
const TASK_ID = 'task-done-wt-rect-fallback';

async function launch(): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady(VITE_URL);
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const page = await context.newPage();

  // checkPendingChanges returns clean (hasPendingChanges: false) so the
  // animated path fires without a dialog - clean drops never show the dialog.
  const preConfigScript = `
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      state.projects.push({
        id: '${PROJECT_ID}',
        name: 'Worktree Rect Fallback Test',
        path: '/mock/wt-rect-fallback-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });
      var laneIds = {};
      state.DEFAULT_SWIMLANES.forEach(function (s, i) {
        var id = 'lane-wt-' + s.name.toLowerCase().replace(/\\s+/g, '-');
        laneIds[s.name] = id;
        state.swimlanes.push(Object.assign({}, s, {
          id: id,
          position: i,
          created_at: ts,
        }));
      });
      state.tasks.push({
        id: '${TASK_ID}',
        title: 'Worktree Animate Me',
        description: 'Task with a worktree - checkPendingChanges will fire',
        swimlane_id: laneIds['Executing'],
        position: 0,
        agent: 'claude',
        session_id: null,
        worktree_path: '/mock/wt/animate-me',
        branch_name: 'animate-me-abcd1234',
        pr_number: null,
        pr_url: null,
        base_branch: 'main',
        use_worktree: 1,
        labels: [],
        priority: 0,
        attachment_count: 0,
        archived_at: null,
        created_at: ts,
        updated_at: ts,
      });
      return { currentProjectId: '${PROJECT_ID}' };
    });
  `;

  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(preConfigScript);
  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });
  return { browser, page };
}

/** Notes whether a flying card is ever drawn, since it is gone again within a second. */
async function watchForFlyingCard(page: Page): Promise<void> {
  await page.evaluate(() => {
    const probe = window as unknown as { __flyingCardSeen: boolean };
    probe.__flyingCardSeen = false;
    new MutationObserver(() => {
      if (document.querySelector('.flying-card')) probe.__flyingCardSeen = true;
    }).observe(document.body, { childList: true, subtree: true });
  });
}

/**
 * Drag a task card to a named column using the robust pattern from
 * move-to-done-confirm.spec.ts: polls the board store's activeTask instead of
 * relying on fixed waits, and polls the drop-zone-active class before releasing
 * the mouse so the drop registers after the hover state is confirmed.
 */
async function dragTaskToColumn(page: Page, taskTitle: string, targetColumn: string): Promise<void> {
  const card = page.locator('[data-testid="swimlane"]').locator(`text=${taskTitle}`).first();
  await card.waitFor({ state: 'visible', timeout: 5000 });

  const target = page.locator(`[data-swimlane-name="${targetColumn}"]`);
  await target.waitFor({ state: 'visible', timeout: 5000 });

  await page.evaluate((col: string) => {
    document.querySelector(`[data-swimlane-name="${col}"]`)?.scrollIntoView({ inline: 'nearest', behavior: 'instant' });
  }, targetColumn);

  // boundingBox() forces a layout flush - scroll geometry is accurate without a fixed wait.
  const cardBox = await card.boundingBox();
  const targetBox = await target.boundingBox();
  if (!cardBox || !targetBox) throw new Error('Could not get bounding boxes for drag');

  const startX = cardBox.x + cardBox.width / 2;
  const startY = cardBox.y + cardBox.height / 2;
  const endX = targetBox.x + targetBox.width / 2;
  const endY = targetBox.y + 120;

  await page.mouse.move(startX, startY);
  await page.mouse.down();
  // The 10px shift + steps satisfies dnd-kit's PointerSensor activation distance.
  // Poll the store's activeTask instead of guessing with a sleep.
  await page.mouse.move(startX + 10, startY, { steps: 3 });
  await expect.poll(async () => page.evaluate(() => {
    const stores = (window as unknown as {
      __zustandStores?: { board: { getState: () => { activeTask: { id: string } | null } } };
    }).__zustandStores;
    return stores?.board.getState().activeTask !== null;
  }), { timeout: 2000 }).toBe(true);

  await page.mouse.move(endX, endY, { steps: 15 });
  // DoneSwimlane toggles the `drop-zone-active` class via dnd-kit's isOver.
  // Poll for it so the drop fires only after the hover state is registered.
  await expect(target.locator('.drop-zone-active')).toBeVisible({ timeout: 2000 });

  await page.mouse.up();
  // The caller asserts what the drop did.
}

test.describe('Move to Done - worktree-path rect fallback', () => {
  test('a worktree task with a clean check flies into Done', async () => {
    // This test covers the most representative failure mode of the original bug.
    // With worktree_path set, checkPendingChanges is called concurrently with
    // the drop's flight. The check causes a re-render mid-drag that could clear
    // dnd-kit's initial rect. The fix (dragStartRectRef snapshot) keeps the card
    // flying even when that rect is null at drop time.
    const { browser, page } = await launch();

    try {
      await page.locator('[data-swimlane-name="Done"]').waitFor({ state: 'visible', timeout: 15000 });
      await expect(
        page.locator('[data-swimlane-name="Executing"]').locator('text=Worktree Animate Me'),
      ).toBeVisible();

      await watchForFlyingCard(page);

      await dragTaskToColumn(page, 'Worktree Animate Me', 'Done');

      const done = page.locator('[data-swimlane-name="Done"]');
      await expect(done.getByText('Completed (1)')).toBeVisible();
      await expect(done.locator('[data-testid="compact-title"]').filter({ hasText: 'Worktree Animate Me' })).toBeVisible();
      await expect(page.locator('.flying-card')).toHaveCount(0);
      // The card flew there. A drop that skipped the flight lands without one.
      expect(await page.evaluate(() => (window as unknown as { __flyingCardSeen: boolean }).__flyingCardSeen)).toBe(true);
    } finally {
      await browser.close();
    }
  });

  // Trimmed (test-suite audit): "the probe always fires for worktree tasks" is
  // the same spy on the same drag in move-to-done-confirm.spec.ts.
});
