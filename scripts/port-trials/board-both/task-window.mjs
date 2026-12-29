/**
 * The steps of board-both.mjs for the task window: its frame, its header and menu, changes, Git actions, conversations.
 *
 *   node scripts/port-trials/board-both.mjs target/debug/kangentic-app.exe --only frame,changes,committing,conversation,keyboard
 *   node scripts/port-trials/board-both.mjs target/debug/kangentic-app.exe --look window-night,window-light
 *
 * The worktrees are made by the app, in a column that starts no agent. The work in them, and the sessions of an agent
 * that never ran, are written by these steps.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from '../../port-bench/cdp.mjs';
import { buildEnvironment } from '../../port-bench/programs.mjs';

const TASK = '[data-testid="task-detail-dialog"]';
const MENU = `${TASK} [data-testid="task-detail-titlebar"] button:has(svg.lucide-ellipsis)`;
const TALK_MENU = '[data-testid="conversation-titlebar"] button:has(svg.lucide-ellipsis)';
const NEW = '[data-testid="new-task-dialog"]';
const RED = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const BLUE = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPj/HwADBwIAMCbHYQAAAABJRU5ErkJggg==';

const test = (id) => `[data-testid="${id}"]`;
const press = (id, wait = 600) => async (hand) => { await hand.press(test(id)); await sleep(wait); };
const key = (combo, wait = 600) => async (hand) => { await hand.key(combo); await sleep(wait); };
const over = (selector) => async (hand) => { await hand.pointAt(selector); await sleep(1200); };

/** A row of the tree, found by the name of its file. */
async function row(hand, name) {
  const at = await hand.page.waitFor((wanted) => {
    const found = [...document.querySelectorAll('[data-testid="changes-file-row"]')].find((one) => one.innerText.split('\n').some((line) => line.trim() === wanted));
    if (!found) return null;
    found.scrollIntoView({ block: 'nearest', behavior: 'instant' });
    const { x, y, width, height } = found.getBoundingClientRect();
    return width > 0 && { x: x + width / 3, y: y + height / 2, width, height };
  }, name, { what: `the row ${name}` });
  return at;
}
const choose = (name, wait = 1200) => async (hand) => { await hand.page.click(await row(hand, name)); await sleep(wait); };
const menuOfFile = (name) => async (hand) => { await hand.mouseWith('right', await row(hand, name)); await hand.there(test('changes-file-context-menu')); await sleep(200); };

/** A task with a worktree in Executing, made as a person does. */
const withWorktree = (title) => [
  [`${title}: a task`, async (hand) => {
    await hand.newTask(title);
    await hand.press(test('worktree-option-project'));
    await hand.press(`${NEW} button[type="submit"]`);
    await hand.gone(NEW);
  }],
  [`${title}: in Executing, with a worktree`, async (hand) => {
    await hand.dragTo(title, 'Executing');
    await hand.inColumn(title, 'Executing');
    await hand.openTask(title);
    await hand.press(`${TASK} ${test('worktree-option-worktree')}`);
    await hand.pressNamed(TASK, 'Save');
    await sleep(4000);
    if (await hand.has(TASK)) await hand.closeTask();
  }],
];

/**
 * The window of a task that has no agent's session, on its terminal and tabs. A press on its card shows the form instead,
 * and a paused session needs a real one before it. The search opens the view, in both apps.
 */
async function openView(hand, title) {
  await hand.key('Mod+Shift+F');
  await hand.there(test('search-palette-input'));
  await hand.write(title);
  const at = await hand.page.waitFor((wanted) => {
    const found = [...document.querySelectorAll('[data-testid="search-palette-result"]')].find((one) => one.innerText.split('\n').some((line) => line.trim() === wanted));
    if (!found) return null;
    const { x, y, width, height } = found.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  }, title, { what: `${title} among the results` });
  await sleep(300);
  await hand.page.click(at);
  await hand.gone(test('search-palette'));
  await hand.there(TASK);
  await sleep(600);
}

