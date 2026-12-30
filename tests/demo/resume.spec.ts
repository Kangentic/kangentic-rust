/**
 * A session that is paused and resumed goes on where the recording says.
 */
import { expect, type Page, type Locator } from '@playwright/test';
import { DEMO_SESSIONS, DEMO_TASKS, SESSION_MIDDLEWARE, SESSION_WEBSOCKET, TASK_MIDDLEWARE, TASK_WEBSOCKET } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene, DemoElectronWindow, monitorFields, countPeekChanges, recordingRequests, stripAnsi, firstStreamedSession, mountedGrid } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/** The ids of every session row the mock lists for one task. */
function sessionIdsForTask(page: Page, taskId: string): Promise<string[]> {
  return page.evaluate(async (wantedTaskId) => {
    const sessions = await (window as unknown as DemoElectronWindow).electronAPI.sessions.list();
    return sessions.filter((session) => session.taskId === wantedTaskId).map((session) => session.id);
  }, taskId);
}

/**
 * Clicks a task window's session toggle while it offers Resume, and waits for the resume to
 * settle. Not on the accessible name: it reads Pause once the session row is active, which can
 * land while the resume is still in flight. The state attribute reads active only once the toggle
 * has settled.
 */
async function resumeAndSettle(toggle: Locator): Promise<void> {
  await toggle.click();
  await expect(toggle).toHaveAttribute('data-session-state', 'active');
}

