/**
 * A new task never gets `--resume`, and a project that is opened again, as a live update does, leaves its running sessions alone. A session
 * that was taken for an orphan came back with `--resume` on a conversation that nobody had written.
 */
import { test, expect } from './shared-app';
import { createTask, getSwimlaneIds, getTaskIdByTitle, moveTaskIpc, waitForTaskScrollback, waitForTaskSession } from './helpers';

test.describe('Claude Agent -- No False Resume on New Tasks', () => {
  test('a new task starts afresh, and opening its project again leaves its session alone', async ({ freshProject }) => {
    const { page } = freshProject;
    await createTask(page, 'Starts afresh', 'Should use --session-id, not --resume');
    const taskId = await getTaskIdByTitle(page, 'Starts afresh');
    await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
    const { sessionId } = await waitForTaskSession(page, taskId);
    const { scrollback } = await waitForTaskScrollback(page, taskId, 'MOCK_CLAUDE_SESSION:');
    expect(scrollback).not.toContain('MOCK_CLAUDE_RESUMED:');

    await page.evaluate(async () => {
      const project = await window.electronAPI.projects.getCurrent();
      await window.electronAPI.projects.open(project!.id);
    });
    // Nothing shows that nothing happens, so this gives it a second.
    await page.waitForTimeout(1000);
    const after = await page.evaluate(
      async (id) => (await window.electronAPI.sessions.list()).find((session) => session.taskId === id && session.status === 'running')?.id ?? null,
      taskId,
    );
    expect(after).toBe(sessionId);
    expect(await page.evaluate((id) => window.electronAPI.sessions.getScrollback(id), sessionId)).toContain('MOCK_CLAUDE_SESSION:');
  });
});
