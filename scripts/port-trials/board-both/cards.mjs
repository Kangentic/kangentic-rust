/**
 * What a card of board-both.mjs shows beyond its title: labels, priority, links, issues and artifacts, the settings that
 * hide them, a refused link, and a worktree whose folder is gone. No link names a server that answers.
 */
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';

const TASK = '[data-testid="task-detail-dialog"]';
const FULL = 'Shows everything';

/** Runs in the page, which hears of nothing it asked for itself. The app is started again to show it. */
async function fill(title) {
  const api = window.electronAPI;
  const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  const issue = (id, name) => ({ url: `https://github.com/example/example/issues/${id}`, tracker: 'github', issue_id: `${id}`, display_id: `#${id}`, repository: 'example/example', title: name });
  const project = (await api.projects.getCurrent()).id;
  const task = await api.tasks.create({
    title, description: 'A first line.\n\n**Bold** and `code`, and a line that is long enough to be cut on a card of the usual width.',
    swimlane_id: lanes['To Do'], useWorktree: false, labels: ['bug', 'a label that is long', 'third', 'fourth'], priority: 4,
    artifacts: [{ url: 'https://example.invalid/one', name: 'The first page' }], issueLinks: [issue(12, 'It breaks'), issue(7, 'Again')],
  });
  await api.localArtifacts.newCanvas(task.id, project);
  await api.tasks.create({ title: 'Shows little', description: '', swimlane_id: lanes['To Do'], useWorktree: false });
}

/** With the app started again, because a page reads its settings when it opens. */
const withSettings = (settings) => async (hand, run) => {
  await run.giveBridge();
  await hand.page.evaluate((wanted) => window.electronAPI.config.set(wanted), settings);
  await sleep(1000);
  await run.restart();
};
const shown = (yes) => ({ showTaskPriority: yes, showTaskLabels: yes, showTaskArtifacts: yes, showTaskIssues: yes });
const menuOf = (id) => async (hand) => { await hand.press(`[data-testid="${id}"]`); await sleep(400); };
const escape = async (hand) => { await hand.key('Escape'); await sleep(300); };

export const CARDS = [
  ['a card with everything', async (hand, run) => {
    await run.giveBridge();
    await hand.page.evaluate(fill, FULL);
    await run.restart();
    await run.hand.card(FULL);
  }],
  ['its artifacts', menuOf('task-card-artifacts')],
  ['Escape', escape],
  ['its issues', menuOf('task-card-issues')],
  ['Escape again', escape],
  ['its labels, priority and links hidden, its number shown', withSettings({ ...shown(false), showTaskNumbers: true, cardDensity: 'compact' })],
  ['shown again, with room, and with its description', withSettings({ ...shown(true), showTaskNumbers: false, cardDensity: 'comfortable', cardPreview: 'description' })],
  ['its form', (hand) => hand.openTask(FULL)],
  ['one more link', async (hand) => {
    await hand.press(`${TASK} [data-testid="artifact-add"]`);
    await hand.write('https://example.invalid/two');
    await hand.key('Enter');
    await sleep(400);
  }],
  ['a link that is there already', async (hand) => {
    if (!(await hand.has(`${TASK} [data-testid="artifact-add-input"]`))) await hand.press(`${TASK} [data-testid="artifact-add"]`);
    await hand.write('https://example.invalid/one');
    await hand.key('Enter');
    await sleep(400);
    await hand.press(`${TASK} input[placeholder="Task title"]`);
  }],
  ['a text that is no issue', async (hand) => {
    await hand.press(`${TASK} [data-testid="issue-link-add"]`);
    await hand.write('not an issue');
    await hand.key('Enter');
    await sleep(1500);
  }],
  ['an issue taken away, and Save', async (hand) => {
    await hand.press(`${TASK} [data-testid="issue-link-remove"]`);
    await hand.pressNamed(TASK, 'Save');
    await sleep(1500);
  }],
  ['its window closed', (hand) => hand.closeTask()],
  ['a worktree whose folder is deleted', async (hand, run) => {
    await run.giveBridge();
    await hand.page.evaluate(async () => {
      const api = window.electronAPI;
      const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
      const task = await api.tasks.create({ title: 'Lost its folder', description: '', swimlane_id: lanes.Executing, useWorktree: false });
      await api.tasks.switchBranch({ taskId: task.id, newBaseBranch: 'main', enableWorktree: true });
    });
    await sleep(2000);
    const worktrees = path.join(run.project, '.kangentic', 'worktrees');
    const folders = fs.readdirSync(worktrees);
    if (folders.length !== 1) throw new Error(`${folders.length} worktrees and not one`);
    fs.rmSync(path.join(worktrees, folders[0]), { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    await run.restart();
    await sleep(4000);
    await run.hand.card('Lost its folder');
  }],
];
