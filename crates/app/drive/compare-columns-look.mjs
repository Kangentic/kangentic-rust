/**
 * The screens that `compare-columns.mjs look` opens in both windows, and what it reads of each. A scene's `open` presses
 * its way there from the board, and Escape brings the board back. What is read is the layout of
 * `scripts/port-trials/board-layout.js`, which the `look` example of `ui-kit` compares, and what has the keyboard.
 */
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { sleep } from '../../../scripts/port-bench/cdp.mjs';

const layoutScript = fs.readFileSync(fileURLToPath(new URL('../../../scripts/port-trials/board-layout.js', import.meta.url)), 'utf8');

const id = (name) => `[data-testid="${name}"]`;
const KEYS = {
  Escape: { key: 'Escape', code: 'Escape', keyCode: 27 },
  Tab: { key: 'Tab', code: 'Tab', keyCode: 9 },
};

/** Runs in the original once, and makes what the scenes show. No card is moved and no column starts an agent. */
export const seed = async ({ api, places }) => {
  const project = await api.projects.getCurrent();
  const work = await api.projectGroups.create({ name: 'Work' });
  await api.projects.setGroup(project.id, work.id);
  const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  for (const lane of Object.values(lanes)) await api.swimlanes.update({ id: lane, auto_spawn: lane === lanes.Testing });
  await api.swimlanes.create({
    name: 'Every field', description: 'Says what it is for', color: '#8844cc', icon: 'rocket', permission_mode: 'plan', auto_spawn: false,
    auto_command: '/code-review {{title}}', first_message_enabled: true, first_message: 'Do {{title}}', plan_exit_target_id: lanes.Executing,
    session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 3,
  });
  const always = { enabled: true, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null };
  await api.automations.replaceForColumn(lanes.Executing, [
    { ...always, name: 'Message', type: 'send_message', trigger: 'enter', config: { message: 'Look at {{title}}', mode: 'deferred' } },
    { ...always, name: 'Webhook', type: 'webhook', trigger: 'enter', enabled: false, config: { url: 'http://127.0.0.1:9/hook', method: 'PUT', headers: { 'X-One': '1' }, body: '{"task": "{{title}}"}' } },
    { ...always, name: 'Script', type: 'run_script', trigger: 'exit', config: { script: 'echo "{{title}}"', timeoutMinutes: 7 }, filter: { priorities: { with: [4], without: [] }, labels: { with: ['ship'], without: ['wait'] } } },
    { ...always, name: 'Move', type: 'move_to_column', trigger: 'turn_end', config: { targetColumn: 'Testing' }, final_line: 'Verdict: Ready*', max_runs: 3 },
    { ...always, name: 'Notice', type: 'notify', trigger: 'exit', config: { title: 'Left', body: '{{title}} has left' } },
  ]);
  await api.tasks.create({ title: 'A card on the board', description: 'With a description', swimlane_id: lanes['To Do'], labels: ['bug'], priority: 3 });
  await api.backlog.create({
    title: 'Every field of an item', description: 'Two\nlines', priority: 3, labels: ['bug', 'later', 'api', 'ship'], assignee: 'dev', dueDate: '2030-01-31',
    externalId: '42', externalSource: 'jira', externalUrl: 'https://jira.example.com/browse/ENG-42', externalRepository: 'https://jira.example.com::project::ENG',
  });
  for (const title of ['Second', 'Third']) await api.backlog.create({ title, labels: [title.toLowerCase()], priority: 1 });
  // The board file is written a moment later, and a project that opens again takes its columns from it.
  await new Promise((done) => setTimeout(done, 3000));
  await api.projects.openByPath(places.second, { name: 'The second' });
  await api.projects.openByPath(project.path);
};