/** The folder of a task's worktree, as its row names it. */
function worktreeOf(run, title) {
  const data = path.join(path.dirname(path.dirname(run.project)), 'projects');
  for (const name of fs.readdirSync(data).filter((one) => one.endsWith('.db'))) {
    const database = new DatabaseSync(path.join(data, name), { readOnly: true });
    try {
      const found = database.prepare('SELECT worktree_path FROM tasks WHERE title = ?').get(title)?.worktree_path;
      if (found) return found;
    } finally {
      database.close();
    }
  }
  throw new Error(`${title} has no worktree`);
}
/** Git with the short environment, so that no signing key and no hook of this computer's settings takes part. */
const git = (folder, ...words) => {
  const home = folder.slice(0, folder.search(/[\\/]data[\\/]test-projects/));
  execFileSync('git', words, { cwd: folder, env: { ...buildEnvironment(home), GIT_AUTHOR_DATE: '2026-02-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-02-01T00:00:00Z' }, stdio: 'ignore' });
};
const put = (folder, name, content) => {
  fs.mkdirSync(path.dirname(path.join(folder, name)), { recursive: true });
  fs.writeFileSync(path.join(folder, name), content);
};
const lines = (count, change = {}) => Array.from({ length: count }, (_, line) => change[line] ?? `const line${line} = ${line};`).join('\n').concat('\n');

/** Two commits and then work in every state Git knows. */
function changeFiles(folder) {
  put(folder, 'long.ts', lines(12_000));
  put(folder, 'old.ts', lines(20));
  put(folder, 'gone.ts', 'gone\n');
  put(folder, 'picture.png', Buffer.from(RED, 'base64'));
  put(folder, 'data.bin', Buffer.from([0, 1, 2, 0]));
  put(folder, 'notes.md', '# Notes\n\n- one\n- two\n');
  git(folder, 'add', '.');
  git(folder, 'commit', '-m', 'The first files', '-m', 'With a body.');
  git(folder, 'mv', 'old.ts', 'src/new.ts');
  put(folder, 'long.ts', lines(12_000, { 5: 'const changed = 5;' }));
  git(folder, 'commit', '-am', 'One renamed, one changed');
  put(folder, 'long.ts', lines(12_000, { 5: 'const changed = 5;', 6000: 'const middle = true;', 11_990: 'const end = true;' }));
  put(folder, 'picture.png', Buffer.from(BLUE, 'base64'));
  put(folder, 'data.bin', Buffer.from([9, 9, 0]));
  put(folder, 'notes.md', '# Notes\n\n- one\n- three\n\n**bold**\n');
  put(folder, 'src/one.ts', 'export const one = 2;\n  export const two = 2;\n');
  put(folder, 'new/untracked.ts', 'export {};\n');
  fs.rmSync(path.join(folder, 'gone.ts'));
  git(folder, 'add', 'notes.md');
}

/** Moves the mouse with its button held. */
async function dragBy(run, from, dx, dy, { letGo = true } = {}) {
  await run.page.mouse('mouseMoved', from);
  await run.page.mouse('mousePressed', from, 1);
  // Only the window hears the mouse until it has gone 4 px, so the first steps are as small as a hand's.
  for (let step = 1; step <= 3; step += 1) {
    await run.page.mouse('mouseMoved', { x: from.x + Math.sign(dx) * step * 2, y: from.y + Math.sign(dy) * step * 2 }, 1);
    await sleep(20);
  }
  for (let step = 1; step <= 10; step += 1) {
    await run.page.mouse('mouseMoved', { x: from.x + (dx * step) / 10, y: from.y + (dy * step) / 10 }, 1);
    await sleep(20);
  }
  await sleep(200);
  if (letGo) await run.page.mouse('mouseReleased', { x: from.x + dx, y: from.y + dy });
  await sleep(500);
}
/** Empty space on the header. Never a button: one of them starts a shell, which only the container may do. */
const titlebar = (hand) => hand.page.waitFor((wanted) => {
  const bar = [...document.querySelectorAll(wanted)].filter((one) => one.getClientRects().length > 0).at(-1);
  if (!bar) return null;
  const { left, right, top, height } = bar.getBoundingClientRect();
  const y = top + height / 2;
  for (let x = left + 12; x < right - 12; x += 3) {
    const at = [-3, 0, 3].map((aside) => document.elementFromPoint(x + aside, y));
    if (at.every((one) => bar.contains(one) && !one.closest('button, a, input, [role="button"], [data-testid="task-title-text"], [data-testid="task-display-id"]'))) return { x, y };
  }
  return null;
}, test('task-detail-titlebar'), { what: 'empty space on the header' });

