// Walks through the finished program beside agents at work, and fails on any error of its page. For the program that
// ships: the screen specs play a page of their own build, and the program holds another one.
//
//   cargo run -p kangentic-app -- screens --small
//   cargo build --profile ship -p kangentic-app
//   cargo build --release -p kangentic-pty-host --example host_replay
//   node scripts/port-bench/walk.mjs --program port:<exe> --host <exe> --template <folder>
//
//   --program <p>      port:<exe>
//   --host <exe>       the played terminal host. No agent starts (`played-host.mjs`)
//   --template <dir>   the seeded home, as in played.mjs
//   --agents <list>    agents at work in each walk (default 1,4,20)
//   --out <folder>     where walk.json, the program's log and a picture of a failure go
//
// Each walk has a start of its own. It opens and closes a running task, a task without an agent, the changes of one, the Command
// Terminal, a finished task's conversation, each tab of the settings and each page of the rail. A panic, an error in the
// console, one that nobody caught, a page that is gone and a crash record each fail it, with the step it came in.
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { findTask, RAIL_PAGES, SETTINGS_TABS } from '../port-actions/actions.mjs';
import { clickOn, ESCAPE, installClock, timeClick, waitUntilShown } from '../port-actions/press.mjs';
import { addConversations, LAST_WORDS } from '../port-actions/seed.mjs';
import { sleep } from './cdp.mjs';
import { format, median } from './numbers.mjs';
import { waitForBoard } from './page-probes.mjs';
import { inPlayedWindow, preparePlayed } from './played-window.mjs';

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    host: { type: 'string' },
    template: { type: 'string' },
    agents: { type: 'string', default: '1,4,20' },
    out: { type: 'string' },
  },
});

const id = (name) => `[data-testid="${name}"]`;
const TASK_WINDOW = id('task-detail-dialog');
const PANEL = id('command-terminal-panel');
const TURNS = 60;
/** What an error needs to get from the page to here. */
const LATE_MS = 400;

/** Hears every error of a page, from its first line on. `take` gives those since the last time. */
async function listen(page) {
  let errors = [];
  page.socket.on('message', (data) => {
    const { method, params } = JSON.parse(data.toString());
    if (method === 'Runtime.exceptionThrown') errors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    if (method === 'Runtime.consoleAPICalled' && ['error', 'assert'].includes(params.type)) {
      errors.push(params.args.map((value) => value.value ?? value.description ?? value.type).join(' '));
    }
    if (method === 'Log.entryAdded' && params.entry.level === 'error') errors.push(`${params.entry.text} ${params.entry.url ?? ''}`.trim());
    if (method === 'Inspector.targetCrashed') errors.push('the page is gone');
  });
  await page.send('Runtime.enable');
  await page.send('Log.enable');
  return () => {
    const taken = errors;
    errors = [];
    return taken;
  };
}

/** The records of crashes the core has written into this home. */
function crashRecords(home) {
  return fs.readdirSync(home, { recursive: true }).map(String)
    .filter((file) => path.basename(path.dirname(file)) === 'crashes' && fs.statSync(path.join(home, file)).isFile());
}

/** What the program has written into its log. The walks share one. */
const logged = (logFile) => (fs.existsSync(logFile) ? fs.readFileSync(logFile, 'utf8') : '');

/** Runs in the page: finishes the task, as a drag to Done does. */
async function finish(taskId) {
  const ask = async (name, params) => JSON.parse(await window.__TAURI__.core.invoke('core_request', { name, params: JSON.stringify(params) }));
  const done = (await ask('swimlane:list', {})).find(({ name }) => name === 'Done');
  await ask('task:move', { input: { taskId, targetSwimlaneId: done.id, targetPosition: 0 } });
}

/** The steps of one walk. Each opens something and closes it again, and gives the time until it showed. */
function stepsOf({ page, program, taskIds, finished }) {
  const close = async () => {
    await clickOn(page, `${TASK_WINDOW} ${id('task-detail-close')}`);
    await waitUntilShown(page, { gone: [TASK_WINDOW] });
  };
  const running = `[data-swimlane-name] [data-task-id="${taskIds[0]}"]`;
  const { diffMark, diffLine } = program.screen;
  const settings = SETTINGS_TABS.map((tab) => [`settings, ${tab}`, async () => {
    await page.evaluate((content) => {
      for (const child of document.querySelector(content).children) child.setAttribute('data-walk-old', '');
    }, id('settings-content'));
    return timeClick(page, id(`settings-tab-${tab}`), { gone: [`${id('settings-content')} > [data-walk-old]`], present: [`${id('settings-content')} > *`] });
  }]);
  return [
    ...['a running task', 'a running task again'].map((name) => [name, async () => {
      const time = await timeClick(page, running, { present: [`${TASK_WINDOW} canvas`] });
      await close();
      return time;
    }]),
    ['a task without an agent, its form', async () => {
      const time = await timeClick(page, `[data-swimlane-name] [data-task-id="${taskIds.at(-1)}"]`, { present: [TASK_WINDOW, id('task-detail-edit-scroll')] });
      await close();
      return time;
    }],
    ['the changes of a task', async () => {
      await clickOn(page, await findTask({ page, program }, 'Executing card 20:'));
      await waitUntilShown(page, { present: [TASK_WINDOW, id('changes-toggle')] });
      const time = await timeClick(page, id('changes-toggle'), { present: [diffMark, diffLine], gone: ['[data-diff-veil="on"]'] });
      await close();
      return time;
    }],
    ['the Command Terminal', async () => {
      const time = await timeClick(page, id('board-command-terminal'), { present: [PANEL] });
      await clickOn(page, id('command-terminal-panel-hide'));
      await waitUntilShown(page, { gone: [PANEL] });
      return time;
    }],
    ['a finished task and its conversation', async () => {
      await clickOn(page, `[data-swimlane-name="Done"] [data-task-id="${finished}"]`);
      await waitUntilShown(page, { present: [id('completed-task-view')] });
      const time = await timeClick(page, '[role="tab"][id*="conversation"]', { text: [{ selector: id('conversation-view'), has: LAST_WORDS }] });
      await close();
      return time;
    }],
    ['the settings', async () => {
      const time = await timeClick(page, id('settings-button'), { present: [id('settings-tab-list'), `${id('settings-content')} *`] });
      // The panel opens on a tab, so another one is there first when that tab gets its turn.
      await clickOn(page, id('settings-tab-developer'));
      return time;
    }],
    ...settings,
    ['the settings close', async () => {
      await page.press(ESCAPE);
      await waitUntilShown(page, { gone: [id('settings-tab-list')] });
    }],
    ...RAIL_PAGES.map(({ name, button, shown }) => [`the rail, ${name}`, async () => {
      const time = await timeClick(page, id(button), shown);
      await clickOn(page, id('app-rail-projects'));
      await waitUntilShown(page, { gone: shown.present });
      return time;
    }]),
  ];
}

