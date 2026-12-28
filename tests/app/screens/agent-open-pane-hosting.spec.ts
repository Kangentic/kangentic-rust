/**
 * UI tests for how an agent's `open_pane` push is hosted, beyond the focus
 * arbitration in agent-open-pane-focus.spec.ts.
 *
 * `resolvePaneOpenAction` is unit-tested; these prove the renderer feeds it the
 * right facts and that the parked window it mounts has no side effect on the user:
 *
 * 1. A stale `detailTaskId` naming the task must not swallow the user's next
 *    click on its card. Red: remove `setDetailTaskId(null)` from
 *    `mountParkedDetailWindow`; the click is read as "no change" and the window
 *    stays parked.
 * 2. With the task's Browser popped out, or the in-app Agent Monitor showing its
 *    detail, the push mounts no board window. Red for the pop-out: report it as
 *    false in `hostPane` and a parked window appears. The Monitor case cannot see
 *    that fault, because the parked window reaper closes such a window at once.
 *    The Rust test `the_bridges_of_the_board`
 *    (crates/renderer/window-manager/tests/recorded/bridges.rs) plays that push
 *    on the port and notes every write of a window store.
 * 3. An agent's parked window does not tick the "user has opened a task"
 *    onboarding step; the user's own open does. Red: count dormant windows in
 *    AppLayout's `taskDetailWindowOpen`.
 *
 * Every test launches its own page, so nothing leaks between tests.
 */
import { test, expect, type Page } from '@playwright/test';
import { PROJECT_ID, launch, boardCard, openMonitor, sessionIdOf, byTestId } from './monitor-writes-seed';

test.describe.configure({ mode: 'parallel' });

const TASK_A = 'task-hosting-a';
const TASK_B = 'task-hosting-b';
const ONBOARDING_STEP = 'taskDetailOpened';

const SEED = {
  tasks: [
    { id: TASK_A, displayId: 71, title: 'Hosting Task A', lane: 'Executing', session: true },
    { id: TASK_B, displayId: 72, title: 'Hosting Task B', lane: 'Executing', session: true },
  ],
};

// The bridge does not check the per-project gate, but a pane that mounts in the
// parked window should find it enabled.
const BROWSER_ENABLED = `
  window.__mockPreConfigure(function (state) {
    state.projectConfigs['/mock/monitor-writes'] = { browser: { enabled: true } };
  });
`;

interface StoreHandles {
  __zustandStores: {
    session: { getState: () => { detailTaskId: string | null; browserOpenTasks: Set<string>; setDetailTaskId: (id: string | null) => void } };
    popOut: { getState: () => { setOpen: (keys: string[]) => void } };
  };
}

async function emitAgentOpen(page: Page, taskId: string): Promise<void> {
  await page.evaluate(
    ([projectId, target]) => { window.__mockBrowser?.emitPaneOpenRequest(projectId, target); },
    [PROJECT_ID, taskId],
  );
}

async function browserOpenFlag(page: Page, taskId: string): Promise<boolean> {
  return page.evaluate((target) => (window as unknown as StoreHandles).__zustandStores.session.getState().browserOpenTasks.has(target), taskId);
}

async function detailTaskId(page: Page): Promise<string | null> {
  return page.evaluate(() => (window as unknown as StoreHandles).__zustandStores.session.getState().detailTaskId);
}

/** The windows on the screen that show the task, the parked ones included. */
function windowsOf(page: Page, title: string) {
  return page.locator('[data-testid^="window-frame-"]').filter({ hasText: title });
}

/** Open the welcome checklist and read whether it ticks the task detail step. */
async function expectTaskOpenedStep(page: Page, done: boolean): Promise<void> {
  await page.evaluate(() => {
    (window as unknown as { __zustandStores: { config: { getState: () => { setOnboardingChecklistOpen: (open: boolean) => void } } } })
      .__zustandStores.config.getState().setOnboardingChecklistOpen(true);
  });
  await expect(page.getByTestId(`onboarding-step-${ONBOARDING_STEP}`)).toHaveAttribute('data-done', String(done));
}

/** Two animation frames: React has committed and flushed the effects of whatever just changed. */
async function flushRenderEffects(page: Page): Promise<void> {
  await page.evaluate(() => new Promise<void>((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
  }));
}

