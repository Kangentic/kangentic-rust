/**
 * A session runs on the clock of its recording: it ends, moves its card, and starts over under loop=1.
 */
import { expect, type Page } from '@playwright/test';
import { SESSION_API_CLIENT, SESSION_MIDDLEWARE, SESSION_VALIDATE, TASK_AUTH, TASK_MIDDLEWARE, TASK_VALIDATE } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene, SCENE_MARKERS, DemoElectronWindow, DemoMonitorWindow, monitorRow, floatingWindowState, encodeState, streamedBytes } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/**
 * A task-detail window on "Add rate limiting", whose session the board seeds IDLE, at the default
 * rect, so the window mounts its terminal on the grid the recording fits and takes the live path
 * rather than the frame fallback.
 */
const RATE_LIMIT_WINDOW_STATE = floatingWindowState('task-cw-rate-limit', 'Add rate limiting');

test('loop=1 starts a finished session over, and without it the session stays finished', async ({ page }) => {
  // The currency-a11y recording runs 20 seconds and ends with Copilot idle, so it is the one
  // session that completes a whole cycle inside a test. Under loop=1 it goes back to working
  // after a beat; without it, needs-you is where it stays.
  test.setTimeout(120_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const session = 'sess-ob-currency-a11y';

  await gotoScene(page, { view: 'monitor', embed: '1', loop: '1' });
  await SCENE_MARKERS.monitor(page);
  expect((await monitorRow(page, session))?.activity).toBe('thinking');
  await expect.poll(async () => (await monitorRow(page, session))?.activity, { timeout: 45_000 }).toBe('idle');
  await expect.poll(async () => (await monitorRow(page, session))?.activity, { timeout: 30_000 }).toBe('thinking');

  await gotoScene(page, { view: 'monitor', embed: '1' });
  await SCENE_MARKERS.monitor(page);
  await expect.poll(async () => (await monitorRow(page, session))?.activity, { timeout: 45_000 }).toBe('idle');
  // Well past the loop's pause: a frame that was not asked to loop must stay put.
  await page.waitForTimeout(12_000);
  expect((await monitorRow(page, session))?.activity).toBe('idle');
  expect(getUnexpectedErrors()).toEqual([]);
});

/** The column a board card sits in, by its name, or null when the board does not draw it. */
function laneOfCard(page: Page, taskId: string): Promise<string | null> {
  return page.evaluate((id) => {
    const card = document.querySelector(`[data-swimlane-name] [data-task-id="${id}"]`);
    return card?.closest('[data-swimlane-name]')?.getAttribute('data-swimlane-name') ?? null;
  }, taskId);
}

test('task-mcp plays its kangentic_* calls through to the move, and loop=1 opens them again', async ({ page }) => {
  // The still paints the moment the first three calls have printed (the scene marker holds that);
  // live, the session's clock runs on from there to kangentic_move_task, about eleven seconds, and
  // loop=1 starts the same stretch over after its pause. The Monitor peek follows the replay
  // whether or not the window's terminal shows it, so it is what this reads. The move is read by
  // its printed result, which holds from the recording's end until the loop restarts: the peek
  // naming kangentic_move_task itself lasts about a second, which a poll on a loaded runner can miss.
  test.setTimeout(120_000);
  const moveResult = 'Moving "Validate request bodies" (#68) to Testing';
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const peekOf = (): Promise<string> => page.evaluate((id) => {
    const row = ((window as unknown as DemoMonitorWindow).__mockMonitorRows ?? []).find((candidate) => candidate.sessionId === id);
    return (row?.outputPeek ?? []).join(' | ');
  }, SESSION_VALIDATE);
  // The scene's timeline: when the move's result lands, the card moves as main moves it, and the
  // Monitor row's column follows; the loop's restart puts both back with the terminal.
  const validateLane = (): Promise<string | null> => laneOfCard(page, TASK_VALIDATE);
  await gotoScene(page, { view: 'task-mcp', embed: '1', loop: '1' });
  await expect(page.locator('[data-testid="task-title-text"]')).toHaveText('Validate request bodies');
  const opening = await peekOf();
  expect(opening, 'the session opens on the third call\'s result').toContain('Merge: no automations.');
  expect(opening, 'the session opens before the move').not.toContain(moveResult);
  expect(await validateLane(), 'the card opens in Code Review').toBe('Code Review');
  await expect.poll(peekOf, { timeout: 30_000, message: 'the replay reaches the move' }).toContain(moveResult);
  await expect.poll(validateLane, { timeout: 5_000, message: 'the move\'s result moves the card' }).toBe('Testing');
  await expect.poll(async () => (await monitorRow(page, SESSION_VALIDATE))?.columnName, { timeout: 5_000 }).toBe('Testing');
  await expect.poll(peekOf, { timeout: 40_000, message: 'loop=1 opens the calls again' }).toContain('Merge: no automations.');
  await expect.poll(validateLane, { timeout: 5_000, message: 'the restart puts the card back' }).toBe('Code Review');
  expect((await monitorRow(page, SESSION_VALIDATE))?.columnName).toBe('Code Review');
  expect((await monitorRow(page, SESSION_VALIDATE))?.activity).toBe('thinking');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('without loop=1 the timeline still moves the card once, and nothing puts it back', async ({ page }) => {
  // The timeline rides the session's clock, which runs in every live frame; only the restart is
  // loop=1's. A still arms no clock, so its card stays in Code Review (the BOOTABLE loop's marker).
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'task-mcp', embed: '1' });
  // Every push main would send for an agent's move, counted from here on.
  await page.evaluate(() => {
    const target = window as unknown as { __mockFireTaskUpdatedByAgent?: (...args: unknown[]) => void; __agentMovePushes: number };
    const original = target.__mockFireTaskUpdatedByAgent;
    target.__agentMovePushes = 0;
    target.__mockFireTaskUpdatedByAgent = (...args: unknown[]) => {
      target.__agentMovePushes += 1;
      original?.(...args);
    };
  });
  const agentMovePushes = (): Promise<number> => page.evaluate(() => (window as unknown as { __agentMovePushes: number }).__agentMovePushes);
  const validateLane = (): Promise<string | null> => laneOfCard(page, TASK_VALIDATE);
  await expect.poll(validateLane, { timeout: 30_000 }).toBe('Testing');
  await expect.poll(agentMovePushes).toBe(1);
  // A terminal that mounts after the session's end asks for its scrollback, which schedules the
  // session's clock again, and the end lands at once. The move is main's, made once, so two more
  // mounts move nothing.
  for (let mount = 0; mount < 2; mount += 1) {
    await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), SESSION_VALIDATE);
  }
  await page.waitForTimeout(1_500);
  expect(await agentMovePushes()).toBe(1);
  expect(await validateLane()).toBe('Testing');
  expect(getUnexpectedErrors()).toEqual([]);
});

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
  await SCENE_MARKERS.workflows(page);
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