/** Runs in the page: the middle of the first element of `selector` that is drawn, once it stands still. */
const placeOf = async (selector) => {
  const box = () => {
    const element = [...document.querySelectorAll(selector)].find((one) => one.getClientRects().length > 0);
    if (!element) return null;
    // A menu grows while it opens. A press before its end lands a pixel beside the middle, in one program and not in the other.
    const isMoving = document.getAnimations().some(({ playState, effect }) => playState === 'running'
      && effect?.getTiming().iterations !== Infinity && effect?.target?.contains(element));
    if (isMoving) return null;
    element.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
    const { x, y, width, height } = element.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  };
  const first = box();
  await new Promise((resolve) => { setTimeout(resolve, 80); });
  const second = box();
  return first && second && Math.hypot(first.x - second.x, first.y - second.y) < 0.5 ? second : null;
};

/** What a scene can do in a window. */
function handOf(page) {
  const find = (selector) => page.waitFor(placeOf, selector, { what: selector, timeoutMs: 6000 });
  return {
    press: async (selector) => page.click(await find(selector)),
    pressRight: async (selector) => {
      const point = await find(selector);
      await page.mouse('mouseMoved', point);
      for (const [type, buttons] of [['mousePressed', 2], ['mouseReleased', 0]]) {
        await page.send('Input.dispatchMouseEvent', { type, ...point, button: 'right', buttons, clickCount: 1 });
      }
    },
    pointAt: async (selector) => {
      await page.mouse('mouseMoved', await find(selector));
      // The time a tip takes to open.
      await sleep(900);
    },
    write: (text) => page.send('Input.insertText', { text }),
    key: (name) => page.press(KEYS[name]),
    there: find,
    numberRows: () => page.evaluate(numberRows),
  };
}

const openManager = async (hand, column) => {
  await hand.press(id('column-manager-button'));
  await hand.there(id('board-manager-dialog'));
  if (column) await hand.press(`${id('board-manager-tab')}[data-tab-name="${column}"]`);
};
const openRow = (name) => async (hand) => {
  await openManager(hand, 'Executing');
  // Every row is there, in the order they were made within their moment.
  const place = { Message: 1, Webhook: 2, Script: 3, Notice: 4, Move: 5 }[name];
  await hand.there(id('column-automation-row'));
  await hand.numberRows();
  await hand.press(`[data-look-row="${place}"]`);
  await hand.there(id('edit-automation-dialog'));
};
const backlog = (then) => async (hand) => {
  await hand.press(id('view-toggle-backlog'));
  await hand.there(id('backlog-view'));
  await then?.(hand);
};

