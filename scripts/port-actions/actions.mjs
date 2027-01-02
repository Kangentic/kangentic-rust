/**
 * The actions of `scripts/port-actions.mjs`. Each one stands for a row of `rows.json`,
 * and gives one or more numbers.
 *
 * Both programs get the same data, the same real mouse and keys, and the same condition for "it shows". The
 * port copies the screens of 0.74.0 with their test ids, so one selector finds the thing in both.
 */
import { sleep } from '../port-bench/cdp.mjs';
import { drawsAtFullRate, droppedShare, median, summarizeFrames } from '../port-bench/numbers.mjs';
import { framesBetween, pageNow, startFrameLog, stopFrameLog } from '../port-bench/page-probes.mjs';
import { CHANGED_TEXT, SEARCH_WORD } from '../port-bench/seed.mjs';
import { clickOn, ESCAPE, findPlace, installClock, shows, timeClick, timeKey, waitUntilShown } from './press.mjs';
import { costParts, watchCost } from './running-cost.mjs';
import { conversationsIndexed, LAST_WORDS, LONG_LANE } from './seed.mjs';
import { timeTool } from './tool-calls.mjs';

const id = (name) => `[data-testid="${name}"]`;
const cardOf = (taskId) => `[data-swimlane-name] [data-task-id="${taskId}"]`;

const TASK_WINDOW = id('task-detail-dialog');
const CLOSE_TASK = id('task-detail-close');
const CARD = '[data-swimlane-name] [data-task-id]';
const DIFF = id('diff-editor-area');
const NEW_TASK = '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]';
const NEW_TASK_DIALOG = id('new-task-dialog');
const PANEL_KEY = { key: 'P', code: 'KeyP', keyCode: 80, modifiers: 2 | 8 };
export const SETTINGS_TABS = [
  'general', 'theme', 'agent', 'git', 'browser', 'shortcuts', 'boardPrompts', 'accounts', 'board', 'task', 'changes',
  'terminal', 'behavior', 'performance', 'hotkeys', 'notifications', 'language', 'workflows', 'dictation',
  'knowledgeGraph', 'mcpServer', 'browserAutomation', 'artifacts', 'mobile', 'ssh', 'privacy', 'developer',
];

/**
 * Each page of the rail: its button and what the page draws. Three of them show a frame first and read what goes
 * into it after, so they end at what they hold and not at the page.
 */
export const RAIL_PAGES = [
  { name: 'Agents', button: 'agent-monitor-button', shown: { present: [id('monitor-scroll')] } },
  { name: 'Graph', button: 'knowledge-graph-button', shown: { present: [id('knowledge-graph-body')] } },
  { name: 'Usage', button: 'usage-stats-button', shown: { present: [id('stats-page')], text: [{ selector: id('stats-page'), has: 'About these numbers' }] } },
  { name: 'Workflows', button: 'app-rail-workflows', shown: { present: [id('workflows-list')], gone: [id('workflows-loading')] } },
  { name: 'Updates', button: 'update-available-button', shown: { present: [id('updates-page'), id('updates-header')] } },
  { name: 'News', button: 'announcements-button', shown: { present: [id('announcements-page'), id('announcements-header')] } },
];

/** The pages somebody may open first after a start. */
const FIRST_PAGES = ['Agents', 'Graph', 'Usage'];

const SCROLL_MS = 2500;
const WHEEL_EVERY_MS = 16;
const WHEEL_STEP = 120;

async function closeWindow(page) {
  await clickOn(page, CLOSE_TASK);
  await waitUntilShown(page, { gone: [TASK_WINDOW] });
  await sleep(300);
}

/** Record the middle of some times, and when the page last changed after such a press. */
function recordTimes(record, name, times) {
  record(name, 'action', median(times.map((time) => time.value)), { settledMs: median(times.map((time) => time.settledMs)) });
}

const TASK_SHOWN = { present: [TASK_WINDOW, id('changes-toggle')] };
const PANEL_SHOWN = { present: [id('command-terminal-panel'), id('command-terminal-start-new')] };
const FORM_SHOWN = { present: [TASK_WINDOW, id('task-detail-edit-scroll'), id('task-description')] };

