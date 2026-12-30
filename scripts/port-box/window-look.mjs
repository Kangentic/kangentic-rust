// Each screen of the port in its real window beside the same one of Electron 0.74.0, on the same screen with the same board.
//
//   node scripts/port-box/window-look.mjs <the port's program> <a folder for pictures>
//
// window.mjs starts it, in the container only. It judges nothing: it leaves one picture for each screen, Electron on the
// left and the port on the right, and says how much of each differs, the most first. A person looks at them.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { buildEnvironment, SCREEN } from '../port-bench/programs.mjs';
import { DRAG_LANES } from '../port-bench/seed.mjs';
import { boardOf, openPrograms, originOf, x } from './three-programs.mjs';

const output = path.resolve(process.argv[3]);
fs.mkdirSync(output, { recursive: true });
const { work, seeded, programs, freshHome } = await openPrograms({ root: process.cwd(), executable: path.resolve(process.argv[2]), output, cards: 100 });

const RAIL = ['agent-monitor-button', 'knowledge-graph-button', 'usage-stats-button', 'app-rail-workflows', 'announcements-button'];
const TABS = '[data-testid="settings-tab-list"] button';

async function shoot(name) {
  const home = freshHome(name, 1);
  const log = fs.openSync(path.join(output, `${name}.log`), 'a');
  const running = await programs[name](home, buildEnvironment(home), log);
  const { page } = running;
  const taken = [];
  try {
    await boardOf(running, seeded.count);
    await sleep(4000);
    const origin = await originOf(page);
    const size = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
    console.log(`${name}: a page of ${size.width} x ${size.height} at ${origin.x}, ${origin.y}`);
    // The heights of one card's lines, which add up over a column.
    console.log(`${name}: a card's boxes: ${await page.evaluate(() => {
      const card = document.querySelector('[data-task-id]');
      return [card, ...card.querySelectorAll('*')].filter((element) => !element.closest('svg'))
        .map((element) => `${Math.round(element.getBoundingClientRect().height * 100) / 100}/${getComputedStyle(element).lineHeight}`).join(' ');
    })}`);
    const picture = async (what) => {
      // In the status bar, away from what shows a tip and from the edge, which belongs to the window and not to the page.
      x('mousemove', origin.x + size.width / 2, origin.y + size.height - 14);
      await sleep(900);
      const file = path.join(output, `${name}-${what}.png`);
      spawnSync('import', ['-window', 'root', '-crop', `${size.width}x${size.height}+${origin.x}+${origin.y}`, '+repage', file]);
      taken.push(what);
    };
    const press = (selector) => page.waitFor((wanted) => {
      const element = document.querySelector(wanted);
      element?.click();
      return Boolean(element);
    }, selector, { what: selector });
    const attempt = async (what, steps) => {
      try {
        await steps();
        await picture(what);
      } catch (error) {
        console.log(`${name}, ${what}: ${error.message.split('\n')[0]}`);
      }
    };

    await attempt('board', async () => undefined);
    await attempt('new-task', () => press('[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]'));
    x('key', 'Escape');
    await sleep(400);
    await attempt('task', () => press(SCREEN.cardOf(seeded.cards[DRAG_LANES[0]][1])));
    await press('[data-testid="task-detail-close"]').catch(() => undefined);
    await sleep(400);
    await attempt('search', async () => { x('key', 'ctrl+shift+f'); });
    x('key', 'Escape');
    await sleep(400);
    await attempt('backlog', () => press('[data-testid="view-toggle-backlog"]'));
    await press('[data-testid="view-toggle-board"]');
    for (const button of RAIL) await attempt(button, () => press(`[data-testid="${button}"]`));
    await attempt('settings', () => press('[data-testid="settings-button"]'));
    const tabs = await page.evaluate((wanted) => document.querySelectorAll(wanted).length, TABS);
    for (let index = 0; index < tabs; index += 1) {
      await attempt(`settings-${String(index).padStart(2, '0')}`, () => page.evaluate(({ wanted, at }) => { document.querySelectorAll(wanted)[at].click(); }, { wanted: TABS, at: index }));
    }
    x('key', 'Escape');
    await press('[data-testid="app-rail-projects"]');
    await attempt('board-light', () => page.evaluate(() => { document.documentElement.classList.add('theme-light'); }));
  } finally {
    await running.close();
    fs.closeSync(log);
  }
  return taken;
}

const [original, port] = [await shoot('electron'), await shoot('port')];
const rows = [];
for (const what of original.filter((one) => port.includes(one))) {
  const [left, right] = ['electron', 'port'].map((name) => path.join(output, `${name}-${what}.png`));
  // Letters are drawn by another library, so a shade is no difference.
  const { stderr } = spawnSync('compare', ['-metric', 'AE', '-fuzz', '25%', left, right, 'null:'], { encoding: 'utf8' });
  spawnSync('convert', [left, right, '+append', path.join(output, `both-${what}.png`)]);
  for (const file of [left, right]) fs.rmSync(file);
  rows.push({ what, pixels: Number.parseFloat(stderr) });
}
rows.sort((one, other) => other.pixels - one.pixels);
for (const { what, pixels } of rows) console.log(`${(pixels / 16_000).toFixed(2)}% of ${what} differs`);
for (const what of [...original, ...port].filter((one) => !(original.includes(one) && port.includes(one)))) {
  console.log(`FAILED  only one of the two showed ${what}`);
  process.exitCode = 1;
}
fs.rmSync(work, { recursive: true, force: true });