/** Each scene is a name and the way there from the board, or from the start of the program with `isStart`. `keyboard` walks on with Tab and writes down what has the keyboard. */
export const SCENES = [
  { name: 'the first steps', isStart: true, open: (hand) => hand.there(id('onboarding-skip')), keyboard: 10, leave: (hand) => hand.press(id('onboarding-skip')) },
  { name: 'board', open: async () => {}, keyboard: 60 },
  { name: 'column header menu', open: (hand) => hand.pressRight(`[data-swimlane-name="Executing"] ${id('swimlane-header')}`) },
  { name: 'priorities', open: (hand) => hand.press(id('manage-priorities-btn')) },
  { name: 'labels', open: (hand) => hand.press(id('manage-labels-btn')) },
  { name: 'manager: all columns', open: (hand) => openManager(hand), keyboard: 25 },
  { name: 'manager: a column with rows', open: (hand) => openManager(hand, 'Executing'), keyboard: 40 },
  { name: 'manager: every field', open: (hand) => openManager(hand, 'Every field') },
  { name: 'manager: To Do', open: (hand) => openManager(hand, 'To Do') },
  { name: 'manager: Done', open: (hand) => openManager(hand, 'Done') },
  { name: 'manager: a new column', open: async (hand) => { await openManager(hand); await hand.press(id('board-manager-add-column')); } },
  { name: 'manager: a new profile', open: async (hand) => { await openManager(hand); await hand.press(id('board-manager-profile-new')); } },
  { name: 'manager: delete a column', open: async (hand) => { await openManager(hand, 'Every field'); await hand.press(id('board-manager-delete')); } },
  { name: 'manager: add an automation', open: async (hand) => { await openManager(hand, 'Executing'); await hand.press(id('column-automation-add')); } },
  { name: 'manager: first message', open: async (hand) => { await openManager(hand, 'Testing'); await hand.press(id('column-first-message-row')); } },
  { name: 'automation: message', open: openRow('Message'), keyboard: 20 },
  { name: 'automation: webhook', open: openRow('Webhook') },
  { name: 'automation: script', open: openRow('Script') },
  { name: 'automation: move', open: openRow('Move') },
  { name: 'automation: notice', open: openRow('Notice') },
  { name: 'automation: its conditions', open: async (hand) => { await openRow('Script')(hand); await hand.press(id('edit-automation-card-condition-header')); } },
  { name: 'automation: its frequency', open: async (hand) => { await openRow('Move')(hand); await hand.press(id('edit-automation-card-frequency-header')); } },
  { name: 'backlog', open: backlog(), keyboard: 40 },
  { name: 'backlog: menu of a row', open: backlog((hand) => hand.press(id('backlog-row-menu-btn'))) },
  { name: 'backlog: two picked', open: backlog(async (hand) => { await hand.press(id('backlog-select-all')); await hand.there(id('backlog-bulk-toolbar')); }) },
  { name: 'backlog: filter', open: backlog((hand) => hand.press(id('backlog-filter-btn'))) },
  { name: 'backlog: nothing found', open: backlog(async (hand) => { await hand.press(id('backlog-search')); await hand.write('no such item'); }) },
  { name: 'backlog: new item', open: backlog((hand) => hand.press(id('new-backlog-task-btn'))) },
  { name: 'backlog: import sources', open: backlog((hand) => hand.press(id('import-sources-btn'))) },
  { name: 'sidebar: menu of a project', open: (hand) => hand.pressRight('[data-testid^="project-row-"]') },
  { name: 'sidebar: menu of a group', open: (hand) => hand.pressRight('[data-testid^="project-group-"]') },
  { name: 'sidebar: menu at the bottom', open: (hand) => hand.press(id('sidebar-footer-more-button')) },
  { name: 'sidebar: nothing found', open: async (hand) => { await hand.press(id('project-sidebar-search')); await hand.write('no such project'); } },
  { name: 'rail: a tip', open: (hand) => hand.pointAt(id('settings-button')) },
  { name: 'settings: prompts', open: async (hand) => { await hand.press(id('settings-button')); await hand.press(id('settings-tab-boardPrompts')); } },
  { name: 'settings: a prompt', open: async (hand) => { await hand.press(id('settings-button')); await hand.press(id('settings-tab-boardPrompts')); await hand.press(id('board-prompt-new')); } },
];

/** The last scene, because no project is left after it. */
export const WELCOME = {
  name: 'welcome',
  open: async (hand, page) => {
    await page.evaluate(async () => {
      for (const project of await window.electronAPI.projects.list()) await window.electronAPI.projects.delete(project.id);
      setTimeout(() => location.reload(), 0);
    });
    await sleep(2500);
    await hand.there(id('welcome-open-project'));
  },
  keyboard: 15,
};

/** Runs in the page: numbers the automation rows, so that a scene can name one in any language. */
const numberRows = () => {
  document.querySelectorAll('[data-testid="column-automation-row"]').forEach((row, place) => { row.dataset.lookRow = String(place + 1); });
};

/** Runs in the page: writes one name and one version, because the port has its own of both, and takes away the elements that
 *  loaded the page, which stand elsewhere in the port. */
