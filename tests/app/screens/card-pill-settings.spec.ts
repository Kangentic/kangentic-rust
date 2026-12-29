/**
 * UI tests for the Task tab's Priority and Labels switches (#1146).
 *
 * Intent: Settings > Task > Cards holds two global switches, showTaskPriority and
 * showTaskLabels. Each writes its own key and leaves the other alone. Off hides the
 * meter or the label row on board cards (the full card and the Done list's compact
 * one), and nowhere else: the task window and the Backlog list keep showing both.
 * A saved config with neither key reads as on, so an upgrade changes nothing.
 *
 * The card specs flip the config store directly; only a click on the real switch
 * proves the row is wired to the right key.
 */
import { test, expect, chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite } from './helpers';

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-card-pill-settings';
const LABELLED_TASK_ID = 'task-pill-settings-labelled';
const DONE_TASK_ID = 'task-pill-settings-done';
const CROWDED_TASK_ID = 'task-pill-settings-crowded';
const BACKLOG_TITLE = 'Backlog item with pills';

function seedScript(deleteKeys: boolean): string {
  return `
  window.__mockPreConfigure(function (state) {
    var timestamp = new Date().toISOString();
    state.config.showTaskNumbers = true;
    ${deleteKeys ? 'delete state.config.showTaskPriority; delete state.config.showTaskLabels;' : ''}
    state.projects.push({
      id: '${PROJECT_ID}', name: 'Card Pill Settings', path: '/mock/card-pill-settings',
      github_url: null, default_agent: 'claude', last_opened: timestamp, created_at: timestamp,
    });
    var laneIds = {};
    state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
      var id = 'lane-pill-settings-' + swimlane.name.toLowerCase().replace(/\\s+/g, '-');
      laneIds[swimlane.name] = id;
      state.swimlanes.push(Object.assign({}, swimlane, { id: id, position: index, created_at: timestamp }));
    });
    function task(fields) {
      return Object.assign({
        description: '', agent: null, session_id: null, worktree_path: null, branch_name: null,
        pr_number: null, pr_url: null, base_branch: null, archived_at: null, labels: [], priority: 0,
        created_at: timestamp, updated_at: timestamp,
      }, fields);
    }
    state.tasks.push(task({
      id: '${LABELLED_TASK_ID}', display_id: 2001, title: 'Task with a meter and labels',
      swimlane_id: laneIds['To Do'], position: 0, priority: 3, labels: ['ui', 'git'],
    }));
    state.archivedTasks.push(task({
      id: '${DONE_TASK_ID}', display_id: 2002, title: 'Done task with labels', description: 'Finished work.',
      swimlane_id: laneIds['Done'], position: 0, priority: 4, labels: ['git'], archived_at: timestamp,
    }));
    state.backlogTasks.push({
      id: 'backlog-pill-settings', title: '${BACKLOG_TITLE}', description: '', priority: 4, labels: ['bug', 'ui'],
      position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
      external_url: null, sync_status: null, external_metadata: null, attachment_count: 0,
      created_at: timestamp, updated_at: timestamp,
    });
    return { currentProjectId: '${PROJECT_ID}' };
  });
`;
}

/** A card with far too much on it, whose paused session gives it a footer. */
const CROWDED_SCRIPT = `
  window.__mockPreConfigure(function (state) {
    var timestamp = new Date().toISOString();
    var lane = state.swimlanes.find(function (candidate) { return candidate.name === 'Code Review'; });
    var labels = [];
    for (var index = 1; index <= 20; index += 1) labels.push('label number ' + index);
    labels[4] = 'one-label-with-no-place-to-break-it-that-is-wider-than-any-column-of-the-board-could-be';
    state.tasks.push({
      id: '${CROWDED_TASK_ID}', display_id: 2003,
      title: 'A title that goes on and on '.repeat(12) + 'x'.repeat(300),
      description: '', swimlane_id: lane.id, position: 0, agent: 'claude', session_id: 'sess-crowded',
      worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
      archived_at: null, labels: labels, priority: 3, created_at: timestamp, updated_at: timestamp,
    });
    state.sessions.push({
      id: 'sess-crowded', taskId: '${CROWDED_TASK_ID}', projectId: '${PROJECT_ID}', pid: null, status: 'suspended',
      shell: 'bash', cwd: '/mock/card-pill-settings', startedAt: timestamp, exitCode: null, suspendedBy: 'user',
    });
  });
`;

