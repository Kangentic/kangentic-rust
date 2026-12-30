/**
 * Which recordings a frame loads, and that a still paints the moment at which the live frame opens.
 */
import { expect, type Page } from '@playwright/test';
import { SESSION_MIDDLEWARE, TASK_VALIDATE } from '../captures/helpers/demo-dataset';
import { server, test, demoUrl, collectUnexpectedErrors, gotoScene, SCENE_MARKERS, DemoElectronWindow, countPeekChanges, encodeState, recordingRequests, Grid, mountedGrid } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

interface DemoRecordingsWindow {
  __demoRecordings: { base: string; sessions: Record<string, { file: string; cols: number; rows: number }> };
  __demoScrollback: Record<string, string>;
}

/** The message trail a session's Monitor card is rendering right now, empty when it draws none. */
function readTrail(page: Page, sessionId: string): Promise<string> {
  return page.evaluate((id) => {
    // Scoped to the card: a terminal tab in the board's bottom panel carries the same id.
    const card = document.querySelector(`[data-testid="monitor-card"][data-session-id="${id}"]`);
    return card?.querySelector('[data-testid="monitor-card-trail"]')?.textContent ?? '';
  }, sessionId);
}

/**
 * How many DISTINCT message trails a session's Monitor CARD renders over the given span.
 *
 * The rendered text, not the mock's state: the point of the trail is what a visitor reads on the
 * card, and the peek counterpart above deliberately measures the row instead.
 */
async function countTrailChanges(page: Page, sessionId: string, spanMs: number): Promise<number> {
  return page.evaluate(({ id, span }) => new Promise<number>((resolve) => {
    let previous: string | null = null;
    let changes = 0;
    const read = (): string => {
      // Scoped to the card: a terminal tab in the board's bottom panel carries the same id.
      const card = document.querySelector(`[data-testid="monitor-card"][data-session-id="${id}"]`);
      return card?.querySelector('[data-testid="monitor-card-trail"]')?.textContent ?? '';
    };
    const timer = setInterval(() => {
      const text = read();
      if (previous !== null && text !== previous) changes += 1;
      previous = text;
    }, 100);
    setTimeout(() => { clearInterval(timer); resolve(changes); }, span);
  }), { id: sessionId, span: spanMs });
}

/** The same session's tiled recording (manifest geometry taskWindowTiled, measured at the rig's 2x launch). */
const MIDDLEWARE_TILED_GRID: Grid = { cols: 115, rows: 37 };

test('still=1 paints every terminal from the seed and fetches no recording', async ({ page }) => {
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'task', embed: '1', still: '1' });
  await SCENE_MARKERS.task(page);
  expect(getRecordingRequests()).toEqual([]);
});

test('a scene-only row\'s recorded sessions are loaded once, by a frame that names the row, and never by a board', async ({ page }) => {
  // The row's frames, diff, peeks and trail are its own script, not the eager seed: demo/boot.js
  // writes it into the page ahead of the seed only when the scene's rows name it (demo-dataset.ts,
  // buildDemoSceneRowScripts).
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const rowRequests: string[] = [];
  page.on('request', (request) => { if (request.url().includes('/scene-rows/')) rowRequests.push(request.url()); });
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  await SCENE_MARKERS.board(page);
  expect(rowRequests).toEqual([]);

  await gotoScene(page, { view: 'task-mcp', embed: '1', still: '1' });
  await SCENE_MARKERS['task-mcp'](page);
  expect(rowRequests).toHaveLength(1);
  expect(rowRequests[0]).toMatch(new RegExp(`/scene-rows/${TASK_VALIDATE}-[0-9a-f]{8}\\.js$`));
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a scene-only row whose script does not load refuses the frame by name rather than booting without it', async ({ page }) => {
  await page.route('**/scene-rows/*', (route) => route.fulfill({ status: 404, contentType: 'text/plain', body: 'missing' }));
  await page.goto(demoUrl({ view: 'task-mcp', embed: '1', still: '1' }));
  const errorCard = page.locator('[data-testid="demo-error"]');
  await expect(errorCard).toBeVisible();
  await expect(errorCard).toContainText(`The recorded sessions of the scene-only task "${TASK_VALIDATE}" did not load.`);
  // Nothing was seeded, as for every other refusal: applyScene returns before __demoApplyFixture.
  await expect(page.locator('[data-swimlane-name]')).toHaveCount(0);
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-ready');
});