/** Look a task up in Quick Find, and give the selector of its result. */
export async function findTask({ page, program }, title) {
  const { searchKey, searchInput, searchResult: result } = program.screen;
  await page.press(searchKey);
  await findPlace(page, searchInput);
  await page.send('Input.insertText', { text: title });
  await waitUntilShown(page, { text: [{ selector: result, has: title }] });
  await sleep(500);
  await page.evaluate(({ selector, has }) => {
    document.querySelector('[data-actions-found]')?.removeAttribute('data-actions-found');
    [...document.querySelectorAll(selector)].find((one) => one.textContent.includes(has)).setAttribute('data-actions-found', '');
  }, { selector: result, has: title });
  return '[data-actions-found]';
}

async function openTask(context) {
  const { page, record, seeded, note } = context;
  const { cards } = seeded.projects.bench;
  // A card with no session opens on its form. From Quick Find the same task opens on its window.
  const cases = [
    {
      name: 'Open a task from its card (its form)',
      find: (index) => cardOf(cards['To Do'].at(-1 - index)),
      shown: FORM_SHOWN,
    },
    { name: 'Open a task from Quick Find (its window)', find: (index) => findTask(context, `Executing card ${12 + index}:`), shown: TASK_SHOWN },
    // The badge on its Changes button comes last, because it waits for git.
    {
      name: 'Open a task from Quick Find, until its changes badge',
      find: (index) => findTask(context, `Executing card ${16 + index}:`),
      shown: { present: [...TASK_SHOWN.present, id('changes-toggle-badge')] },
      isOpenedBefore: true,
    },
  ];
  for (const { name, find, shown, isOpenedBefore = false } of cases) {
    const again = [];
    // Another card each time, as somebody who looks through the board does.
    for (let index = 0; index < 4; index += 1) {
      const time = await timeClick(page, await find(index), shown);
      note(`${name} ${index}`, time);
      if (index === 0 && !isOpenedBefore) recordTimes(record, `${name}, the first`, [time]);
      else again.push(time);
      await closeWindow(page);
    }
    recordTimes(record, `${name}, again`, again);
  }
}

export async function goToProject(page, project) {
  await clickOn(page, id(`project-row-${project.id}`));
  await waitUntilShown(page, boardOf(project));
  await sleep(500);
}

const boardOf = (project) => ({
  present: [`${id(`project-row-${project.id}`)}[data-active="true"]`, cardOf(Object.values(project.cards)[0].at(-1))],
  least: [{ selector: CARD, count: project.count }],
});

/** The new board as far as the window shows it. The cards below can be missing still. */
const screenOf = (project) => ({ present: [`${id(`project-row-${project.id}`)}[data-active="true"]`, cardOf(Object.values(project.cards)[0][0])] });

async function changeProject({ page, record, seeded, note }) {
  const { bench, large } = seeded.projects;
  const times = { 'to 500 tasks': [], 'to 100 tasks': [] };
  const screens = { 'to 500 tasks': [], 'to 100 tasks': [] };
  for (let round = 0; round < 4; round += 1) {
    for (const [name, project] of [['to 500 tasks', large], ['to 100 tasks', bench]]) {
      const time = await timeClick(page, id(`project-row-${project.id}`), boardOf(project), undefined, screenOf(project));
      note(`${name} ${round}`, time);
      const screen = { ...time, value: time.soonerMs ?? time.value };
      if (round === 0) recordTimes(record, `Change the project ${name}, the first`, [time]);
      else times[name].push(time);
      if (round === 0) recordTimes(record, `The cards in the window ${name}, the first`, [screen]);
      else screens[name].push(screen);
      await sleep(500);
    }
  }
  for (const [name, again] of Object.entries(times)) recordTimes(record, `Change the project ${name}, again`, again);
  for (const [name, again] of Object.entries(screens)) recordTimes(record, `The cards in the window ${name}, again`, again);
}