test('a resuming card comes back in the live frame the way a Resume click does', async ({ page }) => {
  // A still holds the moment (the per-scene boot above). Live, the seed plays what main sends:
  // first output a beat after page open, then the status line's usage, so the card ends on its
  // model and the Monitor row gains its model and context with it.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'session-resume', embed: '1' });
  const card = page.locator(`[data-task-id="${TASK_WEBSOCKET}"]`);
  // The resume starts when the frame reveals, as auto-resume starts once the desktop's window is
  // up, so a live visitor sees the moment the scene is named for. Started at page open, it had
  // already resolved by the reveal.
  expect(await card.locator('[data-testid="usage-bar"]').textContent()).toContain('Resuming agent...');
  await expect(card.locator('[data-testid="usage-bar-model"]')).toBeVisible({ timeout: 10_000 });
  // Its first output is timed off the recorded resume boot, so the frame fetched it.
  expect(getRecordingRequests().some((url) => url.includes('/recordings/resume-sess-cw-websocket-'))).toBe(true);
  await expect(card.locator('[data-testid="usage-bar"]')).not.toContainText('Resuming agent...');
  const websocket = DEMO_SESSIONS.find((session) => session.id === SESSION_WEBSOCKET);
  await expect.poll(() => monitorFields(page, SESSION_WEBSOCKET)).toMatchObject({
    modelDisplayName: websocket?.model?.displayName, contextPercent: websocket?.contextPercent,
  });
  // The paused card stays paused: a session paused on purpose does not come back on relaunch.
  await expect(page.locator('[data-task-id="task-cw-empty-states"] [data-testid="status-bar"]')).toContainText('Paused');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('resuming a paused card keeps what its agent last said, and the card never reads Starting agent', async ({ page }) => {
  // A resume continues the paused session's transcript, and main's trail tracker reads its tail on
  // the new session's first read, so the card shows the previous run's last line at once rather
  // than falling back to the task description. The resume goes through the bridge method the
  // task window's Resume control calls.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'session-resume', embed: '1', still: '1' });
  const pausedCard = page.locator('[data-task-id="task-cw-empty-states"]');
  await expect(pausedCard.locator('[data-testid="task-card-trail"]')).toHaveCount(0);
  const footerLabels: string[] = [];
  await page.exposeFunction('__recordFooter', (label: string) => { footerLabels.push(label); });
  await page.evaluate(() => {
    const read = () => document.querySelector('[data-task-id="task-cw-empty-states"] [data-testid="usage-bar"]')?.textContent ?? '';
    new MutationObserver(() => { (window as unknown as { __recordFooter: (label: string) => void }).__recordFooter(read()); })
      .observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  await page.evaluate(() => (window as unknown as { electronAPI: { sessions: { resume: (taskId: string) => Promise<unknown> } } })
    .electronAPI.sessions.resume('task-cw-empty-states'));
  await expect(pausedCard.locator('[data-testid="task-card-trail"]')).toBeVisible({ timeout: 10_000 });
  await expect(pausedCard.locator('[data-testid="usage-bar-model"]')).toBeVisible({ timeout: 10_000 });
  // Between the resume and the model, the spinner says Resuming the whole way through.
  expect(footerLabels.some((label) => label.includes('Resuming agent...'))).toBe(true);
  expect(footerLabels.some((label) => label.includes('Starting agent...'))).toBe(false);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('pausing and resuming a working agent brings back the same session and view, not a fresh boot', async ({ page }) => {
  // Main clears the task's session pointer on a pause and finds the paused record again on
  // Resume, and the respawn carries the paused terminal's scrollback over. The demo once read
  // only the pointer, so a Pause then Resume started the task's recorded boot from scratch.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'task', embed: '1' });
  const toggle = page.locator('[data-testid="header-toggle-session-btn"]');
  await expect(toggle).toHaveAccessibleName('Pause session');
  await toggle.click();
  await expect.poll(async () => (await monitorFields(page, SESSION_MIDDLEWARE))?.status).toBe('suspended');
  // A paused agent stops: its Monitor peek, which changes every 2.5 to 6 seconds while the
  // recording plays, holds still for longer than the longest gap.
  expect(await countPeekChanges(page, SESSION_MIDDLEWARE, 7000)).toBe(0);

  // Pausing closed the window; the card reopens it on the Resume prompt.
  await page.locator(`[data-task-id="${TASK_MIDDLEWARE}"]`).click();
  await expect(toggle).toHaveAccessibleName('Resume session');
  await resumeAndSettle(toggle);

  const readRows = () => page.evaluate(async (taskId) => {
    const sessions = await (window as unknown as { electronAPI: { sessions: { list: () => Promise<Array<{ id: string; taskId: string; status: string; resuming: boolean }>> } } }).electronAPI.sessions.list();
    return sessions.filter((session) => session.taskId === taskId).map((session) => ({ id: session.id, status: session.status, resuming: session.resuming }));
  }, TASK_MIDDLEWARE);
  // The task's only row is the resume: main deletes the paused row when it respawns.
  const rows = await readRows();
  expect(rows).toHaveLength(1);
  expect(rows[0]).toMatchObject({ status: 'running', resuming: true });
  expect(rows[0].id).toContain('-resumed-');

  // The terminal opens on the conversation the paused one showed, not on a fresh CLI's prompt.
  const handed = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), rows[0].id));
  expect(handed).toContain('routes file');
  expect(handed).not.toContain('Try "');
  // And it stays there: a resumed agent waits for the user, so nothing streams on.
  const handedAgain = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), rows[0].id));
  expect(handedAgain).toBe(handed);
  // The usage carries over once the resumed agent's status line lands.
  await expect.poll(() => monitorFields(page, rows[0].id), { timeout: 10_000 }).toMatchObject({ status: 'running', contextPercent: DEMO_SESSIONS.find((session) => session.id === SESSION_MIDDLEWARE)?.contextPercent });
  // Paused mid-recording, so the recorded resume boot, which reprints the WHOLE conversation,
  // would show what the frame had not reached: it is never fetched.
  expect(getRecordingRequests().filter((url) => url.includes('/recordings/resume-'))).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('resuming a session paused at its recording\'s end replays the recorded resume boot', async ({ page }) => {
  // The WebSocket session waits on the user at its recording's end, so the conversation a real
  // resume reprints is exactly the one the frame showed: Resume plays the boot the capture matrix
  // recorded (claude --resume, resume-<sessionId>.json) rather than freezing the paused frame.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'board', embed: '1' });
  const card = page.locator(`[data-task-id="${TASK_WEBSOCKET}"]`);
  const toggle = page.locator('[data-testid="header-toggle-session-btn"]');
  await card.click();
  await expect(toggle).toHaveAccessibleName('Pause session');
  await toggle.click();
  await expect.poll(async () => (await monitorFields(page, SESSION_WEBSOCKET))?.status).toBe('suspended');
  await card.click();
  await expect(toggle).toHaveAccessibleName('Resume session');
  await resumeAndSettle(toggle);

  await expect.poll(() => getRecordingRequests().some((url) => url.includes('/recordings/resume-sess-cw-websocket-')), { timeout: 10_000 }).toBe(true);
  const resumedId = await sessionIdsForTask(page, TASK_WEBSOCKET);
  expect(resumedId).toHaveLength(1);
  // The card goes from Resuming to its model once the boot's first output and usage land.
  await expect(card.locator('[data-testid="usage-bar-model"]')).toBeVisible({ timeout: 10_000 });
  // The terminal was handed the resumed CLI reprinting the session's own conversation.
  const handed = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), resumedId[0]));
  expect(handed).toContain('exponential');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a second Pause then Resume on that same session replays the recorded resume boot again', async ({ page }) => {
  // The sibling test above resumes a session paused at its own recording's end, and that resume
  // boot itself counts as "at its end" the moment it starts (resumeBootEntry's endMs: 0), so a
  // SECOND Pause then Resume must replay the same recorded resume boot again rather than freezing
  // whatever frame the resumed terminal happened to show. The lookup for which resume-*.json to
  // fetch has to walk back through recordedIdBySession to the ORIGINAL dataset session
  // (sess-cw-websocket): the first resumed session's own id has no resume-*.json recording of its
  // own, since only an original seeded session was ever captured pausing at a recording's end.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'board', embed: '1' });
  const card = page.locator(`[data-task-id="${TASK_WEBSOCKET}"]`);
  const toggle = page.locator('[data-testid="header-toggle-session-btn"]');

  // First cycle: identical to the sibling test above.
  await card.click();
  await expect(toggle).toHaveAccessibleName('Pause session');
  await toggle.click();
  await expect.poll(async () => (await monitorFields(page, SESSION_WEBSOCKET))?.status).toBe('suspended');
  await card.click();
  await expect(toggle).toHaveAccessibleName('Resume session');
  await resumeAndSettle(toggle);
  await expect.poll(() => getRecordingRequests().some((url) => url.includes('/recordings/resume-sess-cw-websocket-')), { timeout: 10_000 }).toBe(true);
  const firstResumedIds = await sessionIdsForTask(page, TASK_WEBSOCKET);
  expect(firstResumedIds).toHaveLength(1);
  const firstResumed = firstResumedIds[0];
  expect(firstResumed).toContain('-resumed-');
  await expect(card.locator('[data-testid="usage-bar-model"]')).toBeVisible({ timeout: 10_000 });

  // Second cycle, on the resumed session. The window stays open across a resume (only a pause
  // closes it), so there is no card click to reopen it before pausing again here.
  await toggle.click();
  await expect.poll(async () => (await monitorFields(page, firstResumed))?.status).toBe('suspended');
  await card.click();
  await expect(toggle).toHaveAccessibleName('Resume session');
  // Listen for streamed bytes BEFORE the click that starts the second resume: the resume-boot
  // path streams the recording live through onData, while a frozen fallback emits nothing at all,
  // so which one (if either) streams for the new session id is the direct signal that the second
  // resume took the boot-replay branch rather than silently falling back to a frozen frame.
  const pendingStreamedSessionId = firstStreamedSession(page, 8000);
  await resumeAndSettle(toggle);

  const secondResumedIds = await sessionIdsForTask(page, TASK_WEBSOCKET);
  expect(secondResumedIds).toHaveLength(1);
  const secondResumed = secondResumedIds[0];
  expect(secondResumed).not.toBe(firstResumed);
  expect(secondResumed).toContain('-resumed-');

  expect(await pendingStreamedSessionId).toBe(secondResumed);
  await expect(card.locator('[data-testid="usage-bar-model"]')).toBeVisible({ timeout: 10_000 });

  const handedSecond = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), secondResumed));
  expect(handedSecond).toContain('exponential');

  const description = DEMO_TASKS.find((task) => task.id === TASK_WEBSOCKET)?.description;
  expect((await monitorFields(page, secondResumed))?.description).toBe(description);

  expect(getUnexpectedErrors()).toEqual([]);
});