test('a recorded Send\'s rest frame loads once, on the frame whose scene shows its session finished, and never on a board', async ({ page }) => {
  // The frame is the size of a whole conversation, so it rides in its own script rather than the
  // seed every frame loads (demo-dataset.ts, buildDemoSendFrameScripts).
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const frameRequests: string[] = [];
  page.on('request', (request) => { if (request.url().includes('/send-frames/')) frameRequests.push(request.url()); });
  await gotoScene(page, { view: 'board', embed: '1', still: '1' });
  await SCENE_MARKERS.board(page);
  expect(frameRequests).toEqual([]);

  await gotoScene(page, { view: 'browser', embed: '1', still: '1' });
  expect(frameRequests).toHaveLength(1);
  expect(frameRequests[0]).toMatch(new RegExp(`/send-frames/${SESSION_MIDDLEWARE}-[0-9a-f]{8}\\.js$`));
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a recorded Send whose rest frame does not load refuses the frame by name rather than booting without it', async ({ page }) => {
  await page.route('**/send-frames/*', (route) => route.fulfill({ status: 404, contentType: 'text/plain', body: 'missing' }));
  await page.goto(demoUrl({ view: 'browser', embed: '1', still: '1' }));
  const errorCard = page.locator('[data-testid="demo-error"]');
  await expect(errorCard).toBeVisible();
  await expect(errorCard).toContainText(`The frame the session "${SESSION_MIDDLEWARE}" rests on before its recorded Send did not load.`);
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-ready');
});

/** Each row of a painted frame in cells: the text between the autowrap brackets, plus its cursor-forward gaps. */
function frameRowWidths(frame: string): number[] {
  const start = frame.indexOf('\x1b[?7l');
  const end = frame.lastIndexOf('\x1b[?7h');
  if (start === -1 || end === -1 || end < start) return [];
  return frame.slice(start + 5, end).split('\r\n').map((row) => {
    const text = row.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, '');
    const gaps = (row.match(/\x1b\[(\d*)C/g) ?? []).reduce((sum, move) => sum + Number(move.replace(/\D/g, '') || '1'), 0);
    return Array.from(text).length + gaps;
  });
}

test('a still terminal narrower than its recording and not held paints the open frame cut to its grid', async ({ page }) => {
  // The probe that found the gap: the changes scene with the divider at a quarter of the width
  // leaves the terminal well below the hold floor, so the still paints its recording's opening
  // frame into a grid the frame's rows are wider than. Raw, every row wrapped mid-word; fitted,
  // each is cut at the edge the way the live frame's applier cuts it.
  const getRecordingRequests = recordingRequests(page);
  const narrow = { tasks: [{ id: 'task-cw-middleware', detail_view_state: JSON.stringify({ changesOpen: true, changesViewMode: 'split', changesSelectedFile: 'server/routes.ts', changesScope: 'branch', dividerRatio: 0.25 }) }] };
  await gotoScene(page, { view: 'changes', embed: '1', still: '1', state: encodeState(narrow) });
  await SCENE_MARKERS.changes(page);
  const grid = await mountedGrid(page, 'sess-cw-middleware');
  expect(grid).not.toBeNull();
  // Narrower than either layout's recording and past the hold floor, so the terminal kept its own grid.
  expect((grid as Grid).cols).toBeLessThan(MIDDLEWARE_TILED_GRID.cols * 0.6);
  const painted = await page.evaluate(() => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback('sess-cw-middleware'));
  const widths = frameRowWidths(painted);
  expect(widths.length, 'the still was handed over without the autowrap bracket').toBeGreaterThan(0);
  expect(Math.max(...widths)).toBe((grid as Grid).cols);
  expect(getRecordingRequests()).toEqual([]);
});

