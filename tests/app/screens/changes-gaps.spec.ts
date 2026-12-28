/**
 * The Changes panel of a task window. When this goes, a key can move the diff of a window the user
 * is not in, the find box of a file can stop working, or one odd file can take the window down.
 */
import { test, expect } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { collectPageErrors, loadApp, markSessionFirstOutput, openAlso, settleFrames } from './helpers';

const PROJECT_ID = 'proj-changes-gaps';
const FIRST = { task: 'task-changes-gaps-1', session: 'sess-changes-gaps-1', title: 'First diff task' };
const SECOND = { task: 'task-changes-gaps-2', session: 'sess-changes-gaps-2', title: 'Second diff task' };

interface SeededFile {
  path: string;
  status: string;
  insertions: number;
  deletions: number;
  binary?: boolean;
  original: string;
  modified: string;
  language: string;
}

function file(path: string, original: string, modified: string, binary = false): SeededFile {
  return { path, status: 'M', insertions: 1, deletions: 1, binary, original, modified, language: 'typescript' };
}

/** A long function, so that its first line has somewhere to stick while the file scrolls. */
function longFunction(changed: string): string {
  const body = Array.from({ length: 200 }, (_value, index) => `  const value${index} = ${index};`);
  body[150] = `  const changed = '${changed}';`;
  return ['export function enclosingBlock() {', ...body, '}', ''].join('\n');
}

function seed(files: SeededFile[]): string {
  return `
    window.__mockGitDiff = ${JSON.stringify({ files, totalInsertions: files.length, totalDeletions: files.length })};
    window.__mockPreConfigure(function (state) {
      var now = new Date().toISOString();
      state.projects.push({
        id: '${PROJECT_ID}', name: 'Changes Gaps', path: '/mock/changes-gaps', github_url: null,
        default_agent: 'claude', last_opened: now, created_at: now,
      });
      var lanes = {};
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        lanes[lane.name] = 'lane-cg-' + index;
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-cg-' + index, position: index, created_at: now }));
      });
      [['${FIRST.task}', '${FIRST.session}', '${FIRST.title}'], ['${SECOND.task}', '${SECOND.session}', '${SECOND.title}']]
        .forEach(function (entry, position) {
          state.tasks.push({
            id: entry[0], title: entry[2], description: 'Seeded task', swimlane_id: lanes['Code Review'], position: position,
            agent: 'claude', session_id: entry[1], worktree_path: '/mock/worktrees/changes-gaps-' + position,
            branch_name: 'feature/changes-gaps-' + position, pr_number: null, pr_url: null, base_branch: 'main',
            labels: [], priority: 0, archived_at: null, created_at: now, updated_at: now,
          });
          state.sessions.push({
            id: entry[1], taskId: entry[0], projectId: '${PROJECT_ID}', pid: 3000 + position, status: 'running',
            shell: 'bash', cwd: '/mock/changes-gaps', startedAt: now, exitCode: null, resuming: false,
          });
          state.activityCache[entry[1]] = 'idle';
        });
      return { currentProjectId: '${PROJECT_ID}' };
    });
  `;
}

async function load(page: Page, files: SeededFile[]): Promise<void> {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed(files)) });
  await page.locator('[data-swimlane-name="Code Review"]').waitFor({ state: 'visible' });
}

const dialogOf = (page: Page, title: string): Locator => page.getByTestId('task-detail-dialog').filter({ hasText: title });

async function openWindow(page: Page): Promise<Locator> {
  await page.locator(`[data-task-id="${FIRST.task}"]`).click();
  const dialog = dialogOf(page, FIRST.title);
  await expect(dialog.getByTestId('changes-toggle')).toBeVisible();
  await markSessionFirstOutput(page, FIRST.session);
  return dialog;
}

async function openChanges(page: Page): Promise<Locator> {
  const dialog = await openWindow(page);
  await dialog.getByTestId('changes-toggle').click();
  await expect(dialog.getByTestId('changes-file-tree')).toBeVisible();
  return dialog;
}

const row = (dialog: Locator, path: string): Locator => dialog.locator(`[data-testid="changes-file-row"][data-path="${path}"]`);

const TWO_FILES = [file('src/a.ts', 'old line a\n', 'new line a\n'), file('src/b.ts', 'old line b\n', 'new line b\n')];

