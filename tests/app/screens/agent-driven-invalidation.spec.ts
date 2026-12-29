/**
 * What a person loses when this goes: a change that an agent or the phone made is missing from a board that is
 * open, or from the board of another project when they switch to it, or the app announces its own housekeeping
 * with a toast.
 *
 * Every case changes what the stand-in core holds without telling the page, then sends one push, and looks at
 * the page. The same case with no push keeps the old board, because a switch back to a project that was seen
 * restores what was kept of it and reads nothing again.
 */
import { test, expect, type Page } from '@playwright/test';
import { loadApp, settleFrames, toastCountRightNow } from './helpers';

const PROJECT_A_ID = 'proj-inv-a';
const PROJECT_B_ID = 'proj-inv-b';
const TASK_A_ID = 'task-inv-a';
const TASK_B_ID = 'task-inv-b';
const ALPHA_TITLE = 'Alpha Inv Task';
const BETA_TITLE = 'Beta Inv Task';

interface SeedRow {
  id: string;
  projectId?: string;
  title?: string;
  name?: string;
  position: number;
}

interface PageSeed {
  tasks: SeedRow[];
  swimlanes: SeedRow[];
  backlogTasks: { id: string; title: string; description: string; priority: number; labels: string[]; position: number }[];
}

interface PushWindow {
  __seed: PageSeed;
  __mockFireTaskCreatedByAgent: (taskId: string, title: string, column: string, projectId: string) => void;
  __mockFireTaskUpdatedByAgent: (taskId: string, title: string, projectId: string) => void;
  __mockFireTaskDeletedByAgent: (taskId: string, title: string, projectId: string) => void;
  __mockFireSwimlaneUpdatedByAgent: (swimlaneId: string, name: string, projectId: string) => void;
  __mockFireBacklogChangedByAgent: (projectId: string) => void;
  __mockFireLabelColorsChanged: () => void;
  __mockFireTaskSessionResync: (projectId: string) => void;
  __mockFireTaskPrLinkChanged: (projectId: string) => void;
  __mockFireTaskMovedByMobile: (projectId: string) => void;
  __resetIpcCallCounts: () => void;
  __getIpcCallCounts: () => Record<string, number>;
  __holdShortcuts?: boolean;
  __releaseShortcuts: (() => void)[];
}

type QuietPush = '__mockFireTaskSessionResync' | '__mockFireTaskPrLinkChanged' | '__mockFireTaskMovedByMobile';

const SEED = `
  window.__mockPreConfigure(function (state) {
    var timestamp = new Date().toISOString();
    window.__seed = state;
    [['${PROJECT_A_ID}', 'Inv Alpha', '/mock/inv-alpha'], ['${PROJECT_B_ID}', 'Inv Beta', '/mock/inv-beta']].forEach(function (project) {
      state.projects.push({
        id: project[0], name: project[1], path: project[2], github_url: null, default_agent: 'claude',
        last_opened: timestamp, created_at: timestamp,
      });
    });
    state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
      state.swimlanes.push(Object.assign({}, swimlane, { id: 'inv-lane-' + index, position: index, created_at: timestamp }));
    });
    [['${TASK_A_ID}', '${ALPHA_TITLE}', '${PROJECT_A_ID}'], ['${TASK_B_ID}', '${BETA_TITLE}', '${PROJECT_B_ID}']].forEach(function (task) {
      state.tasks.push({
        id: task[0], title: task[1], projectId: task[2], description: '', swimlane_id: 'inv-lane-0', position: 0,
        agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
        base_branch: null, archived_at: null, created_at: timestamp, updated_at: timestamp,
      });
    });
    return { currentProjectId: '${PROJECT_A_ID}' };
  });
`;

