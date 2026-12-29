/**
 * The steps of board-both.mjs, by group. A step gets the hand that does it and the run it belongs to. A group makes the
 * cards it needs, so one can be played alone. After each group the app is closed, its core too, and started again.
 *
 * Nothing here starts an agent or a shell, opens a dialog of the system or another program.
 */
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';

const NEW = '[data-testid="new-task-dialog"]';
const TASK = '[data-testid="task-detail-dialog"]';
const FINISHED = '[data-testid="completed-tasks-dialog"]';
const DESCRIPTION = '[data-testid="task-description"]';
const base64 = (text) => Buffer.from(text).toString('base64');
/** One red pixel. */
const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==';

const lane = (name) => `[data-swimlane-name="${name}"]`;
/** Presses an entry of a card's menu. */
const entry = (title, id, text = null) => async (hand) => {
  await hand.menuOf(title);
  await hand.press(`[data-testid="${id}"]`, { text });
};
const makes = (...titles) => ['the cards it needs', async (hand) => { for (const title of titles) await hand.createTask(title); }];
const shows = (combo) => async (hand) => {
  await hand.key(combo);
  await sleep(600);
};
/** What has the keyboard after each press of a key. Where the page itself has it, for one press, stands at the end. */
const walk = (combo, times) => async (hand) => {
  const places = [];
  let onThePage = 0;
  while (places.length < times) {
    await hand.key(combo);
    if (onThePage < times && await hand.page.evaluate(() => document.activeElement === document.body)) {
      onThePage += 1;
      continue;
    }
    places.push(await hand.page.evaluate(() => {
      const { tagName, dataset, innerText, placeholder } = document.activeElement;
      return [tagName.toLowerCase(), dataset.testid ?? '', document.activeElement.getAttribute('aria-label') ?? '', placeholder ?? '', (innerText ?? '').replace(/\s+/g, ' ').replace(/^v\d+\.\d+\.\d+$/, '<version>').slice(0, 40)].join('|');
    }));
  }
  return [...places, `on the page itself: ${onThePage}`];
};
const confirm = (text) => (hand) => hand.pressNamed('[data-base-dialog]', text);

