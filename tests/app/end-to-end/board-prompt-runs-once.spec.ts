/**
 * The last part of the original's `tests/e2e/board-prompts.spec.ts`, for a prompt that is saved as 0.74.0 saves it, in
 * the board's own file. The original's spec writes the form from before that, which another card reads.
 *
 * `node scripts/port-box.mjs specs board-prompt-runs-once` plays it.
 */
import { expect, test } from '@playwright/test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTempProject,
  dismissOnboardingChecklist,
  getTestDataDir,
  launchApp,
  mockAgentPath,
  waitForBoard,
} from './helpers';

const SUITE = 'board-prompt-runs-once';

test('a prompt of the board file runs once in a Command Terminal, after a reload of the page too', async () => {
  // As in the original's spec: Windows types a prompt of more than one line, which the mock does not take.
  test.skip(process.platform === 'win32', 'the mock agent takes no typed prompt of more than one line');
  const profile = getTestDataDir(SUITE);
  cleanupTestDataDir(SUITE);
  mkdirSync(profile, { recursive: true });
  const launches = path.join(profile, 'claude-launches.jsonl');
  writeFileSync(launches, '');
  writeFileSync(path.join(profile, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') } },
    git: { worktreesEnabled: false },
  }));
  const board = createTempProject(SUITE);
  const body = 'Keep "quoted words" and a $42 budget.\nCheck the second line.';
  const starts = () => readFileSync(launches, 'utf8').trim().split('\n').filter(Boolean)
    .map((line) => JSON.parse(line) as { prompt: string | null; resumed: boolean })
    .filter(({ prompt }) => prompt === body);
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;

  try {
    const launched = await launchApp({ dataDir: profile, extraEnv: { MOCK_CLAUDE_LAUNCH_RECORD: launches } });
    app = launched.app;
    const { page } = launched;
    await createProject(page, path.basename(board), board);
    const promptId = await page.evaluate(async ({ projectPath, text }) => {
      const project = await window.electronAPI.projects.getCurrent();
      if (!project) throw new Error('The test project did not open');
      await window.electronAPI.projects.setDefaultAgent(project.id, 'claude');
      const saved = await window.electronAPI.boardConfig.applyPromptChange(projectPath, {
        kind: 'create', scope: 'team', prompt: { id: 'p', name: 'Review this board', body: text, icon: 'workflow' },
      });
      if (!saved.ok) throw new Error(`The prompt was not saved: ${JSON.stringify(saved)}`);
      return saved.files.team?.find((entry) => 'name' in entry && entry.name === 'Review this board')?.id ?? '';
    }, { projectPath: board, text: body });
    expect(promptId).not.toBe('');
    expect(readFileSync(path.join(board, 'kangentic.json'), 'utf8')).toContain('Review this board');

    await page.getByTestId('board-prompts-picker').click();
    await page.getByTestId(`board-prompt-option-${promptId}`).click();
    const terminal = page.getByTestId('command-terminal-window');
    await expect(terminal).toHaveCount(1);
    await expect.poll(starts).toEqual([expect.objectContaining({ resumed: false })]);
    const pane = terminal.getByTestId('command-bar-terminal-pane');
    await expect(pane).toHaveAttribute('data-session-id', /\S/);
    const session = (await pane.getAttribute('data-session-id')) ?? '';

    await page.reload();
    await dismissOnboardingChecklist(page);
    await waitForBoard(page);
    await expect(pane).toHaveAttribute('data-session-id', session);
    // Long enough for a second start to have written its line.
    await page.waitForTimeout(2_000);
    expect(starts()).toHaveLength(1);
  } finally {
    await closeApp(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