async function openBoard(
  deleteKeys: boolean,
  options: { deviceScaleFactor?: number; extraSeed?: string } = {},
): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady(VITE_URL);
  const launched = await chromium.launch({ headless: true });
  const context = await launched.newContext({
    viewport: { width: 1920, height: 1080 },
    deviceScaleFactor: options.deviceScaleFactor ?? 1,
  });
  const opened = await context.newPage();
  await opened.addInitScript({ path: MOCK_SCRIPT });
  await opened.addInitScript(seedScript(deleteKeys));
  if (options.extraSeed) await opened.addInitScript(options.extraSeed);
  await gotoVite(opened, VITE_URL);
  await opened.waitForSelector('text=Kangentic', { timeout: 15000 });
  await opened.locator(`[data-task-id="${LABELLED_TASK_ID}"]`).waitFor({ state: 'visible', timeout: 15000 });
  return { browser: launched, page: opened };
}

const card = (target: Page, taskId: string) => target.locator(`[data-task-id="${taskId}"]`);

async function openTaskTab(target: Page): Promise<void> {
  await target.locator('[data-testid="settings-button"]').click();
  await target.locator('h2:has-text("Settings")').waitFor({ state: 'visible', timeout: 3000 });
  await target.getByTestId('settings-tab-list').getByRole('button', { name: 'Task', exact: true }).click();
}

async function closeSettings(target: Page): Promise<void> {
  await target.keyboard.press('Escape');
  await target.locator('h2:has-text("Settings")').waitFor({ state: 'hidden', timeout: 2000 });
}

async function readCardKeys(target: Page): Promise<{ priority: boolean | undefined; labels: boolean | undefined }> {
  return target.evaluate(async () => {
    const globalConfig = (await window.electronAPI.config.getGlobal()) as {
      showTaskPriority?: boolean;
      showTaskLabels?: boolean;
    };
    return { priority: globalConfig.showTaskPriority, labels: globalConfig.showTaskLabels };
  });
}