export const GROUPS = {
  create: [
    ['the dialog as it opens', (hand) => hand.newTask('')],
    ['Create with no title', (hand) => hand.press(`${NEW} button[type="submit"]`)],
    ['a title and Create', async (hand) => {
      await hand.press(`${NEW} input[placeholder="Task title"]`);
      await hand.write('Made with the button');
      await hand.press(`${NEW} button[type="submit"]`);
      await hand.gone(NEW);
    }],
    ['a title and Ctrl+S', async (hand) => { await hand.newTask('  Made with Ctrl+S  '); await hand.key('Mod+S'); await hand.gone(NEW); }],
    ['a title and Enter', async (hand) => { await hand.newTask('Made with Enter'); await hand.key('Enter'); await hand.gone(NEW); }],
    ['the dialog by its shortcut', async (hand) => { await hand.key('Mod+N'); await hand.there(NEW); await sleep(300); }],
    ['Escape on an empty dialog', async (hand) => { await hand.key('Escape'); await hand.gone(NEW); }],
    ['Escape on a changed dialog', async (hand) => { await hand.newTask('Never made'); await hand.key('Escape'); await sleep(400); }],
    ['Keep editing', async (hand) => { await hand.pressNamed('[data-base-dialog]', 'Keep editing'); await sleep(400); }],
    ['Discard', async (hand) => { await hand.key('Escape'); await sleep(400); await hand.pressNamed('[data-base-dialog]', 'Discard'); await hand.gone(NEW); }],
    ['title and description', async (hand) => {
      await hand.newTask('With every field');
      await hand.press(`${NEW} ${DESCRIPTION}`);
      await hand.write('A first line with "quotes", <marks> & an accent: é\n\n- a list\n- 日本語');
    }],
    ['the list of priorities', (hand) => hand.press('[data-testid="task-priority"]')],
    ['a priority', async (hand) => { await hand.press('[data-testid="task-priority-option"]', { text: 'High' }); }],
    ['two labels', async (hand) => {
      await hand.press('input[data-testid="task-labels"]');
      await hand.write('bug');
      await hand.key('Enter');
      await hand.write('two words');
      await hand.key('Enter');
    }],
    ['a label left in the field', async (hand) => { await hand.write('typed only'); await hand.press(`${NEW} ${DESCRIPTION}`); }],
    ['a pasted picture', (hand) => hand.giveFiles(DESCRIPTION, 'paste', [{ name: 'image.png', type: 'image/png', base64: PIXEL }])],
    ['two dropped files', (hand) => hand.giveFiles(DESCRIPTION, 'drop', [
      { name: 'notes, with a comma.txt', type: 'text/plain', base64: base64('some notes\n') },
      { name: 'data.json', type: 'application/json', base64: base64('{"one":1}\n') },
    ])],
    ['the picture shown large', (hand) => hand.press(`${NEW} [data-testid="attachment-open"]`)],
    ['Escape closes the picture alone', async (hand) => { await hand.key('Escape'); await sleep(300); }],
    ['one attachment taken away', (hand) => hand.page.evaluate(() => [...document.querySelectorAll('[data-testid="attachment-chip"]')]
      .find((chip) => chip.innerText.includes('data.json')).querySelector('[data-testid="attachment-remove"]').click())],
    ['a name for the branch that Git refuses', (hand) => hand.replace('[data-testid="custom-branch-name-input"]', 'bad..name')],
    ['a name for the branch', (hand) => hand.replace('[data-testid="custom-branch-name-input"]', 'my-own/branch')],
    ['the list of branches', async (hand) => { await hand.press(`${NEW} [data-testid="branch-picker-chip"]`); await sleep(500); }],
    ['another base branch', async (hand) => { await hand.press('[data-testid="branch-picker-dropdown"] button', { text: 'feature local' }); await sleep(300); }],
    ['in the project folder', (hand) => hand.press('[data-testid="worktree-option-project"]')],
    ['made with every field', async (hand) => { await hand.press(`${NEW} button[type="submit"]`); await hand.gone(NEW); }],
    ['a description over its limit', async (hand) => {
      await hand.newTask('Too long');
      await hand.press(`${NEW} ${DESCRIPTION}`);
      await hand.write('x'.repeat(40_000));
    }],
    ['no task from it', async (hand) => { await hand.key('Mod+S'); await sleep(300); await hand.key('Escape'); await sleep(300); await hand.pressNamed('[data-base-dialog]', 'Discard'); }],
  ],

  edit: [
    makes('To be changed', 'To be left as it is'),
    ['its window', (hand) => hand.openTask('To be changed')],
    ['every field, and Save', async (hand) => {
      await hand.replace(`${TASK} input[placeholder="Task title"]`, 'Changed, with an accent: é');
      await hand.press(`${TASK} ${DESCRIPTION}`);
      await hand.write('Two lines\nof text');
      await hand.press(`${TASK} [data-testid="task-priority"]`);
      await hand.press('[data-testid="task-priority-option"]', { text: 'Urgent' });
      await hand.press(`${TASK} input[data-testid="task-labels"]`);
      await hand.write('changed');
      await hand.key('Enter');
      await hand.pressNamed(TASK, 'Save');
      await hand.card('Changed, with an accent: é');
    }],
    ['a picture pasted into a saved task', async (hand) => {
      if (!(await hand.has(TASK))) await hand.openTask('Changed, with an accent: é');
      await hand.giveFiles(`${TASK} ${DESCRIPTION}`, 'paste', [{ name: 'image.png', type: 'image/png', base64: PIXEL }]);
      await sleep(600);
    }],
    ['a label and the attachment taken away', async (hand) => {
      await hand.press(`${TASK} [data-testid="attachment-remove"]`);
      await hand.press(`${TASK} [data-testid="task-labels-chip"] button`);
      await hand.pressNamed(TASK, 'Save');
      await sleep(500);
    }],
    ['a change that is dropped', async (hand) => {
      await hand.closeTask();
      await hand.openTask('To be left as it is');
      await hand.replace(`${TASK} input[placeholder="Task title"]`, 'Never saved');
      await hand.press('[data-testid="task-detail-close"]');
      await sleep(500);
    }],
    ['Discard', async (hand) => { if (await hand.has('[data-base-dialog]')) await hand.pressNamed('[data-base-dialog]', 'Discard'); await hand.gone(TASK); }],
    ['Ctrl+S in the window', async (hand) => {
      await hand.openTask('To be left as it is');
      await hand.replace(`${TASK} ${DESCRIPTION}`, 'Saved by key');
      await hand.key('Mod+S');
      await sleep(600);
    }],
    ['the shortcut that closes it', async (hand) => { await hand.key('Mod+Shift+W'); await hand.gone(TASK); }],
    ['Delete in its window, and Cancel', async (hand) => {
      await hand.openTask('To be left as it is');
      await hand.pressNamed(TASK, 'Delete');
      await sleep(400);
      await hand.pressNamed('[data-base-dialog]', 'Cancel');
    }],
    ['Delete in its window', async (hand) => {
      await hand.pressNamed(TASK, 'Delete');
      await sleep(400);
      await hand.pressNamed('[data-base-dialog]', 'Delete');
      await hand.gone(TASK);
    }],
  ],

  menu: [
    makes('Card A', 'Card B', 'Card C', 'Card D', 'Card E'),
    ['its menu', (hand) => hand.menuOf('Card A')],
    ['Escape closes it', async (hand) => { await hand.key('Escape'); await hand.gone('[data-dismissable-layer]'); }],
    ['copy its ID', entry('Card A', 'context-copy-task-id')],
    ['Edit', entry('Card A', 'context-edit-task')],
    ['close it', (hand) => hand.closeTask()],
    ['Pause automations', entry('Card A', 'context-toggle-automations')],
    ['its menu while they pause', (hand) => hand.menuOf('Card A')],
    ['Resume automations', (hand) => hand.press('[data-testid="context-toggle-automations"]')],
    ...['Planning', 'Executing', 'Code Review', 'Testing', 'Merge', 'To Do'].map((name) => (
      [`Move to ${name}`, async (hand) => { await entry('Card B', 'context-move-to', name)(hand); await hand.inColumn('Card B', name); }])),
    ['Backlog', async (hand) => { await entry('Card C', 'context-send-to-backlog')(hand); await sleep(500); }],
    ['Backlog, after its question', async (hand) => { if (await hand.has('[data-base-dialog]')) await hand.key('Enter'); await sleep(500); }],
    ['Archive', async (hand) => { await entry('Card D', 'context-archive-task')(hand); await sleep(800); }],
    ['Archive, after its question', async (hand) => { if (await hand.has('[data-base-dialog]')) await hand.key('Enter'); await sleep(500); }],
    ['Delete, and Cancel', async (hand) => { await entry('Card E', 'context-delete-task')(hand); await sleep(400); await confirm('Cancel')(hand); }],
    ['Delete', async (hand) => { await entry('Card E', 'context-delete-task')(hand); await sleep(400); await confirm('Delete')(hand); await sleep(500); }],
    ['New workflow', async (hand) => { await entry('Card A', 'context-new-workflow')(hand); await sleep(1200); }],
    ['back to the board', async (hand) => { await hand.press('[data-testid="app-rail-projects"]'); await sleep(700); }],
    ['the menu of a card in a workflow', async (hand) => { await hand.menuOf('Card A'); }],
    ['Escape once more', (hand) => hand.key('Escape')],
  ],

  drag: [
    makes('One', 'Two', 'Three', 'Four'),
    ...['Planning', 'Executing', 'Code Review', 'Testing', 'Merge'].map((name) => (
      [`by mouse to ${name}`, async (hand) => { await hand.dragTo('One', name); await hand.inColumn('One', name); }])),
    ['by mouse back to To Do', async (hand) => {
      // The board is wider than the window, so a long way goes in two.
      await hand.dragTo('One', 'Code Review');
      await hand.inColumn('One', 'Code Review');
      await hand.dragTo('One', 'To Do');
      await hand.inColumn('One', 'To Do');
    }],
    ['held over Executing', async (hand) => { await hand.drag('Two', `${lane('Executing')} [data-swimlane-task-list]`, { letGo: false }); await sleep(500); }],
    ['Escape puts it back', async (hand, run) => { await hand.key('Escape'); await sleep(500); await run.page.mouse('mouseReleased', { x: 700, y: 500 }); }],
    ['onto another card, in one column', async (hand) => { await hand.drag('Four', await hand.cardSelector('Two')); await sleep(800); }],
    ['onto a card further down in its column', async (hand) => { await hand.drag('Four', await hand.cardSelector('Three')); await sleep(800); }],
    ['onto a card of another column', async (hand) => {
      await hand.dragTo('Three', 'Code Review');
      await hand.inColumn('Three', 'Code Review');
      await hand.drag('Four', await hand.cardSelector('Three'));
      await hand.inColumn('Four', 'Code Review');
    }],
    ['by keyboard to the next column', async (hand) => { await hand.lift('Two'); await hand.key('ArrowRight'); await sleep(400); await hand.key('Space'); await hand.inColumn('Two', 'Planning'); }],
    ['by keyboard down in its column', async (hand) => {
      await hand.dragTo('Two', 'To Do');
      await hand.inColumn('Two', 'To Do');
      await hand.lift('Two');
      await hand.key('ArrowDown');
      await sleep(400);
      await hand.key('Space');
      await sleep(800);
    }],
    ['by keyboard, and Escape', async (hand) => { await hand.lift('One'); await hand.key('ArrowRight'); await sleep(400); await hand.key('Escape'); await sleep(500); }],
    ['into Done', async (hand) => {
      await hand.dragTo('Three', 'Merge');
      await hand.inColumn('Three', 'Merge');
      await hand.dragTo('Three', 'Done');
      await hand.gone('.flying-card');
      await sleep(1200);
    }],
    ['out of Done', async (hand) => { await hand.dragTo('Three', 'Testing'); await hand.inColumn('Three', 'Testing'); }],
  ],

  worktree: [
    ['a task in the project folder', async (hand) => {
      await hand.newTask('Has a worktree');
      await hand.press('[data-testid="worktree-option-project"]');
      await hand.press(`${NEW} button[type="submit"]`);
      await hand.gone(NEW);
    }],
    ['in Executing', async (hand) => { await hand.dragTo('Has a worktree', 'Executing'); await hand.inColumn('Has a worktree', 'Executing'); }],
    ['its window', (hand) => hand.openTask('Has a worktree')],
    ['a worktree for it', async (hand) => {
      await hand.press(`${TASK} [data-testid="worktree-option-worktree"]`);
      await hand.pressNamed(TASK, 'Save');
      await sleep(4000);
    }],
    ['its window closed', (hand) => hand.closeTask()],
    ['its menu, with Show changes', (hand) => hand.menuOf('Has a worktree')],
    ['Escape', (hand) => hand.key('Escape')],
    ['another title renames its branch', async (hand) => {
      await hand.openTask('Has a worktree');
      await hand.replace(`${TASK} input[placeholder="Task title"]`, 'Named again');
      await hand.pressNamed(TASK, 'Save');
      await hand.card('Named again');
      await sleep(1000);
      await hand.closeTask();
    }],
    ['a clean one to Testing', async (hand) => { await hand.dragTo('Named again', 'Testing'); await hand.inColumn('Named again', 'Testing'); }],
    ['work in it, and Done asks', async (hand, run) => {
      const worktrees = path.join(run.project, '.kangentic', 'worktrees');
      const [folder] = fs.readdirSync(worktrees);
      fs.writeFileSync(path.join(worktrees, folder, 'unsaved.txt'), 'not committed\n');
      await hand.dragTo('Named again', 'Done');
      await hand.there('[data-base-dialog]');
      await sleep(500);
    }],
    ['Cancel keeps it where it was', async (hand) => { await hand.pressNamed('[data-base-dialog]', 'Cancel'); await sleep(1000); }],
    ['Move takes the worktree away', async (hand) => {
      await hand.dragTo('Named again', 'Done');
      await hand.there('[data-base-dialog]');
      await hand.pressNamed('[data-base-dialog]', 'Move');
      await sleep(5000);
    }],
    ['out of Done again', async (hand) => { await hand.dragTo('Named again', 'Code Review'); await hand.inColumn('Named again', 'Code Review'); await sleep(4000); }],
    ['to To Do', async (hand) => {
      await hand.dragTo('Named again', 'To Do');
      await sleep(1500);
      if (await hand.has('[data-base-dialog]')) await hand.pressNamed('[data-base-dialog]', 'Reset');
      await sleep(4000);
    }],
  ],

  finished: [
    makes('Done 1', 'Done 2', 'Done 3', 'Done 4', 'Done 5', 'Done 6'),
    ['six finished tasks', async (hand) => {
      for (let number = 1; number <= 6; number += 1) {
        await entry(`Done ${number}`, 'context-archive-task')(hand);
        await sleep(1200);
      }
    }],
    ['the menu of a finished card', async (hand) => { await hand.pressRight(`${lane('Done')} [data-task-id]`); await sleep(400); }],
    ['Escape', (hand) => hand.key('Escape')],
    ['the list', async (hand) => { await hand.press('[data-testid="expand-completed-btn"]'); await hand.there(FINISHED); await sleep(500); }],
    ['a search', async (hand) => { await hand.press('[data-testid="completed-tasks-search"]'); await hand.write('done 3'); }],
    ['a search that finds nothing', (hand) => hand.replace('[data-testid="completed-tasks-search"]', 'zebra')],
    ['no search', (hand) => hand.replace('[data-testid="completed-tasks-search"]', '')],
    ['by title', (hand) => hand.press(`${FINISHED} th, ${FINISHED} th *`, { text: 'TITLE' })],
    ['restore one', async (hand) => { await hand.press(`${FINISHED} [data-testid="restore-task-btn"]`); await hand.there('[data-testid="restore-popover"]'); }],
    ['to Executing', async (hand) => { await hand.pressNamed('[data-testid="restore-popover"]', 'Executing'); await sleep(1500); }],
    ['delete one, and Cancel', async (hand) => { await hand.press(`${FINISHED} [data-testid="delete-task-btn"]`); await sleep(500); await hand.press('[data-base-dialog] button', { text: 'Cancel' }); }],
    ['delete one', async (hand) => { await hand.press(`${FINISHED} [data-testid="delete-task-btn"]`); await sleep(500); await hand.press('[data-base-dialog] button', { text: 'Delete' }); await sleep(1000); }],
    ['two chosen', async (hand) => {
      await hand.page.evaluate(() => [...document.querySelectorAll('[data-testid="completed-task-checkbox"]')].slice(0, 2).forEach((box) => box.click()));
    }],
    ['two restored', async (hand) => { await hand.press('[data-testid="bulk-restore-btn"]'); await sleep(400); await hand.pressNamed('[data-testid="restore-popover"]', 'Testing'); await sleep(2000); }],
    ['all chosen', (hand) => hand.press('[data-testid="select-all-checkbox"]')],
    ['all deleted', async (hand) => { await hand.press('[data-testid="bulk-delete-btn"]'); await sleep(500); await hand.press('[data-base-dialog] button', { text: 'Delete' }); await sleep(2500); }],
    ['closed', async (hand) => { await hand.key('Escape'); await hand.gone(FINISHED); }],
  ],

  toolbar: [
    makes('Apple', 'Pear'),
    ['a label and a priority on one', async (hand) => {
      await hand.newTask('Cherry');
      await hand.press('[data-testid="task-priority"]');
      await hand.press('[data-testid="task-priority-option"]', { text: 'Low' });
      await hand.press('input[data-testid="task-labels"]');
      await hand.write('fruit');
      await hand.key('Enter');
      await hand.press(`${NEW} button[type="submit"]`);
      await hand.gone(NEW);
    }],
    ['a search', async (hand) => { await hand.key('Mod+F'); await hand.write('apple'); }],
    ['a search that finds nothing', (hand) => hand.replace('[data-testid="board-search"]', 'zebra')],
    ['no search', (hand) => hand.press('[data-testid="board-search-clear"]')],
    ['the filter', (hand) => hand.press('[data-testid="board-filter-btn"]')],
    ['by label', (hand) => hand.press('[data-testid="filter-label"]')],
    ['by priority too', (hand) => hand.press('[data-testid="filter-priority"]')],
    ['the filter closed', async (hand) => { await hand.key('Escape'); await sleep(300); }],
    ['no filter', async (hand) => {
      await hand.press('[data-testid="board-filter-btn"]');
      await hand.press('button', { text: 'Clear all filters' });
      await hand.key('Escape');
    }],
    ['the priorities', async (hand) => { await hand.press('button[aria-label="Priorities"], button', { text: 'Priorities' }); await sleep(400); }],
    ['the labels', async (hand) => { await hand.key('Escape'); await hand.press('button', { text: 'Labels' }); await sleep(400); }],
    ['the backlog', async (hand) => { await hand.key('Escape'); await hand.press('[data-testid="view-toggle-backlog"]'); await sleep(600); }],
    ['the board', async (hand) => { await hand.press('[data-testid="view-toggle-board"]'); await sleep(600); }],
    ["a column's menu", async (hand) => { await hand.press(`${lane('Executing')} [data-testid="column-menu-btn"]`); await sleep(300); }],
    ['collapsed', async (hand) => { await hand.press('[data-testid="column-menu-collapse"]'); await sleep(600); }],
    ['the Column Manager', async (hand) => { await hand.press('[data-testid="column-manager-button"]'); await sleep(900); }],
    ['closed', async (hand) => { await hand.key('Escape'); await sleep(600); }],
  ],

  keys: [
    makes('First', 'Second'),
    ...[
      ['settings.toggle', 'Mod+Shift+S'], ['stats.toggle', 'Mod+Shift+U'], ['knowledgeGraph.toggle', 'Mod+Shift+A'], ['monitor.toggle', 'Mod+Shift+M'],
      ['view.toggleBoardBacklog', 'Mod+Shift+B'], ['view.toggleWorkflows', 'Mod+Shift+L'], ['view.toggleSidebar', 'Mod+Shift+E'],
      ['view.toggleTerminalPanel', 'Mod+Shift+J'], ['session.cycleNext', 'Ctrl+Tab'], ['session.cycleAllNext', 'Ctrl+Shift+Tab'],
      ['search.togglePalette', 'Mod+Shift+F'],
    ].flatMap(([id, combo]) => [[`${id}, ${combo}`, shows(combo)], [`${id} once more`, shows(combo)]]),
    ['back to the board', async (hand) => { await hand.press('[data-testid="app-rail-projects"]'); await sleep(700); }],
    ['project.cycleNext, Ctrl+Backquote', async (hand) => { await hand.key('Ctrl+Backquote'); await sleep(1500); }],
    ['project.cyclePrev, Ctrl+Shift+Backquote', async (hand) => { await hand.key('Ctrl+Shift+Backquote'); await sleep(1500); }],
    ['search.plainFind, Mod+F', shows('Mod+F')],
    ['task.create, Mod+N', shows('Mod+N')],
    ['panel.maximize, Mod+Shift+M, in the dialog', shows('Mod+Shift+M')],
    ['panel.maximize once more', shows('Mod+Shift+M')],
    ['description.bold, Mod+B', async (hand) => {
      await hand.press(`${NEW} ${DESCRIPTION}`);
      await hand.write('word');
      await hand.key('Mod+A');
      await hand.page.evaluate((selector) => document.querySelector(selector).select(), `${NEW} ${DESCRIPTION}`);
      await hand.key('Mod+B');
    }],
    ['description.italic, Mod+I', shows('Mod+I')],
    ['description.link, Mod+K', shows('Mod+K')],
    ['panel.close, Mod+Shift+W, in the dialog', shows('Mod+Shift+W')],
    ['Discard', async (hand) => { if (await hand.has('[data-base-dialog]')) await hand.press('[data-base-dialog] button', { text: 'Discard' }); await sleep(400); }],
    // With no session a window opens on its form. There only toggleArtifacts, maximize and the window keys do something.
    ['a window for the keys of a task', (hand) => hand.openTask('First')],
    ...[
      ['taskDetail.toggleBrowser', 'Mod+Shift+B'], ['taskDetail.toggleChanges', 'Mod+Shift+G'], ['taskDetail.toggleArtifacts', 'Mod+Shift+O'],
      ['taskDetail.toggleDescription', 'Mod+Shift+K'],
    ].flatMap(([id, combo]) => [[`${id}, ${combo}`, shows(combo)], [`${id} once more`, shows(combo)]]),
    ['panel.maximize, Mod+Shift+M, in the window', shows('Mod+Shift+M')],
    ['panel.maximize in the window once more', shows('Mod+Shift+M')],
    ['taskDetail.moveColumnRight, Alt+Shift+ArrowRight', shows('Alt+Shift+ArrowRight')],
    ['taskDetail.moveColumnLeft, Alt+Shift+ArrowLeft', shows('Alt+Shift+ArrowLeft')],
    ...['Left', 'Right', 'Up', 'Down'].map((side) => [`window.snap${side}, Mod+Shift+Arrow${side}`, shows(`Mod+Shift+Arrow${side}`)]),
    ['panel.closeViaHeaderClick, the middle button', async (hand) => {
      const { x } = await hand.place(TASK, { scroll: false });
      const box = await hand.page.evaluate((selector) => document.querySelector(selector).getBoundingClientRect().toJSON(), TASK);
      await hand.mouseWith('middle', { x, y: box.top + 20 });
      await sleep(600);
    }],
    ['boardManager.nextColumn, Mod+PageDown', async (hand) => { await hand.press('[data-testid="column-manager-button"]'); await sleep(800); await hand.key('Mod+PageDown'); await sleep(400); }],
    ['boardManager.prevColumn, Mod+PageUp', shows('Mod+PageUp')],
    ['dialog.dismiss, Escape', shows('Escape')],
  ],

  tab: [
    makes('Reached by key', 'And another'),
    ['Tab over the board', async (hand) => { await hand.press('[data-testid="board-search"]'); return walk('Tab', 60)(hand); }],
    ['Shift+Tab back', walk('Shift+Tab', 12)],
    ['Enter on a card', async (hand) => { await hand.tabTo('Reached by key'); await hand.key('Enter'); await sleep(700); }],
    ['Tab in its window', walk('Tab', 45)],
    ['its window closed', (hand) => hand.closeTask()],
    ['Tab in New Task', async (hand) => { await hand.newTask(''); return walk('Tab', 40)(hand); }],
    ['Shift+Tab in it', walk('Shift+Tab', 6)],
    ['it is closed', async (hand) => { await hand.press(`${NEW} input[placeholder="Task title"]`); await hand.key('Escape'); await hand.gone(NEW); }],
    ["the arrows in a card's menu", async (hand) => { await hand.menuOf('And another'); return walk('ArrowDown', 6)(hand); }],
    ['ArrowUp and Tab in it', async (hand) => [...await walk('ArrowUp', 2)(hand), ...await walk('Tab', 2)(hand)]],
    ['the menu is closed', async (hand) => { await hand.key('Escape'); await sleep(300); }],
    ['Tab in the finished tasks', async (hand) => {
      await entry('And another', 'context-archive-task')(hand);
      await sleep(1500);
      await hand.press('[data-testid="expand-completed-btn"]');
      await hand.there(FINISHED);
      return walk('Tab', 20)(hand);
    }],
    ['they are closed', async (hand) => { await hand.key('Escape'); await sleep(400); }],
  ],

  projects: [
    makes('Of the first project'),
    ['the other project', async (hand) => { await hand.key('Ctrl+Backquote'); await sleep(1500); }],
    ['a task in it', (hand) => hand.createTask('Of the other project')],
    ['made while the project changes', async (hand) => {
      await hand.newTask('Made in the change');
      // One tick: the form is sent and the other project is chosen.
      await hand.page.evaluate(() => {
        document.querySelector('[data-testid="new-task-dialog"] button[type="submit"]').click();
        [...document.querySelectorAll('[data-testid^="project-row-"]')].find((row) => row.dataset.active !== 'true').click();
      });
      await sleep(2500);
    }],
    ['a card dropped on Done while the project changes', async (hand) => {
      await hand.createTask('Done in the change');
      await hand.dragTo('Done in the change', 'Done');
      await hand.key('Ctrl+Backquote');
      await sleep(3000);
    }],
    ['back again', async (hand) => { await hand.key('Ctrl+Shift+Backquote'); await sleep(1500); }],
  ],
};