/** One shortcut for each project. A test can hold the answer back, to see what shows before it comes. */
const SHORTCUTS = `
  (function () {
    // A card with no agent opens its edit form, which has no shortcut buttons. Only the card of Alpha is opened.
    window.__mockPreConfigure(function (state) {
      state.tasks.filter(function (task) { return task.projectId === '${PROJECT_A_ID}'; }).forEach(function (task) {
        task.swimlane_id = 'inv-lane-2';
        task.session_id = 'sess-' + task.id;
        state.sessions.push({
          id: task.session_id, taskId: task.id, projectId: task.projectId, pid: 3000, status: 'running', shell: 'bash',
          cwd: '/mock', startedAt: task.created_at, exitCode: null,
        });
      });
    });
    var byProject = {
      '${PROJECT_A_ID}': [{ id: 'sc-alpha', label: 'Alpha Shortcut', command: 'echo alpha', source: 'team' }],
      '${PROJECT_B_ID}': [{ id: 'sc-beta', label: 'Beta Shortcut', command: 'echo beta', source: 'team' }],
    };
    window.electronAPI.boardConfig.getShortcuts = async function () {
      if (window.__holdShortcuts) await new Promise(function (resolve) { (window.__releaseShortcuts = window.__releaseShortcuts || []).push(resolve); });
      var project = await window.electronAPI.projects.getCurrent();
      return project ? byProject[project.id] : [];
    };
  })();
`;

async function open(page: Page, extraScript?: string): Promise<void> {
  await loadApp(page, {
    beforeLoad: async (loading) => {
      await loading.addInitScript(SEED);
      if (extraScript) await loading.addInitScript(extraScript);
    },
  });
  await expect(card(page, ALPHA_TITLE)).toBeVisible();
}

function card(page: Page, title: string) {
  return page.locator('[data-swimlane-name]').getByText(title, { exact: true });
}

/** Switch, and wait for a card only that project has. Both projects have the same columns. */
async function switchTo(page: Page, project: 'Inv Alpha' | 'Inv Beta'): Promise<void> {
  await page.locator(`[role="button"]:has-text("${project}")`).click();
  const [gone, shown] = project === 'Inv Alpha' ? [TASK_B_ID, TASK_A_ID] : [TASK_A_ID, TASK_B_ID];
  await expect(page.locator(`[data-swimlane-name] [data-task-id="${gone}"]`)).toHaveCount(0);
  // The deleted case has no card left in Beta, so the columns stand for it.
  await expect(page.locator('[data-swimlane-name="To Do"]')).toBeVisible();
  if (shown === TASK_A_ID) await expect(page.locator(`[data-swimlane-name] [data-task-id="${shown}"]`)).toBeVisible();
}

/** Both projects seen, Alpha open again. From here a switch restores what was kept. */
async function seeBothProjects(page: Page, extraScript?: string): Promise<void> {
  await open(page, extraScript);
  await switchTo(page, 'Inv Beta');
  await expect(card(page, BETA_TITLE)).toBeVisible();
  await switchTo(page, 'Inv Alpha');
}

/** What an agent did behind the page's back: the card has another title now. */
async function retitle(page: Page, taskId: string, title: string): Promise<void> {
  await page.evaluate(([id, newTitle]) => {
    const { tasks } = (window as unknown as PushWindow).__seed;
    const index = tasks.findIndex((task) => task.id === id);
    tasks[index] = { ...tasks[index], title: newTitle };
  }, [taskId, title]);
}

async function addBacklogItem(page: Page, title: string): Promise<void> {
  await page.evaluate((itemTitle) => {
    const { backlogTasks } = (window as unknown as PushWindow).__seed;
    backlogTasks.push({ id: `backlog-${backlogTasks.length}`, title: itemTitle, description: '', priority: 0, labels: [], position: backlogTasks.length });
  }, title);
}

async function quietPush(page: Page, push: QuietPush, projectId: string): Promise<void> {
  await page.evaluate(([name, id]) => (window as unknown as PushWindow)[name as QuietPush](id), [push, projectId]);
}

