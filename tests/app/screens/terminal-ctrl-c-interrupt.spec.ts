/**
 * UI tests for the Ctrl+C → notifyUserInterrupt IPC wiring in terminal-clipboard.ts.
 *
 * The function `enableTerminalClipboard` attaches a custom key event handler to
 * the xterm Terminal instance. When Ctrl+C is pressed with NO text selected, it:
 *   1. Calls `window.electronAPI.sessions.notifyUserInterrupt(sessionId)` (IPC)
 *   2. Returns `true` so xterm proceeds with its default SIGINT (\x03) behavior
 *
 * These tests prove the IPC call happens for a real mounted xterm instance
 * by driving the command bar overlay (which uses enableTerminalClipboard).
 *
 * The write-batcher-integration.spec.ts already proves the onData / onWrite path.
 * These tests specifically target the notifyUserInterrupt branch.
 */
import { test, expect } from '@playwright/test';
import { chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite, openCommandTerminal } from './helpers';

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-ctrl-c-interrupt-test';
const TRANSIENT_SESSION_ID = 'sess-ctrl-c-interrupt-1';

function basePreConfigScript(): string {
  return `
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      state.projects.push({
        id: '${PROJECT_ID}',
        name: 'Ctrl+C Interrupt Test Project',
        path: '/mock/ctrl-c-interrupt-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });
      state.DEFAULT_SWIMLANES.forEach(function (s, i) {
        state.swimlanes.push(Object.assign({}, s, {
          id: 'lane-cci-' + i,
          position: i,
          created_at: ts,
        }));
      });
      return { currentProjectId: '${PROJECT_ID}' };
    });
  `;
}

/**
 * Override spawnTransient to return a deterministic session ID immediately.
 * Inject sessionFirstOutput so terminalReady flips to true without waiting
 * for real PTY output.
 */
const deterministicSpawnScript = `
  window.electronAPI.sessions.spawnTransient = async function (input) {
    return {
      session: {
        id: '${TRANSIENT_SESSION_ID}',
        taskId: '${TRANSIENT_SESSION_ID}',
        projectId: input.projectId,
        pid: null,
        status: 'running',
        shell: '/bin/bash',
        cwd: '/mock/ctrl-c-interrupt-test',
        startedAt: new Date().toISOString(),
        exitCode: null,
        resuming: false,
        transient: true,
      },
      branch: 'main',
    };
  };
`;

async function launchWithState(extraScript: string): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady();
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const page = await context.newPage();

  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(basePreConfigScript());
  await page.addInitScript(extraScript);

  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });

  return { browser, page };
}

/**
 * Open the command bar overlay and wait for xterm to mount.
 * Mirrors the pattern from write-batcher-integration.spec.ts.
 */
async function openCommandBarWithTerminal(page: Page): Promise<void> {
  await openCommandTerminal(page);
  await expect(page.getByTestId('command-terminal-window')).toBeVisible();

  // Inject sessionFirstOutput so terminalReady flips immediately.
  await page.evaluate((sessionId) => {
    const stores = (window as unknown as {
      __zustandStores?: {
        session?: { getState: () => { markFirstOutput: (id: string) => void } };
      };
    }).__zustandStores;
    stores?.session?.getState().markFirstOutput(sessionId);
  }, TRANSIENT_SESSION_ID);

  // Wait for the xterm textarea to mount (signals xterm.open() completed).
  await expect(
    page.getByTestId('command-terminal-window').locator('.xterm-helper-textarea').first()
  ).toBeAttached({ timeout: 8000 });

  // Focus the terminal so keyboard events route to xterm's handler.
  await page.getByTestId('command-terminal-window').locator('.xterm-helper-textarea').focus();
}

test.describe('terminal-clipboard: Ctrl+C with no selection notifies user interrupt', () => {
  test('Ctrl+C with no selection calls notifyUserInterrupt with the session ID', async () => {
    const { browser, page } = await launchWithState(deterministicSpawnScript);
    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      // Clear any prior calls.
      await page.evaluate(() => {
        window.electronAPI.sessions.__notifyUserInterruptCalls.length = 0;
      });

      await openCommandBarWithTerminal(page);

      // Nothing is selected in a terminal that was just opened.
      await page.keyboard.press('Control+c');

      // Poll for the IPC call to be recorded.
      await expect.poll(async () => {
        return page.evaluate(() => window.electronAPI.sessions.__notifyUserInterruptCalls.length);
      }, { timeout: 3000 }).toBe(1);

      const interruptCalls = await page.evaluate(
        () => window.electronAPI.sessions.__notifyUserInterruptCalls as string[],
      );
      expect(interruptCalls[0]).toBe(TRANSIENT_SESSION_ID);
    } finally {
      await browser.close();
    }
  });

  test('Ctrl+C with a text selection does NOT call notifyUserInterrupt (copy path)', async () => {
    // With a selection, Ctrl+C copies and sends no interrupt.
    const savedOutput = `
      window.electronAPI.sessions.getScrollback = async function () { return 'SELECT-THIS-LINE\\r\\n'; };
    `;
    const { browser, page } = await launchWithState(deterministicSpawnScript + savedOutput);
    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });
      await openCommandBarWithTerminal(page);

      const screen = page.getByTestId('command-terminal-window').locator('.xterm-screen');
      const copied = () => page.evaluate(
        () => (window.electronAPI.clipboard as unknown as { __writeTextCalls: string[] }).__writeTextCalls,
      );
      // Select the first line. Ctrl+Shift+C copies and never interrupts, so it
      // is safe to try until the saved output stands on the screen.
      await expect.poll(async () => {
        const box = await screen.boundingBox();
        if (!box) return [];
        await page.mouse.click(box.x + 20, box.y + 8, { clickCount: 3 });
        await page.keyboard.press('Control+Shift+C');
        return copied();
      }, { timeout: 8000 }).toContain('SELECT-THIS-LINE');

      await page.evaluate(() => {
        (window.electronAPI.clipboard as unknown as { __writeTextCalls: string[] }).__writeTextCalls.length = 0;
        window.electronAPI.sessions.__notifyUserInterruptCalls.length = 0;
      });
      await page.keyboard.press('Control+c');
      await expect.poll(copied).toEqual(['SELECT-THIS-LINE']);

      // A click lets the selection go, and the next Ctrl+C interrupts. It is
      // later than the copy, so one call here means the copy made none.
      const box = await screen.boundingBox();
      if (!box) throw new Error('The terminal is gone');
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      await page.keyboard.press('Control+c');
      await expect.poll(
        () => page.evaluate(() => window.electronAPI.sessions.__notifyUserInterruptCalls),
      ).toEqual([TRANSIENT_SESSION_ID]);
      expect(await copied()).toEqual(['SELECT-THIS-LINE']);
    } finally {
      await browser.close();
    }
  });
});
