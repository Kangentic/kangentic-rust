/**
 * What a frame tells the page that hosts it: that it is ready, where its focus is, and an Escape that the app has no use for.
 */
import { expect, type Page, type Locator } from '@playwright/test';
import { SCENES } from '../captures/scenes';
import { READY_TIMEOUT_MS, DemoBootGlobal, test, demoUrl, DemoReadyMessage, hostFrame, demoContentFrame } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/**
 * Host the frame in an iframe the way the site does and return the ready message it posts.
 * boot.js posts to its parent only when it has one, so a top-level visit observes nothing.
 */
async function readyMessageFor(page: Page, sceneName: string): Promise<DemoReadyMessage> {
  const src = demoUrl({ view: sceneName, embed: '1', still: '1' });
  await page.setContent(
    '<script>window.__demoMessages = []; window.addEventListener("message", (event) => { window.__demoMessages.push(event.data); });</script>'
    + `<iframe id="demo" width="1600" height="1000" style="border:0" src="${src}"></iframe>`,
  );
  await expect(page.frameLocator('#demo').locator('html')).toHaveAttribute('data-demo-ready', '1', { timeout: READY_TIMEOUT_MS });
  const readMessages = () => page.evaluate(() => (window as { __demoMessages?: DemoReadyMessage[] }).__demoMessages ?? []);
  await expect.poll(async () => (await readMessages()).some((message) => message.type === 'kangentic-demo-ready')).toBe(true);
  const message = (await readMessages()).find((candidate) => candidate.type === 'kangentic-demo-ready');
  if (!message) throw new Error('no ready message');
  return message;
}

test('the ready message carries the focus rect of a dialog scene, and null for a scene without one', async ({ page }) => {
  // A dialog, not a popover: the New Task dialog is a large centred box, so a rect that is not
  // its box (a null, a zero, the whole frame) is unmistakable.
  const focusScene = SCENES['new-task'];
  expect(focusScene.focus, 'the new-task scene stopped naming a focus element').toBeDefined();

  const focused = await readyMessageFor(page, focusScene.name);
  expect(focused.scene).toBe(focusScene.name);
  expect(focused.focus).not.toBeNull();
  for (const value of Object.values(focused.focus ?? {})) {
    expect(value).toBeGreaterThanOrEqual(0);
    expect(value).toBeLessThanOrEqual(1);
  }
  const area = (focused.focus?.w ?? 0) * (focused.focus?.h ?? 0);
  expect(area, 'the dialog covers a real region of the frame').toBeGreaterThan(0.1);
  expect(area, 'the dialog is not the whole frame').toBeLessThan(0.9);

  // The capture rig measures each poster's focus through this same function, so the rect in the
  // poster manifest and the rect a live frame posts are one measure (demo/posters.mjs).
  const frame = await demoContentFrame(page);
  const rigRect = await frame.evaluate((selector) => (window as DemoBootGlobal).__demoBoot?.focusRectOf(selector) ?? null, focusScene.focus ?? '');
  expect(rigRect).toEqual(focused.focus);

  const plain = await readyMessageFor(page, 'board');
  expect(plain.scene).toBe('board');
  expect(plain.focus).toBeNull();
});

const hasEscape = (messages: DemoReadyMessage[]) => messages.some((message) => message.type === 'kangentic-demo-escape');

/**
 * Focus an element inside the cross-origin `#demo` iframe and wait for the TOP-LEVEL browsing
 * context's focus to actually land there before returning.
 *
 * `Locator.focus()` calls the element's `focus()` inside the iframe's own renderer, which
 * updates that document's `activeElement` immediately. But `page.keyboard.press()` at the top
 * level dispatches through whichever frame the BROWSER PROCESS currently believes is focused,
 * and for a cross-origin iframe that hand-off is a separate, asynchronous step (an IPC round
 * trip between renderer processes on Chromium). Pressing Escape right after `.focus()` can race
 * that hand-off: the key lands on the top-level document (which has no listener) instead of the
 * iframe, so the dialog never sees it and stays open until Playwright's retry. `document.hasFocus()`,
 * read from INSIDE the iframe, reflects the browser process's actual routing rather than just the
 * iframe's local `activeElement`, so polling it (instead of a fixed pad) makes the wait real.
 */