test('the Changes key opens and closes the panel, and two quick presses leave it as it was', async ({ page }) => {
  await load(page, TWO_FILES);
  const dialog = await openWindow(page);
  const tree = dialog.getByTestId('changes-file-tree');
  await page.keyboard.press('ControlOrMeta+Shift+G');
  await expect(tree).toBeVisible();
  await row(dialog, 'src/a.ts').click();
  const area = dialog.getByTestId('diff-editor-area');
  await expect(area).toContainText('new line a');
  const widthOf = async () => Math.round((await area.boundingBox())?.width ?? 0);
  const openWidth = await widthOf();
  await page.keyboard.press('ControlOrMeta+Shift+G');
  await expect(tree).toHaveCount(0);
  await page.keyboard.press('ControlOrMeta+Shift+G');
  await expect(tree).toBeVisible();
  await expect.poll(widthOf).toBe(openWidth);

  // The button's description says Hide while the panel is open. Each change of that is counted,
  // so that a press that is ignored is seen.
  const toggle = dialog.getByTestId('changes-toggle');
  await expect(toggle).toHaveAccessibleDescription(/^Hide changes/);
  await toggle.evaluate((button) => {
    const isOpen = (description: string | null) => description?.startsWith('Hide') ?? false;
    const states = [isOpen(button.getAttribute('aria-description'))];
    (window as unknown as { __changesStates: boolean[] }).__changesStates = states;
    new MutationObserver((records) => {
      for (const record of records) states.push(isOpen(record.oldValue));
      states.push(isOpen(button.getAttribute('aria-description')));
    }).observe(button, { attributes: true, attributeFilter: ['aria-description'], attributeOldValue: true });
  });
  const toggles = () => page.evaluate(() => {
    const states = (window as unknown as { __changesStates: boolean[] }).__changesStates;
    return states.filter((state, index) => index > 0 && state !== states[index - 1]).length;
  });
  await page.keyboard.press('ControlOrMeta+Shift+G');
  await page.keyboard.press('ControlOrMeta+Shift+G');
  await expect.poll(toggles).toBe(2);
  await settleFrames(page);
  expect(await toggles()).toBe(2);
  await expect(tree).toBeVisible();
  await expect.poll(widthOf).toBe(openWidth);
});

test('the file keys step the Changes panel of the front window only', async ({ page }) => {
  await load(page, TWO_FILES);
  const first = await openChanges(page);
  await row(first, 'src/a.ts').click();
  await openAlso(page, SECOND.task);
  const second = dialogOf(page, SECOND.title);
  await second.getByTestId('changes-toggle').click();
  await row(second, 'src/a.ts').click();
  await expect(row(second, 'src/a.ts')).toHaveAttribute('data-selected', 'true');
  await page.keyboard.press('Alt+Shift+ArrowDown');
  await expect(row(second, 'src/b.ts')).toHaveAttribute('data-selected', 'true');
  await expect(row(first, 'src/a.ts')).toHaveAttribute('data-selected', 'true');
  await expect(row(first, 'src/b.ts')).not.toHaveAttribute('data-selected', 'true');
});

test('with no changed files the file and change keys do nothing and the window stays usable', async ({ page }) => {
  await load(page, []);
  const errors = collectPageErrors(page);
  const dialog = await openWindow(page);
  await dialog.getByTestId('changes-toggle').click();
  await expect(dialog.getByTestId('diff-no-changes')).toBeVisible();
  await expect(dialog.getByTestId('changes-file-row')).toHaveCount(0);
  for (const keys of ['Alt+Shift+ArrowDown', 'Alt+Shift+ArrowUp', 'Alt+ArrowDown', 'Alt+ArrowUp']) await page.keyboard.press(keys);
  await page.keyboard.press('ControlOrMeta+Shift+G');
  await expect(dialog.getByTestId('changes-toggle')).toBeVisible();
  await expect(dialog.locator('.xterm-screen').first()).toBeVisible();
  expect(errors()).toEqual([]);
});

test('a binary file says it cannot be shown in place of its bytes', async ({ page }) => {
  await load(page, [file('data/model.bin', 'SEEDEDBYTESBEFORE', 'SEEDEDBYTESAFTER', true)]);
  const dialog = await openChanges(page);
  await row(dialog, 'data/model.bin').click();
  await expect(dialog.getByText('Binary file - cannot display diff')).toBeVisible();
  await expect(dialog.getByText('SEEDEDBYTES')).toHaveCount(0);
});

