/**
 * E2E tests for Claude Code activity detection (thinking vs idle).
 *
 * Verifies:
 * - Merged settings file contains hooks for tool_start, prompt, and idle events
 * - Events JSONL file watcher emits state changes to the renderer
 * - The task's card wears the working mark while the agent works, and the idle mark when it does not
 *
 * Uses mock Claude CLI. Since mock Claude doesn't invoke hooks,
 * tests write event files directly to simulate Claude Code's behavior.
 */
import { test, expect } from '@playwright/test';
import {
  launchApp,
  waitForBoard,
  createProject,
  createTask,
  createTempProject,
  cleanupTempProject,
  getTestDataDir,
  closeApp,
} from './helpers';
import type { ElectronApplication, Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'activity-detection';
const runId = Date.now();
const PROJECT_NAME = `Activity Test ${runId}`;
let app: ElectronApplication;
let page: Page;
let tmpDir: string;
let dataDir: string;

/** Resolve the platform-appropriate mock Claude path */
function mockClaudePath(): string {
  const fixturesDir = path.join(__dirname, '..', '..', 'fixtures');
  if (process.platform === 'win32') {
    return path.join(fixturesDir, 'mock-claude.cmd');
  }
  const jsPath = path.join(fixturesDir, 'mock-claude.js');
  fs.chmodSync(jsPath, 0o755);
  return jsPath;
}

test.beforeAll(async () => {
  tmpDir = createTempProject(TEST_NAME);
  dataDir = getTestDataDir(TEST_NAME);

  // Pre-write config with mock Claude CLI path, worktrees disabled
  fs.writeFileSync(
    path.join(dataDir, 'config.json'),
    JSON.stringify({
      claude: {
        cliPath: mockClaudePath(),
        permissionMode: 'default',
        maxConcurrentSessions: 5,
      },
      git: {
        worktreesEnabled: false,
      },
    }),
  );

  const result = await launchApp({ dataDir });
  app = result.app;
  page = result.page;
  await createProject(page, PROJECT_NAME, tmpDir);
});

test.afterAll(async () => {
  await closeApp(app);
  cleanupTempProject(TEST_NAME);
});

async function ensureBoard() {
  await page.keyboard.press('Escape');
  await page.waitForTimeout(200);
  const backlog = page.locator('[data-swimlane-name="To Do"]');
  if (await backlog.isVisible().catch(() => false)) return;
  await page.locator(`button:has-text("${PROJECT_NAME}")`).first().click();
  await waitForBoard(page);
}

async function dragTaskToColumn(taskTitle: string, targetColumn: string) {
  const card = page.locator('[data-testid="swimlane"]').locator(`text=${taskTitle}`).first();
  await card.waitFor({ state: 'visible', timeout: 5000 });

  const target = page.locator(`[data-swimlane-name="${targetColumn}"]`);
  await target.waitFor({ state: 'visible', timeout: 5000 });

  await page.evaluate((col) => {
    const el = document.querySelector(`[data-swimlane-name="${col}"]`);
    if (el) el.scrollIntoView({ inline: 'nearest', behavior: 'instant' });
  }, targetColumn);
  await page.waitForTimeout(100);

  const cardBox = await card.boundingBox();
  const targetBox = await target.boundingBox();
  if (!cardBox || !targetBox) throw new Error('Could not get bounding boxes');

  const startX = cardBox.x + cardBox.width / 2;
  const startY = cardBox.y + cardBox.height / 2;
  const endX = targetBox.x + targetBox.width / 2;
  const endY = targetBox.y + 80;

  await page.mouse.move(startX, startY);
  await page.mouse.down();
  await page.mouse.move(startX + 10, startY, { steps: 3 });
  await page.waitForTimeout(100);
  await page.mouse.move(endX, endY, { steps: 15 });
  await page.waitForTimeout(200);
  await page.mouse.up();
  await page.waitForTimeout(500);
}

async function waitForTerminalOutput(marker: string, timeoutMs = 15000): Promise<string> {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    const scrollback = await page.evaluate(async () => {
      const sessions = await window.electronAPI.sessions.list();
      const texts: string[] = [];
      for (const s of sessions) {
        const sb = await window.electronAPI.sessions.getScrollback(s.id);
        texts.push(sb);
      }
      return texts.join('\n');
    });

    if (scrollback.includes(marker)) {
      return scrollback;
    }

    await page.waitForTimeout(500);
  }
  throw new Error(`Timed out waiting for terminal output containing: ${marker}`);
}