async function focusAcrossFrame(locator: Locator): Promise<void> {
  await locator.focus();
  await expect
    .poll(() => locator.evaluate((element) => document.hasFocus() && document.activeElement === element))
    .toBe(true);
}

test('Escape posts an escape message when the app has nothing of its own to close', async ({ page }) => {
  // The case a host cannot handle itself: keyboard focus is inside the cross-origin frame, on the
  // terminal's textarea, where the renderer's arrival-focus arbiter puts it, so every key goes
  // there and no listener on the parent page ever sees one.
  const readMessages = await hostFrame(page, 'board');
  const textarea = page.frameLocator('#demo').locator('.xterm-helper-textarea').first();
  await textarea.waitFor({ state: 'attached', timeout: READY_TIMEOUT_MS });
  await textarea.focus();
  // The keyboard, not `locator('#demo').press()`: that form focuses the iframe ELEMENT first, so
  // the keystroke reaches the textarea only by Chromium restoring the frame's previously focused
  // descendant. That is the one thing this test is proving, so it must not also be the mechanism.
  await page.keyboard.press('Escape');

  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
  const escape = (await readMessages()).find((message) => message.type === 'kangentic-demo-escape');
  expect(escape?.scene).toBe('board');
});

test('Escape posts nothing while a plain text field is focused, with no dialog or window involved', async ({ page }) => {
  // The BASE rule the xterm-helper-textarea case above carves its one exemption out of: a focused
  // INPUT/TEXTAREA/contenteditable blocks the post on its own, with no dialog and no restored
  // window anywhere in the DOM. The board scene's search field is always mounted (no click needed
  // to reveal it), which is what keeps this rung 1 rather than accidentally exercising rung 2
  // ([data-dismissable-layer]) or rung 3 ([data-testid^="window-frame-"]).
  const readMessages = await hostFrame(page, 'board');
  const frame = page.frameLocator('#demo');
  // Pin the isolation: nothing in the DOM could make this pass on rung 2 or 3 instead of rung 1.
  await expect(frame.locator('[data-dismissable-layer]')).toHaveCount(0);
  await expect(frame.locator('[data-testid^="window-frame-"]')).toHaveCount(0);

  const searchInput = frame.locator('[data-testid="board-search"]');
  await searchInput.focus();
  await page.keyboard.press('Escape');
  // Fixed wait, not a poll: this is a negative assertion (nothing posted). Polling "is it still
  // false" would pass the instant it is called, whether or not the guard is even wired up.
  await page.waitForTimeout(500);
  expect(hasEscape(await readMessages()), 'a focused text field owns Escape before xterm is ever asked').toBe(false);

  // Positive control, same frame: focusing the terminal's helper textarea (the one exemption)
  // does post, so the absence above is the base rule firing rather than dead plumbing.
  const textarea = frame.locator('.xterm-helper-textarea').first();
  await textarea.waitFor({ state: 'attached', timeout: READY_TIMEOUT_MS });
  await textarea.focus();
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
});

test('Escape posts nothing while the app owns it, and the app closes its own surface', async ({ page }) => {
  // Each case settles on the app's OWN visible answer (the surface closing), never on a timer:
  // that is both the proof the keystroke was processed and the behaviour being asserted. A
  // second Escape, which this does not press, is what would then reach the host.
  //
  // Both cases focus a BUTTON inside the frame and press through the frame's own keyboard, for two
  // separate reasons. `page.locator('#demo').press()` focuses the iframe ELEMENT, so the key
  // reaches the frame's content only if Chromium restores the frame's previously focused
  // descendant: it does on Windows and does NOT on the headless Linux runner, where this read
  // green locally and red on every CI push. And a button rather than a text field keeps each case
  // on the rung it is named for, since a focused input would satisfy rung 1 first and the assertion
  // would hold for the wrong reason (rung 1 has its own test above).
  const readDialogMessages = await hostFrame(page, 'new-task');
  const dialog = page.frameLocator('#demo').locator('[data-testid="new-task-dialog"]');
  await expect(dialog).toBeVisible();
  await focusAcrossFrame(dialog.getByRole('button', { name: 'Cancel' }));
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  expect(hasEscape(await readDialogMessages()), 'a dialog owns the first Escape').toBe(false);

  // A restored task window owns it the same way, through the [data-testid^="window-frame-"] rung.
  const readWindowMessages = await hostFrame(page, 'task');
  const frame = page.frameLocator('#demo');
  const detail = frame.locator('[data-testid="task-detail-titlebar"]');
  await expect(detail).toBeVisible();
  // Pin the isolation the way the rung-1 test does: no dialog is open, so this can only be rung 3.
  await expect(frame.locator('[data-dismissable-layer]')).toHaveCount(0);
  // A script's focus opens no tip (only Tab does), so the first Escape is the window's.
  await focusAcrossFrame(frame.locator('[data-testid="task-detail-close"]'));
  await page.keyboard.press('Escape');
  await expect(detail).toBeHidden();
  expect(hasEscape(await readWindowMessages()), 'a task window owns the first Escape').toBe(false);
});

