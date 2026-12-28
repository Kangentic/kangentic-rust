/**
 * Copy, paste and file drags on a terminal. Without these a person can paste a command twice or in
 * pieces, copy a command broken over two lines, or keep a drop hint lying over the terminal.
 */
import { test, expect, type Page } from '@playwright/test';
import { fireSessionData, loadApp,TERMINAL_TEXT_LAUNCH_ARGS, writtenToSession } from './helpers';

// WebGL off, so the rows of a terminal are text that can be read.
test.use({ launchOptions: { args: TERMINAL_TEXT_LAUNCH_ARGS } });

interface Seed {
  platform?: 'darwin';
}

/** One project with no session, and a clipboard that belongs to the page alone. */
async function seed(page: Page, options: Seed = {}): Promise<void> {
  await page.addInitScript((platform) => {
    if (platform) window.__mockPlatform = platform;
  }, options.platform);
  await page.addInitScript(`
    window.__mockPreConfigure(function (state) {
      var timestamp = new Date().toISOString();
      state.projects.push({ id: 'proj-gaps', name: 'Gaps', path: '/mock/gaps', github_url: null,
        default_agent: 'claude', last_opened: timestamp, created_at: timestamp });
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-gaps-' + index, position: index, created_at: timestamp }));
      });
      return { currentProjectId: 'proj-gaps' };
    });
    window.__clipboardText = '';
    window.__clipboardReads = 0;
    navigator.clipboard.readText = function () {
      window.__clipboardReads += 1;
      return Promise.resolve(window.__clipboardText);
    };
    window.__imageReads = 0;
    window.electronAPI.clipboard.readImage = function () {
      window.__imageReads += 1;
      return Promise.resolve(null);
    };
  `);
}

interface OpenTerminal {
  sessionId: string;
  columns: number;
}

const TERMINAL = '[data-testid="command-terminal-window"]';

/** A Command Terminal with the keyboard in it, on a cleared screen that takes live output. */
async function openTerminal(page: Page): Promise<OpenTerminal> {
  await page.getByTestId('board-command-terminal').click();
  await page.getByTestId('command-terminal-start-new').click();
  const textarea = page.locator(`${TERMINAL} .xterm-helper-textarea`);
  let sessionId = '';
  await expect.poll(async () => {
    sessionId = await page.evaluate(async () => (await window.electronAPI.sessions.list())
      .find((session) => session.transient)?.id ?? '');
    return sessionId;
  }).not.toBe('');
  await page.evaluate((id) => (window as unknown as { __mockFireFirstOutput: (session: string) => void }).__mockFireFirstOutput(id), sessionId);
  await expect(textarea).toBeAttached();
  await textarea.focus();
  const rows = page.locator(`${TERMINAL} .xterm-rows`);
  // Output that lands during the mount's replay is dropped, so it is fired until it shows.
  await expect.poll(async () => {
    await fireSessionData(page, sessionId, 'ready-mark\r\n');
    return rows.innerText();
  }).toContain('ready-mark');
  await fireSessionData(page, sessionId, '\x1b[2J\x1b[3J\x1b[H');
  await expect(rows).not.toContainText('ready-mark');
  let columns = 0;
  await expect.poll(async () => {
    columns = await page.evaluate((id) => window.electronAPI.sessions.__resizeCalls
      .filter((call) => call.sessionId === id).at(-1)?.cols ?? 0, sessionId);
    return columns;
  }).toBeGreaterThan(0);
  return { sessionId, columns };
}

async function setClipboard(page: Page, text: string): Promise<void> {
  await page.evaluate((value) => { (window as unknown as { __clipboardText: string }).__clipboardText = value; }, text);
}

async function copied(page: Page): Promise<string[]> {
  return page.evaluate(() => (window.electronAPI.clipboard as unknown as { __writeTextCalls: string[] }).__writeTextCalls);
}

/** Three presses on the first row, which select the whole line that starts there. */
async function selectFirstLine(page: Page): Promise<void> {
  const box = await page.locator(`${TERMINAL} .xterm-rows > div`).first().boundingBox();
  if (!box) throw new Error('The first row has no box');
  await page.mouse.click(box.x + 20, box.y + box.height / 2, { clickCount: 3 });
}