async function railPages({ page, record, note }) {
  for (const round of ['the first', 'again']) {
    for (const { name, button, shown } of RAIL_PAGES) {
      const time = await timeClick(page, id(button), shown);
      note(`${name}, ${round}`, time);
      recordTimes(record, `Rail page ${name}, ${round}`, [time]);
      const back = await timeClick(page, id('app-rail-projects'), { gone: shown.present });
      if (name === RAIL_PAGES[0].name) recordTimes(record, `Back to the board, ${round}`, [back]);
    }
  }
}

async function settingsAndNewTask({ page, record, note }) {
  const dialog = NEW_TASK_DIALOG;
  for (const round of ['the first', 'again']) {
    const time = await timeClick(page, NEW_TASK, { present: [dialog, `${dialog} button[type="submit"]`] });
    note(`New Task, ${round}`, time);
    recordTimes(record, `New Task dialog, ${round}`, [time]);
    await page.press(ESCAPE);
    await waitUntilShown(page, { gone: [dialog] });
    await sleep(300);
  }
  for (const round of ['the first', 'again']) {
    const time = await timeClick(page, id('settings-button'), { present: [id('settings-tab-list'), `${id('settings-content')} *`] });
    note(`Settings, ${round}`, time);
    recordTimes(record, `Open the settings, ${round}`, [time]);
    // The panel opens on a tab, so that one is left first.
    await clickOn(page, id('settings-tab-theme'));
    await sleep(500);
    for (const tab of SETTINGS_TABS.filter((one) => one !== 'theme').concat('theme')) {
      const button = id(`settings-tab-${tab}`);
      await page.evaluate(({ content }) => {
        for (const child of document.querySelector(content).children) child.setAttribute('data-actions-old', '');
      }, { content: id('settings-content') });
      const opened = await timeClick(page, button, { gone: [`${id('settings-content')} > [data-actions-old]`], present: [`${id('settings-content')} > *`] });
      note(`tab ${tab}, ${round}`, opened);
      recordTimes(record, `Settings tab ${tab}, ${round}`, [opened]);
    }
    await page.press(ESCAPE);
    await waitUntilShown(page, { gone: [id('settings-tab-list')] });
    await sleep(300);
  }
}

async function quickFind(context) {
  const { page, program, record, note } = context;
  const times = [];
  for (let round = 0; round < 5; round += 1) {
    const time = await timeSearch(context);
    note(`search ${round}`, time);
    if (round > 0) times.push(time);
    await page.press(ESCAPE);
    await waitUntilShown(page, { gone: [program.screen.searchInput] });
    await sleep(300);
  }
  recordTimes(record, 'Quick Find, from the last key until the result', times);
}

/** Type a word that finds nothing, then the key that makes it the word with one result. */
async function timeSearch({ page, program }) {
  const { screen } = program;
  await page.press(screen.searchKey);
  await findPlace(page, screen.searchInput);
  await sleep(300);
  await page.type(`q${SEARCH_WORD}`);
  await waitUntilShown(page, { gone: [screen.searchResult] });
  await sleep(600);
  await page.press({ key: 'Home', code: 'Home', keyCode: 36 });
  return timeKey(page, { key: 'Delete', code: 'Delete', keyCode: 46 }, { present: [screen.searchResult], text: [{ selector: screen.searchResult, has: 'Merge card 1:' }] });
}

async function openDiff(context) {
  const { page, program } = context;
  await clickOn(page, await findTask(context, 'Executing card 20:'));
  await waitUntilShown(page, TASK_SHOWN);
  await sleep(500);
  return timeClick(page, program.screen.changesButton, {
    present: [program.screen.diffMark],
    text: [{ selector: program.screen.diffLine, has: CHANGED_TEXT }],
    // Both programs keep the diff invisible under this until its lines are in place, for at most 200 ms.
    gone: ['[data-diff-veil="on"]'],
  });
}

async function diff(context) {
  const { page, record, note } = context;
  for (const round of ['the first', 'again']) {
    const time = await openDiff(context);
    note(`diff, ${round}`, time);
    recordTimes(record, `A diff of 12,000 lines, ${round}`, [time]);
    await clickOn(page, id('changes-toggle'));
    await waitUntilShown(page, { gone: [DIFF] });
    await closeWindow(page);
  }
}

