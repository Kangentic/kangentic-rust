/**
 * Without these a rename or delete can hit another project than the one clicked, a cancelled folder
 * dialog can add a project, and a backlog search result can open the backlog and show nothing.
 */
import { test, expect, type Locator, type Page } from '@playwright/test';
import { loadApp } from './helpers';

test.use({ viewport: { width: 1600, height: 900 } });

const NAMES = ['Alpha', 'Beta', 'Gamma'];

async function open(page: Page): Promise<void> {
  const seed = `
    window.__mockPreConfigure(function (state) {
      var timestamp = new Date().toISOString();
      ${JSON.stringify(NAMES)}.forEach(function (name, position) {
        state.projects.push({
          id: 'proj-' + name, name: name, path: '/mock/' + name, github_url: null, position: position,
          default_agent: 'claude', last_opened: timestamp, created_at: timestamp,
        });
      });
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-' + index, position: index, created_at: timestamp }));
      });
      state.tasks.push({
        id: 'task-open', display_id: 1, title: 'Window stays', description: '', swimlane_id: 'lane-0', position: 0,
        agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
        base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: null,
        created_at: timestamp, updated_at: timestamp,
      });
      for (var index = 1; index <= 60; index += 1) {
        state.backlogTasks.push({
          id: 'backlog-' + index, title: 'Backlog row ' + index, description: '', priority: 0, labels: [], position: index,
          assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null,
          sync_status: null, external_metadata: null, attachment_count: 0, created_at: timestamp, updated_at: timestamp,
        });
      }
      var hit = function (id, title) {
        return {
          kind: 'backlog', projectId: 'proj-Alpha', projectName: 'Alpha', backlogId: id, backlogTitle: title,
          snippetField: 'title', snippet: title, matchStart: 0, matchEnd: 6,
        };
      };
      return {
        currentProjectId: 'proj-Alpha',
        searchHits: [hit('backlog-18', 'Backlog row 18'), hit('backlog-gone', 'Backlog removed row')],
        memoryStatus: { indexingEnabled: true, semantic: 'disabled' },
      };
    });
  `;
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed) });
  await expect(page.locator('[data-swimlane-name="To Do"]')).toBeVisible();
}

const row = (page: Page, name: string): Locator => page.getByTestId(`project-row-proj-${name}`);
/** The project menu is the fixed box that holds Project Settings. */
const menu = (page: Page): Locator => page.locator('[data-dismissable-layer]').filter({ hasText: 'Project Settings' });
const storedNames = (page: Page): Promise<string[]> => page.evaluate(async () => (await window.electronAPI.projects.list())
  .map((project) => project.name).sort());

test('rename and delete from a project menu hit that row and leave an open task window open', async ({ page }) => {
  await open(page);
  await page.locator('[data-task-id="task-open"]').click();
  const taskWindow = page.getByTestId('task-detail-dialog');
  await expect(taskWindow).toBeVisible();

  await test.step('rename the last row while the first is the open one', async () => {
    await row(page, 'Gamma').click({ button: 'right' });
    await menu(page).getByRole('button', { name: 'Rename' }).click();
    const input = page.getByTestId('project-row-proj-Gamma').locator('input');
    await expect(input).toHaveValue('Gamma');
    await input.fill('Delta');
    await input.press('Enter');
    await expect.poll(() => storedNames(page)).toEqual(['Alpha', 'Beta', 'Delta']);
    await expect(taskWindow).toBeVisible();
  });

  await test.step('delete the middle row', async () => {
    await row(page, 'Beta').click({ button: 'right' });
    await menu(page).getByRole('button', { name: 'Delete' }).click();
    await page.getByTestId('sidebar-area').getByRole('button', { name: 'Delete', exact: true }).click();
    await expect.poll(() => storedNames(page)).toEqual(['Alpha', 'Delta']);
    await expect(row(page, 'Beta')).toHaveCount(0);
    await expect(row(page, 'Alpha')).toHaveAttribute('data-active', 'true');
    await expect(taskWindow).toBeVisible();
  });
});

test('a project menu asked for at the window edge stays inside the window', async ({ page }) => {
  await open(page);
  await row(page, 'Beta').evaluate((node) => {
    node.dispatchEvent(new MouseEvent('contextmenu', {
      bubbles: true, cancelable: true, button: 2, clientX: window.innerWidth - 4, clientY: window.innerHeight - 4,
    }));
  });
  await expect(menu(page)).toBeVisible();
  await expect.poll(() => menu(page).evaluate((node) => {
    const box = node.getBoundingClientRect();
    return box.right <= window.innerWidth && box.bottom <= window.innerHeight;
  })).toBe(true);
});