test.describe('useAgentDrivenInvalidation - background project push invalidates cache', () => {
  test('tasks.onCreatedByAgent targeting background project forces cold reload on next switch', async ({ page }) => {
    await seeBothProjects(page);
    await page.evaluate(([projectId, taskId]) => {
      const pageWindow = window as unknown as PushWindow;
      const beta = pageWindow.__seed.tasks.find((task) => task.id === taskId) as SeedRow;
      pageWindow.__seed.tasks.push({ ...beta, id: 'task-inv-new', title: 'New Beta Task', position: 1 });
      pageWindow.__mockFireTaskCreatedByAgent('task-inv-new', 'New Beta Task', 'To Do', projectId);
    }, [PROJECT_B_ID, TASK_B_ID]);

    await switchTo(page, 'Inv Beta');
    await expect(card(page, 'New Beta Task')).toBeVisible();
  });

  test('tasks.onUpdatedByAgent targeting background project forces cold reload on next switch', async ({ page }) => {
    await seeBothProjects(page);
    await retitle(page, TASK_B_ID, 'Updated Beta Task');
    await page.evaluate(([taskId, projectId]) => {
      (window as unknown as PushWindow).__mockFireTaskUpdatedByAgent(taskId, 'Updated Beta Task', projectId);
    }, [TASK_B_ID, PROJECT_B_ID]);

    await switchTo(page, 'Inv Beta');
    await expect(card(page, 'Updated Beta Task')).toBeVisible();
    await expect(card(page, BETA_TITLE)).toHaveCount(0);
  });

  test('tasks.onDeletedByAgent targeting background project forces cold reload on next switch', async ({ page }) => {
    await seeBothProjects(page);
    await page.evaluate(([taskId, projectId]) => {
      const pageWindow = window as unknown as PushWindow;
      const { tasks } = pageWindow.__seed;
      tasks.splice(tasks.findIndex((task) => task.id === taskId), 1);
      pageWindow.__mockFireTaskDeletedByAgent(taskId, 'Beta Inv Task', projectId);
    }, [TASK_B_ID, PROJECT_B_ID]);

    await switchTo(page, 'Inv Beta');
    await expect(card(page, BETA_TITLE)).toHaveCount(0);
  });

  test('swimlanes.onUpdatedByAgent targeting background project forces cold reload on next switch', async ({ page }) => {
    await seeBothProjects(page);
    await page.evaluate((projectId) => {
      const pageWindow = window as unknown as PushWindow;
      const { swimlanes } = pageWindow.__seed;
      swimlanes[0] = { ...swimlanes[0], name: 'Renamed By Agent' };
      pageWindow.__mockFireSwimlaneUpdatedByAgent(swimlanes[0].id, 'Renamed By Agent', projectId);
    }, PROJECT_B_ID);

    await page.locator('[role="button"]:has-text("Inv Beta")').click();
    await expect(page.locator('[data-swimlane-name="Renamed By Agent"]')).toBeVisible();
  });

  test('backlog.onChangedByAgent targeting background project forces cold reload on next switch', async ({ page }) => {
    await seeBothProjects(page);
    await addBacklogItem(page, 'Pushed To Beta');
    await page.evaluate((projectId) => (window as unknown as PushWindow).__mockFireBacklogChangedByAgent(projectId), PROJECT_B_ID);

    await switchTo(page, 'Inv Beta');
    await expect(page.getByTestId('view-toggle-backlog')).toContainText('1');
    await page.getByTestId('view-toggle-backlog').click();
    await expect(page.getByTestId('backlog-task-row')).toContainText('Pushed To Beta');
  });

  test('backlog.onLabelColorsChanged invalidates all cached projects', async ({ page }) => {
    await seeBothProjects(page);
    await retitle(page, TASK_B_ID, 'Beta Read Again');
    await page.evaluate(() => (window as unknown as PushWindow).__mockFireLabelColorsChanged());

    await switchTo(page, 'Inv Beta');
    await expect(card(page, 'Beta Read Again')).toBeVisible();
  });
});

test.describe('useAgentDrivenInvalidation - current project push does not dirty cache', () => {
  test('tasks.onCreatedByAgent for the current project keeps the board warm for the way back', async ({ page }) => {
    await seeBothProjects(page);
    await retitle(page, TASK_A_ID, 'Alpha After Push');
    await page.evaluate(([taskId, projectId]) => {
      (window as unknown as PushWindow).__mockFireTaskCreatedByAgent(taskId, 'Alpha After Push', 'To Do', projectId);
    }, [TASK_A_ID, PROJECT_A_ID]);
    await expect(card(page, 'Alpha After Push')).toBeVisible();

    // A change that nobody told the page of. A board that reads again on the way back would show it.
    await retitle(page, TASK_A_ID, 'Alpha Read Again');
    await switchTo(page, 'Inv Beta');
    await switchTo(page, 'Inv Alpha');
    await card(page, 'Alpha After Push').click();
    await expect(page.getByTestId('task-detail-dialog')).toBeVisible();
    await expect(card(page, 'Alpha After Push')).toBeVisible();
    await expect(card(page, 'Alpha Read Again')).toHaveCount(0);
  });
});

