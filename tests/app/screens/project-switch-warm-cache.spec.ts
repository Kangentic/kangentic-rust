/**
 * UI tests for the warm project-switch cache.
 *
 * Acceptance criteria for the perf(project-switch) change:
 *  - The profiles, automations and shortcuts paint from the in-memory
 *    snapshot on a warm return, then are read again.
 *  - Per-project view state survives the round-trip: detailTaskId set
 *    in A is restored when the user returns to A, and the dialog
 *    re-renders bound to the live session (no Resume button).
 *  - Each board keeps its own Board Profiles across a switch, and the
 *    Column Manager can never save one board's list over another's or
 *    over one that has not loaded yet.
 *
 * The first switch to a project (cold) is allowed to fire the normal
 * fan-out. Only the warm re-entry must skip it.
 *
 * Coverage gap before this spec: project-session-scope.spec.ts asserts
 * that the sidebar / status bar update on switch, but never asserts
 * IPC traffic counts or detail-dialog persistence. Both of those are
 * the user-visible signatures of the cache layer landing correctly.
 *
 * Dropped as a case of its own: "A -> B -> A round-trip re-lists no tasks, backlog or config on return". Its
 * counts are checked on the last warm return of the profiles case. What a switch asks the core, cold and warm,
 * is also compared with the original's in `a_switch_does_what_the_original_did`
 * (crates/renderer/app/tests/recorded/project_switch.rs).
 */
import { test, expect } from '@playwright/test';
import { chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite } from './helpers';

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_A_ID = 'proj-warm-a';
const PROJECT_B_ID = 'proj-warm-b';
const SESSION_A_ID = 'sess-warm-a';
const SESSION_B_ID = 'sess-warm-b';
const TASK_A_ID = 'task-warm-a';
const TASK_B_ID = 'task-warm-b';

/**
 * Two projects, each with one running session. Project A starts active.
 * Kept separate from twoProjectPreConfig in project-session-scope.spec.ts
 * because that fixture is in a different test file's closure; duplicating
 * here keeps the spec self-contained.
 */
const PRE_CONFIG = `
  window.__mockPreConfigure(function (state) {
    var ts = new Date().toISOString();

    state.projects.push({
      id: '${PROJECT_A_ID}',
      name: 'Project Alpha',
      path: '/mock/project-alpha',
      github_url: null,
      default_agent: 'claude',
      last_opened: ts,
      created_at: ts,
    });
    state.projects.push({
      id: '${PROJECT_B_ID}',
      name: 'Project Beta',
      path: '/mock/project-beta',
      github_url: null,
      default_agent: 'claude',
      last_opened: ts,
      created_at: ts,
    });

    state.DEFAULT_SWIMLANES.forEach(function (s, i) {
      state.swimlanes.push(Object.assign({}, s, {
        id: 'lane-warm-' + i,
        position: i,
        created_at: ts,
      }));
    });

    state.sessions.push({
      id: '${SESSION_A_ID}',
      taskId: '${TASK_A_ID}',
      projectId: '${PROJECT_A_ID}',
      pid: 2001,
      status: 'running',
      shell: 'bash',
      cwd: '/mock/project-alpha',
      startedAt: ts,
      exitCode: null,
    });
    state.sessions.push({
      id: '${SESSION_B_ID}',
      taskId: '${TASK_B_ID}',
      projectId: '${PROJECT_B_ID}',
      pid: 2002,
      status: 'running',
      shell: 'bash',
      cwd: '/mock/project-beta',
      startedAt: ts,
      exitCode: null,
    });

    state.activityCache['${SESSION_A_ID}'] = 'idle';
    state.activityCache['${SESSION_B_ID}'] = 'idle';

    state.tasks.push({
      id: '${TASK_A_ID}',
      projectId: '${PROJECT_A_ID}',
      title: 'Alpha Task',
      description: '',
      swimlane_id: 'lane-warm-0',
      position: 0,
      agent: null,
      session_id: '${SESSION_A_ID}',
      worktree_path: null,
      branch_name: null,
      pr_number: null,
      pr_url: null,
      base_branch: null,
      archived_at: null,
      created_at: ts,
      updated_at: ts,
    });
    state.tasks.push({
      id: '${TASK_B_ID}',
      projectId: '${PROJECT_B_ID}',
      title: 'Beta Task',
      description: '',
      swimlane_id: 'lane-warm-0',
      position: 1,
      agent: null,
      session_id: '${SESSION_B_ID}',
      worktree_path: null,
      branch_name: null,
      pr_number: null,
      pr_url: null,
      base_branch: null,
      archived_at: null,
      created_at: ts,
      updated_at: ts,
    });

    return { currentProjectId: '${PROJECT_A_ID}' };
  });
`;