test('Escape in a task window terminal under the pointer closes the window, then the next one posts', async ({ page }) => {
  // The reported case. A task window's terminal keeps Escape for the agent while the pointer is
  // over it (terminal-clipboard.ts, `releaseEscapeWhenPointerOutside`), and a card click leaves
  // the pointer exactly there once the window opens. The web build's terminals replay a recording
  // with no agent to interrupt, so the key did nothing: the window stayed open and nothing posted.
  const readMessages = await hostFrame(page, 'task');
  const frame = page.frameLocator('#demo');
  const detail = frame.locator('[data-testid="task-detail-titlebar"]');
  await expect(detail).toBeVisible();
  const terminal = frame.locator('[data-testid^="window-frame-"] .xterm').first();
  // Page coordinates: `setContent` gives body a margin, so the iframe is not at 0,0.
  const box = await terminal.boundingBox();
  expect(box, 'the task window terminal has a box to hover').not.toBeNull();
  if (!box) return;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  // The predicate the terminal itself reads, so a pointer that missed cannot pass this vacuously.
  await expect.poll(() => terminal.evaluate((element) => element.parentElement?.matches(':hover') ?? false)).toBe(true);
  await focusAcrossFrame(frame.locator('[data-testid^="window-frame-"] .xterm-helper-textarea').first());

  await page.keyboard.press('Escape');
  await expect(detail).toBeHidden();
  expect(hasEscape(await readMessages()), 'the window takes the first Escape').toBe(false);

  // The focused textarea left with its window. A visitor presses again without clicking, so the
  // second key must still route into the frame. Read that from inside it rather than assume it.
  await expect.poll(() => frame.locator('html').evaluate(() => document.hasFocus())).toBe(true);
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
});

test('Escape with a terminal find bar open closes the bar, keeps the window, and posts nothing', async ({ page }) => {
  // boot.js closes a hovered terminal's task window ahead of the renderer, so an open find bar has
  // to take the key first, as it does on the desktop.
  const readMessages = await hostFrame(page, 'task');
  const frame = page.frameLocator('#demo');
  const detail = frame.locator('[data-testid="task-detail-titlebar"]');
  await expect(detail).toBeVisible();
  const terminal = frame.locator('[data-testid^="window-frame-"] .xterm').first();
  const box = await terminal.boundingBox();
  expect(box, 'the task window terminal has a box to hover').not.toBeNull();
  if (!box) return;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await expect.poll(() => terminal.evaluate((element) => element.parentElement?.matches(':hover') ?? false)).toBe(true);
  const textarea = frame.locator('[data-testid^="window-frame-"] .xterm-helper-textarea').first();
  await focusAcrossFrame(textarea);

  await page.keyboard.press('ControlOrMeta+f');
  await expect(frame.locator('[data-testid="terminal-find-input"]')).toBeFocused();
  await focusAcrossFrame(textarea);

  await page.keyboard.press('Escape');
  await expect(frame.locator('[data-testid="terminal-find-bar"]')).toHaveCount(0);
  await expect(detail).toBeVisible();
  expect(hasEscape(await readMessages()), 'the find bar takes the first Escape').toBe(false);
});

test('Escape in a Command Terminal posts, since the desktop never closes that window on Escape', async ({ page }) => {
  // A Command Terminal renders through WindowFrame like a task window, but its layer hides on the
  // panel-close combo, the toggle, or a backdrop click, never on Escape. An open frame alone is
  // therefore no sign the app will use the key, and without this the frame never posted at all.
  const readMessages = await hostFrame(page, 'command-terminal');
  const frame = page.frameLocator('#demo');
  const commandWindow = frame.locator('[data-testid="command-terminal-window"]');
  await expect(commandWindow).toBeVisible();
  await focusAcrossFrame(commandWindow.locator('.xterm-helper-textarea').first());
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
  await expect(commandWindow, 'the app keeps the window open, as the desktop does').toBeVisible();
});

