/**
 * The title and the description of a task reach its agent as its first prompt, and Planning starts it in plan mode.
 *
 * The shell shows the line that starts the agent, and that line has the whole prompt in it. So only what the mock says itself counts:
 * `MOCK_CLAUDE_PROMPT:<text>` and `MOCK_CLAUDE_PERMISSION_MODE:<mode>`.
 */
import { test, expect } from '@playwright/test';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTask,
  createTempProject,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  mockAgentPath,
  moveTaskIpc,
  waitForTaskScrollback,
} from './helpers';
import type { ElectronApplication, Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'task-prompt';
let app: ElectronApplication;
let page: Page;

function writeTestConfig(dataDir: string): void {
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') }, permissionMode: 'default', maxConcurrentSessions: 5 },
    git: { worktreesEnabled: false },
  }));
}

test.beforeAll(async () => {
  const project = createTempProject(TEST_NAME);
  const dataDir = getTestDataDir(TEST_NAME);
  writeTestConfig(dataDir);
  ({ app, page } = await launchApp({ dataDir }));
  await createProject(page, TEST_NAME, project);
});

test.afterAll(async () => {
  await closeApp(app);
  cleanupTempProject(TEST_NAME);
  cleanupTestDataDir(TEST_NAME);
});

/** Makes a task in this column, and claims that its agent gets both texts. Gives back all that its terminal shows. */
async function startsWithPrompt(title: string, description: string, column: string): Promise<string> {
  await createTask(page, title, description);
  const taskId = await getTaskIdByTitle(page, title);
  const lane = await page.evaluate(async (name) => (await window.electronAPI.swimlanes.list()).find((one) => one.name === name)?.id, column);
  if (!lane) throw new Error(`No column ${column}`);
  await moveTaskIpc(page, taskId, lane);
  const marker = 'MOCK_CLAUDE_PROMPT:';
  let shown = '';
  // A long line can be broken anywhere, so the spaces go.
  const prompt = () => shown.slice(shown.indexOf(marker)).replace(/\s+/g, '');
  await expect.poll(async () => {
    shown = (await waitForTaskScrollback(page, taskId, marker)).scrollback;
    return prompt();
  }, { timeout: 15_000 }).toContain(description.replace(/\s+/g, ''));
  expect(prompt()).toContain(title.replace(/\s+/g, ''));
  return shown;
}

test.describe('Claude Agent -- Task Prompt', () => {
  test('fresh session receives task title and description as prompt', async () => {
    await startsWithPrompt('Prompt Fresh', 'Implement the login feature with OAuth support', 'Code Review');
  });

  test('fresh session to Planning receives prompt in plan mode', async () => {
    const shown = await startsWithPrompt('Prompt Plan', 'Design the authentication architecture', 'Planning');
    expect(shown).toContain('MOCK_CLAUDE_PERMISSION_MODE:plan');
  });
});