/** Alpha has two Board Profiles and Beta has none. */
const PROFILES_PRE_CONFIG = `
  window.__mockBoardProfilesByProject = {
    '${PROJECT_A_ID}': [
      { id: 'profile-upgrade', name: 'Upgrade', columns: {} },
      { id: 'profile-fable', name: 'Fable', columns: {} },
    ],
  };
`;

const PROFILE_SELECT = '[data-testid="board-manager-profile-select"]';
const NEW_PROFILE = '[data-testid="board-manager-profile-new"]';

async function switchTo(page: Page, project: 'Alpha' | 'Beta'): Promise<void> {
  await page.locator(`[role="button"]:has-text("Project ${project}")`).click();
  await expect(page.locator(`button:has-text("${project.toLowerCase()}-task")`)).toBeVisible({ timeout: 3000 });
}

async function openColumnManager(page: Page): Promise<void> {
  await page.locator('[data-testid="column-manager-button"]').click();
  await page.locator('[data-testid="board-manager-dialog"]').waitFor({ state: 'visible', timeout: 3000 });
}

async function addProfileAndSave(page: Page, name: string): Promise<void> {
  await page.locator(NEW_PROFILE).click();
  await page.locator('[data-testid="profile-name-input"]').fill(name);
  await page.locator('[data-testid="profile-name-confirm"]').click();
  await page.locator('[data-testid="board-manager-save"]').click();
  await page.locator('[data-testid="board-manager-dialog"]').waitFor({ state: 'detached', timeout: 3000 });
}

const AUTOMATIONS_PRE_CONFIG = `
  window.__mockAutomations = [
    { swimlane_id: 'lane-warm-0', name: 'Greet', type: 'send_message', config: { message: 'Hello' } },
  ];
`;

/** The profile names saved for a project, read past the renderer's store. */
function savedProfileNames(page: Page, projectId: string): Promise<string[]> {
  return page.evaluate(async (id) => {
    const profiles = await window.electronAPI.boardConfig.getBoardProfiles(id);
    return profiles.map((profile) => profile.name);
  }, projectId);
}

/** Switches with no sidebar click, as a notification click or a folder open does. */
function openProjectFromOutside(page: Page, projectId: string): Promise<void> {
  return page.evaluate((id) => {
    (window as unknown as { __mockFireProjectAutoOpened: (id: string) => void })
      .__mockFireProjectAutoOpened(id);
  }, projectId);
}

type BoardStore = {
  getState: () => {
    boardProfiles: { name: string }[];
    boardProfilesLoaded: boolean;
    automations: { name: string }[];
    shortcuts: { label: string }[];
    loadBoardProfiles: () => Promise<void>;
    loadShortcuts: () => Promise<void>;
  };
};

/** For what no page shows. The three per-board lists as the renderer holds them now, by name. */
function boardLists(page: Page): Promise<{ profiles: string[]; automations: string[]; shortcuts: string[] }> {
  return page.evaluate(() => {
    const board = (window as unknown as { __zustandStores: { board: BoardStore } })
      .__zustandStores.board.getState();
    return {
      profiles: board.boardProfiles.map((profile) => profile.name),
      automations: board.automations.map((automation) => automation.name),
      shortcuts: board.shortcuts.map((shortcut) => shortcut.label),
    };
  });
}

/** Holds the reads the Column Manager makes itself, so it shows only what a switch brought. */
function holdColumnManagerReads(page: Page): Promise<void> {
  return page.evaluate(() => {
    const automations = window.electronAPI.automations;
    const originalList = automations.list;
    (window as unknown as { __restoreAutomationList: () => void }).__restoreAutomationList =
      () => { automations.list = originalList; };
    automations.list = () => new Promise(() => {});
    window.__mockHoldBoardProfileReads = true;
  });
}