test('the Priority and Labels switches write their own keys, and only cards obey them', async () => {
  test.setTimeout(60_000);
  const { browser, page } = await openBoard(false);
  try {
    const prioritySwitch = page.getByTestId('setting-row-showTaskPriority');
    const labelsSwitch = page.getByTestId('setting-row-showTaskLabels');

    await test.step('each switch writes its own key and leaves the other alone', async () => {
      await openTaskTab(page);
      await expect(prioritySwitch).toHaveAttribute('aria-checked', 'true');
      await expect(labelsSwitch).toHaveAttribute('aria-checked', 'true');

      await prioritySwitch.click();
      await expect(prioritySwitch).toHaveAttribute('aria-checked', 'false');
      await expect.poll(() => readCardKeys(page), { timeout: 3000 }).toEqual({ priority: false, labels: true });

      await prioritySwitch.click();
      await expect.poll(() => readCardKeys(page), { timeout: 3000 }).toEqual({ priority: true, labels: true });

      await labelsSwitch.click();
      await expect(labelsSwitch).toHaveAttribute('aria-checked', 'false');
      await expect.poll(() => readCardKeys(page), { timeout: 3000 }).toEqual({ priority: true, labels: false });

      // Both off, for the checks below.
      await prioritySwitch.click();
      await expect.poll(() => readCardKeys(page), { timeout: 3000 }).toEqual({ priority: false, labels: false });
      await closeSettings(page);
    });

    await test.step('the Artifacts, Issues and Pull requests switches write their own keys, below Labels', async () => {
      await openTaskTab(page);
      const readLinkKeys = () => page.evaluate(async () => {
        const globalConfig = (await window.electronAPI.config.getGlobal()) as {
          showTaskArtifacts?: boolean; showTaskIssues?: boolean; showTaskPullRequests?: boolean;
        };
        // A key never written reads as on, so compare what the card reads, not the raw key.
        return {
          artifacts: globalConfig.showTaskArtifacts !== false,
          issues: globalConfig.showTaskIssues !== false,
          pullRequests: globalConfig.showTaskPullRequests !== false,
        };
      });
      const artifactsSwitch = page.getByTestId('setting-row-showTaskArtifacts');
      const issuesSwitch = page.getByTestId('setting-row-showTaskIssues');
      const pullRequestsSwitch = page.getByTestId('setting-row-showTaskPullRequests');
      for (const linkSwitch of [artifactsSwitch, issuesSwitch, pullRequestsSwitch]) {
        await expect(linkSwitch).toHaveAttribute('aria-checked', 'true');
      }
      const labelsBox = await labelsSwitch.boundingBox();
      const artifactsBox = await artifactsSwitch.boundingBox();
      expect(labelsBox && artifactsBox && artifactsBox.y > labelsBox.y).toBe(true);

      await issuesSwitch.click();
      await expect(issuesSwitch).toHaveAttribute('aria-checked', 'false');
      await expect.poll(readLinkKeys, { timeout: 3000 }).toEqual({ artifacts: true, issues: false, pullRequests: true });
      await issuesSwitch.click();
      await pullRequestsSwitch.click();
      await expect.poll(readLinkKeys, { timeout: 3000 }).toEqual({ artifacts: true, issues: true, pullRequests: false });
      await pullRequestsSwitch.click();
      await artifactsSwitch.click();
      await expect.poll(readLinkKeys, { timeout: 3000 }).toEqual({ artifacts: false, issues: true, pullRequests: true });
      await artifactsSwitch.click();
      await expect.poll(readLinkKeys, { timeout: 3000 }).toEqual({ artifacts: true, issues: true, pullRequests: true });
      await closeSettings(page);
    });

    await test.step('with both off, board and Done cards draw neither', async () => {
      await expect(card(page, LABELLED_TASK_ID).locator('[data-testid="priority-pill"]')).toHaveCount(0);
      await expect(card(page, LABELLED_TASK_ID).locator('[data-testid="task-pills"]')).toHaveCount(0);
      await expect(card(page, DONE_TASK_ID).locator('[data-testid="task-pills"]')).toHaveCount(0);
      await expect(card(page, DONE_TASK_ID).locator('[data-testid="priority-pill"]')).toHaveCount(0);
    });

    await test.step('with both off, the task window still shows the meter and the labels', async () => {
      // A To Do task opens its edit form, which carries the priority picker and the
      // label chips. A Done task opens the read-only view, whose `task-pills` row is
      // the one TaskPills draws.
      await card(page, DONE_TASK_ID).click();
      const dialog = page.locator('[data-testid="task-detail-dialog"]');
      await dialog.waitFor({ state: 'visible', timeout: 5000 });
      await page.getByRole('tab', { name: 'Description' }).click();
      await expect(dialog.locator('[data-testid="priority-pill"]')).toHaveAccessibleName('Priority: Urgent');
      await expect(dialog.locator('[data-testid="task-pills"]')).toContainText('git');
      // Escape at document level: a dialog holding xterm swallows a keyboard press.
      await page.evaluate(() => {
        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await dialog.waitFor({ state: 'hidden', timeout: 3000 });
    });

    await test.step('with both off, the Backlog list still shows the priority and labels', async () => {
      await page.locator('[data-testid="view-toggle-backlog"]').click();
      const row = page.locator('[data-testid="backlog-task-row"]', { hasText: BACKLOG_TITLE });
      await row.waitFor({ state: 'visible', timeout: 10000 });
      await expect(row.locator('[data-testid="priority-pill"]')).toHaveCount(1);
      await expect(row.locator('[data-testid="backlog-labels"]')).toContainText('bug');
      await expect(row.locator('[data-testid="backlog-labels"]')).toContainText('ui');
    });
  } finally {
    await browser.close();
  }
});

test('at 125 percent scaling the meter stays even, and a long title and twenty labels stay inside the card', async () => {
  test.setTimeout(60_000);
  const scaling = 1.25;
  const { browser, page } = await openBoard(false, { deviceScaleFactor: scaling, extraSeed: CROWDED_SCRIPT });
  try {
    await test.step('every bar and gap of the meter is a whole number of the screen\'s pixels', async () => {
      const bars = card(page, LABELLED_TASK_ID).locator('[data-testid="priority-meter"] > span');
      await expect(bars).not.toHaveCount(0);
      const boxes = await bars.evaluateAll((elements) => elements.map((element) => {
        const box = element.getBoundingClientRect();
        return { left: box.left, width: box.width };
      }));
      expect(boxes.length).toBeGreaterThan(1);
      const gaps = boxes.slice(1).map((box, index) => box.left - boxes[index].left - boxes[index].width);
      for (const length of [...boxes.map((box) => box.width), ...gaps]) {
        const screenPixels = length * scaling;
        expect(screenPixels).toBeGreaterThan(0.9);
        // The browser itself lays out in parts of a 64th of a pixel.
        expect(Math.abs(screenPixels - Math.round(screenPixels))).toBeLessThan(0.05);
      }
    });

    await test.step('the crowded card is as wide as any other, and holds its labels and its footer', async () => {
      const crowded = card(page, CROWDED_TASK_ID);
      await expect(crowded.locator('[data-testid="status-bar"]')).toBeVisible();
      const measured = await crowded.evaluate((element) => {
        const boxOf = (target: Element) => {
          const box = target.getBoundingClientRect();
          return { left: box.left, right: box.right, top: box.top, bottom: box.bottom, width: box.width };
        };
        const one = (selector: string) => boxOf(element.querySelector(selector) as Element);
        return {
          card: boxOf(element),
          title: one('[data-card-title-row]'),
          labels: [...(element.querySelector('[data-testid="task-pills"]') as Element).children].map(boxOf),
          footer: one('[data-testid="status-bar"]'),
          lane: boxOf(element.closest('[data-swimlane-name]') as Element),
          otherLane: boxOf(document.querySelector('[data-swimlane-name="Testing"]') as Element),
        };
      });
      expect(measured.labels).toHaveLength(20);
      expect(Math.abs(measured.lane.width - measured.otherLane.width)).toBeLessThan(2);
      expect(measured.card.right).toBeLessThanOrEqual(measured.lane.right + 1);
      for (const part of [measured.title, measured.footer, ...measured.labels]) {
        expect(part.left).toBeGreaterThanOrEqual(measured.card.left - 1);
        expect(part.right).toBeLessThanOrEqual(measured.card.right + 1);
        expect(part.bottom).toBeLessThanOrEqual(measured.card.bottom + 1);
      }
      // The labels take rows of their own, and the footer comes below all of them.
      expect(measured.footer.top).toBeGreaterThanOrEqual(Math.max(...measured.labels.map((label) => label.bottom)) - 1);
      expect(measured.title.bottom).toBeLessThanOrEqual(Math.min(...measured.labels.map((label) => label.top)) + 1);
    });
  } finally {
    await browser.close();
  }
});

test('a saved config without the keys reads as on', async () => {
  test.setTimeout(60_000);
  const { browser, page } = await openBoard(true);
  try {
    expect(await readCardKeys(page)).toEqual({ priority: undefined, labels: undefined });
    await expect(card(page, LABELLED_TASK_ID).locator('[data-card-title-row] > [data-testid="priority-pill"]')).toHaveCount(1);
    await expect(card(page, LABELLED_TASK_ID).locator('[data-testid="task-pills"]')).toContainText('ui');

    await openTaskTab(page);
    await expect(page.getByTestId('setting-row-showTaskPriority')).toHaveAttribute('aria-checked', 'true');
    await expect(page.getByTestId('setting-row-showTaskLabels')).toHaveAttribute('aria-checked', 'true');
    // The three link switches (#1317) read as on with no saved key too.
    await expect(page.getByTestId('setting-row-showTaskArtifacts')).toHaveAttribute('aria-checked', 'true');
    await expect(page.getByTestId('setting-row-showTaskIssues')).toHaveAttribute('aria-checked', 'true');
    await expect(page.getByTestId('setting-row-showTaskPullRequests')).toHaveAttribute('aria-checked', 'true');
  } finally {
    await browser.close();
  }
});