test('a second Pause then Resume on a working agent frozen mid-recording opens on the same frame, not a later one', async ({ page }) => {
  // The middleware session pauses mid-recording (the sibling test above), so its resume takes the
  // frozen-frame path rather than replaying a recorded resume boot. A session resumed that way is
  // itself pausable and resumable again, and on a SECOND cycle the seed must carry the ORIGINAL
  // freeze forward rather than re-deriving a later one from a fresh wall-clock elapsed time: "a
  // session already frozen by an earlier resume stays on its frame". So the second resumed
  // terminal must open on exactly the frame the first one did, not one further into the recording.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'task', embed: '1' });
  const toggle = page.locator('[data-testid="header-toggle-session-btn"]');
  const readScrollback = async (sessionId: string): Promise<string> => {
    // Read only once the renderer has resized this session's own terminal: getScrollback fits its
    // frozen frame to the LAST grid it was told about (mountedGeometry), which is unset until that
    // resize call lands. A read before it returns the raw frame and a read after returns the
    // grid-fitted one, a difference the fitter introduces on its own and not the bug this guards.
    await expect.poll(() => mountedGrid(page, sessionId), { timeout: 10_000 }).not.toBeNull();
    return stripAnsi(await page.evaluate((id) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(id), sessionId));
  };

  // First cycle.
  await expect(toggle).toHaveAccessibleName('Pause session');
  await toggle.click();
  await expect.poll(async () => (await monitorFields(page, SESSION_MIDDLEWARE))?.status).toBe('suspended');
  await page.locator(`[data-task-id="${TASK_MIDDLEWARE}"]`).click();
  await expect(toggle).toHaveAccessibleName('Resume session');
  await resumeAndSettle(toggle);

  const firstResumedIds = await sessionIdsForTask(page, TASK_MIDDLEWARE);
  expect(firstResumedIds).toHaveLength(1);
  const firstResumed = firstResumedIds[0];
  const firstView = await readScrollback(firstResumed);
  expect(firstView).toContain('routes file');

  // A fixed wait, not a poll: the divergence a wrong re-derivation would introduce grows with REAL
  // wall-clock time since the ORIGINAL session's own start, so the gap between cycles has to be an
  // actual span of elapsed time, not a condition to poll for.
  await page.waitForTimeout(4000);

  // Second cycle, on the resumed session.
  await toggle.click();
  await expect.poll(async () => (await monitorFields(page, firstResumed))?.status).toBe('suspended');
  await page.locator(`[data-task-id="${TASK_MIDDLEWARE}"]`).click();
  await expect(toggle).toHaveAccessibleName('Resume session');
  await resumeAndSettle(toggle);

  const secondResumedIds = await sessionIdsForTask(page, TASK_MIDDLEWARE);
  expect(secondResumedIds).toHaveLength(1);
  const secondResumed = secondResumedIds[0];
  expect(secondResumed).not.toBe(firstResumed);
  const secondView = await readScrollback(secondResumed);
  expect(secondView).toBe(firstView);

  // No recorded resume boot was fetched at either cycle: the session paused before its recording
  // reached its own end, so both resumes carried the frozen frame over instead.
  expect(getRecordingRequests().filter((url) => url.includes('/recordings/resume-'))).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});