function releaseColumnManagerReads(page: Page): Promise<void> {
  return page.evaluate(() => {
    (window as unknown as { __restoreAutomationList: () => void }).__restoreAutomationList();
    window.__mockHoldBoardProfileReads = false;
    window.__mockReleaseBoardProfileReads?.();
  });
}

function resetCallCounts(page: Page): Promise<void> {
  return page.evaluate(() => (window as unknown as { __resetIpcCallCounts: () => void }).__resetIpcCallCounts());
}

/** Counts the automation reads from here on. */
function countAutomationReads(page: Page): Promise<void> {
  return page.evaluate(() => {
    const probe = window as unknown as { __automationReads: number };
    const automations = window.electronAPI.automations;
    const originalList = automations.list;
    probe.__automationReads = 0;
    automations.list = (projectId) => {
      probe.__automationReads += 1;
      return originalList(projectId);
    };
  });
}

/** Waits until a switch has asked for the automations again. */
async function waitForAutomationsRead(page: Page): Promise<void> {
  await expect.poll(() => page.evaluate(() => (window as unknown as { __automationReads: number }).__automationReads))
    .toBeGreaterThan(0);
}

async function closeColumnManager(page: Page): Promise<void> {
  await page.keyboard.press('Escape');
  await page.locator('[data-testid="board-manager-dialog"]').waitFor({ state: 'detached', timeout: 3000 });
}

function nextFrames(page: Page): Promise<void> {
  return page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
}

type ShortcutRead = typeof window.electronAPI.boardConfig.getShortcuts;

/** The mock's board has no shortcuts, so this gives the next read one. */
function serveShortcut(page: Page, label: string): Promise<void> {
  return page.evaluate((shortcutLabel) => {
    const getShortcuts: ShortcutRead = async () => [
      { id: 'shortcut-warm', label: shortcutLabel, command: 'echo ready', source: 'local' },
    ];
    window.electronAPI.boardConfig.getShortcuts = getShortcuts;
  }, label);
}

type ColumnSaveProbe = {
  __columnUpdateHeld: boolean;
  __releaseColumnUpdate: () => void;
};

/**
 * Lets the next column update land, then holds its answer, so a Save stays
 * running while the project changes under it.
 */
function holdNextColumnUpdate(page: Page): Promise<void> {
  return page.evaluate(() => {
    const probe = window as unknown as ColumnSaveProbe;
    const swimlanes = window.electronAPI.swimlanes;
    const originalUpdate = swimlanes.update;
    probe.__columnUpdateHeld = false;
    swimlanes.update = async (input, projectId) => {
      swimlanes.update = originalUpdate;
      const saved = await originalUpdate(input, projectId);
      await new Promise<void>((resolve) => {
        probe.__releaseColumnUpdate = resolve;
        probe.__columnUpdateHeld = true;
      });
      return saved;
    };
  });
}

async function waitForHeldColumnUpdate(page: Page): Promise<void> {
  await expect.poll(() => page.evaluate(() => (window as unknown as ColumnSaveProbe).__columnUpdateHeld)).toBe(true);
}

function releaseColumnUpdate(page: Page): Promise<void> {
  return page.evaluate(() => (window as unknown as ColumnSaveProbe).__releaseColumnUpdate());
}

/** Opens one column's tab in the Column Manager, looked up by id so no name is assumed. */
async function openColumnTab(page: Page, columnId: string): Promise<void> {
  const name = await page.evaluate(async (id) => {
    const lanes = await window.electronAPI.swimlanes.list();
    return lanes.find((lane) => lane.id === id)?.name ?? '';
  }, columnId);
  expect(name).not.toBe('');
  await page.locator('[data-testid="board-manager-tab"]').filter({ hasText: name }).click();
}

async function launch(extraInitScript?: string): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady(VITE_URL);
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const page = await context.newPage();

  if (extraInitScript) await page.addInitScript(extraInitScript);
  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(PRE_CONFIG);

  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });

  return { browser, page };
}