/**
 * Find the most recent merged settings file and return its parsed contents.
 * Settings are at .kangentic/sessions/<id>/settings.json.
 */
function findMergedSettings(): Record<string, unknown> | null {
  const sessionsDir = path.join(tmpDir, '.kangentic', 'sessions');
  if (!fs.existsSync(sessionsDir)) return null;

  const settingsFiles = fs.readdirSync(sessionsDir)
    .map(dir => path.join(sessionsDir, dir, 'settings.json'))
    .filter(f => fs.existsSync(f))
    .map(f => ({
      path: f,
      mtime: fs.statSync(f).mtimeMs,
    }))
    .sort((a, b) => b.mtime - a.mtime);

  if (settingsFiles.length === 0) return null;

  return JSON.parse(fs.readFileSync(settingsFiles[0].path, 'utf-8'));
}

/**
 * Resolve the events.jsonl path for a specific task's currently-running
 * session. Polls until the session appears in the manager - PTY scrollback
 * markers can arrive before listSessions() reflects the new session, and
 * unique mtime-based lookups race against unrelated sessions in this file.
 */
async function eventsPathForTask(taskTitle: string, timeoutMs = 10000): Promise<string> {
  const start = Date.now();
  let lastError = '';
  while (Date.now() - start < timeoutMs) {
    const result = await page.evaluate(async (title) => {
      const tasks = await window.electronAPI.tasks.list();
      const task = tasks.find((t) => t.title === title);
      if (!task) return { error: `task missing` };
      const sessions = await window.electronAPI.sessions.list();
      const taskSessions = sessions.filter((s) => s.taskId === task.id);
      if (taskSessions.length === 0) {
        return { error: `0 sessions for task ${task.id}, total sessions: ${sessions.length}` };
      }
      return { sessionId: taskSessions[taskSessions.length - 1].id };
    }, taskTitle);
    if ('sessionId' in result && result.sessionId) {
      return path.join(tmpDir, '.kangentic', 'sessions', result.sessionId, 'events.jsonl');
    }
    lastError = (result as { error: string }).error;
    await page.waitForTimeout(200);
  }
  throw new Error(`No session found for task "${taskTitle}" after ${timeoutMs}ms (${lastError})`);
}

// The four event-bridge.js script tests (tool_start, idle, prompt, append) lived
// here until 2026-11. They ran the script through execSync with no Electron,
// so they paid an app launch to prove what tests/unit/event-bridge.test.ts
// already asserts ("writes event with type and timestamp", "appends to existing
// file", "prompt event with no directives", "tool + nested detail combined
// (Claude PreToolUse pattern)", and the shell-form round trips). The remap
// directive tests moved to tests/unit/event-bridge-remap.test.ts on 2026-04-19
// for the same reason. The real hook-command path is covered end to end by
// claude-hook-path.spec.ts.

