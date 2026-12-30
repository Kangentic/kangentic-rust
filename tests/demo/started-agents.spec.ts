/**
 * A card dragged into a column and a new Command Terminal start from a recorded boot.
 */
import { expect, type Page } from '@playwright/test';
import { DEMO_SCENE_TASKS, DEMO_HOST_AGENT_MODELS, PROJECT_REDIS, TASK_REDIS_OBJECT_FREQ } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene, DemoElectronWindow, monitorFields, recordingRequests, firstStreamedSession } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/**
 * A spawn's boot has to ARRIVE, whichever path carries it. Bytes replay only into a terminal whose
 * grid equals the recording's; any other grid plays the recording's frames instead. Both reach the
 * page through the mock's onData path, which is what the bottom-panel case below proves at a grid
 * no font size can ever reconcile, so one listener observes either path and the grid does not have
 * to be classified first.
 *
 * `streamed` is armed by the caller BEFORE the spawn, and that timing is the whole point: a boot
 * recording is short and plays out in seconds, so a listener attached after the fact hears an
 * already-finished session and reports silence. An earlier version classified the grid first and
 * only then attached a listener on the non-fitting branch. That branch is unreachable on a machine
 * whose fonts fit the recorded grid, so it went green on Windows and failed on CI's Linux runner,
 * where it spent its whole budget waiting for a fit that never comes and then heard nothing.
 */
async function expectStreamedOrStill(page: Page, sessionId: string, streamed: Promise<string | null>): Promise<void> {
  expect(await streamed).toBe(sessionId);
}