test('the conversation scene shows the transcript recorded beside the middleware session', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  const transcriptRequests: string[] = [];
  page.on('request', (request) => { if (request.url().includes('/transcripts/')) transcriptRequests.push(request.url()); });
  await gotoScene(page, { view: 'conversation', embed: '1', still: '1' });
  await expect(page.locator('[data-testid="conversation-window"]')).toBeVisible();
  await expect(page.locator('[data-testid="conversation-title"]')).toContainText('Extract auth middleware');
  // Rendered from the transcript, not the mock's empty default. The viewer follows a running
  // session to its newest turn, so what is on screen is the agent's closing message: the same
  // line the recording's trail ends on (tests/unit/demo-transcript-seeded.test.ts ties the two).
  await expect(page.locator('[data-testid="conversation-row-assistant"]').first()).toBeVisible();
  await expect(page.locator('[data-testid="conversation-view"]')).toContainText('Typecheck is clean and the suite passes');
  await expect(page.locator('[data-testid="conversation-empty"]')).toHaveCount(0);
  // The transcript is its own lazy asset: one fetch for the viewer, none of the recordings.
  expect(transcriptRequests).toHaveLength(1);
  const transcript = await (await page.request.get(transcriptRequests[0])).json() as { entries?: unknown[] };
  expect(Array.isArray(transcript.entries) && transcript.entries.length > 10).toBe(true);
  expect(getRecordingRequests()).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a still paints a working session at the moment the live frame opens it', async ({ page }) => {
  // The auth-middleware recording ran until Claude finished. The live frame opens it 90 seconds
  // before that end and streams the rest; a still paints that same moment (the open frame the
  // capture script kept beside the end), so both read working and neither shows the finished
  // answer at first. The flaky-test recording was cut mid-work, shorter than the tail, so its
  // still is its end and it reads working too.
  const readFrames = () => page.evaluate(async () => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    const demo = window as unknown as DemoRecordingsWindow;
    const endFrameOf = async (id: string) => ((await (await fetch(demo.__demoRecordings.base + demo.__demoRecordings.sessions[id].file)).json()) as { serialized: string }).serialized;
    return {
      activity: await api.sessions.getActivity(),
      middlewareSeeded: demo.__demoScrollback['sess-cw-middleware'].length,
      middlewareIsEnd: demo.__demoScrollback['sess-cw-middleware'] === await endFrameOf('sess-cw-middleware'),
      flakyIsEnd: demo.__demoScrollback['sess-pc-flaky-tests'] === await endFrameOf('sess-pc-flaky-tests'),
    };
  });
  await gotoScene(page, { view: 'board', still: '1' });
  await SCENE_MARKERS.board(page);
  const still = await readFrames();
  expect(still.activity['sess-cw-middleware']).toBe('thinking');
  expect(still.activity['sess-pc-flaky-tests']).toBe('thinking');
  expect(still.middlewareSeeded).toBeGreaterThan(0);
  expect(still.middlewareIsEnd).toBe(false);
  expect(still.flakyIsEnd).toBe(true);
  await gotoScene(page, { view: 'board' });
  await SCENE_MARKERS.board(page);
  const live = await readFrames();
  expect(live.activity['sess-cw-middleware']).toBe('thinking');
  expect(live.activity['sess-pc-flaky-tests']).toBe('thinking');
});

test('a live Monitor changes its output peeks as the recordings play, and a still does not', async ({ page }) => {
  // A Monitor row carries the last lines its session's terminal is displaying, and on the desktop
  // those change as the agent works. The frame schedules the recording's own changes on the same
  // clock it replays the bytes on, so the row moves without a terminal being open anywhere. A
  // still has no clock, so its rows must sit exactly where the seed put them: a capture that
  // shot a moving target would give the hero figures a different Monitor every run.
  //
  // This reads the ROW STATE the mock publishes, not the rendered card. Since the Card Preview
  // default is agent-latest-message, a card whose session has a message trail draws the trail and
  // never the peek (MonitorBody drops it from the wanted set); only a session with no trail draws
  // a peek. The card side of both is asserted in the message-trail test below.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'monitor', embed: '1' });
  await SCENE_MARKERS.monitor(page);
  // A positive claim: resolves at the second change, with 12s as the ceiling.
  expect(await countPeekChanges(page, 'sess-cw-api-client', 12_000, 2)).toBeGreaterThan(1);

  await gotoScene(page, { view: 'monitor', embed: '1', still: '1' });
  await SCENE_MARKERS.monitor(page);
  // One window for both stills claims: the row's peek and the card's message trail on the same
  // session and URL both hold where the seed put them.
  const [stillPeekChanges, stillTrailChanges] = await Promise.all([
    countPeekChanges(page, 'sess-cw-api-client', 6_000),
    countTrailChanges(page, 'sess-cw-api-client', 6_000),
  ]);
  await test.step('a still holds its output peek', () => {
    expect(stillPeekChanges).toBe(0);
  });
  await test.step('a still holds the message trail the seed put there', () => {
    expect(stillTrailChanges).toBe(0);
  });
  expect(getUnexpectedErrors()).toEqual([]);
});