/** Runs in the page: how far the scroller under a point is. */
function scrolledBy({ x, y }) {
  let total = 0;
  for (let element = document.elementFromPoint(x, y); element; element = element.parentElement) total += element.scrollTop;
  // The editor moves its lines itself.
  const lines = document.elementFromPoint(x, y)?.closest('.monaco-editor')?.querySelector('.lines-content');
  return Math.round(total + Math.abs(Number.parseFloat(lines?.style.top || '0')) + (lines ? Math.abs(new DOMMatrix(getComputedStyle(lines).transform).m42) : 0));
}

/** Turn the wheel over an element, and count the frames the page did not draw. */
async function scroll({ page, refreshMs, note }, name, selector, direction = 1) {
  const place = await findPlace(page, selector);
  await page.mouse('mouseMoved', place);
  await sleep(300);
  const from = await page.evaluate(scrolledBy, place);
  await page.evaluate(startFrameLog);
  await sleep(200);
  const start = await page.evaluate(pageNow);
  const sent = [];
  let moved = 0;
  const startedAt = performance.now();
  for (let turn = 0; performance.now() - startedAt < SCROLL_MS; turn += 1) {
    // Down and up again, so a short list does not end before the time does.
    const down = Math.floor((performance.now() - startedAt) / (SCROLL_MS / 2)) % 2 === 0 ? 1 : -1;
    sent.push(page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...{ x: place.x, y: place.y }, deltaX: 0, deltaY: WHEEL_STEP * down * direction }));
    if (turn === 30) moved = Math.abs(await page.evaluate(scrolledBy, place) - from);
    await sleep(WHEEL_EVERY_MS);
  }
  await Promise.all(sent);
  const end = await page.evaluate(pageNow);
  await page.evaluate(stopFrameLog);
  const frames = summarizeFrames(await page.evaluate(framesBetween, { start, end }), refreshMs);
  if (!frames) throw new Error(`${name}: the page drew nothing`);
  if (moved === 0) throw new Error(`${name}: the wheel did not move it`);
  const slowPage = !drawsAtFullRate(frames.usualGapMs, refreshMs);
  note(name, { value: droppedShare([frames]), pressedAt: start, shownAt: end, moved, ...frames, slowPage });
  return { ...frames, slowPage };
}

async function scrolling(context) {
  const { page, seeded, record } = context;
  const put = (name, frames) => {
    const { slowPage } = frames;
    record(`Scroll ${name}`, 'frames', droppedShare([frames]), { slowPage });
    record(`Scroll ${name}, the longest frame`, 'fact', frames.longestGapMs, { unit: 'ms', slowPage });
  };

  const { bench, column } = seeded.projects;
  await goToProject(page, column);
  put('a column of 500 cards', await scroll(context, 'column', `[data-swimlane-name="${LONG_LANE}"] [data-swimlane-task-list]`));
  await goToProject(page, bench);

  await openDiff(context);
  put('a diff of 12,000 lines', await scroll(context, 'diff', DIFF));
  await clickOn(page, id('changes-toggle'));
  await closeWindow(page);

  await openConversation(context);
  put('a long conversation', await scroll(context, 'conversation', id('conversation-scroll-container'), -1));
  await closeWindow(page);
}

/** The conversation of the finished task, up to its last message. */
async function openConversation({ page, seeded, record, note, skip }) {
  // It was finished last, so it is the first card of Done.
  const card = `[data-swimlane-name="Done"] [data-task-id="${seeded.conversationTask}"]`;
  try {
    const window = await timeClick(page, card, { present: [id('completed-task-view'), id('completed-status')] }, 5000);
    note('finished task', window);
    recordTimes(record, 'Open a finished task', [window]);
  } catch (error) {
    // The window is there without its summary, and its conversation can still be timed.
    if (!await shows(page, { present: [id('completed-task-view')] })) throw error;
    skip('Open a finished task', error.message);
  }
  await sleep(500);
  const tab = await timeClick(page, '[role="tab"][id*="conversation"]', { text: [{ selector: id('conversation-view'), has: LAST_WORDS }] });
  note('conversation', tab);
  recordTimes(record, 'Open a conversation of 1200 messages', [tab]);
  await sleep(500);
}

