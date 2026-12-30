/**
 * The Activity Engine Debugger, the panel of the Developer setting `developer.activityDebugOverlay`. It asks the core
 * every two seconds, so what it does between two answers, with the keyboard and with its place on the screen shows only
 * in a page. How it is drawn is in the recordings of the board's components.
 */
import { test, expect, type Browser, type Locator, type Page } from '@playwright/test';
import { launchPage, launchWithTransientTerminal, openTransientCommandTerminal, settleFrames } from './helpers';

test.describe.configure({ mode: 'parallel' });

const FIRST_PROJECT = 'proj-overlay-first';
const SECOND_PROJECT = 'proj-overlay-second';

interface OverlayWindow {
  /** What the core says of each session, by its id. */
  __stats: Record<string, unknown>;
  /** While it is set, each question waits until `__answerStats`. */
  __holdStats?: boolean;
  __heldStats: number;
  __answerStats: () => void;
  __mockFireExit: (sessionId: string, exitCode: number, projectId: string, intentional: boolean) => void;
}

interface DeveloperSettings { developer?: { activityDebugOverlay?: boolean } }
interface SettingsWindow {
  __zustandStores: { config: { getState: () => { config: DeveloperSettings; globalConfig: DeveloperSettings } } };
}

const snapshotOf = (sessionId: string) => ({
  sessionId, activity: 'thinking', reason: { kind: 'turn-active' }, pendingToolCount: 0, subagentDepth: 0, backgroundShellIds: [],
  anonymousBackgroundShellCount: 0, exemptBackgroundShellIds: [], turnActive: true, permissionPending: false, permissionAwaitedToolId: null,
  permissionWaitKind: null, msSinceLastSignal: 1000, lastSignalAt: null, lastPtyOutputAt: null, msSincePtyOutput: null, pendingIdleArmed: false,
  needsUserSince: null, idleHintPending: false, retryFailurePending: false, recentTransitions: [], recentPtyChunks: [],
  compensationCounters: {
    staleThinking: 0, bgShellHatch: 0, stuckPendingTools: 0, forceThinking: 0, forceIdle: 0, unmatchedBgShellEnd: 0, ignoredInnerSubagentStop: 0,
    duplicateSubagentStop: 0, duplicateSubagentStart: 0, internalAgentToolEvent: 0, stuckSubagent: 0,
  },
});

/** Answers the panel's questions from `__stats`, and holds them back when asked to. */
const STATS_SCRIPT = `
  window.__heldStats = 0;
  window.__stats = {};
  window.electronAPI.sessions.getActivityStats = function (sessionId) {
    var answer = window.__stats[sessionId] || null;
    if (!window.__holdStats) return Promise.resolve(answer);
    window.__heldStats += 1;
    return new Promise(function (resolve) {
      var before = window.__answerStats;
      window.__answerStats = function () { if (before) before(); resolve(answer); };
    });
  };
`;

/**
 * The stand-in core says that this is Windows. xterm asks the browser itself, and on Linux a terminal with the keyboard keeps
 * Ctrl+Alt+Shift+D for its agent. So the browser says the same as the core, on every computer.
 */
const sayWindows = (page: Page) => page.addInitScript(() => {
  Object.defineProperty(navigator, 'platform', { get: () => 'Win32' });
});