test('cards show the agent message trail the recordings carry, and it moves on the session clock', async ({ page }) => {
  // The Card Preview default is agent-latest-message, so a default install prints the agent's
  // newest message where the description used to be. The demo seeds that from each recording's own
  // transcript, on the recording's own clock, so a visitor sees what an install does. Before the
  // trails were seeded every card here fell back to its description and the demo silently showed
  // behaviour no install produces.
  //
  // Two scene loads plus a 60s poll, so the worst case is around 75s. 90s left barely ten
  // seconds of margin, and CI's runner boots the bundle slower than this machine does.
  test.setTimeout(120_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'board' });
  await SCENE_MARKERS.board(page);

  // A board card with a trail draws it INSTEAD of the description, which is the whole change.
  const middlewareCard = page.locator('[data-task-id="task-cw-middleware"]').first();
  await expect(middlewareCard.getByTestId('task-card-trail')).toBeVisible();
  await expect(middlewareCard.getByTestId('task-card-description')).toHaveCount(0);
  const seededLine = (await middlewareCard.getByTestId('task-card-trail').innerText()).trim();
  expect(seededLine.length).toBeGreaterThan(0);

  // The snapshot backs the seed, which is what makes it durable: syncSessions reconciles the store
  // against getMessageTrails(), so a trail only pushed would be dropped on the next re-sync.
  const snapshotSessions = await page.evaluate(async () => {
    const api = (window as unknown as { electronAPI: { sessions: { getMessageTrails?: () => Promise<Record<string, unknown[]>> } } }).electronAPI;
    const trails = (await api.sessions.getMessageTrails?.()) ?? {};
    return Object.entries(trails).filter(([, entries]) => entries.length > 0).map(([id]) => id);
  });
  expect(snapshotSessions).toContain('sess-cw-middleware');

  // On the Monitor, the same session draws the trail and NOT the output peek, because MonitorBody
  // stops asking for a peek once a row has one. A session whose agent has no transcript at all
  // (Copilot here) still draws its peek, which is what the desktop does.
  await gotoScene(page, { view: 'monitor', embed: '1' });
  await SCENE_MARKERS.monitor(page);
  // Scoped to the card: a session's id is also on its terminal tab in the board's bottom panel,
  // which sits earlier in the document, so an unscoped data-session-id lands on the tab.
  const trailCard = page.locator('[data-testid="monitor-card"][data-session-id="sess-cw-api-client"]');
  await expect(trailCard.getByTestId('monitor-card-trail')).toBeVisible();
  await expect(trailCard.getByTestId('monitor-card-peek')).toHaveCount(0);
  const peekCard = page.locator('[data-testid="monitor-card"][data-session-id="sess-ob-currency-a11y"]');
  await expect(peekCard.getByTestId('monitor-card-peek')).toBeVisible();
  await expect(peekCard.getByTestId('monitor-card-trail')).toHaveCount(0);

  // The api-client recording carries one more line after the moment its live frame opens (its
  // "Done." summary, about 24 s in), so the card changes while the visitor watches, on the same
  // clock the terminal replays on. Polled for
  // the change rather than counted over a fixed span: the clock's offsets are the recording's, but
  // when it starts relative to the page rides on how long the bundle takes to boot.
  const openingLine = await readTrail(page, 'sess-cw-api-client');
  expect(openingLine.length).toBeGreaterThan(0);
  await expect.poll(() => readTrail(page, 'sess-cw-api-client'), { timeout: 60_000 }).not.toBe(openingLine);

  // That a still arms no timer and holds the seeded line is asserted with the still peek in the
  // live Monitor test above, which loads the same URL and session.
  expect(getUnexpectedErrors()).toEqual([]);
});

test('the live task scene fetches its session recording from the serving origin', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const getRecordingRequests = recordingRequests(page);
  await gotoScene(page, { view: 'task', embed: '1' });
  await SCENE_MARKERS.task(page);
  await expect.poll(() => getRecordingRequests().length, { timeout: 10_000 }).toBeGreaterThan(0);
  const offOrigin = getRecordingRequests().filter((url) => !url.startsWith(`${server.origin}/`));
  expect(offOrigin).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});
