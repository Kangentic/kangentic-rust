/**
 * The activity marks beyond the board card. Without these, a person who turned animations off keeps
 * paying for spinning marks, or a mark takes another size or color and the row around it jumps.
 */
import { test, expect, type Page } from '@playwright/test';
import path from 'node:path';
import { loadApp, gotoVite } from './helpers';

test.describe.configure({ mode: 'parallel', timeout: 45_000 });
test.use({ viewport: { width: 1600, height: 1000 } });

const PROJECT = 'proj-mark-gap';
const SESSION = 'sess-mark-gap';

function seed(): string {
  return `
    window.__mockMonitorRows = [{
      sessionId: '${SESSION}', projectId: '${PROJECT}', projectName: 'Mark Gap', taskId: 'task-mark-gap',
      taskTitle: 'Marked task', outputPeek: [], displayId: 1, columnName: 'Executing', commandTerminalBranch: null,
      priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: null,
      effort: null, permissionMode: null, startedAt: new Date().toISOString(), exitedAt: null, status: 'running',
      activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: null, isolated: false,
      isCommandTerminal: false,
    }];
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      state.projects.push({ id: '${PROJECT}', name: 'Mark Gap', path: '/mock/mark-gap', github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts });
      state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
        state.swimlanes.push(Object.assign({}, swimlane, { id: 'lane-mark-gap-' + index, position: index, created_at: ts }));
      });
      var executing = state.swimlanes.find(function (swimlane) { return swimlane.name === 'Executing'; });
      state.sessions.push({ id: '${SESSION}', taskId: 'task-mark-gap', projectId: '${PROJECT}', pid: 9999, status: 'running', shell: 'bash', cwd: '/mock/mark-gap', startedAt: ts, exitCode: null });
      state.activityCache['${SESSION}'] = 'thinking';
      state.tasks.push({ id: 'task-mark-gap', title: 'Marked task', description: '', swimlane_id: executing.id, position: 0, agent: 'claude', session_id: '${SESSION}', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: ts, updated_at: ts });
      return { currentProjectId: '${PROJECT}' };
    });
  `;
}

const durations = (page: Page) => page.locator('.kng-spin, .kng-blink').evaluateAll(
  (nodes) => [...new Set(nodes.map((node) => getComputedStyle(node).animationDuration))],
);

async function setConfig(page: Page, partial: Record<string, string | boolean>): Promise<void> {
  await page.evaluate(async (change) => {
    const scope = window as unknown as {
      electronAPI: { config: { set: (partial: Record<string, string | boolean>) => Promise<void> } };
      __zustandStores: { config: { getState: () => { loadConfig: () => Promise<void> } } };
    };
    await scope.electronAPI.config.set(change);
    await scope.__zustandStores.config.getState().loadConfig();
  }, partial);
}

test('turning animations off stops the motion of the marks already on screen, and turning them on starts it', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed()) });
  const card = page.locator('[data-task-id="task-mark-gap"] [data-mark="agent-working"] .kng-spin');
  await expect(card).toHaveCSS('animation-duration', '1.4s');

  await setConfig(page, { animationsEnabled: false });
  await expect(card).toHaveCSS('animation-duration', '0s');
  await expect.poll(() => durations(page)).toEqual(['0s']);

  await setConfig(page, { animationsEnabled: true });
  await expect(card).toHaveCSS('animation-duration', '1.4s');
});

test('a detached monitor window whose settings arrive late stops the motion of its marks once they do', async ({ page }) => {
  await page.addInitScript({ path: path.join(__dirname, 'mock-electron-api.js') });
  await page.addInitScript(`
    ${seed()}
    window.__mockPreConfigure(function (state) { state.config.animationsEnabled = false; return {}; });
    window.electronAPI.popOut.descriptor = { kind: 'monitor', params: {} };
    var gate = new Promise(function (resolve) { window.__releaseConfig = resolve; });
    ['get', 'getGlobal'].forEach(function (name) {
      var original = window.electronAPI.config[name];
      window.electronAPI.config[name] = function () {
        var given = arguments;
        window.__configAsked = true;
        return gate.then(function () { return original.apply(window.electronAPI.config, given); });
      };
    });
    `);
  // Not loadApp: it waits for the app's name, which a window of its own does not draw.
  await gotoVite(page);
  await page.waitForFunction(() => (window as unknown as { __configAsked?: boolean }).__configAsked);
  await page.evaluate(() => (window as unknown as { __releaseConfig: () => void }).__releaseConfig());
  await expect(page.getByTestId('app-rail-workflows')).toHaveCount(0);
  const mark = page.locator('[data-mark="agent-working"] .kng-spin').first();
  await expect(mark).toBeVisible();
  await expect(mark).toHaveCSS('animation-duration', '0s');
});

test('a mark is 12 px in its tip, keeps the card as high when it turns idle, and takes the color of the theme', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed()) });
  const card = page.locator('[data-task-id="task-mark-gap"]').first();
  const cardMark = card.locator('svg[data-mark]');
  await expect(cardMark).toHaveAttribute('data-mark', 'agent-working');
  const workingHeight = (await card.boundingBox())?.height ?? 0;

  await test.step('on the app rail in another theme', async () => {
    const railMark = page.getByTestId('app-rail-workflows').locator('svg[data-mark]');
    // A line of the drawing itself: the svg's own color only repeats the button's.
    const line = railMark.locator('path').first();
    const color = () => line.evaluate((node) => getComputedStyle(node).stroke);
    const before = await color();
    await setConfig(page, { theme: 'light' });
    await expect.poll(color).not.toBe(before);
    // The color eases to the new one, so both are read in one look.
    await expect.poll(() => line.evaluate((node) => {
      const button = node.closest('button');
      return button !== null && getComputedStyle(node).stroke === getComputedStyle(button).color;
    })).toBe(true);
  });

  await test.step('idle', async () => {
    await page.evaluate(([session, project]) => {
      (window as unknown as {
        __mockFireActivity: (sessionId: string, state: string, reason: unknown, projectId: string, taskId: string) => void;
      }).__mockFireActivity(session, 'idle', { kind: 'idle', since: Date.now() - 120000 }, project, 'task-mark-gap');
    }, [SESSION, PROJECT] as const);
    await expect(cardMark).toHaveAttribute('data-mark', 'agent-idle');
    await expect(cardMark).toHaveCSS('width', '16px');
    const idleHeight = (await card.boundingBox())?.height ?? 0;
    expect(Math.abs(idleHeight - workingHeight)).toBeLessThan(1.5);
    await cardMark.hover();
    await expect(page.getByRole('tooltip').locator('svg[data-mark]')).toHaveCSS('width', '12px');
  });
});
