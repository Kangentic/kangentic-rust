/**
 * The open task window. When this goes, Escape meant for the agent can close the window, a second
 * press can undo a pause, a pasted picture or the task's brief can be lost, or the wrong command
 * can be sent to the agent.
 */
import { test, expect } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { loadApp, markSessionFirstOutput, writtenToSession } from './helpers';

const PROJECT_ID = 'proj-taskwindow-gaps';
const TASK_ID = 'task-taskwindow-gaps';
const SESSION_ID = 'sess-taskwindow-gaps';
const TODO_TASK = 'task-taskwindow-gaps-todo';

/** One running task with a long Markdown brief that holds raw HTML, and one To Do task. */
function seed(language?: string): string {
  const description = [
    '**Bold brief** and a list:',
    '',
    '- first point',
    '',
    '<script>window.__descriptionRan = true</script>',
    '',
    '<img src="missing.png" onerror="window.__descriptionRan = true">',
    '',
    ...Array.from({ length: 150 }, (_value, index) => `Paragraph number ${index} of a long brief.\n`),
  ].join('\n');
  const inLanguage = language
    ? `state.config.displayLanguage = '${language}'; state.config.hasAnsweredLanguageSuggestion = true;`
    : '';
  return `
    window.__mockPreConfigure(function (state) {
      ${inLanguage}
      var now = new Date().toISOString();
      state.projects.push({
        id: '${PROJECT_ID}', name: 'Task Window Gaps', path: '/mock/task-window-gaps', github_url: null,
        default_agent: 'claude', last_opened: now, created_at: now,
      });
      var lanes = {};
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        lanes[lane.name] = 'lane-twg-' + index;
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-twg-' + index, position: index, created_at: now }));
      });
      function task(id, title, text, lane, sessionId) {
        state.tasks.push({
          id: id, title: title, description: text, swimlane_id: lanes[lane], position: 0,
          agent: sessionId ? 'claude' : null, session_id: sessionId, worktree_path: null, branch_name: null,
          pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0, archived_at: null,
          created_at: now, updated_at: now,
        });
      }
      task('${TASK_ID}', 'A running task with quite a long title', ${JSON.stringify(description)}, 'Executing', '${SESSION_ID}');
      task('${TODO_TASK}', 'A planned task', 'Seeded task', 'To Do', null);
      state.sessions.push({
        id: '${SESSION_ID}', taskId: '${TASK_ID}', projectId: '${PROJECT_ID}', pid: 4242, status: 'running',
        shell: 'bash', cwd: '/mock/task-window-gaps', startedAt: now, exitCode: null, resuming: false,
      });
      state.activityCache['${SESSION_ID}'] = 'idle';
      return { currentProjectId: '${PROJECT_ID}' };
    });
  `;
}

async function load(page: Page, options: { language?: string; width?: number; height?: number } = {}): Promise<void> {
  await page.setViewportSize({ width: options.width ?? 1920, height: options.height ?? 1080 });
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed(options.language)) });
  await page.locator('[data-swimlane-name="Executing"]').waitFor({ state: 'visible' });
}

/** The agent has drawn something, so nothing covers its terminal. */
async function showAgent(page: Page): Promise<void> {
  await markSessionFirstOutput(page, SESSION_ID);
  await expect(page.getByTestId('launch-overlay')).toHaveCount(0);
}

async function openRunning(page: Page): Promise<Locator> {
  await page.locator(`[data-task-id="${TASK_ID}"]`).click();
  const dialog = page.getByTestId('task-detail-dialog');
  await expect(dialog.locator('[data-testid="header-toggle-session-btn"][data-session-state="active"]')).toBeVisible();
  await expect(dialog.locator('.xterm-screen').first()).toBeVisible();
  await showAgent(page);
  return dialog;
}

/** A closing window plays its leave animation before it goes, so wait that out before looking. */
async function letAnyCloseFinish(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const finite = document.getAnimations().filter((animation) => animation.effect?.getTiming().iterations !== Infinity);
    await Promise.allSettled(finite.map((animation) => animation.finished));
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
}