test.describe('an agent open_pane push, hosting and its side effects', () => {
  test('a stale detail signal on the task does not swallow the click that shows its parked window', async () => {
    const { browser, page } = await launch(SEED, BROWSER_ENABLED);
    try {
      // Reach the stale signal: the signal names B, but the ownership request never
      // answers, so no window mounts for it (a request main has not resolved yet).
      await page.evaluate((target) => {
        const ownership = window.electronAPI.taskDetailOwnership as unknown as { requestOpen: unknown };
        const stash = window as unknown as { __realRequestOpen: unknown };
        stash.__realRequestOpen = ownership.requestOpen;
        ownership.requestOpen = () => new Promise(() => undefined);
        (window as unknown as StoreHandles).__zustandStores.session.getState().setDetailTaskId(target);
      }, TASK_B);
      expect(await detailTaskId(page)).toBe(TASK_B);
      await expect(windowsOf(page, 'Hosting Task B')).toHaveCount(0);
      await page.evaluate(() => {
        const ownership = window.electronAPI.taskDetailOwnership as unknown as { requestOpen: unknown };
        ownership.requestOpen = (window as unknown as { __realRequestOpen: unknown }).__realRequestOpen;
      });

      await emitAgentOpen(page, TASK_B);
      const frame = windowsOf(page, 'Hosting Task B');
      await expect(frame).toHaveCount(1, { timeout: 10000 });
      await expect(frame).toHaveCSS('opacity', '0');
      const parked = await frame.getAttribute('data-testid');
      // The signal is let go of, which is what lets the next click register.
      await expect.poll(() => detailTaskId(page), { timeout: 5000 }).toBeNull();

      await boardCard(page, TASK_B).click();
      await expect(frame).toHaveCSS('opacity', '1', { timeout: 10000 });
      await expect(frame).toHaveAttribute('data-testid', String(parked));
      await expect(frame).toHaveCount(1);
    } finally {
      await browser.close();
    }
  });

  test('a push mounts no window while the task\'s Browser pop-out is open', async () => {
    const { browser, page } = await launch(SEED, BROWSER_ENABLED);
    try {
      await page.evaluate(([projectId, target]) => {
        (window as unknown as StoreHandles).__zustandStores.popOut.getState().setOpen([`browser:${projectId}:${target}`]);
      }, [PROJECT_ID, TASK_A]);
      await emitAgentOpen(page, TASK_A);
      // The flag is set before the host is resolved, so once it shows the host decision has run.
      await expect.poll(() => browserOpenFlag(page, TASK_A), { timeout: 5000 }).toBe(true);
      await flushRenderEffects(page);
      await expect(page.locator('#window-layer-root [data-testid^="window-frame-"]')).toHaveCount(0);
    } finally {
      await browser.close();
    }
  });

  test('a push mounts no board window while the Agent Monitor shows the task\'s detail', async () => {
    const { browser, page } = await launch(SEED, BROWSER_ENABLED);
    try {
      await openMonitor(page);
      await byTestId(page, 'monitor-page').locator(`[data-session-id="${sessionIdOf(TASK_A)}"] [data-testid="monitor-card-title"]`).click();
      await expect(page.locator('#monitor-detail-layer-root [data-testid^="window-frame-"]')).toHaveCount(1);
      await emitAgentOpen(page, TASK_A);
      await expect.poll(() => browserOpenFlag(page, TASK_A), { timeout: 5000 }).toBe(true);
      await flushRenderEffects(page);
      await expect(page.locator('#window-layer-root [data-testid^="window-frame-"]')).toHaveCount(0);
    } finally {
      await browser.close();
    }
  });

  test('an agent\'s parked window does not mark the user as having opened a task', async () => {
    const { browser, page } = await launch(SEED, BROWSER_ENABLED);
    try {
      await emitAgentOpen(page, TASK_A);
      await expect(windowsOf(page, 'Hosting Task A')).toHaveCSS('opacity', '0', { timeout: 10000 });
      // The step is stamped by an effect on the window set, which has run by now.
      await flushRenderEffects(page);
      await expectTaskOpenedStep(page, false);
    } finally {
      await browser.close();
    }
  });

  test('the user\'s own open of a task marks the onboarding step', async () => {
    const { browser, page } = await launch(SEED, BROWSER_ENABLED);
    try {
      await boardCard(page, TASK_A).click();
      await expect(windowsOf(page, 'Hosting Task A')).toHaveCSS('opacity', '1', { timeout: 10000 });
      await expectTaskOpenedStep(page, true);
    } finally {
      await browser.close();
    }
  });
});
