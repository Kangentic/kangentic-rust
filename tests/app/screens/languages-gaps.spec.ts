/**
 * A session in German at the smallest window. Without this, English words stand in the middle of a
 * translated screen, a longer word pushes a button out to a side, or a name a person typed is changed.
 */
import { test, expect } from '@playwright/test';
import { loadApp, APP_WINDOW_FLOOR } from './helpers';

test.describe.configure({ timeout: 45_000 });
test.use({ viewport: { ...APP_WINDOW_FLOOR } });

const PROJECT = 'proj-language-gap';
/** A project name with a word the app has a translation for. */
const NAME = 'Delete task';

function seed(): string {
  return `
    window.__mockShippedLocales = ['en', 'de'];
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      state.config.displayLanguage = 'de';
      state.projects.push({ id: '${PROJECT}', name: '${NAME}', path: '/mock/language-gap', github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts });
      state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
        state.swimlanes.push(Object.assign({}, swimlane, { id: 'lane-language-' + index, position: index, created_at: ts }));
      });
      [['task-default', 'Default priority', 4], ['task-typed', 'Typed priority', 5]].forEach(function (row, index) {
        state.tasks.push({ id: row[0], title: row[1], description: '', swimlane_id: 'lane-language-0', position: index, labels: [], priority: row[2], display_id: index + 1, agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: ts, updated_at: ts });
      });
      state.config.backlog = Object.assign({}, state.config.backlog, {
        priorities: state.config.backlog.priorities.concat([{ label: 'Cancel', color: '#22c55e' }]),
      });
      return { currentProjectId: '${PROJECT}' };
    });
  `;
}

test('a German session at the smallest window keeps its dialog buttons inside the sides of the window, translates the default priority names and leaves typed names alone', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed()) });
  const toDo = page.locator('[data-swimlane-name="To Do"]');

  await test.step('the priority names on the cards', async () => {
    const pill = (taskId: string) => page.locator(`[data-task-id="${taskId}"] [data-testid="priority-pill"]`);
    await expect(pill('task-default')).toHaveAccessibleName(/Dringend/);
    await expect(pill('task-default')).not.toHaveAccessibleName(/Urgent/);
    await expect(pill('task-typed')).toHaveAccessibleName(/Cancel/);
  });

  await test.step('the New Task dialog and the question before it is thrown away', async () => {
    await expect(toDo).not.toContainText('Add task');
    await toDo.getByText('Aufgabe hinzufügen').click();
    const dialog = page.getByTestId('new-task-dialog');
    await expect(dialog).toContainText('Neue Aufgabe');
    // In 0.74.0 the form is a little higher than this window, so its buttons show only in part. A longer
    // word can push them out to a side, which is what is asked here.
    const cancel = dialog.getByRole('button', { name: 'Abbrechen' });
    for (const button of [dialog.getByRole('button', { name: 'Erstellen' }), cancel]) {
      await expect(button).toBeInViewport({ ratio: 0.4 });
      const box = await button.boundingBox();
      expect(box?.x ?? -1).toBeGreaterThanOrEqual(0);
      expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(APP_WINDOW_FLOOR.width);
    }
    await dialog.getByTestId('task-description').fill('Not saved yet');
    await cancel.click();
    await expect(page.getByText('Nicht gespeicherte Änderungen verwerfen?')).toBeVisible();
    const discard = page.getByRole('button', { name: 'Verwerfen' });
    await expect(discard).toBeInViewport({ ratio: 1 });
    await discard.click();
    await expect(dialog).toHaveCount(0);
  });

  await test.step('a project name inside the delete question', async () => {
    await page.getByTestId('sidebar-area').getByText(NAME, { exact: true }).click({ button: 'right' });
    await page.getByText('Löschen', { exact: true }).click();
    await expect(page.getByText(`Möchten Sie „${NAME}“ wirklich löschen?`)).toBeVisible();
  });
});