test('a file of 12,000 lines opens and the window still takes typing and keys', async ({ page }) => {
  const lines = Array.from({ length: 12000 }, (_value, index) => `const row${index} = ${index};`);
  const changed = lines.map((line, index) => (index % 100 === 0 ? `${line} // changed` : line));
  await load(page, [file('src/huge.ts', lines.join('\n'), changed.join('\n')), ...TWO_FILES]);
  const dialog = await openChanges(page);
  await row(dialog, 'src/huge.ts').click();
  await expect(dialog.getByTestId('diff-editor-area')).toContainText('const row0 = 0; // changed');
  await dialog.getByTestId('diff-editor-area').locator('.view-lines').last().click();
  await page.keyboard.press('ControlOrMeta+F');
  const find = dialog.locator('.find-widget textarea').first();
  await find.pressSequentially('row11999');
  await expect(find).toHaveValue('row11999');
  await expect(dialog.getByTestId('diff-editor-area')).toContainText('const row11999 = 11999;');
  await row(dialog, 'src/a.ts').click();
  await expect(dialog.getByTestId('diff-editor-area')).toContainText('new line a');
});

test('the find key in a diff finds in that file, also an unfinished pattern and a word outside ASCII', async ({ page }) => {
  await load(page, [file('src/words.ts', 'const before = 1;\n', "const before = 1;\nconst greeting = 'grüße (';\n")]);
  const dialog = await openChanges(page);
  await row(dialog, 'src/words.ts').click();
  const area = dialog.getByTestId('diff-editor-area');
  await expect(area).toContainText('greeting');
  await area.locator('.view-lines').last().click();
  await page.keyboard.press('ControlOrMeta+F');
  const widget = area.locator('.find-widget').last();
  const find = widget.locator('textarea').first();
  await expect(find).toBeFocused();
  await expect(page.getByTestId('search-palette-input')).toHaveCount(0);
  await find.fill('grüße');
  await expect(widget.locator('.matchesCount')).toHaveText('1 of 1');
  await find.press('Alt+R');
  await find.fill('grüße (');
  await expect(widget.locator('.matchesCount')).toHaveText('No results');
  await find.fill('grüße');
  await expect(widget.locator('.matchesCount')).toHaveText('1 of 1');
});

test('the line that opens a block stays at the top while its body scrolls past', async ({ page }) => {
  await load(page, [file('src/long.ts', longFunction('before'), longFunction('after'))]);
  const dialog = await openChanges(page);
  await row(dialog, 'src/long.ts').click();
  const area = dialog.getByTestId('diff-editor-area');
  await expect(area).toContainText('after');
  // The diff opens at its first change, inside the block, so go to the top before the scroll.
  const lines = area.locator('.view-lines').last();
  const stuck = area.locator('.sticky-line-content').filter({ hasText: 'enclosingBlock' }).last();
  await expect(lines).toContainText("const changed = 'after'");
  await lines.click();
  await page.keyboard.press('Control+Home');
  await expect(lines).toContainText('enclosingBlock');
  await settleFrames(page);
  await expect(stuck).toBeHidden();
  await page.mouse.wheel(0, 1500);
  await expect(stuck).toBeVisible();
});

test('a file that cannot be read leaves the window working and the next file still opens', async ({ page }) => {
  await load(page, TWO_FILES);
  const dialog = await openWindow(page);
  await page.evaluate(() => {
    const read = window.electronAPI.git.fileContent.bind(window.electronAPI.git);
    window.electronAPI.git.fileContent = async (...args: Parameters<typeof window.electronAPI.git.fileContent>) => {
      if (args[0].filePath === 'src/a.ts') throw new Error('Seeded read failure');
      return read(...args);
    };
  });
  await dialog.getByTestId('changes-toggle').click();
  await row(dialog, 'src/a.ts').click();
  await expect(row(dialog, 'src/a.ts')).toHaveAttribute('data-selected', 'true');
  await row(dialog, 'src/b.ts').click();
  await expect(dialog.getByTestId('diff-editor-area')).toContainText('new line b');
  await expect(dialog.locator('.xterm-screen').first()).toBeVisible();
});