const evenOut = () => {
  for (const script of document.querySelectorAll('body script')) script.remove();
  const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (texts.nextNode()) {
    if (/^Kangentic( Port)?$/.test(texts.currentNode.data)) texts.currentNode.data = 'Kangentic';
    if (/^v\d+\.\d+\.\d+$/.test(texts.currentNode.data)) texts.currentNode.data = 'v0.0.0';
  }
};

/** Runs in the page: a name for what has the keyboard. */
const focused = () => {
  const active = document.activeElement;
  if (!active || active === document.body) return 'body';
  const { x, y, width, height } = active.getBoundingClientRect();
  return [active.tagName.toLowerCase(), active.dataset.testid ?? '', active.getAttribute('aria-label') ?? active.innerText?.slice(0, 40) ?? '',
    ...[x, y, width, height].map(Math.round)].join(' | ');
};

/** The layout of everything the page shows, once it does not change any more. */
async function readLook(page) {
  let last = '';
  let lastStill = '';
  let quiet = 0;
  for (let turn = 0; turn < 20 && quiet < 3; turn += 1) {
    await page.evaluate(evenOut);
    const { result, exceptionDetails } = await page.send('Runtime.evaluate', { expression: `window.layoutRoot = 'body'; ${layoutScript}`, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    // The dashes of a link that waits run all the time, in both. They count for whether the page stands still, and nowhere else.
    const still = result.value.replaceAll(/"stroke-dashoffset":"[^"]*"/g, '');
    quiet = still === lastStill ? quiet + 1 : 0;
    [last, lastStill] = [result.value, still];
    await sleep(250);
  }
  if (quiet < 3) throw new Error('the page never stood still');
  return last;
}

/** Closes what a scene opened, and shows the board. */
async function calm(page, hand) {
  await page.mouse('mouseMoved', { x: 2, y: 2 });
  for (let turn = 0; turn < 6; turn += 1) {
    const isOpen = await page.evaluate(() => [...document.querySelectorAll('[data-base-dialog], [data-dismissable-layer], [data-testid="settings-panel"], [role="dialog"]')].some((one) => one.getClientRects().length > 0));
    if (!isOpen) break;
    await hand.key('Escape');
    await sleep(250);
  }
  // A search keeps its words. A page that is loaded again has none, and shows the board.
  await page.evaluate(() => { setTimeout(() => location.reload(), 0); });
  await sleep(300);
  await page.evaluateWhenReady(() => document.querySelectorAll('[data-swimlane-name]').length > 0);
  await sleep(300);
}

/** Plays every scene in one window, and answers the look and the way of the keyboard for each. */
export async function readScenes(page, scenes, size, prepare) {
  await page.send('Emulation.setDeviceMetricsOverride', { ...size, deviceScaleFactor: 1, mobile: false });
  const seen = {};
  for (const scene of scenes) {
    if (!scene.isStart) await calm(page, handOf(page));
    await prepare?.(page);
    const hand = handOf(page);
    const found = seen[scene.name] = { keyboard: [] };
    try {
      await scene.open(hand, page);
      // The port starts no WSL outside its container, so it lists none.
      await page.evaluate(() => { for (const option of document.querySelectorAll('option')) if (option.text.startsWith('WSL: ')) option.remove(); });
      found.look = await readLook(page);
      found.words = await page.evaluate(() => {
        // What a chart measured last, far above the page.
        const measured = document.getElementById('recharts_measurement_span');
        if (measured) measured.style.display = 'none';
        const words = document.body.innerText.split('\n').map((line) => line.trim()).filter(Boolean);
        if (measured) measured.style.display = '';
        return words;
      });
      for (let turn = 0; turn < (scene.keyboard ?? 0); turn += 1) {
        await hand.key('Tab');
        found.keyboard.push(await page.evaluate(focused));
      }
    } catch (error) {
      found.failed = error.message;
    }
    const { data } = await page.send('Page.captureScreenshot', { format: 'png' });
    found.picture = Buffer.from(data, 'base64');
    if (!found.failed) await scene.leave?.(hand);
  }
  return seen;
}