test('loop=1 leaves a session that was never working alone', async ({ page }) => {
  // Every session with a recording gets a replay entry, but only one the board seeds as WORKING
  // carries a tail: the rest are already at their recording's end, so their clock lands the
  // moment a terminal mounts. Looping those would flip an idle session to working and blank its
  // terminal, having no opening frame to repaint from and no chunk left to schedule. The
  // reachable case is a visitor opening a task window on such a session, which is a task-window
  // mount on the grid its recording fits, so the frame-fallback guard never sees it.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'task', embed: '1', loop: '1', state: encodeState(RATE_LIMIT_WINDOW_STATE) });
  await expect(page.locator('[data-testid="task-title-text"]')).toHaveText('Add rate limiting');
  expect((await monitorRow(page, 'sess-cw-rate-limit'))?.activity).toBe('idle');
  // Its recording is already at its end, so nothing should reach the terminal at all. A wrongly
  // armed cycle announces itself here first: it clears the screen and repaints an opening frame
  // this session does not have, which is a blank terminal. Twice the loop's six-second pause.
  expect(await streamedBytes(page, 'sess-cw-rate-limit', 15_000)).toBe(0);
  expect((await monitorRow(page, 'sess-cw-rate-limit'))?.activity).toBe('idle');
  expect(getUnexpectedErrors()).toEqual([]);
});