test.describe('a push while the Column Manager is open', () => {
  test('an agent renames columns, and the name being typed there stays', async ({ page }) => {
    await open(page);
    await page.locator('[data-swimlane-name="Planning"]').getByText('Planning', { exact: true }).click();
    const manager = page.getByTestId('board-manager-dialog');
    const name = manager.getByTestId('board-manager-name');
    await expect(name).toHaveValue('Planning');
    await name.fill('Typed by hand');

    await page.evaluate((projectId) => {
      const pageWindow = window as unknown as PushWindow;
      const { swimlanes } = pageWindow.__seed;
      const rename = (from: string, to: string) => {
        const index = swimlanes.findIndex((swimlane) => swimlane.name === from);
        swimlanes[index] = { ...swimlanes[index], name: to };
        pageWindow.__mockFireSwimlaneUpdatedByAgent(swimlanes[index].id, to, projectId);
      };
      rename('Planning', 'Planned By Agent');
      rename('Executing', 'Built By Agent');
    }, PROJECT_A_ID);

    // The column nobody typed in shows that the change arrived in the dialog.
    await expect(manager.locator('[data-testid="board-manager-tab"][data-tab-name="Built By Agent"]')).toBeVisible();
    await expect(page.locator('[data-swimlane-name="Planned By Agent"]')).toBeAttached();
    await expect(name).toHaveValue('Typed by hand');
  });
});

test.describe('Cross-project shortcuts isolation via warm cache', () => {
  // A narrow task window folds the shortcut buttons into its menu.
  test.use({ viewport: { width: 1920, height: 1080 } });

  test('A->B->A round-trip never shows B shortcuts on A, before or after they are read again', async ({ page }) => {
    const alphaPill = page.getByTestId('shortcut-pill-alpha-shortcut');
    const betaPill = page.getByTestId('shortcut-pill-beta-shortcut');
    // No page shows the shortcuts with no task window open, so the store says when each project has its own.
    const held = () => page.evaluate(() => (window as unknown as { __zustandStores: { board: { getState: () => { shortcuts: { label: string }[] } } } })
      .__zustandStores.board.getState().shortcuts.map((shortcut) => shortcut.label));

    await open(page, SHORTCUTS);
    await expect.poll(held).toEqual(['Alpha Shortcut']);
    await switchTo(page, 'Inv Beta');
    await expect.poll(held).toEqual(['Beta Shortcut']);

    // The first way back reads the whole board again, because the first visit to Beta wrote settings. It keeps
    // Alpha's shortcuts for the round trip after it, which restores them.
    await switchTo(page, 'Inv Alpha');
    await expect.poll(held).toEqual(['Alpha Shortcut']);
    await switchTo(page, 'Inv Beta');
    await expect.poll(held).toEqual(['Beta Shortcut']);

    // The second way back reads the shortcuts again. Until that answer comes, Alpha shows the ones it had.
    await page.evaluate(() => { (window as unknown as PushWindow).__holdShortcuts = true; });
    await switchTo(page, 'Inv Alpha');
    await expect.poll(() => page.evaluate(() => (window as unknown as PushWindow).__releaseShortcuts?.length ?? 0))
      .toBeGreaterThan(0);
    await card(page, ALPHA_TITLE).click();
    await expect(page.getByTestId('task-detail-dialog')).toBeVisible();
    await expect(page.getByTestId('task-detail-close')).toBeVisible();
    await expect(alphaPill).toBeVisible();
    await expect(betaPill).toHaveCount(0);

    await page.evaluate(() => {
      const pageWindow = window as unknown as PushWindow;
      pageWindow.__holdShortcuts = false;
      pageWindow.__releaseShortcuts.forEach((release) => release());
    });
    await settleFrames(page);
    await expect(alphaPill).toBeVisible();
    await expect(betaPill).toHaveCount(0);
  });
});

test.describe('useAgentDrivenInvalidation - current project create renders the card', () => {
  test('tasks.onCreatedByAgent for the current project renders the new card in its lane', async ({ page }) => {
    await open(page);
    const todoLane = page.locator('[data-swimlane-name="To Do"]');
    await expect(todoLane.getByText('Agent Created To Do Card')).toHaveCount(0);

    const newTaskId = await page.evaluate(async (projectId) => {
      const created = await window.electronAPI.tasks.create({ title: 'Agent Created To Do Card', description: '', swimlane_id: 'inv-lane-0' });
      (window as unknown as PushWindow).__mockFireTaskCreatedByAgent(created.id, created.title, 'To Do', projectId);
      return created.id;
    }, PROJECT_A_ID);

    await expect(todoLane.getByText('Agent Created To Do Card')).toBeVisible();
    await expect(todoLane.locator(`[data-task-id="${newTaskId}"]`)).toBeVisible();
  });
});