test('Escape in a Command Terminal still posts when a header control holds focus, not the terminal', async ({ page }) => {
  // The test above focuses the terminal's own textarea. For that focus, `terminalKeepsKey` in
  // isEscapeTheAppOwns skips the frame loop, so the Command Terminal frame skip never runs there.
  // A control in the window's chrome sends the key through the frame loop, which must pass over
  // this frame as it does an inert one. The kebab button opens nothing until it is pressed, and it
  // is a protected header control, so it renders at every window width.
  const readMessages = await hostFrame(page, 'command-terminal');
  const frame = page.frameLocator('#demo');
  const commandWindow = frame.locator('[data-testid="command-terminal-window"]');
  await expect(commandWindow).toBeVisible();
  // Pin the isolation the way the rung-1 and rung-3 tests do, so this can only be decided by the
  // frame loop.
  await expect(frame.locator('[data-dismissable-layer]')).toHaveCount(0);
  // The window's terminal takes keyboard focus once, when its replay arrives (the arrival-focus
  // arbiter). Focusing the header control before that let the arrival take focus back, so the
  // wait below timed out on CI and passed only on retry. Wait for the arrival first; it is
  // discharged once, so nothing moves focus after it and the key reaches the frame loop.
  const textarea = commandWindow.locator('.xterm-helper-textarea').first();
  await expect
    .poll(() => textarea.evaluate((element) => document.activeElement === element), { timeout: READY_TIMEOUT_MS })
    .toBe(true);
  await focusAcrossFrame(commandWindow.locator('button[aria-label="Actions"]'));
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
  await expect(commandWindow, 'the app keeps the window open, as the desktop does').toBeVisible();
});

test('Escape in a Command Terminal under the pointer still posts and leaves the window open', async ({ page }) => {
  // The other hovered case is a task window's terminal. A Command Terminal frame has no
  // `task-detail-close`, so `taskWindowOf` returns null and closeHoveredTerminalWindow must decline
  // rather than call `.querySelector` on it. Neither Command Terminal test above moves the pointer,
  // so both stop at the hover check and a missing guard would still read as covered.
  const readMessages = await hostFrame(page, 'command-terminal');
  const frame = page.frameLocator('#demo');
  const commandWindow = frame.locator('[data-testid="command-terminal-window"]');
  await expect(commandWindow).toBeVisible();
  const terminal = commandWindow.locator('.xterm').first();
  const box = await terminal.boundingBox();
  expect(box, 'the Command Terminal terminal has a box to hover').not.toBeNull();
  if (!box) return;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  // The predicate the terminal itself reads, so a pointer that missed cannot pass this vacuously.
  await expect.poll(() => terminal.evaluate((element) => element.parentElement?.matches(':hover') ?? false)).toBe(true);
  await focusAcrossFrame(commandWindow.locator('.xterm-helper-textarea').first());
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
  await expect(commandWindow, 'the app keeps the window open, as the desktop does').toBeVisible();
});

test('Escape in the bottom panel terminal posts even with a task window open', async ({ page }) => {
  // xterm stops propagation of every key it handles, so an Escape in a terminal outside the task
  // window never reaches the document listener the window closes on. A visitor gets here by
  // clicking into the panel's terminal, which light dismiss deliberately leaves the window open
  // for. The open window alone used to read as "the app owns this", so nothing ever posted.
  const readMessages = await hostFrame(page, 'task');
  const frame = page.frameLocator('#demo');
  const detail = frame.locator('[data-testid="task-detail-titlebar"]');
  await expect(detail).toBeVisible();
  await focusAcrossFrame(frame.locator('[data-testid="terminal-session-pane"] .xterm-helper-textarea').first());
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
  await expect(detail, 'the app keeps the window open, as the desktop does').toBeVisible();
});

