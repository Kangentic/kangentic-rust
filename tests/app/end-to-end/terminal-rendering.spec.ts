/**
 * The panel below the board has a tab for a new session, and its terminal is drawn there.
 */
import { test, expect } from '@playwright/test';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTask,
  createTempProject,
  getSwimlaneIds,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  mockAgentPath,
  moveTaskIpc,
  waitForTaskScrollback,
} from './helpers';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'terminal-rendering';

function writeTestConfig(dataDir: string): void {
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') }, permissionMode: 'default', maxConcurrentSessions: 5 },
    git: { worktreesEnabled: false },
  }));
}

test.describe('Terminal Rendering', () => {
  test('bottom terminal panel shows xterm after session spawn', async () => {
    const project = createTempProject(TEST_NAME);
    const dataDir = getTestDataDir(TEST_NAME);
    writeTestConfig(dataDir);
    const { app, page } = await launchApp({ dataDir });
    try {
      await createProject(page, TEST_NAME, project);
      await createTask(page, 'Term Panel', 'Test terminal in bottom panel');
      const taskId = await getTaskIdByTitle(page, 'Term Panel');
      await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
      await waitForTaskScrollback(page, taskId, 'MOCK_CLAUDE_SESSION:');

      const panel = page.locator('.resize-handle ~ div');
      const tab = panel.locator('button', { hasText: /term-panel/i }).first();
      await expect(tab).toBeVisible({ timeout: 5000 });
      await tab.click();
      await expect(panel.locator('.xterm').first()).toBeVisible({ timeout: 5000 });
      const screen = panel.locator('.xterm-screen').first();
      await expect(screen).toBeVisible({ timeout: 3000 });
      const box = await screen.boundingBox();
      if (!box) throw new Error('The terminal has no place');
      expect(box.width).toBeGreaterThan(50);
      expect(box.height).toBeGreaterThan(20);
    } finally {
      await closeApp(app);
      cleanupTempProject(TEST_NAME);
      cleanupTestDataDir(TEST_NAME);
    }
  });
});
