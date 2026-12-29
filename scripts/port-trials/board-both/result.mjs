/**
 * The window of a finished task for board-both.mjs, tab by tab: a task that worked in three columns, on a worktree of its
 * own with one commit. No agent ran for it, so it has no conversation and no cost.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';

const VIEW = '[data-testid="completed-task-view"]';
const TITLE = 'It is finished';
const DAY = '2026-01-02T00:00:00Z';

/** Runs in the page. */
async function work(title) {
  const api = window.electronAPI;
  const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  const issue = { url: 'https://github.com/example/example/issues/12', tracker: 'github', issue_id: '12', display_id: '#12', repository: 'example/example', title: 'It breaks' };
  const task = await api.tasks.create({
    title, description: '# What to do\n\n- One\n- **Two**', swimlane_id: lanes.Planning, useWorktree: false, labels: ['bug'], priority: 2, issueLinks: [issue],
  });
  await api.tasks.switchBranch({ taskId: task.id, newBaseBranch: 'main', enableWorktree: true });
  for (const name of ['Executing', 'Testing']) await api.tasks.move({ taskId: task.id, targetSwimlaneId: lanes[name], targetPosition: 0 });
}

/** Runs in the page: what the core answers for the window, or the words of the refusal. */
async function readRecord(title) {
  const api = window.electronAPI;
  const project = (await api.projects.getCurrent()).id;
  const task = (await api.tasks.listArchived()).find((one) => one.title === title).id;
  const answers = {};
  for (const name of ['getTaskReport', 'getTaskRoute', 'getTaskLastMessage']) {
    answers[name] = await api.sessions[name](project, task).catch((error) => 'refused: ' + error.message);
  }
  return { answers };
}

/** Runs in the page. */
async function finish(title) {
  const api = window.electronAPI;
  const done = (await api.swimlanes.list()).find(({ name }) => name === 'Done').id;
  const task = (await api.tasks.list()).find((one) => one.title === title);
  await api.tasks.move({ taskId: task.id, targetSwimlaneId: done, targetPosition: 0 });
}

const tab = (name) => async (hand) => {
  await hand.press(`${VIEW} [role="tab"]`, { text: name });
  await sleep(900);
};

export const RESULT = [
  ['a task that worked in three columns', async (hand, run) => {
    await run.giveBridge();
    await hand.page.evaluate(work, TITLE);
    await sleep(2000);
    const root = path.join(run.project, '.kangentic', 'worktrees');
    const at = path.join(root, fs.readdirSync(root)[0]);
    fs.writeFileSync(path.join(at, 'src', 'one.ts'), 'export const one = 11;\nexport const more = 2;\n');
    fs.writeFileSync(path.join(at, 'new file.txt'), 'new\n');
    const env = { ...run.environment, GIT_AUTHOR_DATE: DAY, GIT_COMMITTER_DATE: DAY };
    const git = (...words) => execFileSync('git', ['-C', at, ...words], { stdio: 'ignore', windowsHide: true, env });
    git('add', '.');
    git('-c', 'user.name=board-both', '-c', 'user.email=board-both@example.invalid', '-c', 'commit.gpgsign=false', 'commit', '-q', '-m', 'Change one, add one');
    await hand.page.evaluate(finish, TITLE);
    await sleep(4000);
    await run.restart();
  }],
  ['its record', async (hand, run) => {
    await run.giveBridge();
    return hand.page.evaluate(readRecord, TITLE);
  }],
  ['its window', async (hand) => {
    await hand.press('[data-swimlane-name="Done"] [data-task-id]');
    await hand.there(VIEW);
    await sleep(1500);
  }],
  ...['Changes', 'Conversation', 'Usage', 'Description', 'Summary'].map((name) => [name, tab(name)]),
  ['ArrowRight on the tabs', async (hand) => { await hand.key('ArrowRight'); await sleep(900); }],
  ['End on the tabs', async (hand) => { await hand.key('End'); await sleep(900); }],
  ['a column of its route', async (hand) => {
    await tab('Summary')(hand);
    await hand.press('[data-testid="route-column-pill"]');
    await sleep(900);
  }],
  ['Escape closes it', async (hand) => { await hand.key('Escape'); await sleep(500); }],
];