async function searchWhileIndexing(context) {
  const { page, program, home, seeded, record, note } = context;
  const searches = [];
  const startedAt = performance.now();
  for (let round = 0; round < 12; round += 1) {
    const time = await timeSearch(context);
    const indexed = conversationsIndexed(home, seeded);
    note(`search ${round}, ${Math.round(performance.now() - startedAt)} ms after the board`, { ...time, indexed });
    searches.push({ value: time.value, indexed });
    await page.press(ESCAPE);
    await waitUntilShown(page, { gone: [program.screen.searchInput] });
  }
  // Only the ones that ended while conversations were still missing. The two programs count one apart when they are
  // done, so the end is the last count and not the number of conversations.
  const built = searches.at(-1).indexed;
  const times = searches.filter(({ indexed }) => indexed < built).map(({ value }) => value);
  if (times.length === 0) throw new Error(`the index did not grow while the search ran: ${built} conversations`);
  record('Quick Find while the index is built', 'action', median(times));
  record('Quick Find while the index is built, the slowest', 'action', Math.max(...times));
}

const TOOLS = [
  { name: 'kangentic_list_projects', arguments: {} },
  { name: 'kangentic_list_tasks', arguments: {} },
  { name: 'kangentic_search_tasks', arguments: { query: SEARCH_WORD } },
];

async function tools({ seeded, record, holdMs }) {
  for (const { name, arguments: toolArguments } of TOOLS) {
    const { alone, together } = await timeTool(seeded.projects.bench.path, name, toolArguments, holdMs);
    record(`Tool ${name}, one caller`, 'call', alone);
    record(`Tool ${name}, 20 callers at once`, 'call', together);
  }
}

/** Record the one press of a start. */
function recordFirst({ record, note }, name, time) {
  note(name, time);
  recordTimes(record, `The first thing after a start: ${name}`, [time]);
}

async function firstForm(context) {
  const { page, seeded } = context;
  recordFirst(context, 'a task from its card (its form)', await timeClick(page, cardOf(seeded.projects.bench.cards['To Do'].at(-1)), FORM_SHOWN));
}

async function firstFind(context) {
  const { page, program } = context;
  recordFirst(context, 'the window of Quick Find', await timeKey(page, program.screen.searchKey, { present: [program.screen.searchInput] }));
}

const MADE_TITLE = 'A task made by the bench';
const MAKE_TASK = `${NEW_TASK_DIALOG} button[type="submit"]`;
const MADE_SHOWN = { text: [{ selector: CARD, has: MADE_TITLE }] };

/** Open the dialog of a new task and type its title, up to the button that makes it. */
async function fillNewTask(page) {
  await clickOn(page, NEW_TASK);
  await clickOn(page, `${NEW_TASK_DIALOG} input[type="text"]`);
  await page.type(MADE_TITLE);
}

/** The dialog opens with no clock. The time is that of its button, until the board has the card. */
async function firstNewTask(context) {
  const { page } = context;
  await fillNewTask(page);
  await sleep(500);
  recordFirst(context, 'a new task, until its card', await timeClick(page, MAKE_TASK, MADE_SHOWN));
}

/** Runs in the port's page. A panel with no terminal asks for a shell ahead, and no shell may start here. */
function holdShellBack() {
  const { core } = window.__TAURI__;
  const ask = core.invoke;
  core.invoke = (command, members, ...rest) => (
    command === 'core_request' && members.name === 'session:readyTransient' ? new Promise(() => {}) : ask(command, members, ...rest)
  );
}

/** With no terminal in the project, so the panel is empty and neither program starts one. */
async function firstPanel(context) {
  const { page, program } = context;
  if (program.kind === 'port') await page.evaluate(holdShellBack);
  recordFirst(context, 'the Command Terminal panel', await timeKey(page, PANEL_KEY, PANEL_SHOWN));
}