/** Claude's own file of a conversation, and the row that names it. */
function addConversation(run, title, { id, agent, started, turns, output = 0 }) {
  const data = path.join(path.dirname(path.dirname(run.project)), 'projects');
  const user = path.join(path.dirname(path.dirname(path.dirname(run.project))), 'user');
  for (const name of fs.readdirSync(data).filter((one) => one.endsWith('.db'))) {
    const database = new DatabaseSync(path.join(data, name));
    const task = database.prepare('SELECT id, worktree_path FROM tasks WHERE title = ?').get(title);
    if (task) {
      const file = path.join('.claude', 'projects', task.worktree_path.replace(/[^a-zA-Z0-9]/g, '-'), `${agent}.jsonl`);
      const transcript = path.join(user, file);
      const at = (turn) => new Date(Date.parse(started) + turn * 20_000).toISOString();
      const said = [];
      for (let turn = 0; turn < turns; turn += 4) {
        said.push({ type: 'user', uuid: `u${turn}`, timestamp: at(turn), message: { role: 'user', content: turn === 40 ? 'Where is the zeppelin parked?' : `Question ${turn}, with **bold** words.` } });
        said.push({ type: 'assistant', uuid: `a${turn}`, timestamp: at(turn + 1), message: { role: 'assistant', model: 'claude-opus-4-8', content: [{ type: 'thinking', thinking: `Thinking about ${turn}.`, signature: 's' }] } });
        said.push({ type: 'assistant', uuid: `t${turn}`, timestamp: at(turn + 2), message: { role: 'assistant', model: 'claude-opus-4-8', content: [{ type: 'tool_use', id: `tool${turn}`, name: turn % 8 === 0 ? 'Edit' : 'Bash', input: turn % 8 === 0 ? { file_path: 'src/one.ts', old_string: 'one', new_string: 'two' } : { command: `echo ${turn}` } }] } });
        said.push({ type: 'user', uuid: `r${turn}`, timestamp: at(turn + 2.5), message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: `tool${turn}`, content: `done ${turn}${'.'.repeat(output)}` }] } });
        said.push({ type: 'assistant', uuid: `e${turn}`, timestamp: at(turn + 3), message: { role: 'assistant', model: 'claude-opus-4-8', content: [{ type: 'text', text: `Answer ${turn}.\n\n- one\n- two\n\n\`\`\`ts\nconst value = ${turn};\n\`\`\`` }] } });
      }
      // The port looks for an agent's files in a home of its own, inside its data folder.
      for (const home of [user, path.join(path.dirname(data), 'home')]) put(home, file, said.map((one) => JSON.stringify(one)).join('\n').concat('\n'));
      database.prepare(`INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, permission_mode, prompt, status, exit_code, started_at, exited_at, transcript_path)
        VALUES (?, ?, 'claude_agent', ?, 'agent', ?, 'default', 'Work', 'exited', 0, ?, ?, ?)`)
        .run(id, task.id, agent, task.worktree_path, started, at(turns), transcript);
    }
    database.close();
  }
}

/** Where the keyboard goes with Tab. A key that a script sends leaves the page of the port at its end, for one stop: WebView2 looks for another window there. */
const tabs = (count) => async (hand) => {
  const stops = [];
  for (let press = 0; press < count + 5 && stops.length < count; press += 1) {
    await hand.key('Tab');
    const stop = await hand.page.evaluate(() => {
      const { activeElement: one } = document;
      if (one === document.body) return null;
      const { outlineStyle, boxShadow } = getComputedStyle(one);
      return [one.tagName.toLowerCase(), one.dataset.testid, one.getAttribute('aria-label'), one.innerText?.slice(0, 40), outlineStyle, boxShadow].join(' | ');
    });
    if (stop !== null) stops.push(stop);
  }
  return { stops };
};
const formText = `${TASK} input[type="text"]`;
const headerFocused = async (hand) => { await hand.press(`${TASK} ${test('task-title-text')}`); await sleep(400); };