test('an open tip takes the first Escape, in a task window and in the bare app, and the next one goes on', async ({ page }) => {
  // A Tooltip closes on the first Escape through a window capture listener it adds when it opens,
  // which is AFTER boot.js added its own. boot.js therefore reads the key first, with the tip
  // still in the DOM, and has to treat it as the app's (isOverlayOpen counts `[data-tooltip]`).
  const readMessages = await hostFrame(page, 'task');
  const frame = page.frameLocator('#demo');
  const detail = frame.locator('[data-testid="task-detail-titlebar"]');
  const tip = frame.locator('[data-tooltip]');
  await expect(detail).toBeVisible();
  // The window's terminal takes keyboard focus once, when its replay arrives (the arrival-focus
  // arbiter). Wait for that first, so nothing moves focus back after the focus change below.
  const windowTextarea = frame.locator('[data-testid^="window-frame-"] .xterm-helper-textarea').first();
  await expect
    .poll(() => windowTextarea.evaluate((element) => document.activeElement === element), { timeout: READY_TIMEOUT_MS })
    .toBe(true);

  // In the task window. Focus sits on a control with no tip of its own, not in the terminal: a
  // focused terminal keeps Escape for the agent, so the tip would close and the window would too.
  const maximize = frame.locator('[data-testid="task-detail-maximize"]');
  await focusAcrossFrame(maximize);
  await frame.locator('[data-testid="changes-toggle"]').hover();
  await expect(tip).toBeVisible();
  expect(await maximize.evaluate((element) => document.activeElement === element), 'focus is still off the terminal').toBe(true);
  await page.keyboard.press('Escape');
  await expect(tip).toHaveCount(0);
  await expect(detail, 'the tip took the first Escape, not the window').toBeVisible();
  expect(hasEscape(await readMessages()), 'the app owned that Escape').toBe(false);
  await page.keyboard.press('Escape');
  await expect(detail).toBeHidden();
  expect(hasEscape(await readMessages()), 'the window took the second Escape').toBe(false);

  // With no window open. This is the half boot.js's `[data-tooltip]` check decides: nothing else
  // in the frame claims the key, and a focused terminal outside every window keeps no Escape of
  // its own, so without the check the first press would post to the host as well as closing the tip.
  const panelTextarea = frame.locator('[data-testid="terminal-session-pane"] .xterm-helper-textarea').first();
  await focusAcrossFrame(panelTextarea);
  await frame.locator('[data-testid="status-bar-version-pill"]').hover();
  await expect(tip).toBeVisible();
  expect(await panelTextarea.evaluate((element) => document.activeElement === element), 'focus is in the panel terminal').toBe(true);
  await page.keyboard.press('Escape');
  await expect(tip).toHaveCount(0);
  expect(hasEscape(await readMessages()), 'an open tip owns the first Escape').toBe(false);

  // The same press with the tip gone is the host's.
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
});

test('a parked task window does not hold Escape once it is closed', async ({ page }) => {
  // Closing a task window whose Browser pane has a live guest PARKS it: the frame stays mounted,
  // invisible and inert, so the guest survives a reopen. A parked frame has nothing left to close,
  // so the next Escape must reach the host rather than being held by a window nobody can see.
  const readMessages = await hostFrame(page, 'browser');
  const frame = page.frameLocator('#demo');
  const windowFrame = frame.locator('[data-testid^="window-frame-"]').first();
  await expect(windowFrame).toBeVisible();
  await focusAcrossFrame(windowFrame.locator('.xterm-helper-textarea').first());
  await page.keyboard.press('Escape');
  // Parked, not unmounted: without this the case would pass on a window that simply went away.
  await expect(windowFrame).toHaveAttribute('inert', '');
  expect(hasEscape(await readMessages()), 'the window takes the first Escape').toBe(false);

  await expect.poll(() => frame.locator('html').evaluate(() => document.hasFocus())).toBe(true);
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
});

test('an Escape a script dispatches never reaches the host', async ({ page }) => {
  // A choreography's key, or a boot step's press, is the app's to act on. Only a visitor's own
  // Escape may close the dialog the host shows the frame in. The positive control is the same key
  // pressed for real, which posts (the first Escape test above).
  const readMessages = await hostFrame(page, 'board');
  const textarea = page.frameLocator('#demo').locator('.xterm-helper-textarea').first();
  await textarea.waitFor({ state: 'attached', timeout: READY_TIMEOUT_MS });
  await textarea.focus();
  await textarea.evaluate((element) => element.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })));
  await page.waitForTimeout(500);
  expect(hasEscape(await readMessages())).toBe(false);
  await page.keyboard.press('Escape');
  await expect.poll(async () => hasEscape(await readMessages())).toBe(true);
});