/** What the right-click menu of the app sends the page, at the middle of the terminal. */
async function chooseInMenu(page: Page, entry: 'terminal-copy' | 'terminal-paste'): Promise<void> {
  const box = await page.locator(`${TERMINAL} .xterm`).boundingBox();
  if (!box) throw new Error('The terminal has no box');
  await page.evaluate(({ name, x, y }) => {
    window.dispatchEvent(new CustomEvent(name, { detail: { x, y } }));
  }, { name: entry, x: box.x + box.width / 2, y: box.y + box.height / 2 });
}

test('Ctrl+V and the menu paste the clipboard once, in brackets only when the program asked for them', async ({ page }) => {
  await loadApp(page, { beforeLoad: seed });
  const { sessionId } = await openTerminal(page);
  const written = () => writtenToSession(page, sessionId);
  let sofar = '';

  await test.step('at a plain prompt, one copy and no brackets', async () => {
    await setClipboard(page, 'echo one\necho two');
    await page.keyboard.press('Control+v');
    sofar = 'echo one\recho two';
    await expect.poll(written).toBe(sofar);
  });

  await test.step('the paste event of the browser adds nothing', async () => {
    await page.locator(`${TERMINAL} .xterm-helper-textarea`).evaluate((textarea) => {
      const data = new DataTransfer();
      data.setData('text/plain', 'from the browser');
      textarea.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    });
    await page.keyboard.type('z');
    sofar += 'z';
    await expect.poll(written).toBe(sofar);
  });

  await test.step('the menu pastes it once too', async () => {
    await chooseInMenu(page, 'terminal-paste');
    sofar += 'echo one\recho two';
    await expect.poll(written).toBe(sofar);
  });

  await test.step('a program that asked for brackets gets one pair around the whole paste', async () => {
    await fireSessionData(page, sessionId, '\x1b[?2004hbrackets-on\r\n');
    await expect(page.locator(`${TERMINAL} .xterm-rows`)).toContainText('brackets-on');
    const large = 'a line of a large paste\n'.repeat(20000);
    await setClipboard(page, large);
    await page.keyboard.press('Control+v');
    sofar += `\x1b[200~${large.replace(/\n/g, '\r')}\x1b[201~`;
    await expect.poll(async () => (await written()).length).toBe(sofar.length);
    expect(await written()).toBe(sofar);
  });
});

test('an empty clipboard pastes nothing, not even the brackets', async ({ page }) => {
  await loadApp(page, { beforeLoad: seed });
  const { sessionId } = await openTerminal(page);
  await fireSessionData(page, sessionId, '\x1b[?2004hbrackets-on\r\n');
  await expect(page.locator(`${TERMINAL} .xterm-rows`)).toContainText('brackets-on');

  await page.keyboard.press('Control+v');
  // With no text it looks for an image, and there is none either.
  await expect.poll(() => page.evaluate(() => (window as unknown as { __imageReads: number }).__imageReads)).toBe(1);
  await page.keyboard.type('z');
  await expect.poll(() => writtenToSession(page, sessionId)).toBe('z');
});

test('copying a selection takes a wrapped line whole, and Ctrl+C interrupts only with nothing selected', async ({ page }) => {
  await loadApp(page, { beforeLoad: seed });
  const { sessionId, columns } = await openTerminal(page);
  const command = `run ${'--flag '.repeat(Math.ceil(columns / 5))}end-of-command`;
  await fireSessionData(page, sessionId, `${command}\r\n`);
  // The command has to wrap: its end is on the second row of the screen.
  await expect(page.locator(`${TERMINAL} .xterm-rows > div`).nth(1)).toContainText('end-of-command');

  await test.step('Ctrl+C with no selection interrupts and copies nothing', async () => {
    await page.keyboard.press('Control+c');
    await expect.poll(() => writtenToSession(page, sessionId)).toBe('\x03');
    expect(await copied(page)).toEqual([]);
  });

  await test.step('Ctrl+C with the line selected copies it in one piece and does not interrupt', async () => {
    await selectFirstLine(page);
    await page.keyboard.press('Control+c');
    await expect.poll(() => copied(page)).toEqual([command]);
  });

  await test.step('Ctrl+Shift+C and the menu copy the same', async () => {
    await selectFirstLine(page);
    await page.keyboard.press('Control+Shift+C');
    await expect.poll(() => copied(page)).toEqual([command, command]);
    await chooseInMenu(page, 'terminal-copy');
    await expect.poll(() => copied(page)).toEqual([command, command, command]);
    expect(await writtenToSession(page, sessionId)).toBe('\x03');
  });
});