test.describe('Claude Agent -- Merged Settings Hooks', () => {
  test.beforeEach(async () => {
    await ensureBoard();
  });

  test('merged settings file contains event-bridge hooks', async () => {
    const title = `Hooks Check ${runId}`;
    await createTask(page, title, 'Check hooks in merged settings');

    await dragTaskToColumn(title, 'Code Review');
    await waitForTerminalOutput('MOCK_CLAUDE_SESSION:');

    const settings = findMergedSettings();
    expect(settings).toBeTruthy();
    const hooks = settings!.hooks as Record<string, Array<{ hooks: Array<{ command: string; type: string }> }>>;
    expect(hooks).toBeTruthy();

    // PreToolUse hooks -- should contain event-bridge tool_start
    expect(hooks.PreToolUse).toBeInstanceOf(Array);
    expect(hooks.PreToolUse.length).toBeGreaterThanOrEqual(1);
    const ptuCommands = hooks.PreToolUse.flatMap(e => e.hooks.map(h => h.command));
    expect(ptuCommands.some(c => c.includes('event-bridge') && c.includes('tool_start'))).toBe(true);

    // UserPromptSubmit hooks -- should contain event-bridge prompt
    expect(hooks.UserPromptSubmit).toBeInstanceOf(Array);
    const upsCommands = hooks.UserPromptSubmit.flatMap(e => e.hooks.map(h => h.command));
    expect(upsCommands.some(c => c.includes('event-bridge') && c.includes('prompt'))).toBe(true);

    // Stop hooks -- should contain event-bridge idle
    expect(hooks.Stop).toBeInstanceOf(Array);
    const stopCommands = hooks.Stop.flatMap(e => e.hooks.map(h => h.command));
    expect(stopCommands.some(c => c.includes('event-bridge') && c.includes('idle'))).toBe(true);
    // Events file should be in .kangentic/sessions/<id>/events.jsonl
    expect(stopCommands[0]).toMatch(/\.kangentic[/\\]sessions[/\\].*events\.jsonl/);
  });
});

test.describe('Claude Agent -- Activity State', () => {
  test.beforeEach(async () => {
    await ensureBoard();
  });

  test('a fresh session is thinking, and its events take it and the mark of its card to idle and back', async () => {
    test.slow();
    const title = `Marked Card ${runId}`;
    await createTask(page, title, 'Test the marks of the card');

    await dragTaskToColumn(title, 'Planning');
    await waitForTerminalOutput('MOCK_CLAUDE_SESSION:');
    const eventsPath = await eventsPathForTask(title);
    const sessionId = path.basename(path.dirname(eventsPath));
    const activity = async (): Promise<string> => {
      const all = await page.evaluate(() => window.electronAPI.sessions.getActivity());
      return (all as Record<string, string>)[sessionId];
    };
    // Mock Claude runs no hooks, so this writes what they would.
    const write = (event: Record<string, unknown>): void => {
      fs.mkdirSync(path.dirname(eventsPath), { recursive: true });
      fs.appendFileSync(eventsPath, JSON.stringify({ ts: Date.now(), ...event }) + '\n');
    };
    const card = page.locator('[data-swimlane-name="Planning"]').locator('[data-task-id]').filter({ hasText: title });
    const mark = card.locator('[data-card-title-row] svg[data-mark]').first();

    // A fresh spawn is already processing its initial prompt, so the activity
    // engine seeds 'thinking' (resumes and recovery spawns start idle instead).
    // The mock CLI fires no idle hook, so the seeded state persists here.
    await expect.poll(activity, { timeout: 10000, message: 'Expected the fresh session to be thinking' }).toBe('thinking');
    await expect(mark).toHaveAttribute('data-mark', 'agent-working', { timeout: 5000 });

    write({ type: 'idle' });
    await expect.poll(activity, { timeout: 10000, message: 'Expected the session to be idle' }).toBe('idle');
    await expect(mark).toHaveAttribute('data-mark', 'agent-idle', { timeout: 5000 });

    write({ type: 'tool_start', tool: 'Read' });
    await expect.poll(activity, { timeout: 10000, message: 'Expected the session to be thinking' }).toBe('thinking');
    await expect(mark).toHaveAttribute('data-mark', 'agent-working', { timeout: 5000 });
    // The mock names no model, so the footer still says that the agent starts.
    await expect(card.locator('.animate-spin').first()).toBeVisible({ timeout: 5000 });
  });
});