async function dragCardToColumn(page: Page, title: string, column: string): Promise<void> {
  const card = page.locator('[data-testid="swimlane"]').locator(`text=${title}`).first();
  const target = page.locator(`[data-swimlane-name="${column}"]`);
  await expect(card).toBeVisible();
  await expect(target).toBeVisible();
  const cardBox = await card.boundingBox();
  const targetBox = await target.boundingBox();
  if (!cardBox || !targetBox) throw new Error(`no geometry for "${title}" or "${column}"`);
  await page.mouse.move(cardBox.x + cardBox.width / 2, cardBox.y + cardBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(cardBox.x + cardBox.width / 2 + 10, cardBox.y + cardBox.height / 2, { steps: 3 });
  await page.mouse.move(targetBox.x + targetBox.width / 2, targetBox.y + 80, { steps: 15 });
  await page.mouse.up();
}

test('dragging a To Do card into Executing starts its agent from the recorded boot', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'board' });
  // The boot recording is fetched at spawn time (its first window's arrival time is what fires
  // the session's first output), so the request listener attaches before the drag.
  const getRecordingRequests = recordingRequests(page);
  const streamed = firstStreamedSession(page, 20_000);
  await dragCardToColumn(page, 'Add user auth flow', 'Executing');

  // The card now carries a running session, as it would after main's transition engine ran.
  await expect.poll(async () => page.evaluate(async () => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    const tasks = await api.tasks.list();
    const sessions = await api.sessions.list();
    const task = tasks.find((row) => row.title === 'Add user auth flow');
    const session = task?.session_id ? sessions.find((row) => row.id === task.session_id) : undefined;
    return session?.status ?? null;
  }), { timeout: 10_000 }).toBe('running');

  // Opening the card mounts its terminal once the session's first output is reported; the boot
  // recorded for this task in the lane's permission mode replays into it, and the bytes after
  // the mount arrive through the mock's onData path.
  await page.locator('[data-testid="swimlane"]').locator('text=Add user auth flow').first().click();
  await expect(page.locator('[data-testid="task-title-text"]')).toHaveText('Add user auth flow');
  await expect.poll(() => getRecordingRequests().some((url) => url.includes('/recordings/spawn-task-cw-auth-acceptEdits-')), { timeout: 15_000 }).toBe(true);
  const recordingUrl = getRecordingRequests().find((url) => url.includes('/recordings/spawn-task-cw-auth-acceptEdits-')) as string;
  const sessionId = await page.evaluate(async () => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    return (await api.tasks.list()).find((row) => row.title === 'Add user auth flow')?.session_id ?? null;
  });
  expect(sessionId).not.toBeNull();
  await expectStreamedOrStill(page, sessionId as string, streamed);
  // The context bar's spinner gives way to the pills once the session's usage is pushed, a beat
  // after its first output, as main's status-line push does on the desktop.
  await expect(page.getByText('Starting agent...')).toHaveCount(0, { timeout: 15_000 });
  // The recording ships its own last displayed lines beside the stream: the Monitor row's output
  // peek once the boot has played out (too long for this tier to wait on, so the contract is checked).
  const recording = await (await page.request.get(recordingUrl)).json() as { peek?: unknown };
  expect(Array.isArray(recording.peek) && recording.peek.length > 0).toBe(true);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('dragging a card on a host project\'s board starts the host\'s recorded boot, on the host\'s model', async ({ page }) => {
  // A boot on a host is one of the Linux recordings, made on Opus 5.5 with its 200K window. A
  // session started from it once reported the sample install's own Opus 5 (1M), so its card and
  // context bar disagreed with its terminal.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'ssh-remote-project' });
  const getRecordingRequests = recordingRequests(page);
  const objectFreq = DEMO_SCENE_TASKS.find((task) => task.id === TASK_REDIS_OBJECT_FREQ);
  await dragCardToColumn(page, objectFreq?.title ?? '', 'Planning');

  const runningSessionOf = (taskId: string): Promise<string | null> => page.evaluate(async (id) => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    const task = (await api.tasks.list()).find((row) => row.id === id);
    const session = task?.session_id ? (await api.sessions.list()).find((row) => row.id === task.session_id) : undefined;
    return session?.status === 'running' ? session.id : null;
  }, taskId);
  await expect.poll(() => runningSessionOf(TASK_REDIS_OBJECT_FREQ), { timeout: 10_000 }).not.toBeNull();
  const sessionId = await runningSessionOf(TASK_REDIS_OBJECT_FREQ);
  await expect.poll(() => getRecordingRequests().some((url) => url.includes(`/recordings/spawn-${TASK_REDIS_OBJECT_FREQ}-plan-`)), { timeout: 15_000 }).toBe(true);
  expect((await monitorFields(page, sessionId as string))?.modelDisplayName).toBe(DEMO_HOST_AGENT_MODELS.claude.model.displayName);
  await expect(page.locator(`[data-task-id="${TASK_REDIS_OBJECT_FREQ}"]`).first()).toContainText(DEMO_HOST_AGENT_MODELS.claude.model.displayName, { timeout: 15_000 });
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a new Command Terminal on a host project reports the host\'s model, not the sample install\'s', async ({ page }) => {
  // The seed's spawnTransient passes the project to seedUsage, so a terminal started on redis
  // (which lives on a host) takes the host's Opus 5.5 rather than the install's own Claude model.
  // A Command Terminal is the only start a visitor has on redis besides a drag: a resume needs a
  // paused session, and redis's boards hold none. The call goes through the bridge the "New
  // terminal" button calls, since the redis frame has no terminal to tile beside.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'ssh-remote-project' });
  // The Monitor row takes its model from the row's own project, so it cannot tell the seed's usage
  // call apart; the usage the status line would push (getUsage) is what seedUsage fills.
  const reported = await page.evaluate(async (projectId) => {
    const api = (window as unknown as { electronAPI: { sessions: {
      spawnTransient: (input: { projectId: string }) => Promise<{ session: { id: string } }>;
      getUsage: () => Promise<Record<string, { model: { displayName: string } | null; contextWindow: { contextWindowSize: number } }>>;
    } } }).electronAPI;
    const sessionId = (await api.sessions.spawnTransient({ projectId })).session.id;
    const usage = (await api.sessions.getUsage())[sessionId];
    return { model: usage?.model?.displayName ?? null, contextWindowSize: usage?.contextWindow.contextWindowSize ?? null };
  }, PROJECT_REDIS);
  expect(reported).toEqual({
    model: DEMO_HOST_AGENT_MODELS.claude.model.displayName,
    contextWindowSize: DEMO_HOST_AGENT_MODELS.claude.contextWindowSize,
  });
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a new Command Terminal boots the project default agent from the recorded boot', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'board' });
  // Opening the panel reattaches the project's existing Command Terminal (its own recording); "Add
  // terminal" is what spawns another, and that one boots the project's default agent.
  await page.locator('[data-testid="board-command-terminal"]').click();
  await expect(page.locator('[data-testid="command-terminal-new"]')).toBeVisible();
  const streamed = firstStreamedSession(page, 20_000);
  await page.locator('[data-testid="command-terminal-new"]').click();
  await expect.poll(async () => page.evaluate(async () => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    const sessions = await api.sessions.list();
    return sessions.filter((row) => row.transient && row.status === 'running').length;
  }), { timeout: 10_000 }).toBeGreaterThan(1);
  // The project already has a running Command Terminal, so the new window opens tiled beside
  // it and boots the recording made at that size, not the single-window one.
  await expect.poll(() => getRecordingRequests().some((url) => url.includes('/recordings/terminal-proj-contoso-web-tiled-')), { timeout: 15_000 }).toBe(true);
  const sessionId = await page.evaluate(async () => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    const sessions = await api.sessions.list();
    return sessions.filter((row) => row.transient && row.status === 'running' && row.id !== 'sess-cw-terminal-1').map((row) => row.id)[0] ?? null;
  });
  expect(sessionId).not.toBeNull();
  await expectStreamedOrStill(page, sessionId as string, streamed);
  await expect(page.getByText('Starting agent...')).toHaveCount(0, { timeout: 15_000 });
  expect(getUnexpectedErrors()).toEqual([]);
});