/** Two projects: two running sessions in the first, one in the second. */
async function launchWithSessions(settings: { isOn: boolean; projectOverride?: boolean }): Promise<{ browser: Browser; page: Page }> {
  const seed = `
    ${STATS_SCRIPT}
    window.__mockPreConfigure(function (state) {
      var time = new Date().toISOString();
      state.config.developer = Object.assign({}, state.config.developer, { activityDebugOverlay: ${settings.isOn} });
      [['${FIRST_PROJECT}', 'Overlay First'], ['${SECOND_PROJECT}', 'Overlay Second']].forEach(function (pair) {
        state.projects.push({ id: pair[0], name: pair[1], path: '/mock/' + pair[0], github_url: null, default_agent: 'claude', last_opened: time, created_at: time });
      });
      ${settings.projectOverride ? `state.projectConfigs['/mock/${FIRST_PROJECT}'] = { developer: { activityDebugOverlay: true } };` : ''}
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-' + index, position: index, created_at: time }));
      });
      [['one', 'Task one', '${FIRST_PROJECT}'], ['two', 'Task two', '${FIRST_PROJECT}'], ['other', 'Task other', '${SECOND_PROJECT}']].forEach(function (row, index) {
        state.sessions.push({
          id: row[0] + '-session', taskId: 'task-' + row[0], projectId: row[2], pid: 100 + index, status: 'running', shell: 'bash',
          cwd: '/mock/' + row[2], startedAt: time, exitCode: null, resuming: false,
        });
        state.tasks.push({
          id: 'task-' + row[0], display_id: index + 1, title: row[1], description: '', swimlane_id: 'lane-2', position: index, agent: 'claude',
          session_id: row[0] + '-session', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
          labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: time, updated_at: time,
        });
      });
      window.__stats = ${JSON.stringify(Object.fromEntries(['one-session', 'two-session', 'other-session'].map((id) => [id, snapshotOf(id)])))};
      return { currentProjectId: '${FIRST_PROJECT}' };
    });
  `;
  const launched = await launchPage({ beforeLoad: async (page) => {
    await sayWindows(page);
    await page.addInitScript(seed);
  } });
  await launched.page.locator('[data-task-id="task-one"]').waitFor({ state: 'visible', timeout: 15000 });
  return launched;
}

const overlayOf = (page: Page): Locator => page.getByTestId('activity-debug-overlay');

test('a session that ends while the panel asks for it leaves the panel, and its late answer does not bring it back', async () => {
  const { browser, page } = await launchWithSessions({ isOn: true });
  try {
    const overlay = overlayOf(page);
    await expect(overlay).toContainText('Task one');
    await expect(overlay).toContainText('Task two');

    // The next round has asked for the first session when that one ends.
    await page.evaluate(() => { (window as unknown as OverlayWindow).__holdStats = true; });
    await expect.poll(() => page.evaluate(() => (window as unknown as OverlayWindow).__heldStats), { timeout: 8000 }).toBeGreaterThan(0);
    await page.evaluate((projectId) => {
      const held = window as unknown as OverlayWindow;
      held.__holdStats = false;
      held.__mockFireExit('one-session', 0, projectId, false);
    }, FIRST_PROJECT);
    await expect(overlay).not.toContainText('Task one');
    await page.evaluate(() => (window as unknown as OverlayWindow).__answerStats());
    await settleFrames(page);

    // Read once: the next round would take a wrong row away again. Without a title it has the start of the session's id.
    const shown = await overlay.innerText();
    expect(shown).toContain('Task two');
    expect(shown).not.toContain('one-sess');
  } finally {
    await browser.close();
  }
});

test('after a switch of the project the panel has none of the old rows, and with no session it is gone', async () => {
  const { browser, page } = await launchWithSessions({ isOn: true });
  try {
    const overlay = overlayOf(page);
    await expect(overlay).toContainText('Task one');

    await page.getByTestId(`project-row-${SECOND_PROJECT}`).click();
    await expect(overlay).toContainText('Task other');
    await expect(overlay).not.toContainText('Task one');
    await expect(overlay).not.toContainText('Task two');

    // The last session of this project ends, and nothing is left to show.
    await page.evaluate((projectId) => {
      (window as unknown as OverlayWindow).__mockFireExit('other-session', 0, projectId, false);
    }, SECOND_PROJECT);
    await expect(overlay).toHaveCount(0);
  } finally {
    await browser.close();
  }
});