export const TASK_WINDOW_GROUPS = {
  keyboard: [
    ...withWorktree('Work'),
    ['work to look at', async (hand, run) => {
      changeFiles(worktreeOf(run, 'Work'));
      addConversation(run, 'Work', { id: '5e551011-0000-4000-8000-000000000001', agent: 'a6e47000-0000-4000-8000-000000000001', started: '2026-11-20T10:00:00.000Z', turns: 40 });
      await openView(hand, 'Work');
      await hand.key('Mod+Shift+G');
      await sleep(3000);
    }],
    ['Tab through the window', async (hand) => { await headerFocused(hand); return tabs(60)(hand); }],
    ['its menu by the keyboard', async (hand) => { await headerFocused(hand); await hand.press(MENU); await sleep(400); for (let turn = 0; turn < 3; turn += 1) await hand.key('ArrowDown'); await sleep(300); }],
    ['up in it', key('ArrowUp', 300)],
    ['its last line', key('End', 300)],
    ['the menu closed by Escape', key('Escape')],
    ['the next change by key', key('Alt+ArrowDown', 900)],
    ['the next file by key', key('Alt+Shift+ArrowDown', 1500)],
    ['the file before by key', key('Alt+Shift+ArrowUp', 1500)],
    ['the edit form', async (hand) => { await hand.press(MENU); await sleep(300); await hand.press('[role="menu"] button'); await sleep(1200); }],
    ['Tab through the form', tabs(50)],
    ['the form left', async (hand) => { await hand.press(formText); await hand.key('Escape'); await sleep(700); }],
    ['a conversation', async (hand) => { if (!(await hand.has(TASK))) await openView(hand, 'Work'); await hand.press(MENU); await sleep(400); await hand.press(test('view-conversation-btn')); await hand.there(test('conversation-window')); await sleep(2500); }],
    ['Tab through the conversation', tabs(50)],
  ],
  frame: [
    ...withWorktree('Alpha'),
    ...withWorktree('Beta'),
    ['the window', (hand) => openView(hand, 'Alpha')],
    ['a tip of its header', over(test('task-detail-close'))],
    ['a tip of its number', over(`${TASK} ${test('task-display-id')}`)],
    ['its number copied', press('task-display-id')],
    ['its menu', async (hand) => { await hand.press(MENU); await sleep(500); }],
    ['down in the menu', key('ArrowDown', 200)],
    ['the menu closed', key('Escape')],
    ['moved', async (hand, run) => dragBy(run, await titlebar(hand), 120, 80)],
    ['made larger at a corner', async (hand, run) => dragBy(run, await hand.place('[data-testid^="window-resize-"][data-testid$="-se"]'), 60, 40)],
    ['made as small as it goes', async (hand, run) => dragBy(run, await hand.place('[data-testid^="window-resize-"][data-testid$="-se"]'), -1500, -900)],
    ['larger again', async (hand, run) => dragBy(run, await hand.place('[data-testid^="window-resize-"][data-testid$="-se"]'), 60, 40)],
    ['held at the left edge', async (hand, run) => { const at = await titlebar(hand); await dragBy(run, at, 2 - at.x, 300 - at.y, { letGo: false }); }],
    ['let go there', async (_, run) => { await run.page.mouse('mouseReleased', { x: 2, y: 300 }); await sleep(600); }],
    ['snapped to the right by its key', key('Mod+Shift+ArrowRight')],
    ['snapped up by its key', key('Mod+Shift+ArrowUp')],
    ['as large as it goes', key('Mod+Shift+M')],
    ['as it was', key('Mod+Shift+M')],
    ['two presses on its header', async (hand) => { await hand.mouseWith('left', await titlebar(hand), 2); await sleep(600); }],
    ['two more', async (hand) => { await hand.mouseWith('left', await titlebar(hand), 2); await sleep(600); }],
    ['a second window', (hand) => openView(hand, 'Beta')],
    ['a card pressed while they are open', async (hand) => { await hand.press(await hand.cardSelector('Alpha')); await sleep(600); }],
    ['a smaller app', async (_, run) => { await run.resize({ width: 964, height: 600 }); await sleep(900); }],
    ['the size as before', async (_, run) => { await run.resize({ width: 1600, height: 1000 }); await sleep(900); }],
    ['the project left', key('Ctrl+Backquote', 1800)],
    ['and opened again', key('Ctrl+Shift+Backquote', 1800)],
    ['the title written over in its header', async (hand) => {
      await hand.mouseWith('left', await hand.place(`${TASK} ${test('task-title-text')}`), 2);
      await sleep(500);
    }],
    ['Escape', key('Escape')],
  ],

  changes: [
    ...withWorktree('Work'),
    ['files changed in every way', async (hand, run) => {
      const folder = worktreeOf(run, 'Work');
      changeFiles(folder);
      await sleep(500);
      await openView(hand, 'Work');
      await sleep(800);
    }],
    ['the Changes panel by its key', key('Mod+Shift+G', 2500)],
    ['a long file', choose('long.ts', 2500)],
    ['the next change', press('diff-next-change')],
    ['the one after it', press('diff-next-change')],
    ['the one before', press('diff-prev-change')],
    ['in one column', press('diff-view-inline', 1500)],
    ['side by side', press('diff-view-split', 1500)],
    ['a picture', choose('picture.png')],
    ['the pictures laid over', press('diff-image-mode-overlay')],
    ['the pictures with a slider', press('diff-image-mode-slider')],
    ['a file that is no text', choose('data.bin')],
    ['a new file', choose('untracked.ts')],
    ['a file that is gone', choose('gone.ts')],
    ['notes', choose('notes.md')],
    ['seen', async (hand) => { await hand.press(test('changes-viewed-toggle')); await sleep(600); }],
    ['the folders closed', press('changes-collapse-all')],
    ['the folders open', press('changes-collapse-all')],
    ['a flat list', press('changes-tree-flat')],
    ['a tree again', press('changes-tree-flat')],
    ['the orders', press('changes-sort')],
    ['by size', async (hand) => { await hand.press('[data-testid^="changes-sort-option-"]:last-of-type'); await sleep(600); }],
    ['the menu of a file', menuOfFile('one.ts')],
    ['its path copied', press('context-copy-path')],
    ['staged from the menu', async (hand) => { await menuOfFile('one.ts')(hand); await hand.press(test('context-stage')); await sleep(1500); }],
    ['unstaged from the menu', async (hand) => { await menuOfFile('one.ts')(hand); await hand.press(test('context-unstage')); await sleep(1500); }],
    ['all staged', press('changes-stage-all', 1800)],
    ['all unstaged', press('changes-unstage-all', 1800)],
    ['asked to discard', async (hand) => { await menuOfFile('one.ts')(hand); await hand.press(test('context-discard')); await hand.there('[data-base-dialog]'); await sleep(400); }],
    ['no', async (hand) => { await hand.pressNamed('[data-base-dialog]', 'Cancel'); await sleep(400); }],
    ['discarded', async (hand) => { await menuOfFile('one.ts')(hand); await hand.press(test('context-discard')); await hand.there('[data-base-dialog]'); await sleep(400); await hand.pressNamed('[data-base-dialog]', 'Discard'); await sleep(1800); }],
    ['the history of a file', async (hand) => { await menuOfFile('long.ts')(hand); await hand.press(test('context-file-history')); await sleep(1500); }],
    ['who wrote its lines', async (hand) => { await choose('long.ts')(hand); await hand.press(test('diff-view-options')); await sleep(300); await hand.press(test('diff-blame-toggle')); await sleep(300); await hand.key('Escape'); await sleep(1500); }],
    ['the whole branch', async (hand) => { await hand.press(test('changes-scope-select')); await sleep(300); await hand.press(test('changes-scope-branch')); await sleep(1500); }],
    ['a commit', async (hand) => { const folded = `${test('changes-history-toggle')}[aria-expanded="false"]`; if (await hand.has(folded)) await hand.press(folded); await sleep(900); await hand.press(test('commit-graph-row-select')); await sleep(1500); }],
    ['a file of it', choose('new.ts')],
    ['no commit', async (hand) => { await hand.key('Escape'); await sleep(1500); }],
    ['only the work', async (hand) => { await hand.press(test('changes-scope-select')); await sleep(300); await hand.press(test('changes-scope-working')); await sleep(1500); }],
    ['the panel alone', press('changes-expand', 900)],
    ['with the rest again', press('changes-collapse', 900)],
    ['a change from outside', async (_, run) => { put(worktreeOf(run, 'Work'), 'from-outside.ts', 'export const outside = 1;\n'); await sleep(4000); }],
    ['a smaller app', async (_, run) => { await run.resize({ width: 964, height: 600 }); await sleep(1500); }],
    ['the size as before', async (_, run) => { await run.resize({ width: 1600, height: 1000 }); await sleep(1500); }],
    ['the panel closed by its key', key('Mod+Shift+G', 900)],
    ['and open again', key('Mod+Shift+G', 2500)],
  ],

  committing: [
    // Both apps keep the list of a folder's remotes for a while, so the remote is there before the worktree is.
    ['a remote', async (_, run) => {
      const remote = path.join(path.dirname(run.project), 'remote.git');
      git(path.dirname(run.project), 'clone', '--bare', run.project, remote);
      git(run.project, 'remote', 'add', 'origin', remote.replaceAll('\\', '/'));
      git(run.project, 'fetch', 'origin');
    }],
    ...withWorktree('Work'),
    ['work to commit', async (hand, run) => {
      const folder = worktreeOf(run, 'Work');
      put(folder, 'src/one.ts', 'export const one = 3;\n');
      put(folder, 'more.ts', 'export {};\n');
      await openView(hand, 'Work');
      await hand.key('Mod+Shift+G');
      await sleep(3000);
    }],
    ['the next step', press('changes-next-step-button', 900)],
    ['a commit with no message', async (hand) => { await hand.key('Mod+A'); await hand.key('Delete'); await hand.key('Mod+S'); await sleep(900); }],
    ['a message', async (hand) => { await hand.write('Say what changed\n\nAnd why.'); await sleep(400); }],
    ['committed', async (hand) => { await hand.key('Mod+S'); await sleep(3500); }],
    ['pushed from the menu', async (hand) => { await hand.press(MENU); await sleep(400); await hand.press(test('kebab-git-push')); await sleep(4000); }],
    ['a next commit from the menu', async (hand, run) => {
      put(worktreeOf(run, 'Work'), 'third.ts', 'export {};\n');
      await sleep(3500);
      await hand.press(MENU);
      await sleep(400);
      await hand.press(test('kebab-git-commit'));
      await sleep(800);
    }],
    ['Escape on it', key('Escape')],
  ],

  conversation: [
    ...withWorktree('Talk'),
    ['two conversations of before', async (hand, run) => {
      // Past the 16 MB that both apps load at once, so there is history to page to.
      addConversation(run, 'Talk', { id: '5e551011-0000-4000-8000-000000000001', agent: 'a6e47000-0000-4000-8000-000000000001', started: '2026-11-20T10:00:00.000Z', turns: 2400, output: 30_000 });
      addConversation(run, 'Talk', { id: '5e551011-0000-4000-8000-000000000002', agent: 'a6e47000-0000-4000-8000-000000000002', started: '2026-11-21T18:00:00.000Z', turns: 12 });
      await run.restart();
      await sleep(3000);
    }],
    ['the window', async (_, run) => { await openView(run.hand, 'Talk'); await sleep(1000); }],
    ['its menu', async (_, run) => { await run.hand.press(MENU); await sleep(500); }],
    ['the conversation', async (_, run) => { await run.hand.press(test('view-conversation-btn')); await run.hand.there(test('conversation-window')); await sleep(2500); }],
    ['a thought open', async (_, run) => { await run.hand.press(test('conversation-thinking-toggle')); await sleep(400); }],
    ['a tool open', async (_, run) => { await run.hand.press(test('conversation-tool-toggle')); await sleep(400); }],
    ['to its start', async (_, run) => { await run.hand.press(TALK_MENU); await run.hand.press(test('conversation-jump-to-start')); await sleep(2500); }],
    ['a search', async (_, run) => { await run.hand.key('Mod+F'); await sleep(400); await run.hand.write('zeppelin'); await sleep(2000); }],
    ['its first hit', async (_, run) => { await run.hand.key('Enter'); await sleep(2000); }],
    ['no search', async (_, run) => { await run.hand.key('Escape'); await sleep(600); }],
    ['to the newest', async (_, run) => { await run.hand.press(test('conversation-jump-to-latest')); await sleep(1500); }],
    ['copied', async (_, run) => { await run.hand.press(test('conversation-copy-markdown-button')); await sleep(800); }],
    ['its task', async (_, run) => { await run.hand.press(test('conversation-open-task-button')); await sleep(800); }],
    ['closed', async (_, run) => { await run.hand.press(test('conversation-close')); await sleep(600); }],
  ],
};