/** Note every pause, resume and resume prompt the page asks for. A pause takes a while, as the real one does. */
async function watchSessionCalls(page: Page): Promise<() => Promise<string[]>> {
  await page.evaluate(() => {
    const holder = window as unknown as { __sessionCalls: string[] };
    holder.__sessionCalls = [];
    const sessions = window.electronAPI.sessions;
    const suspend = sessions.suspend.bind(sessions);
    const resume = sessions.resume.bind(sessions);
    // A window that opens on a paused session asks whether it still runs. It does not.
    sessions.reconcile = async () => null;
    sessions.suspend = async (...args: Parameters<typeof sessions.suspend>) => {
      holder.__sessionCalls.push('suspend');
      await new Promise((resolve) => setTimeout(resolve, 600));
      return suspend(...args);
    };
    sessions.resume = (...args: Parameters<typeof sessions.resume>) => {
      holder.__sessionCalls.push(args[1] ? `resume ${args[1]}` : 'resume');
      return resume(...args);
    };
  });
  return () => page.evaluate(() => (window as unknown as { __sessionCalls: string[] }).__sessionCalls);
}


test('a second press of Pause on the closing window resumes the session, as the original does', async ({ page }) => {
  await load(page);
  const dialog = await openRunning(page);
  const calls = await watchSessionCalls(page);
  await dialog.locator('button[aria-label="Pause session"]').dblclick();
  await expect(dialog).toHaveCount(0);
  await expect.poll(calls).toEqual(['suspend', 'resume']);
});

test('Escape goes to the agent while the pointer is over its terminal and closes the window while it is not', async ({ page }) => {
  await load(page);
  const dialog = await openRunning(page);
  const terminal = dialog.locator('.xterm-screen').first();
  await terminal.click();
  await terminal.hover();
  await page.keyboard.press('Escape');
  await expect.poll(() => writtenToSession(page, SESSION_ID)).toContain('\x1b');
  await letAnyCloseFinish(page);
  await expect(dialog).toBeVisible();
  const written = await writtenToSession(page, SESSION_ID);
  await page.mouse.move(3, 3);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  expect((await writtenToSession(page, SESSION_ID)).split('\x1b').length).toBe(written.split('\x1b').length);
});

test('in the bottom panel terminal Escape reaches the agent wherever the pointer is', async ({ page }) => {
  await load(page);
  const terminal = page.locator('.xterm-screen').first();
  await expect(terminal).toBeVisible();
  await showAgent(page);
  await terminal.click();
  await page.mouse.move(3, 3);
  await page.keyboard.press('Escape');
  await expect.poll(() => writtenToSession(page, SESSION_ID)).toContain('\x1b');
});

test('a click on Pause still counts when the agent starts working between press and release', async ({ page }) => {
  await load(page);
  const dialog = await openRunning(page);
  const calls = await watchSessionCalls(page);
  const button = dialog.getByTestId('header-toggle-session-btn');
  await button.hover();
  const markBefore = await button.innerHTML();
  await page.mouse.down();
  await page.evaluate((sessionId) => {
    (window as unknown as { __mockFireActivity: (id: string, state: string) => void }).__mockFireActivity(sessionId, 'thinking');
  }, SESSION_ID);
  // The mark under the pointer has changed before the button comes up.
  await expect.poll(() => button.innerHTML()).not.toBe(markBefore);
  await page.mouse.up();
  await expect.poll(calls).toEqual(['suspend']);
});

test('Escape closes a pasted picture open full size and keeps the task window', async ({ page }) => {
  await load(page);
  await page.locator(`[data-task-id="${TODO_TASK}"]`).click();
  const dialog = page.getByTestId('task-detail-dialog');
  const description = dialog.locator('textarea').first();
  await expect(description).toBeVisible();
  await description.evaluate((element) => {
    const png = atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==');
    const bytes = Uint8Array.from(png, (character) => character.charCodeAt(0));
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], 'image.png', { type: 'image/png' }));
    element.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: transfer }));
  });
  const pictures = page.locator('img[alt*="pasted-image-1"]');
  await expect(pictures).toHaveCount(1);
  await pictures.click();
  await expect(pictures).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(pictures).toHaveCount(1);
  await expect(dialog).toBeVisible();
  await expect(page.getByTestId('task-detail-unsaved-confirm')).toHaveCount(0);
});

