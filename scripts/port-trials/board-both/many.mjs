/**
 * What board-both.mjs does beyond the specs: a board of 500 cards with 100 finished ones, a move while the core is busy, and
 * two windows of the port on one board.
 */
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from '../../port-bench/cdp.mjs';

const FINISHED = '[data-testid="completed-tasks-dialog"]';
const TASK = '[data-testid="task-detail-dialog"]';
const lane = (name) => `[data-swimlane-name="${name}"]`;
/** To Do gets 100 more, which `finishSome` makes finished ones. */
const SHARES = { 'To Do': 260, Executing: 100, 'Code Review': 80, Testing: 40, Merge: 20 };

/** Makes the 500 cards, through the bridge of the original. */
export async function fillMany(page) {
  await page.evaluate(async (shares) => {
    const bridge = window.electronAPI;
    const lanes = Object.fromEntries((await bridge.swimlanes.list()).map((one) => [one.name, one.id]));
    for (const [name, count] of Object.entries(shares)) {
      for (let number = 1; number <= count; number += 1) {
        await bridge.tasks.create({
          title: `${name} ${number}`, description: number % 3 ? 'A line of text, as a card has.' : '', swimlane_id: lanes[name], useWorktree: false,
          priority: number % 5, labels: number % 4 ? [] : ['bug'],
        });
      }
    }
  }, SHARES);
}

export function finishSome(data) {
  for (const name of fs.readdirSync(path.join(data, 'projects')).filter((one) => one.endsWith('.db'))) {
    const database = new DatabaseSync(path.join(data, 'projects', name));
    try {
      database.exec(`UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE name = 'Done'), archived_at = strftime('2026-01-05T10:%M:%S.000Z', rowid, 'unixepoch')
        WHERE title LIKE 'To Do %' AND CAST(substr(title, 7) AS INTEGER) > 160`);
    } finally {
      database.close();
    }
  }
}

const count = (page, name) => page.evaluate((wanted) => document.querySelectorAll(`[data-swimlane-name="${wanted}"] [data-task-id]`).length, name);

/** The cards are where they belong when the last of what was asked has come. */
const waitForCount = (page, name, wanted) => page.waitFor(
  ({ name: column, wanted: number }) => document.querySelectorAll(`[data-swimlane-name="${column}"] [data-task-id]`).length === number,
  { name, wanted }, { what: `${wanted} cards in ${name}`, timeoutMs: 40_000 },
);

export const MANY = [
  ['the cards of each column', (hand) => hand.page.evaluate(() => [...document.querySelectorAll('[data-swimlane-name]')].map((one) => [one.dataset.swimlaneName, one.querySelectorAll('[data-task-id]').length]))],
  ['the last card of the longest column', async (hand) => { await hand.place(await hand.cardSelector('To Do 160')); await sleep(400); }],
  ['a card dragged from there', async (hand) => { await hand.drag('To Do 160', `${lane('Executing')} [data-swimlane-task-list]`); await hand.inColumn('To Do 160', 'Executing'); }],
  ['a search', async (hand) => { await hand.press('[data-testid="board-search"]'); await hand.write('Testing 3'); await sleep(600); }],
  ['no search', async (hand) => { await hand.press('[data-testid="board-search-clear"]'); await sleep(600); }],
  ['a new card', (hand) => hand.createTask('The newest one')],
  ['a window over it', async (hand) => { await hand.openTask('Merge 20'); await hand.closeTask(); }],
  ['100 tasks restored, and a move right after', async (hand) => {
    const before = await count(hand.page, 'Testing');
    await hand.press('[data-testid="expand-completed-btn"]');
    await hand.there(FINISHED);
    await hand.press('[data-testid="select-all-checkbox"]');
    await hand.press('[data-testid="bulk-restore-btn"]');
    await sleep(300);
    await hand.pressNamed('[data-testid="restore-popover"]', 'Testing');
    if (await hand.has(FINISHED)) await hand.key('Escape');
    await hand.gone(FINISHED);
    // Executing is not touched by the restore, so its order says whether the move was kept.
    await hand.drag('Code Review 1', await hand.cardSelector('Executing 1'));
    await hand.inColumn('Code Review 1', 'Executing');
    await waitForCount(hand.page, 'Testing', before + 100);
  }],
  ['a move behind 300 changes that have no answer yet', async (hand, run) => {
    await run.giveBridge();
    const to = await hand.drag('Code Review 2', await hand.cardSelector('Executing 2'), { letGo: false });
    await hand.page.evaluate(() => {
      const ids = [...document.querySelectorAll('[data-swimlane-name="Merge"] [data-task-id]')].map((card) => card.dataset.taskId);
      window.__waiting = null;
      // The window hears the button before the board does, so all of them are asked before the move is.
      addEventListener('pointerup', () => {
        window.__waiting = 300;
        const answered = () => { window.__waiting -= 1; };
        for (let turn = 0; turn < 300; turn += 1) {
          window.electronAPI.tasks.update({ id: ids[turn % ids.length], description: `Change ${turn}` }).then(answered, answered);
        }
      }, { once: true, capture: true });
    });
    await hand.page.mouse('mouseReleased', to);
    await hand.inColumn('Code Review 2', 'Executing');
    await hand.page.waitFor(() => window.__waiting === 0, undefined, { what: 'every answer', timeoutMs: 40_000 });
  }],
];

/**
 * Two windows of the port on one home, which has one core. The original never shows a board twice: its second start brings
 * the first window to the front, and it sends changes to that window only. So a window here is loaded again before it is asked
 * what the other one did, and what counts is that nothing is lost or there twice.
 */
export async function twoWindows({ first, second, say }) {
  const one = first.hand;
  const two = second.hand;
  const found = [];
  const again = async (run) => {
    await run.page.send('Page.reload');
    await sleep(1500);
    await run.page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length > 0, undefined, { what: 'the board again' });
    await sleep(1500);
  };
  const board = (hand) => hand.page.evaluate(() => [...document.querySelectorAll('[data-swimlane-name]')]
    .map((lane) => [lane.dataset.swimlaneName, ...[...lane.querySelectorAll('[data-task-id]')].map((card) => card.innerText.split('\n')[0].trim())].join('|')).join(' / '));
  const check = async (what, work) => {
    try {
      const said = await work();
      found.push(`holds: ${what}${said ? ` (${said})` : ''}`);
    } catch (error) {
      found.push(`FAILS: ${what}: ${error.message}`);
      for (const run of [first, second]) await run.picture(`${found.length}-failed`).catch(() => {});
    }
    say(`   ${found.at(-1)}`);
  };
  await check('a card made in each at the same moment', async () => {
    await Promise.all([one.createTask('From the first'), two.createTask('From the second')]);
    await Promise.all([again(first), again(second)]);
    for (const hand of [one, two]) {
      await hand.inColumn('From the first', 'To Do');
      await hand.inColumn('From the second', 'To Do');
    }
  });
  await check('a move in one shows in the other at once', async () => {
    await one.dragTo('From the first', 'Executing');
    await two.inColumn('From the first', 'Executing');
  });
  await check('one card dragged in both at the same moment ends in one column', async () => {
    await Promise.all([one.dragTo('From the second', 'Planning'), two.dragTo('From the second', 'Executing')]);
    await sleep(3000);
    await Promise.all([again(first), again(second)]);
    const boards = await Promise.all([board(one), board(two)]);
    if (boards[0] !== boards[1]) throw new Error(`the windows show ${boards.join(' and ')}`);
    if (boards[0].split('From the second').length !== 2) throw new Error(`the card is not there once: ${boards[0]}`);
    return boards[0];
  });
  return found;
}