test('a setting of the project does not turn the panel on', async () => {
  const { browser, page } = await launchWithSessions({ isOn: false, projectOverride: true });
  try {
    // The setting of the project has arrived, and the one of the app is still off.
    await expect.poll(() => page.evaluate(() => {
      const { config, globalConfig } = (window as unknown as SettingsWindow).__zustandStores.config.getState();
      return [config.developer?.activityDebugOverlay, globalConfig.developer?.activityDebugOverlay];
    })).toEqual([true, false]);
    await settleFrames(page);
    await expect(overlayOf(page)).toHaveCount(0);
    // The shortcut reads the setting of the app as off, so it turns the panel on.
    await page.keyboard.press('Control+Alt+Shift+D');
    await expect(overlayOf(page)).toBeVisible();
  } finally {
    await browser.close();
  }
});

test('sessions the core knows nothing of are named, and Resync asks for the list again', async () => {
  const { browser, page } = await launchWithSessions({ isOn: true });
  try {
    const overlay = overlayOf(page);
    await expect(overlay).toContainText('Task one');
    await page.evaluate(() => { (window as unknown as OverlayWindow).__stats = {}; });
    await expect(overlay).toContainText('Activity engine has no state for 2 sessions', { timeout: 8000 });
    await expect(overlay).toContainText('Task one');

    // The list of the core has one session less, which no push has said.
    await page.evaluate(() => {
      const { sessions } = window.electronAPI;
      const list = sessions.list.bind(sessions);
      sessions.list = async () => (await list()).filter((session) => session.id !== 'one-session');
    });
    await overlay.getByRole('button', { name: 'Resync' }).click();
    await expect(overlay).toContainText('Activity engine has no state for 1 session ', { timeout: 8000 });
    await expect(overlay).not.toContainText('Task one');
  } finally {
    await browser.close();
  }
});

test('the shortcut works while a Command Terminal has the keyboard, and a terminal just started has its row', async () => {
  const sessionId = 'session-overlay-terminal';
  const { browser, page } = await launchWithTransientTerminal({ projectId: FIRST_PROJECT, projectName: 'Overlay First', sessionId, beforeLoad: sayWindows });
  try {
    const answer = snapshotOf(sessionId);
    await page.evaluate((snapshot) => {
      window.electronAPI.sessions.getActivityStats = (async () => snapshot) as unknown as typeof window.electronAPI.sessions.getActivityStats;
    }, answer);
    const terminal = await openTransientCommandTerminal(page, sessionId);
    const keyboard = terminal.locator('.xterm-helper-textarea').first();
    await keyboard.focus();
    await expect(keyboard).toBeFocused();

    await page.keyboard.press('Control+Alt+Shift+D');
    // The core has not sent the list of its sessions again: the row comes from the start itself.
    await expect(overlayOf(page)).toContainText('Command Terminal');

    await expect(keyboard).toBeFocused();
    await page.keyboard.press('Control+Alt+Shift+D');
    await expect(overlayOf(page)).toHaveCount(0);
  } finally {
    await browser.close();
  }
});

test('a panel left outside a smaller window comes back into it when it is turned off and on', async () => {
  const { browser, page } = await launchWithSessions({ isOn: true });
  try {
    const overlay = overlayOf(page);
    await expect(overlay).toContainText('Task one');
    const handle = overlay.getByText('Activity Engine Debugger');
    const start = await handle.boundingBox();
    if (!start) throw new Error('The panel has no place');
    await page.mouse.move(start.x + 5, start.y + 5);
    await page.mouse.down();
    await page.mouse.move(1900, 1060, { steps: 5 });
    await page.mouse.up();
    const isInside = () => overlay.evaluate((panel) => {
      const box = panel.getBoundingClientRect();
      return box.left >= 0 && box.top >= 0 && box.right <= window.innerWidth + 1 && box.bottom <= window.innerHeight + 1;
    });
    expect(await isInside()).toBe(true);

    await page.setViewportSize({ width: 964, height: 700 });
    expect(await isInside()).toBe(false);

    await page.keyboard.press('Control+Alt+Shift+D');
    await expect(overlay).toHaveCount(0);
    await page.keyboard.press('Control+Alt+Shift+D');
    // It comes back into the window when its rows are there and it has its full width.
    await expect(overlay).toContainText('Task two');
    await expect.poll(isInside).toBe(true);
  } finally {
    await browser.close();
  }
});