/** The push reaches the open project: the card changes, and nothing is announced. */
async function reloadsQuietly(page: Page, push: QuietPush): Promise<void> {
  await seeBothProjects(page);
  await retitle(page, TASK_A_ID, 'Alpha Moved On');
  await quietPush(page, push, PROJECT_A_ID);
  await expect(card(page, 'Alpha Moved On')).toBeVisible();
  expect(await toastCountRightNow(page)).toBe(0);
}

/** The push is for the other project: this board is not read again, that one is, and nothing is announced. */
async function invalidatesQuietly(page: Page, push: QuietPush): Promise<void> {
  await seeBothProjects(page);
  await retitle(page, TASK_A_ID, 'Alpha Read Again');
  await retitle(page, TASK_B_ID, 'Beta Moved On');
  await quietPush(page, push, PROJECT_B_ID);

  // The backlog has a wait of its own, as long as the board's and started later. When its item shows, a board
  // that had wrongly been read again would show too.
  await addBacklogItem(page, 'Later Than The Board');
  await page.evaluate((projectId) => (window as unknown as PushWindow).__mockFireBacklogChangedByAgent(projectId), PROJECT_A_ID);
  await expect(page.getByTestId('view-toggle-backlog')).toContainText('1');
  await expect(card(page, ALPHA_TITLE)).toBeVisible();
  await expect(card(page, 'Alpha Read Again')).toHaveCount(0);
  expect(await toastCountRightNow(page)).toBe(0);

  await switchTo(page, 'Inv Beta');
  await expect(card(page, 'Beta Moved On')).toBeVisible();
  expect(await toastCountRightNow(page)).toBe(0);
}

test.describe('useAgentDrivenInvalidation - task:sessionResync is a quiet reconcile', () => {
  test('same-project resync reloads the board and raises no toast', async ({ page }) => {
    await reloadsQuietly(page, '__mockFireTaskSessionResync');
  });

  test('background-project resync invalidates that project cache, does not reload the active board, and raises no toast', async ({ page }) => {
    await invalidatesQuietly(page, '__mockFireTaskSessionResync');
  });
});

test.describe('useAgentDrivenInvalidation - task:prLinkChanged is a quiet reconcile', () => {
  test('same-project PR-link change reloads the board and raises no toast', async ({ page }) => {
    await reloadsQuietly(page, '__mockFireTaskPrLinkChanged');
  });

  // The sweep sends one push for each task it changed, a few hundred ms apart at most.
  test('a burst of PR-link pushes raises no toasts at all', async ({ page }) => {
    await seeBothProjects(page);
    await page.evaluate(() => (window as unknown as PushWindow).__resetIpcCallCounts());
    await retitle(page, TASK_A_ID, 'Alpha After Burst');
    await page.evaluate((projectId) => {
      for (let push = 0; push < 6; push += 1) (window as unknown as PushWindow).__mockFireTaskPrLinkChanged(projectId);
    }, PROJECT_A_ID);
    await expect(card(page, 'Alpha After Burst')).toBeVisible();

    // One more push, so that any read the burst still owed has happened when its title shows.
    await retitle(page, TASK_A_ID, 'Alpha After One More');
    await quietPush(page, '__mockFireTaskPrLinkChanged', PROJECT_A_ID);
    await expect(card(page, 'Alpha After One More')).toBeVisible();

    // One read for the six and one for the last. A read for each push would make seven.
    expect(await page.evaluate(() => (window as unknown as PushWindow).__getIpcCallCounts()['tasks.list'])).toBe(2);
    expect(await toastCountRightNow(page)).toBe(0);
  });

  test('background-project PR-link change invalidates that cache, does not reload the active board, and raises no toast', async ({ page }) => {
    await invalidatesQuietly(page, '__mockFireTaskPrLinkChanged');
  });
});

test.describe('useAgentDrivenInvalidation - task:movedByMobile is a quiet invalidation', () => {
  test('same-project mobile move reloads the board and raises no toast', async ({ page }) => {
    await reloadsQuietly(page, '__mockFireTaskMovedByMobile');
  });

  test('background-project mobile move invalidates that project cache, does not reload the active board, and raises no toast', async ({ page }) => {
    await invalidatesQuietly(page, '__mockFireTaskMovedByMobile');
  });
});