test('the description peek shows raw HTML without running it and a long brief leaves the terminal its height', async ({ page }) => {
  await load(page);
  const dialog = await openRunning(page);
  const host = dialog.locator('[data-terminal-host]').first();
  const heightOf = async () => Math.round((await host.boundingBox())?.height ?? 0);
  const heightBefore = await heightOf();
  await page.keyboard.press('ControlOrMeta+Shift+K');
  const panel = dialog.getByTestId('task-detail-description-panel');
  await expect(panel.locator('strong', { hasText: 'Bold brief' })).toBeVisible();
  await expect(panel.getByText('Paragraph number 149 of a long brief.')).toBeAttached();
  await expect(panel.locator('script')).toHaveCount(0);
  await expect(panel.locator('img[onerror]')).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __descriptionRan?: boolean }).__descriptionRan ?? false)).toBe(false);
  await expect.poll(heightOf).toBe(heightBefore);
});

test('Commands sends the highlighted match to the agent, once, and hundreds of them stay in the window', async ({ page }) => {
  await load(page);
  const dialog = await openRunning(page);
  const calls = await watchSessionCalls(page);
  await page.evaluate(() => {
    window.electronAPI.agent.listCommands = async () => Array.from({ length: 300 }, (_value, index) => ({
      name: `skill-${index}`, displayName: `/skill-${index}`, description: 'A seeded skill', argumentHint: '', source: 'command' as const,
    }));
  });
  await dialog.locator('button[aria-label="Actions"]').click();
  await page.getByTestId('kebab-commands-button').hover();
  const search = page.getByTestId('command-search-input');
  const items = page.locator('[data-command-item]');
  await test.step('the list stays inside the window', async () => {
    await expect(items).toHaveCount(300);
    await expect.poll(() => search.evaluate((input) => {
      let element: HTMLElement | null = input.parentElement;
      while (element && !element.querySelector('[data-command-item]')) element = element.parentElement;
      const box = element?.getBoundingClientRect();
      return box ? box.top >= 0 && box.bottom <= window.innerHeight : false;
    })).toBe(true);
  });
  await test.step('the filter, the arrow and Enter pick one command', async () => {
    await search.fill('skill-12');
    await expect(items.first()).toContainText('/skill-12');
    await expect(items).toHaveCount(11);
    await search.press('ArrowDown');
    await search.press('Enter');
    await page.keyboard.press('Enter');
    await expect.poll(calls).toContain('resume /skill-120');
    expect((await calls()).filter((call) => call.startsWith('resume'))).toEqual(['resume /skill-120']);
  });
});

for (const language of ['de', 'ja']) {
  test(`the running task window keeps its header buttons inside it at the smallest size in ${language}`, async ({ page }) => {
    await load(page, { language, width: 964, height: 600 });
    await page.locator(`[data-task-id="${TASK_ID}"]`).click();
    const dialog = page.getByTestId('task-detail-dialog');
    await expect(dialog.getByTestId('task-detail-close')).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('lang', language);
    await expect.poll(() => dialog.evaluate((root) => {
      const outer = root.getBoundingClientRect();
      const header = root.querySelector('[data-testid="task-detail-titlebar"]');
      const buttons = Array.from(header?.querySelectorAll('button') ?? []).filter((button) => button.getClientRects().length > 0);
      if (buttons.length < 3) return `only ${buttons.length} buttons`;
      return buttons
        .filter((button) => {
          const box = button.getBoundingClientRect();
          return box.left < outer.left - 1 || box.right > outer.right + 1 || box.right > window.innerWidth + 1;
        })
        .map((button) => button.getAttribute('aria-label') ?? button.textContent)
        .join(', ');
    })).toBe('');
  });
}