/** Up to `most` looks, one for each control of a part of the window with the mouse on it. In both apps the same ones are left out. */
const tips = (name, selector, most) => Array.from({ length: most }, (_, place) => [`${name} ${place + 1}`, async (hand) => {
  const at = await hand.page.evaluate(([wanted, nth]) => {
    const part = [...document.querySelectorAll(wanted)].find((one) => one.getClientRects().length > 0);
    const control = [...part?.querySelectorAll('button, [role="switch"], [data-testid="task-display-id"]') ?? []]
      .filter((one) => one.getClientRects().length > 0 && !one.closest('[data-testid="changes-file-row"], [data-testid="commit-graph-row"], [data-testid="diff-editor-area"], [data-testid="conversation-entries"]'))[nth];
    const box = control?.getBoundingClientRect();
    return box && box.top >= 0 && box.bottom <= innerHeight ? { x: box.x + box.width / 2, y: box.y + box.height / 2 } : null;
  }, [selector, place]);
  if (!at) return false;
  await hand.page.mouse('mouseMoved', { x: 3, y: 3 });
  await sleep(250);
  await hand.page.mouse('mouseMoved', at);
  await sleep(900);
  return true;
}]);
const away = async (hand) => { await hand.page.mouse('mouseMoved', { x: 3, y: 3 }); await sleep(400); };
/** A press on something, with the mouse gone from it after. */
const opened = (id, wait = 700) => async (hand) => { await hand.press(test(id)); await sleep(wait); await away(hand); };
/** What the step before opened is closed first. */
const after = (close, work) => async (hand, run) => { await close(hand); await work(hand, run); };
const escape = key('Escape', 500);
const changesOpen = async (hand, isOpen) => { if (await hand.has(test('changes-file-tree')) !== isOpen) await hand.key('Mod+Shift+G'); await sleep(isOpen ? 3000 : 700); await away(hand); };

