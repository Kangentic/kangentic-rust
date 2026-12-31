/**
 * An agent that names its conversation itself gets that name again when its task comes back, wherever the agent wrote it: Codex and Droid
 * in a file of theirs, OpenCode in the terminal, and Kimi in its index of sessions when its welcome box does not say it.
 *
 * Each mock leaves out the other places where its agent would say the name. Agents that say it in the usual way are in
 * `agent-session-resume.spec.ts`, and those that take a name from the program are there and in `agents-resume-whole.spec.ts`.
 */
import { test, expect } from '@playwright/test';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  codexHomeForDataDir,
  createProject,
  createTask,
  createTempProject,
  getSwimlaneIds,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  mockAgentPath,
  moveTaskIpc,
  setProjectDefaultAgent,
  waitForAgentSessionId,
  waitForTaskScrollback,
  waitForTaskSession,
  waitForTaskSessionNotRunning,
  type AgentName,
} from './helpers';
import type { ElectronApplication, Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'agent-session-id-capture';
const CODEX_ID = 'aaaa1111-bbbb-cccc-dddd-eeeeeeeeeeee';
const OPENCODE_ID = 'ses_2349b5c91ffeKd6qajuUTR4clq';

test.describe('Agent session-ID capture pipeline', () => {
  let app: ElectronApplication;
  let page: Page;
  let project: string;
  let dataDir: string;

  test.beforeAll(async () => {
    project = createTempProject(TEST_NAME);
    dataDir = getTestDataDir(TEST_NAME);
    const agents: AgentName[] = ['codex', 'droid', 'kimi', 'opencode'];
    fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
      agent: {
        cliPaths: Object.fromEntries(agents.map((agent) => [agent, mockAgentPath(agent)])),
        permissionMode: 'acceptEdits',
        maxConcurrentSessions: 5,
      },
      git: { worktreesEnabled: false },
    }));
    ({ app, page } = await launchApp({
      dataDir,
      extraEnv: { MOCK_CODEX_NO_HEADER: '1', MOCK_CODEX_NO_ROLLOUT: '1', MOCK_KIMI_NO_BANNER: '1' },
    }));
    await createProject(page, TEST_NAME, project);
  });

  test.afterAll(async () => {
    await closeApp(app);
    cleanupTempProject(TEST_NAME);
    cleanupTestDataDir(TEST_NAME);
  });

  /** Writes the file that Codex would, below the home that this program gave it. */
  function writeRollout(): void {
    const now = new Date().toISOString();
    const folder = path.join(codexHomeForDataDir(dataDir), 'sessions', now.slice(0, 4), now.slice(5, 7), now.slice(8, 10));
    fs.mkdirSync(folder, { recursive: true });
    fs.writeFileSync(path.join(folder, `rollout-${now.replace(/[:.]/g, '-').replace('Z', '')}-${CODEX_ID}.jsonl`), `${JSON.stringify({
      timestamp: now,
      type: 'session_meta',
      payload: { id: CODEX_ID, cli_version: '0.118.0', cwd: project, timestamp: now },
    })}\n`);
  }

  /** Has a task go to Done and back, and claims that its agent goes on with this conversation. `named` finds it in the first run. */
  async function comesBack(agent: AgentName, named: (shown: string) => string): Promise<void> {
    const mock = `MOCK_${agent.toUpperCase()}`;
    await setProjectDefaultAgent(page, agent);
    await createTask(page, `Capture of ${agent}`, `Capture pipeline for ${agent}`);
    const lanes = await getSwimlaneIds(page);
    const taskId = await getTaskIdByTitle(page, `Capture of ${agent}`);
    await moveTaskIpc(page, taskId, lanes.planning);
    const conversation = named((await waitForTaskScrollback(page, taskId, `${mock}_SESSION:`)).scrollback);
    // The program has read it by then.
    await waitForAgentSessionId(page, taskId, conversation);

    await moveTaskIpc(page, taskId, lanes.done);
    await waitForTaskSessionNotRunning(page, taskId);
    await page.evaluate((move) => window.electronAPI.tasks.unarchive(move), { id: taskId, targetSwimlaneId: lanes.planning });
    await waitForTaskSession(page, taskId);
    await expect.poll(() => page.evaluate(async (id) => {
      const texts: string[] = [];
      for (const session of await window.electronAPI.sessions.list()) {
        if (session.taskId === id) texts.push(await window.electronAPI.sessions.getScrollback(session.id));
      }
      return texts.join('\n');
    }, taskId), { timeout: 15_000 }).toContain(`${mock}_RESUMED:${conversation}`);

    // Its agent would else run beside those of the next cases.
    await moveTaskIpc(page, taskId, lanes.done);
    await waitForTaskSessionNotRunning(page, taskId);
  }

  function idAfter(marker: string): (shown: string) => string {
    return (shown) => {
      const id = new RegExp(`${marker}([\\w-]+)`).exec(shown)?.[1];
      if (!id) throw new Error(`The mock said nothing after ${marker}`);
      return id;
    };
  }

  test('Codex: planted rollout JSONL is captured and used on resume', async () => {
    await comesBack('codex', () => {
      writeRollout();
      return CODEX_ID;
    });
  });

  test('Droid: filesystem scanner picks up the session ID for resume', async () => {
    await comesBack('droid', idAfter('MOCK_DROID_SESSION:'));
  });

  test('OpenCode: PTY-emitted session ID is captured and used on resume', async () => {
    await comesBack('opencode', () => OPENCODE_ID);
  });

  test('Kimi: filesystem fallback captures the session ID when the banner is suppressed', async () => {
    await comesBack('kimi', idAfter('MOCK_KIMI_SESSION:'));
  });
});
