/**
 * The Command Terminals of the demo: tiled, finished and stopped.
 */
import { expect } from '@playwright/test';
import { DEMO_SESSIONS, SESSION_CONTOSO_TERMINAL } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene, DemoElectronWindow, DemoMonitorWindow, encodeState, mountedGrid } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('a still of the tiled Command Terminals paints the first window from its tiled recording', async ({ page }) => {
  // The scene's pose opens the first window, which paints at its single width, and then docks the
  // second beside it. A still has no clock to repaint from, so the seed repaints it for the tiled
  // layout (repaintStill). Without that it kept the single recording's frame cut to the narrower
  // pane, with its closing rows wrapped: the poster the site crops showed the wrong run. The two
  // recordings are separate runs of one prompt: the tiled one's turn ends "Cogitated for 36s", the
  // single one's "Churned for 9s". Single words, since a frame moves the cursor over a space.
  await gotoScene(page, { view: 'command-terminal-tiled', embed: '1', still: '1' });
  const paintedFrame = () => page.evaluate((sessionId) => (window as unknown as { __demoPainted?: Record<string, { frame: string }> }).__demoPainted?.[sessionId]?.frame ?? '', SESSION_CONTOSO_TERMINAL);
  await expect.poll(paintedFrame, { timeout: 10_000 }).toContain('Cogitated');
  expect(await paintedFrame()).not.toContain('Churned');
});

test('a finished Command Terminal that tiles beside a new one rests on its tiled run\'s end and plays none of it on', async ({ page }) => {
  // The tiled recording is a second, longer run of the prompt (70 s against the single's 46 s),
  // and the session's clock is the single's, which the idle session has already reached. So the
  // tiled run ends with it (playedEndMs): the window repaints once, to the tiled run's final frame,
  // and then receives nothing. It used to replay the 24 s the tiled run outlasted the single, a
  // working agent repainted every 110 ms under a card that read finished. Read off the data path,
  // so it holds whether the pane takes bytes or the emulator's frames.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript((sessionId) => {
    const received: string[] = [];
    (window as unknown as { __tiledTerminalData: string[] }).__tiledTerminalData = received;
    (window as unknown as { __mockDataListeners: Array<(id: string, data: string) => void> }).__mockDataListeners = [
      (id, data) => { if (id === sessionId) received.push(data); },
    ];
  }, SESSION_CONTOSO_TERMINAL);
  await gotoScene(page, { view: 'command-terminal-tiled', embed: '1' });
  const received = () => page.evaluate(() => (window as unknown as { __tiledTerminalData: string[] }).__tiledTerminalData.slice());
  await expect.poll(async () => (await received()).some((data) => data.includes('Cogitated')), { timeout: 10_000 }).toBe(true);
  const settled = (await received()).length;
  // A run still playing repaints every REPAINT_INTERVAL_MS, so two seconds of nothing is many of them.
  await page.waitForTimeout(2000);
  expect((await received()).length, 'a finished session receives nothing once it has repainted').toBe(settled);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('Stop on the tiled scene\'s second Command Terminal takes its Monitor row and its replay with it', async ({ page }) => {
  // killTransient is main's endCommandTerminal: the terminal's row goes, and with it the Monitor's
  // row, since main's snapshot reads the live sessions. The seed also forgets the session's replay,
  // so a stopped terminal has nothing left to read back. What the replay's clock would emit is the
  // next test's: by the time this scene reaches its pose the second window's boot is over, so
  // watching its data path here would assert nothing.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'command-terminal-tiled', embed: '1' });
  const secondWindow = page.locator('[data-command-slot="slot-2"]');
  const sessionId = await secondWindow.locator('[data-testid="command-bar-terminal-pane"]').getAttribute('data-session-id');
  if (!sessionId) throw new Error('the scene docked no second terminal');
  const monitorHas = () => page.evaluate((id) => ((window as unknown as DemoMonitorWindow).__mockMonitorRows ?? []).some((row) => row.sessionId === id), sessionId);
  const registryHas = () => page.evaluate(async (id) => (await (window as unknown as DemoElectronWindow).electronAPI.sessions.list()).some((row) => row.id === id), sessionId);
  const scrollback = () => page.evaluate((id) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(id), sessionId);
  await expect.poll(monitorHas, { message: 'a running Command Terminal is a Monitor row' }).toBe(true);
  expect(await registryHas(), 'and a live session').toBe(true);
  expect((await scrollback()).length, 'its replay has a screen to read back').toBeGreaterThan(0);

  await secondWindow.locator('[data-testid="command-bar-terminate-button"]').click();
  await expect(secondWindow).toHaveCount(0);
  await expect.poll(monitorHas, { message: 'Stop takes the terminal\'s Monitor row' }).toBe(false);
  expect(await registryHas(), 'and the session').toBe(false);
  expect(await scrollback(), 'a stopped terminal has no replay left to read back').toBe('');
  expect(getUnexpectedErrors()).toEqual([]);
});

