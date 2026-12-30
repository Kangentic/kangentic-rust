/**
 * What happens in a frame after a minute or more, seen with the page's clock moved on. It stays in TypeScript until the browser part in
 * Rust can move a page's clock.
 */
import { expect } from '@playwright/test';
import { SESSION_API_CLIENT, SESSION_MIDDLEWARE, TASK_AUTH, TASK_MIDDLEWARE } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene, expectWorkflowsScene, type DemoElectronWindow } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

interface ActivitySnapshotWindow {
  electronAPI: {
    sessions: {
      getActivityStats: (sessionId: string) => Promise<{
        activity: string;
        msSinceLastSignal: number | null;
        recentTransitions: Array<{ to: string; trigger: string }>;
      } | null>;
    };
  };
}

test('the activity overlay\'s snapshot follows the session clock live, and a still keeps the seeded one', async ({ page }) => {
  // Main takes the snapshot when it is asked, so the time since a session's last signal counts up
  // between the overlay's polls, and a session whose recording ends is idle with the engine's
  // event:idle step logged. A still keeps what the seed built, so it is the same frame every time.
  test.setTimeout(90_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const snapshot = (): ReturnType<ActivitySnapshotWindow['electronAPI']['sessions']['getActivityStats']> => page.evaluate(
    (sessionId) => (window as unknown as ActivitySnapshotWindow).electronAPI.sessions.getActivityStats(sessionId),
    SESSION_API_CLIENT,
  );
  await page.clock.install();
  await gotoScene(page, { view: 'activity-overlay', embed: '1' });
  await expect(page.locator('[data-testid="activity-debug-overlay"]')).toBeVisible();
  const opening = await snapshot();
  expect(opening?.activity).toBe('thinking');
  await page.clock.fastForward(5_000);
  const later = await snapshot();
  expect((later?.msSinceLastSignal ?? 0) - (opening?.msSinceLastSignal ?? 0)).toBeGreaterThanOrEqual(4_000);
  // api-client's 25 s stretch ends and its turn with it.
  await page.clock.fastForward(22_000);
  await expect.poll(async () => (await snapshot())?.activity).toBe('idle');
  const finished = await snapshot();
  expect(finished?.recentTransitions.at(-1)).toMatchObject({ to: 'idle', trigger: 'event:idle' });

  await gotoScene(page, { view: 'activity-overlay', embed: '1', still: '1' });
  await expect(page.locator('[data-testid="activity-debug-overlay"]')).toBeVisible();
  const stillOpening = await snapshot();
  await page.clock.fastForward(5_000);
  expect((await snapshot())?.msSinceLastSignal).toBe(stillOpening?.msSinceLastSignal);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('workflows: the middleware step finishes its route, the engine starts Add user auth flow, and loop=1 undoes both', async ({ page }) => {
  // The step lands when the middleware session's recorded turn ends, 90 s after the frame opens,
  // so the test moves page time rather than waiting for it: Playwright's clock fires the session
  // clock's timers in their order, as real time would. Reduced motion holds the choreography at
  // rest, so no drag is in flight when time jumps.
  test.setTimeout(120_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.clock.install();
  await gotoScene(page, { view: 'workflows', embed: '1', loop: '1' });
  await expectWorkflowsScene(page);
  const view = page.locator('[data-testid="workflows-view"]');
  const currentStep = (taskId: string) => view.locator(`[data-testid="workflow-canvas-card"][data-workflow-task-key="${taskId}"] [data-step-state="current"]`);
  const links = (state: string) => view.locator(`path.react-flow__edge-path[data-link-state="${state}"]`);
  await expect(currentStep(TASK_MIDDLEWARE)).toHaveAttribute('aria-label', 'Executing: now');
  await expect(currentStep(TASK_AUTH)).toHaveAttribute('aria-label', 'To Do: now');

  await page.clock.fastForward(91_000);
  // Middleware is done (its route ended at Executing), which meets its two links; auth's only
  // blocker is done, so it starts in Planning. Refactor API error handling still waits on rate limiting.
  await expect(currentStep(TASK_MIDDLEWARE)).toHaveAttribute('aria-label', 'Done: now');
  await expect(links('satisfied')).toHaveCount(4);
  await expect(links('pending')).toHaveCount(1);
  await expect(currentStep(TASK_AUTH)).toHaveAttribute('aria-label', 'Planning: now');
  await expect.poll(() => page.evaluate(async (taskId) => {
    const sessions = await (window as unknown as DemoElectronWindow).electronAPI.sessions.list();
    return sessions.some((session) => session.taskId === taskId && session.status === 'running');
  }, TASK_AUTH), { message: 'the start runs auth\'s agent, from its recorded plan-mode boot' }).toBe(true);
  // A terminal that mounts after the end asks for its scrollback, which schedules the session's
  // clock again and lands its end at once. Main moved the cards once: a second run would move an
  // archived card that is no longer on the board, and stack a second undo for the restart.
  for (let mount = 0; mount < 2; mount += 1) {
    await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), SESSION_MIDDLEWARE);
  }
  await page.clock.fastForward(500);
  expect(getUnexpectedErrors(), 'a mount after the end runs no move again').toEqual([]);
  await expect(currentStep(TASK_AUTH)).toHaveAttribute('aria-label', 'Planning: now');

  // The restart pause, then the session starts its stretch over and the workflow is back where it opened.
  await page.clock.fastForward(7_000);
  await expect(currentStep(TASK_MIDDLEWARE)).toHaveAttribute('aria-label', 'Executing: now');
  await expect(currentStep(TASK_AUTH)).toHaveAttribute('aria-label', 'To Do: now');
  await expect(links('satisfied')).toHaveCount(2);
  await expect(links('pending')).toHaveCount(3);
  expect(getUnexpectedErrors()).toEqual([]);
});
