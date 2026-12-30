/**
 * A board draws and moves what somebody can see. Another project's board, and one that comes back from the Backlog,
 * shows the cards that fit first and gets the others after it, and a mark that is scrolled out of its column stands still. 0.74.0 draws all cards at once and moves
 * every mark. Without these, a card could stay missing on a large board, or a mark could stand still in view.
 */
import { test, expect, type Page } from '@playwright/test';
import { loadApp } from './helpers';

test.describe.configure({ mode: 'parallel', timeout: 60_000 });
test.use({ viewport: { width: 1600, height: 900 } });

/** Of the large project. A board with fewer than 200 is drawn whole. */
const CARDS = 300;
const COLUMN = 'Executing';

/** A small project, which is open, and a large one, each with columns of its own. */
const SEED = `
  window.__mockPreConfigure(function (state) {
    var ts = new Date().toISOString();
    [['small', 'Small one', 2], ['large', 'Large one', ${CARDS}]].forEach(function (project) {
      var id = project[0];
      state.projects.push({ id: id, name: project[1], path: '/mock/' + id, github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts });
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        state.swimlanes.push(Object.assign({}, lane, { id: id + '-lane-' + index, projectId: id, position: index, created_at: ts }));
      });
      var column = state.swimlanes.find(function (lane) { return lane.projectId === id && lane.name === '${COLUMN}'; });
      for (var index = 0; index < project[2]; index += 1) {
        var isFirst = index === 0;
        state.tasks.push({ id: id + '-task-' + index, projectId: id, title: id + ' card ' + index, description: '', swimlane_id: column.id, position: index, agent: isFirst ? 'claude' : null, session_id: isFirst ? id + '-session' : null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: ts, updated_at: ts });
      }
      state.sessions.push({ id: id + '-session', taskId: id + '-task-0', projectId: id, pid: 2001, status: 'running', shell: 'bash', cwd: '/mock/' + id, startedAt: ts, exitCode: null });
      state.activityCache[id + '-session'] = 'thinking';
    });
    return { currentProjectId: 'small' };
  });
`;

const open = (page: Page) => loadApp(page, { beforeLoad: (target) => target.addInitScript(SEED) });
const change = (page: Page, project: 'Small one' | 'Large one') => page.locator(`[role="button"]:has-text("${project}")`).click();
const cards = (page: Page) => page.locator(`[data-swimlane-name="${COLUMN}"] [data-task-id]`);

/** The cards of the column from top to bottom, by their tasks. */
const order = (page: Page) => cards(page).evaluateAll((drawn) => drawn.map((card) => card.getAttribute('data-task-id')));
const tasks = (project: string, count: number) => Array.from({ length: count }, (_, index) => `${project}-task-${index}`);

/** Notes how many cards are there in the first picture that has one of the large project. */
const watchFirst = (page: Page) => page.evaluate(() => {
  const look = () => {
    const drawn = document.querySelectorAll('[data-task-id^="large-task-"]').length;
    if (drawn === 0) requestAnimationFrame(look);
    else document.documentElement.dataset.first = `${drawn}`;
  };
  requestAnimationFrame(look);
});

/** All cards are there in their order, and the first picture had only a part of them. */
async function expectFilled(page: Page) {
  await expect(cards(page)).toHaveCount(CARDS);
  expect(await order(page)).toEqual(tasks('large', CARDS));
  const first = Number(await page.locator('html').getAttribute('data-first'));
  expect(first).toBeGreaterThan(5);
  expect(first).toBeLessThan(CARDS);
}

test('another project shows its first cards at once and has all of them in their order soon after', async ({ page }) => {
  await open(page);
  await expect(cards(page)).toHaveCount(2);
  await watchFirst(page);
  await change(page, 'Large one');
  await expectFilled(page);
});

test('a board that comes back from the Backlog shows its first cards at once and then the others', async ({ page }) => {
  await open(page);
  await change(page, 'Large one');
  await expect(cards(page)).toHaveCount(CARDS);
  await page.getByTestId('view-toggle-backlog').click();
  await expect(cards(page)).toHaveCount(0);
  await watchFirst(page);
  await page.getByTestId('view-toggle-board').click();
  await expectFilled(page);
});

test('going away while the cards still come and back again leaves each board whole', async ({ page }) => {
  await open(page);
  await expect(cards(page)).toHaveCount(2);
  for (const project of ['Large one', 'Small one', 'Large one', 'Small one'] as const) {
    await change(page, project);
    await expect(cards(page).first()).toHaveAttribute('data-task-id', project === 'Large one' ? 'large-task-0' : 'small-task-0');
  }
  await expect.poll(() => order(page)).toEqual(tasks('small', 2));
  await change(page, 'Large one');
  await expect(cards(page)).toHaveCount(CARDS);
  expect(await order(page)).toEqual(tasks('large', CARDS));
});

test('a working mark stands still while it is scrolled out of its column and turns in step again in view', async ({ page }) => {
  await open(page);
  await change(page, 'Large one');
  await expect(cards(page)).toHaveCount(CARDS);
  const mark = page.locator('[data-task-id="large-task-0"] svg[data-mark="agent-working"]');
  /** The start of each motion on the page's own time. In step is 0. */
  const motions = () => mark.locator('.kng-spin').evaluate((shape) => shape.getAnimations().map(({ startTime }) => startTime));
  await expect.poll(motions).toEqual([0]);

  await cards(page).last().scrollIntoViewIfNeeded();
  await expect(mark).toHaveAttribute('data-out-of-view', '');
  await expect.poll(motions).toEqual([]);

  await cards(page).first().scrollIntoViewIfNeeded();
  await expect(mark).not.toHaveAttribute('data-out-of-view', '');
  await expect.poll(motions).toEqual([0]);
});