test.describe('Project switch warm cache', () => {
  test('detail dialog open in A survives a switch to B and back', async () => {
    const { browser, page } = await launch();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      // Open the detail dialog for Alpha Task. Cards expose a stable
      // `data-task-id` attribute, which is safer than matching on
      // title text (title text has no unique guarantees across layouts).
      const card = page.locator(`[data-task-id="${TASK_A_ID}"]`).first();
      await card.waitFor({ state: 'visible', timeout: 5000 });
      await card.click();

      // Detail dialog is rooted by data-testid in TaskDetailDialog.
      const dialog = page.locator('[data-testid="task-detail-dialog"]');
      await expect(dialog).toBeVisible({ timeout: 5000 });

      // Switch projects via the programmatic auto-open path. We can't use
      // a sidebar click here because the dialog's fullscreen backdrop
      // intercepts clicks (and would fire onClose, wiping detailTaskId
      // before the switch even runs). In practice this path is exercised
      // by notification clicks (App.tsx sessions.onActivity handler) and
      // by the --cwd CLI auto-open, both of which set currentProject
      // directly without dismissing an open dialog.
      await page.evaluate((id) => {
        (window as unknown as { __mockFireProjectAutoOpened: (id: string) => void })
          .__mockFireProjectAutoOpened(id);
      }, PROJECT_B_ID);

      // Beta is now current. Alpha's dialog must be unmounted: the
      // detailTaskId selector reads from the current project's slice,
      // and Beta's snapshot has no open dialog.
      await expect(page.locator('button:has-text("beta-task")')).toBeVisible({ timeout: 3000 });
      await expect(dialog).not.toBeVisible({ timeout: 3000 });

      // Return to Alpha via the same path. The cached snapshot includes
      // the open dialog, so it must come back without any user action.
      await page.evaluate((id) => {
        (window as unknown as { __mockFireProjectAutoOpened: (id: string) => void })
          .__mockFireProjectAutoOpened(id);
      }, PROJECT_A_ID);

      await expect(dialog).toBeVisible({ timeout: 3000 });

      // The dialog should be bound to the still-running session, not
      // showing a Resume button. (The Resume button only renders when
      // the session is suspended, and our mock keeps it running across
      // the switch.) The button is labeled "Resume session" in
      // TaskDetailBody.tsx; assert no such button exists inside the dialog.
      await expect(dialog.locator('button:has-text("Resume session")')).toHaveCount(0);
    } finally {
      await browser.close();
    }
  });

  test('each board keeps its own profiles across a switch, and a save after it keeps them all', async () => {
    const { browser, page } = await launch(`${PROFILES_PRE_CONFIG} ${AUTOMATIONS_PRE_CONFIG}`);

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });
      const options = page.locator(`${PROFILE_SELECT} option`);
      const dialog = page.locator('[data-testid="board-manager-dialog"]');

      // The first visit to a project writes config, which marks every cached
      // project stale, so the first return to Alpha is a cold load.
      await switchTo(page, 'Beta');
      await switchTo(page, 'Alpha');
      await openColumnManager(page);
      await expect(options).toHaveText(['Default', 'Upgrade', 'Fable']);
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'detached', timeout: 3000 });

      await test.step('Beta shows none of Alpha profiles', async () => {
        await switchTo(page, 'Beta');
        await openColumnManager(page);
        await expect(page.locator(PROFILE_SELECT)).toBeEnabled();
        await expect(options).toHaveText(['Default']);
        await page.keyboard.press('Escape');
        await dialog.waitFor({ state: 'detached', timeout: 3000 });
      });

      await test.step('Alpha shows its own at once, before any read answers', async () => {
        // Held, so what shows can only come from the snapshot.
        await page.evaluate(() => {
          window.__mockHoldBoardProfileReads = true;
          (window as unknown as { __resetIpcCallCounts: () => void }).__resetIpcCallCounts();
        });
        await switchTo(page, 'Alpha');
        await openColumnManager(page);
        await expect(options).toHaveText(['Default', 'Upgrade', 'Fable']);
        const counts = await page.evaluate(() =>
          (window as unknown as { __getIpcCallCounts: () => Record<string, number> }).__getIpcCallCounts(),
        );
        // Proves this was the warm path: a cold one would have listed the board.
        expect(counts['tasks.list'] ?? 0).toBe(0);
      });

      await test.step('until the read answers, the profile controls are off and say why', async () => {
        const reason = "Profiles haven't loaded yet";
        for (const selector of [PROFILE_SELECT, NEW_PROFILE]) {
          const control = page.locator(selector);
          await expect(control).toBeDisabled();
          await expect(control).toHaveAccessibleDescription(reason);
          // The description is there without a hover, so the tip is checked too.
          await control.hover();
          await expect(page.getByRole('tooltip')).toHaveText(reason);
          await page.mouse.move(0, 0);
          await expect(page.getByRole('tooltip')).toHaveCount(0);
        }
      });

      await test.step('a profile added after the switch back joins the others', async () => {
        await page.evaluate(() => { window.__mockReleaseBoardProfileReads?.(); });
        await addProfileAndSave(page, 'Nightly');
        await expect.poll(() => savedProfileNames(page, PROJECT_A_ID)).toEqual(['Upgrade', 'Fable', 'Nightly']);
        expect(await savedProfileNames(page, PROJECT_B_ID)).toEqual([]);
      });

      await test.step('a switch back fills an automations list cached before it had loaded', async () => {
        const greet = page.locator('[data-testid="board-manager-dialog"]').getByText('Greet');
        // Alpha is left holding an empty list, as a board switched away from before its read answered is.
        await page.evaluate(() => {
          const automations = window.electronAPI.automations;
          const originalList = automations.list;
          (window as unknown as { __answerAutomations: () => void }).__answerAutomations =
            () => { automations.list = originalList; };
          automations.list = async () => [];
        });
        await switchTo(page, 'Beta');
        await switchTo(page, 'Alpha');
        await openColumnManager(page);
        await openColumnTab(page, 'lane-warm-0');
        await expect(page.locator('[data-testid="board-manager-description"]')).toBeVisible();
        await expect(greet).toHaveCount(0);
        await closeColumnManager(page);
        await switchTo(page, 'Beta');
        await page.evaluate(() => (window as unknown as { __answerAutomations: () => void }).__answerAutomations());
        await countAutomationReads(page);
        await switchTo(page, 'Alpha');
        await waitForAutomationsRead(page);
        await holdColumnManagerReads(page);
        await openColumnManager(page);
        await openColumnTab(page, 'lane-warm-0');
        await expect(greet.first()).toBeVisible();
        await closeColumnManager(page);
        await releaseColumnManagerReads(page);
      });

      await test.step('a change made while the board was in the background shows after the switch back', async () => {
        await switchTo(page, 'Beta');
        await page.evaluate(async (projectId) => {
          await window.electronAPI.boardConfig.setBoardProfiles(
            [{ id: 'profile-agent', name: 'Added by an agent', columns: {} }],
            projectId,
          );
        }, PROJECT_A_ID);
        await serveShortcut(page, 'Alpha editor');
        await resetCallCounts(page);
        await countAutomationReads(page);
        await switchTo(page, 'Alpha');
        await waitForAutomationsRead(page);
        await nextFrames(page);
        // Read before anything else is opened. The board, the backlog, the settings and the sessions come from
        // what was kept.
        const counts = await page.evaluate(() =>
          (window as unknown as { __getIpcCallCounts: () => Record<string, number> }).__getIpcCallCounts(),
        );
        for (const read of [
          'tasks.list', 'tasks.listArchived', 'tasks.listArchivedPreview', 'swimlanes.list', 'backlog.list',
          'config.get', 'config.getGlobal', 'sessions.list', 'sessions.getUsage', 'sessions.getActivity',
          'sessions.getActivityReasons', 'sessions.getEventsCache',
        ]) {
          expect(counts[read] ?? 0, read).toBe(0);
        }
        // Held, so the Column Manager cannot fetch the list itself and hide a switch that does not.
        await holdColumnManagerReads(page);
        await openColumnManager(page);
        await expect(page.locator(`${PROFILE_SELECT} option`)).toHaveText(['Default', 'Added by an agent']);
        await closeColumnManager(page);
        await page.locator(`[data-task-id="${TASK_A_ID}"]`).first().click();
        await expect(page.getByTestId('task-detail-dialog').getByTestId('shortcut-pill-alpha-editor')).toBeVisible();
      });
    } finally {
      await browser.close();
    }
  });

  test('a Column Manager opened before the profiles load cannot save over them', async () => {
    const { browser, page } = await launch(`${PROFILES_PRE_CONFIG} window.__mockHoldBoardProfileReads = true;`);

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });
      await openColumnManager(page);

      await expect(page.locator(PROFILE_SELECT)).toBeDisabled();
      await expect(page.locator(NEW_PROFILE)).toBeDisabled();

      await page.evaluate(() => { window.__mockReleaseBoardProfileReads?.(); });
      await expect(page.locator(`${PROFILE_SELECT} option`)).toHaveText(['Default', 'Upgrade', 'Fable']);

      await addProfileAndSave(page, 'Nightly');
      await expect.poll(() => savedProfileNames(page, PROJECT_A_ID)).toEqual(['Upgrade', 'Fable', 'Nightly']);
    } finally {
      await browser.close();
    }
  });

  test('the Column Manager closes on a project change, and reads and follows the profile list when reopened', async () => {
    const { browser, page } = await launch(PROFILES_PRE_CONFIG);

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });
      const dialog = page.locator('[data-testid="board-manager-dialog"]');
      const options = page.locator(`${PROFILE_SELECT} option`);

      await test.step('an open Column Manager closes when the project changes under it', async () => {
        await openColumnManager(page);
        await openProjectFromOutside(page, PROJECT_B_ID);
        await expect(page.locator('button:has-text("beta-task")')).toBeVisible({ timeout: 3000 });
        await expect(dialog).toHaveCount(0);
      });

      await test.step('opening it reads again after a profile read that failed', async () => {
        await page.evaluate(() => {
          const probe = window as unknown as { __failedProfileReads: number; __restoreProfileReads: () => void };
          const boardConfig = window.electronAPI.boardConfig;
          const originalRead = boardConfig.getBoardProfiles;
          probe.__failedProfileReads = 0;
          probe.__restoreProfileReads = () => { boardConfig.getBoardProfiles = originalRead; };
          boardConfig.getBoardProfiles = async () => {
            probe.__failedProfileReads += 1;
            throw new Error('profile read failed');
          };
        });
        await openProjectFromOutside(page, PROJECT_A_ID);
        await expect(page.locator('button:has-text("alpha-task")')).toBeVisible({ timeout: 3000 });
        await expect.poll(() => page.evaluate(() =>
          (window as unknown as { __failedProfileReads: number }).__failedProfileReads,
        )).toBeGreaterThan(0);
        await page.evaluate(() => (window as unknown as { __restoreProfileReads: () => void }).__restoreProfileReads());
        await openColumnManager(page);
        await expect(page.locator(PROFILE_SELECT)).toBeEnabled();
        await expect(options).toHaveText(['Default', 'Upgrade', 'Fable']);
      });

      await test.step('a selected profile that a refresh removes falls back to Default', async () => {
        await page.locator(PROFILE_SELECT).selectOption('profile-fable');
        const deleteProfile = page.locator('[data-testid="board-manager-profile-delete"]');
        await expect(deleteProfile).toBeVisible();

        await page.evaluate(async (projectId) => {
          await window.electronAPI.boardConfig.setBoardProfiles(
            [{ id: 'profile-upgrade', name: 'Upgrade', columns: {} }],
            projectId,
          );
          await (window as unknown as { __zustandStores: { board: BoardStore } })
            .__zustandStores.board.getState().loadBoardProfiles();
        }, PROJECT_A_ID);

        // The select's own value proves nothing here: with no matching option the
        // browser shows the first one. The action row follows the selection.
        await expect(options).toHaveText(['Default', 'Upgrade']);
        await expect(deleteProfile).toHaveCount(0);
        await expect(page.locator(NEW_PROFILE)).toHaveText('New profile');
      });

      await test.step('a refresh leaves an unsaved profile edit in place, and Save keeps it', async () => {
        await page.locator(NEW_PROFILE).click();
        await page.locator('[data-testid="profile-name-input"]').fill('Nightly');
        await page.locator('[data-testid="profile-name-confirm"]').click();
        await expect(options).toHaveText(['Default', 'Upgrade', 'Nightly']);

        // An agent rewrites the list while the edit is unsaved.
        await page.evaluate(async (projectId) => {
          await window.electronAPI.boardConfig.setBoardProfiles(
            [
              { id: 'profile-upgrade', name: 'Upgrade', columns: {} },
              { id: 'profile-agent', name: 'Added by an agent', columns: {} },
            ],
            projectId,
          );
          await (window as unknown as { __zustandStores: { board: BoardStore } })
            .__zustandStores.board.getState().loadBoardProfiles();
        }, PROJECT_A_ID);
        await nextFrames(page);
        await expect(options).toHaveText(['Default', 'Upgrade', 'Nightly']);
        // The refresh reached the store, so the dialog had it to take. No page can show this while the edit is open.
        expect((await boardLists(page)).profiles).toEqual(['Upgrade', 'Added by an agent']);
        await page.locator('[data-testid="board-manager-save"]').click();
        await dialog.waitFor({ state: 'detached', timeout: 3000 });
        await expect.poll(() => savedProfileNames(page, PROJECT_A_ID)).toContain('Nightly');
      });
    } finally {
      await browser.close();
    }
  });

  test('a Save still running when the project changes writes to the board it was made on', async () => {
    const automationOnColumn = `
      window.__mockAutomations = [
        { swimlane_id: 'lane-warm-2', name: 'Greet', type: 'send_message', config: { message: 'Hello' } },
      ];
    `;
    const { browser, page } = await launch(`${PROFILES_PRE_CONFIG} ${automationOnColumn}`);

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });
      const dialog = page.locator('[data-testid="board-manager-dialog"]');
      const description = page.locator('[data-testid="board-manager-description"]');
      const save = page.locator('[data-testid="board-manager-save"]');

      await test.step('profiles and automations follow it, and the next board keeps its Column Manager', async () => {
        await page.evaluate(() => {
          const probe = window as unknown as { __automationWriteProjects: (string | null | undefined)[] };
          const automations = window.electronAPI.automations;
          const originalReplace = automations.replaceForColumn;
          probe.__automationWriteProjects = [];
          automations.replaceForColumn = async (columnId, rows, projectId) => {
            probe.__automationWriteProjects.push(projectId);
            return originalReplace(columnId, rows, projectId);
          };
        });
        await openColumnManager(page);
        await openColumnTab(page, 'lane-warm-2');
        await description.fill('Edited before the switch');
        const automationSwitch = page.locator('[data-testid="column-automation-enabled"]');
        await automationSwitch.click();
        await expect(automationSwitch).toHaveAttribute('aria-checked', 'false');
        await page.locator(NEW_PROFILE).click();
        await page.locator('[data-testid="profile-name-input"]').fill('Nightly');
        await page.locator('[data-testid="profile-name-confirm"]').click();

        await holdNextColumnUpdate(page);
        await save.click();
        await waitForHeldColumnUpdate(page);

        await openProjectFromOutside(page, PROJECT_B_ID);
        await expect(page.locator('button:has-text("beta-task")')).toBeVisible({ timeout: 3000 });
        await expect(dialog).toHaveCount(0);
        await openColumnManager(page);

        await releaseColumnUpdate(page);
        // The toast is raised in the same turn as the old dialog's close would be.
        await expect(page.getByText('Board saved')).toBeVisible();
        await expect(dialog).toBeVisible();
        expect(await savedProfileNames(page, PROJECT_A_ID)).toEqual(['Upgrade', 'Fable', 'Nightly']);
        expect(await savedProfileNames(page, PROJECT_B_ID)).toEqual([]);
        expect(await page.evaluate(() =>
          (window as unknown as { __automationWriteProjects: string[] }).__automationWriteProjects,
        )).toEqual([PROJECT_A_ID]);

        await page.keyboard.press('Escape');
        await dialog.waitFor({ state: 'detached', timeout: 3000 });
      });

      await test.step('a column write left after the switch is refused, not made on the new board', async () => {
        await switchTo(page, 'Alpha');
        await openColumnManager(page);
        await openColumnTab(page, 'lane-warm-2');
        await description.fill('Edited again');
        await page.locator('[data-testid="board-manager-add-column"]').click();
        await expect(page.locator('[data-testid="board-manager-name"]')).toHaveValue('New column');

        await holdNextColumnUpdate(page);
        await save.click();
        await waitForHeldColumnUpdate(page);

        await openProjectFromOutside(page, PROJECT_B_ID);
        await expect(page.locator('button:has-text("beta-task")')).toBeVisible({ timeout: 3000 });
        await releaseColumnUpdate(page);

        await expect(page.getByText('Another project was opened before this column change was saved')).toBeVisible();
        const columnNames = await page.evaluate(async () =>
          (await window.electronAPI.swimlanes.list()).map((lane) => lane.name),
        );
        expect(columnNames).not.toContain('New column');
        await expect(page.locator('[data-swimlane-name="New column"]')).toHaveCount(0);
      });
    } finally {
      await browser.close();
    }
  });

  test('a board never shows another board profiles, automations or shortcuts', async () => {
    const { browser, page } = await launch(`${PROFILES_PRE_CONFIG} ${AUTOMATIONS_PRE_CONFIG}`);

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });
      const alphaLists = { profiles: ['Upgrade', 'Fable'], automations: ['Greet'], shortcuts: ['Alpha editor'] };
      const noLists = { profiles: [], automations: [], shortcuts: [] };
      await serveShortcut(page, 'Alpha editor');
      await page.evaluate(() =>
        (window as unknown as { __zustandStores: { board: BoardStore } })
          .__zustandStores.board.getState().loadShortcuts(),
      );
      await expect.poll(() => boardLists(page)).toEqual(alphaLists);

      const detail = page.getByTestId('task-detail-dialog');
      const shortcutPill = detail.getByTestId('shortcut-pill-alpha-editor');

      await test.step('a first switch shows none of them before the new board has answered', async () => {
        await page.locator(`[data-task-id="${TASK_A_ID}"]`).first().click();
        await expect(shortcutPill).toBeVisible();
        await page.keyboard.press('Escape');
        await expect(detail).toHaveCount(0);
        // All three reads are held, so only the switch itself can empty the lists.
        await page.evaluate(() => {
          const probe = window as unknown as { __restoreShortcuts: () => void; __resetIpcCallCounts: () => void };
          const boardConfig = window.electronAPI.boardConfig;
          const originalShortcuts = boardConfig.getShortcuts;
          probe.__restoreShortcuts = () => { boardConfig.getShortcuts = originalShortcuts; };
          boardConfig.getShortcuts = () => new Promise(() => {});
          probe.__resetIpcCallCounts();
        });
        await holdColumnManagerReads(page);
        await switchTo(page, 'Beta');
        const counts = await page.evaluate(() =>
          (window as unknown as { __getIpcCallCounts: () => Record<string, number> }).__getIpcCallCounts(),
        );
        // Proves this was the cold path, which lists the board.
        expect(counts['tasks.list'] ?? 0).toBeGreaterThan(0);
        await openColumnManager(page);
        await expect(page.locator(`${PROFILE_SELECT} option`)).toHaveText(['Default']);
        await openColumnTab(page, 'lane-warm-0');
        await expect(page.locator('[data-testid="board-manager-description"]')).toBeVisible();
        await expect(page.locator('[data-testid="board-manager-dialog"]').getByText('Greet')).toHaveCount(0);
        await closeColumnManager(page);
        await page.locator(`[data-task-id="${TASK_B_ID}"]`).first().click();
        await expect(detail).toBeVisible();
        await expect(shortcutPill).toHaveCount(0);
        await page.keyboard.press('Escape');
        await expect(detail).toHaveCount(0);
      });

      await test.step('with no project open, the lists are empty', async () => {
        await page.evaluate(() => {
          (window as unknown as { __restoreShortcuts: () => void }).__restoreShortcuts();
        });
        await releaseColumnManagerReads(page);
        await switchTo(page, 'Alpha');
        await expect.poll(() => boardLists(page)).toEqual(alphaLists);

        // The other project goes first, so deleting the open one has no next to open.
        await page.evaluate(async (projectIds) => {
          const projectStore = (window as unknown as {
            __zustandStores: { project: { getState: () => { deleteProject: (id: string) => Promise<unknown> } } };
          }).__zustandStores.project;
          for (const projectId of projectIds) await projectStore.getState().deleteProject(projectId);
        }, [PROJECT_B_ID, PROJECT_A_ID]);

        await expect(page.locator('button:has-text("alpha-task")')).toHaveCount(0);
        await expect.poll(() => boardLists(page)).toEqual(noLists);
      });
    } finally {
      await browser.close();
    }
  });
});