/**
 * Everything somebody may do first after a start, with no clock: a task's form, Quick Find, a task's window, a new task, the
 * Command Terminal panel and the pages Agents, Graph and Usage. `scripts/port-first-functions.mjs` records what the page runs for it.
 */
export async function openFirstThings(context) {
  const { page, seeded } = context;
  await page.evaluate(installClock, { holdMs: 0 });
  await page.evaluate(holdShellBack);
  await clickOn(page, cardOf(seeded.cards['To Do'].at(-1)));
  await waitUntilShown(page, FORM_SHOWN);
  await sleep(500);
  await closeWindow(page);

  await clickOn(page, await findTask(context, 'Executing card 1:'));
  await waitUntilShown(page, TASK_SHOWN);
  await sleep(500);
  await closeWindow(page);

  await fillNewTask(page);
  await clickOn(page, MAKE_TASK);
  await waitUntilShown(page, MADE_SHOWN);

  await page.press(PANEL_KEY);
  await waitUntilShown(page, PANEL_SHOWN);
  await sleep(500);
  await page.press(PANEL_KEY);
  await waitUntilShown(page, { gone: PANEL_SHOWN.present });

  for (const { button, shown } of RAIL_PAGES.filter(({ name }) => FIRST_PAGES.includes(name))) {
    await clickOn(page, id(button));
    await waitUntilShown(page, shown);
    await sleep(500);
    await clickOn(page, id('app-rail-projects'));
    await waitUntilShown(page, { gone: shown.present });
  }
}

const COST_SETTLE_MS = 20_000;

async function runningCost({ running, home, record, note, costMs }) {
  await sleep(COST_SETTLE_MS);
  const cost = await watchCost(running, home, costMs);
  note('changed files', cost.changedFiles);
  note('by process', costParts(cost.parts));
  record('Idle: written in a minute', 'cost', cost.kilobytesPerMinute, { unit: 'KB' });
  record('Idle: writes in a minute', 'cost', cost.writesPerMinute);
  record('Idle: wake-ups in a second', 'cost', cost.wakeUpsPerSecond);
}

/**
 * Every probe, and in `rows` how each row of the goals begins that it answers. `needsAgents` marks the ones that
 * start agents or shells. They run in the test container only, through `scripts/port-actions/port-box-agents.mjs`.
 * `starts` says in which start of a program a probe runs. The ones of `board` share one start, so "the first" is
 * the first of its kind there. Each `first-` has a start of its own, because it is the first thing somebody does.
 */
export const ACTIONS = [
  { id: 'open-task', rows: ['Open a task'], starts: 'board', run: openTask },
  { id: 'change-project', rows: ['Change the project'], starts: 'board', run: changeProject },
  { id: 'rail', rows: ['Each page of the rail'], starts: 'board', run: railPages },
  { id: 'settings', rows: ['Each settings tab', 'Open the settings'], starts: 'board', run: settingsAndNewTask },
  { id: 'quick-find', rows: ['Quick Find'], starts: 'board', run: quickFind },
  { id: 'diff', rows: ['A diff of 12,000 lines'], starts: 'board', run: diff },
  { id: 'scroll', rows: ['Scroll a column', 'Open a conversation'], starts: 'board', run: scrolling },
  { id: 'resize', rows: ['Change the size of the window'], needsAgents: true },
  { id: 'move-to-agent', rows: ['Move a card into a column with an agent'], needsAgents: true },
  { id: 'pause-resume', rows: ['Pause 20 sessions'], needsAgents: true },
  { id: 'search-indexing', rows: ['Search while the index is built'], starts: 'unread', run: searchWhileIndexing },
  { id: 'tools', rows: ['A tool of an agent'], starts: 'board', run: tools },
  ...Object.entries({ 'first-form': firstForm, 'first-find': firstFind, 'first-new-task': firstNewTask, 'first-panel': firstPanel })
    .map(([name, run]) => ({ id: name, rows: ['The first thing after a start'], starts: name, run })),
  { id: 'idle', rows: ['Writes to the disk'], starts: 'idle', run: runningCost },
];