/** One start of the program with this many agents at work. Gives the times, and what went wrong in which step. */
async function walk({ program, home, seeded, logFile, agents }) {
  const finished = seeded.cards.Merge[0];
  addConversations(home, seeded.projectId, [{ taskId: finished, turns: TURNS, topic: 'the large file', lastWords: LAST_WORDS }]);
  const failures = [];
  const times = {};
  const before = logged(logFile).length;
  let take = () => [];
  const watch = async (page) => {
    take = await listen(page);
    await page.evaluateWhenReady(waitForBoard, { card: program.screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    // The page hears nothing of it, as of any move it did not make. It is loaded again before the steps.
    await page.evaluate(finish, finished);
  };
  const opened = { program, home, seeded, hostProgram: options.host, logFile, watch };
  await inPlayedWindow(opened, async ({ page, startAgents, taskIds, timeKeys }) => {
    const note = (step) => { for (const error of take()) failures.push({ step, error }); };
    note('the start');
    await page.evaluate(installClock, { holdMs: 0 });
    await startAgents(agents);
    await sleep(3000);
    note('the agents start');
    for (const [step, run] of stepsOf({ page, program, taskIds, finished })) {
      let stops;
      try {
        const time = await run();
        if (time) times[step] = time.value;
      } catch (error) {
        stops = error;
      }
      await sleep(LATE_MS);
      note(step);
      if (stops) {
        failures.push({ step, error: stops.message });
        try {
          const { data } = await page.send('Page.captureScreenshot', { format: 'png' });
          fs.writeFileSync(path.join(path.dirname(logFile), `walk-${agents}.png`), Buffer.from(data, 'base64'));
        } catch (error) {
          // A page that is gone gives no picture, and what went wrong before is still told.
          failures.push({ step: 'the picture', error: error.message });
        }
        // What is still open would stop every step after it.
        return;
      }
    }
    try {
      times['a key'] = median((await timeKeys()).times);
    } catch (error) {
      failures.push({ step: 'typing', error: error.message });
    }
    await sleep(LATE_MS);
    note('typing');
  });
  // The window and the core have ended, so all that they had to say is written.
  for (const file of crashRecords(home)) failures.push({ step: 'a crash record', error: file });
  for (const line of logged(logFile).slice(before).split('\n')) {
    if (line.includes('panicked at')) failures.push({ step: 'a panic', error: line.trim() });
  }
  return { agents, times, failures };
}

async function main() {
  if (!options.host) throw new Error('--host names the played terminal host');
  const { programs, seeded, out, logFile, freshHome, clear } = await preparePlayed(options);
  if (programs.length !== 1) throw new Error('A walk takes one program');
  const walks = [];
  for (const agents of options.agents.split(',').map(Number)) {
    const result = await walk({ program: programs[0], home: freshHome(), seeded, logFile, agents });
    walks.push(result);
    const tabs = Object.entries(result.times).filter(([step]) => step.startsWith('settings, ')).map(([, time]) => time);
    console.log(`${agents} agents: ${Object.keys(result.times).length} steps, ${result.failures.length} errors`);
    for (const [step, time] of Object.entries(result.times).filter(([name]) => !name.startsWith('settings, '))) console.log(`  ${step}: ${format(time)} ms`);
    if (tabs.length > 0) console.log(`  a tab of the settings, in the middle: ${format(median(tabs))} ms`);
    for (const { step, error } of result.failures) console.log(`  FAILED in ${step}: ${error}`);
  }
  fs.writeFileSync(path.join(out, 'walk.json'), JSON.stringify(walks, null, 2));
  clear();
  const failed = walks.reduce((sum, { failures }) => sum + failures.length, 0);
  console.log(failed === 0 ? '\nWalk: passed' : `\nWalk: ${failed} errors, see ${out}`);
  if (failed > 0) process.exitCode = 1;
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