interface StopTap {
  /** Chunks delivered through the mock's data path, per session. */
  chunks: Record<string, number>;
  /** The session the tap stopped on its first chunk, and whether its Monitor row still existed when it did. */
  stopped: { sessionId: string; rowExisted: boolean } | null;
  /** Each session's chunk count at the moment its killTransient resolved. */
  killedAt: Record<string, number>;
  arm: () => void;
}

test('Stop on a Command Terminal ends its recorded boot: no chunk reaches it once Stop returns', async ({ page }) => {
  // The seed ends the replay of a stopped terminal, or its clock would go on emitting into nothing,
  // one more each time a visitor starts and stops one. A project with no Command Terminal yet boots
  // its first alone, on the recording's own grid, so its chunks go out as bytes through the mock's
  // data path; a terminal on any other grid is fed by the emulator, whose repaints already stop
  // when the pane unmounts, so it would show nothing here. The stop is made in the page, from the
  // tap, at the boot's FIRST chunk, because a Playwright round trip (a hundred milliseconds or
  // more) can land after the next one and would leave nothing to suppress.
  test.setTimeout(60_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript(() => {
    const WINDOW = '[data-testid="command-terminal-window"]';
    const chunks: Record<string, number> = {};
    let armed = false;
    const tap: StopTap = { chunks, stopped: null, killedAt: {}, arm: () => { armed = true; } };
    (window as unknown as { __stopTap: StopTap }).__stopTap = tap;
    // The mock adds its listeners to this list rather than replacing it (mock-electron-api.js).
    (window as unknown as { __mockDataListeners: Array<(sessionId: string, data: string) => void> }).__mockDataListeners = [
      (sessionId) => {
        chunks[sessionId] = (chunks[sessionId] ?? 0) + 1;
        if (!armed) return;
        const pane = document.querySelector(`${WINDOW} [data-testid="command-bar-terminal-pane"]`);
        if (pane?.getAttribute('data-session-id') !== sessionId) return;
        armed = false;
        const rows = (window as unknown as { __mockMonitorRows?: Array<{ sessionId: string }> }).__mockMonitorRows ?? [];
        tap.stopped = { sessionId, rowExisted: rows.some((row) => row.sessionId === sessionId) };
        setTimeout(() => document.querySelector<HTMLElement>(`${WINDOW} [data-testid="command-bar-terminate-button"]`)?.click(), 0);
      },
    ];
  });
  await gotoScene(page, { view: 'board' });
  // spring-petclinic has no Command Terminal yet, so the panel opens empty and New conversation
  // boots one alone.
  await page.locator('[data-testid="sidebar-project-list"]').getByText('spring-pet', { exact: false }).first().click();
  // Chunks are counted at the moment killTransient resolves, in the page: that is after the seed
  // has ended the replay and taken the row, so a chunk between the click and then is legitimate,
  // and a poll from here would read the count too late to tell (the whole boot is over within
  // about a second).
  await page.evaluate(() => {
    const tap = (window as unknown as { __stopTap: StopTap }).__stopTap;
    const sessions = (window as unknown as { electronAPI: { sessions: { killTransient: (sessionId: string) => Promise<unknown> } } }).electronAPI.sessions;
    const seeded = sessions.killTransient;
    sessions.killTransient = (sessionId) => seeded.call(sessions, sessionId).then((result) => {
      tap.killedAt[sessionId] = tap.chunks[sessionId] ?? 0;
      return result;
    });
    tap.arm();
  });
  await page.locator('[data-testid="board-command-terminal"]').click();
  await page.locator('[data-testid="command-terminal-start-new"]').click();
  const readTap = () => page.evaluate(() => {
    const { chunks, stopped, killedAt } = (window as unknown as { __stopTap: StopTap }).__stopTap;
    return { chunks: { ...chunks }, stopped, killedAt: { ...killedAt } };
  });
  await expect.poll(async () => (await readTap()).stopped, { timeout: 15_000, message: 'the terminal streamed and was stopped on its first chunk' }).not.toBeNull();
  const stopped = (await readTap()).stopped;
  if (!stopped) throw new Error('the tap never stopped a terminal');
  expect(stopped.rowExisted, 'the Monitor knew the terminal before it was stopped').toBe(true);
  // A fresh spawn. Had the project switch not landed before the panel opened, it would reattach
  // the sample install's own terminal, whose repaints the unmount guard silences and which proves nothing.
  expect(DEMO_SESSIONS.map((session) => session.id), 'a new session, not a seeded one reattached').not.toContain(stopped.sessionId);
  await expect.poll(async () => (await readTap()).killedAt[stopped.sessionId], { message: 'killTransient resolved' }).toBeGreaterThan(0);
  const chunksAtKill = (await readTap()).killedAt[stopped.sessionId];
  // Whether this run fed the terminal bytes (where the check has teeth) or the emulator's frames.
  const replayMode = await page.evaluate((id) => (window as unknown as { __demoReplayMode?: Record<string, string> }).__demoReplayMode?.[id] ?? 'none', stopped.sessionId);
  test.info().annotations.push({ type: 'replay mode', description: replayMode });
  // A fixed window, since nothing can be polled for "never": the rest of the boot is a few hundred
  // milliseconds apart and over within about a second of its first chunk, so two seconds has room
  // to catch a clock left running.
  await page.waitForTimeout(2_000);
  expect((await readTap()).chunks[stopped.sessionId], 'no chunk reaches a stopped terminal').toBe(chunksAtKill);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a Command Terminal that tiles beside a new one repaints from the boot recorded at the tiled width', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  // The panel opens maximized, as in the tiled scene: in the 1600px frame only a maximized panel
  // holds two terminals at the 650px floor, and at its default place the second would open
  // expanded over the first instead of tiling beside it. The panel keeps a place per grid shape,
  // and the terminal opens alone before the second joins it, so both shapes are placed.
  const maximizedPlace = { x: 0.18, y: 0.15, w: 0.64, h: 0.7, maximized: true };
  const maximizedPanel = { config: { commandTerminalPanelByShape: { one: maximizedPlace, two: maximizedPlace } } };
  await gotoScene(page, { view: 'board', state: encodeState(maximizedPanel) });
  // spring-petclinic has no Command Terminal yet, so New conversation boots one alone, at the
  // single-window width.
  await page.locator('[data-testid="sidebar-project-list"]').getByText('spring-pet', { exact: false }).first().click();
  await page.locator('[data-testid="board-command-terminal"]').click();
  await page.locator('[data-testid="command-terminal-start-new"]').click();
  await expect(page.locator('[data-testid="command-terminal-new"]')).toBeVisible();
  const transientIds = () => page.evaluate(async () => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    const sessions = await api.sessions.list();
    return sessions.filter((row) => row.transient && row.status === 'running' && row.projectId === 'proj-spring-petclinic').map((row) => row.id);
  });
  await expect.poll(transientIds, { timeout: 10_000 }).toHaveLength(1);
  const [firstId] = await transientIds();
  // Let that terminal mount alone first: the repaint under test is what its resize triggers. Its
  // resize is only the FIRST thing a mount does; the renderer then asks for the scrollback, and
  // the seed answers with the boot (a frame through the emulator, or the bytes) and starts the
  // terminal's replay. A tile that lands in between is repainted by the resize AND superseded by
  // that late scrollback answer (the repaint's emulator start is replaced, so it emits nothing
  // and the boot reaches the terminal as the getScrollback result instead of a pushed chunk).
  // So wait for the boot to be in place: the seed notes the replay mode when it answers, and
  // for a frame-fed terminal the painted frame once the emulator has started.
  await expect.poll(() => mountedGrid(page, firstId), { timeout: 10_000 }).not.toBeNull();
  await expect.poll(() => page.evaluate((sessionId) => {
    const seeded = window as unknown as { __demoReplayMode?: Record<string, string>; __demoPainted?: Record<string, unknown> };
    const mode = seeded.__demoReplayMode?.[sessionId];
    return mode === 'bytes' || (mode === 'frames' && !!seeded.__demoPainted?.[sessionId]);
  }, firstId), { timeout: 10_000, message: 'the first terminal has its boot before the second tiles beside it' }).toBe(true);
  // The desktop's PTY resize makes the CLI repaint at the tiled width; the frame does the same
  // from the tiled recording, starting with a cleared screen (after leaving the alternate
  // screen, so the clear lands on the buffer the boot is written into). The listener is in
  // place, and confirmed so, before the second terminal opens; the verdict is polled, never
  // timed inside the page.
  await page.evaluate((sessionId) => {
    const seeded = window as unknown as { __tiledRepaint?: { seen: boolean } };
    const probe = { seen: false };
    seeded.__tiledRepaint = probe;
    (window as unknown as DemoElectronWindow).electronAPI.sessions.onData((id, data) => {
      if (id === sessionId && data.replace(/^\x1b\[\?1049l/, '').startsWith('\x1b[2J\x1b[3J')) probe.seen = true;
    });
  }, firstId);
  await page.locator('[data-testid="command-terminal-new"]').click();
  await expect.poll(transientIds, { timeout: 10_000 }).toHaveLength(2);
  await expect.poll(
    () => page.evaluate(() => (window as unknown as { __tiledRepaint?: { seen: boolean } }).__tiledRepaint?.seen === true),
    { timeout: 15_000, message: 'the first terminal is repainted from a cleared screen at the tiled width' },
  ).toBe(true);
  expect(getUnexpectedErrors()).toEqual([]);
});