/** The task window's screens: every state, menu, tip, empty place and error of it. */
const LOOKS = [
  ['the window', async (hand) => { await openView(hand, 'Work'); await sleep(1500); await away(hand); }],
  ...tips('header, control', test('task-detail-titlebar'), 14),
  ['its menu', after(away, async (hand) => { await hand.press(MENU); await sleep(700); await away(hand); })],
  ...tips('menu, line', '[role="menu"]', 16),
  ['the description', after(escape, async (hand) => { await hand.key('Mod+Shift+K'); await sleep(900); })],
  ['the edit form', after(key('Mod+Shift+K', 700), async (hand) => { await hand.press(MENU); await sleep(300); await hand.press('[role="menu"] button'); await sleep(1200); await away(hand); })],
  ['the form with a change, left', async (hand) => { await hand.replace(formText, 'Work, by another name'); await sleep(300); await hand.key('Escape'); await sleep(900); }],
  ['the Changes panel', async (hand) => {
    await escape(hand);
    await hand.replace(formText, 'Work');
    await sleep(300);
    await escape(hand);
    if (!(await hand.has(TASK))) await openView(hand, 'Work');
    await changesOpen(hand, true);
  }],
  ...tips('Changes panel, control', `${TASK} ${test('task-detail-side-panel')}, ${TASK} ${test('task-detail-right-panel')}`, 30),
  ['a file with notes', after(away, choose('notes.md', 1800))],
  ['a long file', choose('long.ts', 2500)],
  ['a picture', choose('picture.png', 1500)],
  ['pictures laid over', opened('diff-image-mode-overlay')],
  ['pictures with a slider', opened('diff-image-mode-slider')],
  ['what differs in the pictures', opened('diff-image-mode-diff', 1200)],
  ['a file that is no text', choose('data.bin')],
  ['a file that is gone', choose('gone.ts')],
  ['the choices of the diff', opened('diff-view-options')],
  ['the whole branch', after(escape, opened('changes-scope-branch', 1800))],
  ['the orders', after(opened('changes-scope-working', 1500), opened('changes-sort'))],
  ['the menu of a file', after(escape, async (hand) => { await menuOfFile('one.ts')(hand); await sleep(500); })],
  ['the question before a discard', opened('context-discard', 900)],
  ['the history of a file', after(escape, async (hand) => { await menuOfFile('long.ts')(hand); await hand.press(test('context-file-history')); await sleep(1800); await away(hand); })],
  ['a commit', after(escape, async (hand) => {
    const folded = `${test('changes-history-toggle')}[aria-expanded="false"]`;
    if (await hand.has(folded)) await hand.press(folded);
    await sleep(900);
    await opened('commit-graph-row-select', 1800)(hand);
  })],
  ['the dialog for a commit', after(escape, opened('changes-next-step-button', 1500))],
  ['the panel alone', after(escape, opened('changes-expand', 1200))],
  ['a conversation', after(opened('changes-collapse', 900), async (hand) => {
    await hand.press(MENU);
    await sleep(400);
    await hand.press(test('view-conversation-btn'));
    await hand.there(test('conversation-window'));
    await sleep(2500);
    await away(hand);
  })],
  ...tips('conversation, control', test('conversation-window'), 16),
  ['a search that finds something', after(away, async (hand) => { await hand.key('Mod+F'); await sleep(400); await hand.write('Answer 8'); await sleep(1500); })],
  ['a search that finds nothing', async (hand) => { await hand.key('Mod+A'); await hand.write('nothing like it'); await sleep(1500); }],
  ['a task with nothing changed', async (hand) => {
    await escape(hand);
    await hand.press(test('conversation-close'));
    await sleep(600);
    await hand.closeTask();
    await openView(hand, 'Empty');
    await changesOpen(hand, true);
  }],
  ['its folder gone', async (hand, run) => {
    await changesOpen(hand, false);
    fs.rmSync(worktreeOf(run, 'Empty'), { recursive: true, force: true, maxRetries: 20, retryDelay: 200 });
    await changesOpen(hand, true);
  }],
];
/** With the inside of the diff editor left out: Monaco draws it in the original, and the walks of `crates/libraries/diff-editor` compare it. */
const LOOK = { looks: LOOKS, seed: 'task-window-seed', without: '[data-testid="diff-editor-area"]' };
/** Added to the passes of looks.mjs, whose theme, language and size they take. */
export const taskWindowPasses = (passes) => Object.fromEntries(Object.entries(passes).map(([name, pass]) => [`window-${name}`, { ...pass, ...LOOK }]));

/** The tasks that the looks show, made through the bridge of the original. */
export async function fillTaskWindow(page) {
  await page.evaluate(async () => {
    const bridge = window.electronAPI;
    const lanes = Object.fromEntries((await bridge.swimlanes.list()).map((one) => [one.name, one.id]));
    for (const title of ['Work', 'Empty']) {
      const task = await bridge.tasks.create({ title, description: title === 'Work' ? 'What to do.\n\n- one\n- **two**' : '', swimlane_id: lanes['To Do'], useWorktree: false });
      await bridge.tasks.move({ taskId: task.id, targetSwimlaneId: lanes.Executing, targetPosition: 0 });
      await bridge.tasks.switchBranch({ taskId: task.id, newBaseBranch: 'main', enableWorktree: true });
    }
  });
}
/** What has been done in their worktrees, and a conversation that ended. */
export function workInTaskWindow(data) {
  const run = { project: path.join(data, 'projects-of-a-person', 'one') };
  changeFiles(worktreeOf(run, 'Work'));
  addConversation(run, 'Work', { id: '5e551011-0000-4000-8000-000000000001', agent: 'a6e47000-0000-4000-8000-000000000001', started: '2026-11-20T10:00:00.000Z', turns: 40 });
}
