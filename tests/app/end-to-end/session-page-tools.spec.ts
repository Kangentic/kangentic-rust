/**
 * The tools that answer only to an agent that runs, with a real page in its Browser pane: opening, popping out and
 * docking the pane, an Original and a design kit taken from the page, and a note relayed to the Design agent.
 * `scripts/port-trials/board-both.mjs` plays every other browser and artifact tool, and starts no agent.
 *
 * `node scripts/port-box.mjs specs session-page-tools --original` plays it in the original. The port's window of the
 * specs opens no page, so there `crates/app/drive/drive-agent-page.mjs` plays the same steps in the real one. Each keeps
 * its answers, so the two can be compared. It starts an agent, so it plays in the test container only.
 */
import type { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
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
  markAgentStarted,
  mockAgentPath,
  moveTaskIpc,
  setProjectDefaultAgent,
  waitForTaskSession,
} from './helpers';
import { askAboutPages, connectAsAgent, startSite } from './session-page-steps.mjs';

const SUITE = 'session-page-tools';
const TITLE = 'Works on a page';

interface Kept {
  tool: string;
  given: Record<string, unknown>;
  isError: boolean;
  text: string;
}

test('the tools of a running agent answer about a real page', async () => {
  test.setTimeout(180_000);
  cleanupTestDataDir(SUITE);
  const dataDir = getTestDataDir(SUITE);
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') } },
    git: { worktreesEnabled: false },
  }));
  const board = createTempProject(SUITE);
  const pictures = fs.mkdtempSync(path.join(os.tmpdir(), 'kng-page-tools-'));
  const site = await startSite();
  const kept: Kept[] = [];
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;
  let client: Client | undefined;
  try {
    const launched = await launchApp({ dataDir });
    app = launched.app;
    const { page } = launched;
    await createProject(page, path.basename(board), board);
    await setProjectDefaultAgent(page, 'claude');
    await createTask(page, TITLE);
    const taskId = await getTaskIdByTitle(page, TITLE);
    await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
    const { sessionId } = await waitForTaskSession(page, taskId);
    await markAgentStarted(page, board, taskId);
    await page.locator('[data-testid="swimlane"]').locator(`text=${TITLE}`).first().click();
    await page.locator('[data-testid="task-detail-dialog"]').waitFor({ state: 'visible', timeout: 10_000 });

    await expect.poll(() => fs.existsSync(path.join(board, '.kangentic', 'mcp-config.json')), { timeout: 10_000 }).toBe(true);
    client = await connectAsAgent(board, sessionId);
    await askAboutPages({ client, origin: site.origin, board, pictures, kept });
  } finally {
    const folder = process.env.PORT_SPEC_OUTPUT;
    if (folder) fs.writeFileSync(path.join(folder, `${SUITE}.json`), `${JSON.stringify(kept, null, 2)}\n`);
    await client?.close();
    await closeApp(app);
    await site.close();
    fs.rmSync(pictures, { recursive: true, force: true });
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