test('a cancelled folder dialog adds no project, and the next pick adds one', async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    (window as unknown as { __mockSelectFolderCancel: boolean }).__mockSelectFolderCancel = true;
  });
  await page.getByTestId('sidebar-new-project-button').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __mockSelectFolderLastOptions?: unknown }).__mockSelectFolderLastOptions !== undefined))
    .toBe(true);
  await page.evaluate(() => {
    const mock = window as unknown as { __mockSelectFolderCancel: boolean; __mockFolderPath: string };
    mock.__mockSelectFolderCancel = false;
    mock.__mockFolderPath = '/mock/My Projects/Ünïcode folder';
  });
  // The pick afterwards is surely later than anything the cancel did.
  await page.getByTestId('sidebar-new-project-button').click();
  await expect.poll(() => storedNames(page)).toEqual(['Alpha', 'Beta', 'Gamma', 'Ünïcode folder']);
  await expect.poll(() => page.evaluate(async () => (await window.electronAPI.projects.list())
    .find((project) => project.name === 'Ünïcode folder')?.path)).toBe('/mock/My Projects/Ünïcode folder');
});

async function openHit(page: Page, title: string): Promise<void> {
  await page.keyboard.press('Control+Shift+F');
  await expect(page.getByTestId('search-palette')).toBeVisible();
  await page.getByTestId('search-palette-input').fill('Backlog');
  await page.locator('[data-result-kind="backlog"]').filter({ hasText: title }).click();
  await expect(page.getByTestId('search-palette')).toHaveCount(0);
}

test('a backlog hit of the search drops the search text, scrolls to the row and opens it', async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 600 });
  await open(page);
  await page.keyboard.press('Control+Shift+B');
  // The row is drawn under the fold. 0.74.0 does not scroll to a row so far down that the table has not drawn it.
  await expect(page.locator('[data-row-id="backlog-18"]')).not.toBeInViewport();
  const search = page.getByTestId('backlog-search');
  await search.fill('row 2');
  await expect(page.locator('[data-row-id="backlog-18"]')).toHaveCount(0);
  await openHit(page, 'Backlog row 18');
  const dialog = page.getByTestId('new-backlog-task-dialog');
  await expect(dialog.getByTestId('backlog-task-title')).toHaveValue('Backlog row 18');
  await expect(search).toHaveValue('');
  await expect(page.locator('[data-row-id="backlog-18"]')).toBeInViewport();
});

test('a backlog hit that is gone opens the backlog and no dialog', async ({ page }) => {
  await open(page);
  await openHit(page, 'Backlog removed row');
  await expect(page.getByTestId('backlog-view')).toBeVisible();
  // A real hit opened afterwards is surely later than anything the gone one did.
  await openHit(page, 'Backlog row 18');
  await expect(page.getByTestId('new-backlog-task-dialog')).toHaveCount(1);
  await expect(page.getByTestId('backlog-task-title')).toHaveValue('Backlog row 18');
});

test('a right click in the rename field opens the project menu, as 0.74.0 does', async ({ page }) => {
  await open(page);
  await row(page, 'Gamma').click({ button: 'right' });
  await menu(page).getByRole('button', { name: 'Rename' }).click();
  const input = row(page, 'Gamma').locator('input');
  await expect(input).toBeFocused();
  await input.click({ button: 'right' });
  await expect(menu(page)).toBeVisible();
});

test('a project deleted while its menu is open takes no other project with it', async ({ page }) => {
  await open(page);
  await row(page, 'Beta').click({ button: 'right' });
  await expect(menu(page)).toBeVisible();
  await page.evaluate(async () => {
    await window.electronAPI.projects.delete('proj-Beta');
    (window as unknown as { __mockFireProjectListChanged: () => void }).__mockFireProjectListChanged();
  });
  await expect(row(page, 'Beta')).toHaveCount(0);
  // 0.74.0 leaves the menu of the gone project open, and its Delete still asks and answers.
  await expect(menu(page)).toBeVisible();
  await menu(page).getByRole('button', { name: 'Delete' }).click();
  await page.getByTestId('sidebar-area').getByRole('button', { name: 'Delete', exact: true }).click();
  // The notice comes once this second delete has answered.
  await expect(page.getByTestId('toast').filter({ hasText: 'Project deleted' })).toBeVisible();
  await expect.poll(() => storedNames(page)).toEqual(['Alpha', 'Gamma']);
  await expect(row(page, 'Alpha')).toBeVisible();
  await expect(row(page, 'Gamma')).toBeVisible();
});

test('two clicks on Add project while the folder dialog is open ask for two dialogs, as 0.74.0 does', async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const mock = window as unknown as { __dialogs: number };
    mock.__dialogs = 0;
    window.electronAPI.dialog.selectFolder = () => {
      mock.__dialogs += 1;
      return new Promise(() => {});
    };
  });
  await page.getByTestId('sidebar-new-project-button').click();
  await page.getByTestId('sidebar-new-project-button').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __dialogs: number }).__dialogs)).toBe(2);
});