test('wide characters are copied as printed, with no spaces put between them', async ({ page }) => {
  await loadApp(page, { beforeLoad: seed });
  const { sessionId } = await openTerminal(page);
  const rows = page.locator(`${TERMINAL} .xterm-rows`);
  await fireSessionData(page, sessionId, '日本語のパス ✅ 🔥 done\r\n');
  await expect(rows).toContainText('done');

  await selectFirstLine(page);
  await page.keyboard.press('Control+c');
  await expect.poll(() => copied(page)).toEqual(['日本語のパス ✅ 🔥 done']);
});

test('on macOS Cmd+C copies the selection and Ctrl+C still interrupts', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { platform: 'darwin' }) });
  const { sessionId } = await openTerminal(page);
  const rows = page.locator(`${TERMINAL} .xterm-rows`);
  await fireSessionData(page, sessionId, 'copy me\r\n');
  await expect(rows).toContainText('copy me');

  await page.keyboard.press('Control+c');
  await expect.poll(() => writtenToSession(page, sessionId)).toBe('\x03');
  await selectFirstLine(page);
  await page.keyboard.press('Meta+c');
  await expect.poll(() => copied(page)).toEqual(['copy me']);
  expect(await writtenToSession(page, sessionId)).toBe('\x03');
});

test('dragged files show the drop hint until they leave or drop, and dragged text shows none', async ({ page }) => {
  await loadApp(page, { beforeLoad: seed });
  const { sessionId } = await openTerminal(page);
  const hint = page.getByText('Drop files to insert path');
  const box = await page.locator(`${TERMINAL} .xterm`).boundingBox();
  if (!box) throw new Error('The terminal has no box');
  const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };

  /** One drag event at whatever is under the pointer, as the browser aims it. The element stays in the page's hand. */
  async function fire(type: 'dragenter' | 'dragleave' | 'drop', carrying: 'files' | 'text', at: 'under' | 'last'): Promise<void> {
    await page.evaluate(({ name, kind, target, x, y }) => {
      const holder = window as unknown as { __dragTarget?: Element };
      const element = target === 'under' ? document.elementFromPoint(x, y) : holder.__dragTarget;
      if (!element) throw new Error('Nothing to drag over');
      const data = new DataTransfer();
      if (kind === 'files') data.items.add(new File(['x'], 'notes.txt'));
      else data.setData('text/plain', 'just words');
      element.dispatchEvent(new DragEvent(name, { dataTransfer: data, bubbles: true, cancelable: true }));
      holder.__dragTarget = element;
    }, { name: type, kind: carrying, target: at, ...middle });
  }
  /** The first enter lands on the terminal and wakes the overlay, which the next one lands on. */
  async function hover(carrying: 'files' | 'text'): Promise<void> {
    await fire('dragenter', carrying, 'under');
    const first = await page.evaluateHandle(() => (window as unknown as { __dragTarget: Element }).__dragTarget);
    await fire('dragenter', carrying, 'under');
    await first.evaluate((element) => {
      if (element !== (window as unknown as { __dragTarget: Element }).__dragTarget) {
        element.dispatchEvent(new DragEvent('dragleave', { bubbles: true }));
      }
    });
  }

  await test.step('dragged text shows no hint', async () => {
    await hover('text');
    await expect(hint).toHaveCount(0);
    await fire('dragleave', 'text', 'last');
  });

  await test.step('files show it, and leaving takes it away', async () => {
    await hover('files');
    await expect(hint).toBeVisible();
    await fire('dragleave', 'files', 'last');
    await expect(hint).toHaveCount(0);
  });

  await test.step('a drop takes it away and pastes the path', async () => {
    await hover('files');
    await expect(hint).toBeVisible();
    await fire('drop', 'files', 'last');
    await expect(hint).toHaveCount(0);
    await expect.poll(() => writtenToSession(page, sessionId)).toContain('file.txt');
  });
});
