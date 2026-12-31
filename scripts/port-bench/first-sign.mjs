// Presses every button, row, field and menu entry of the port once, and times the first change somebody can see.
//
//   node scripts/port-bench/first-sign.mjs --program port:<exe> --template <folder>
//
//   --screens a,b      only the screens whose name has one of these in it
//   --every            list all presses, and not only the slow ones
//   --out <folder>     where the list goes
//
// The time runs from the browser's own stamp of the press to the frame after the one in which something changed: the
// markup, or the look of what was pressed. Goal: two frames. A text that also changes while nobody presses, such as a
// clock or a number that is asked for again and again, is no sign.
//
// The page has played agents. A message that would open a dialog, start a program, reach the network or take something
// away for good never leaves the page and is never answered, so what shows is what somebody sees while it runs.
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './cdp.mjs';
import { format, median } from './numbers.mjs';
import { inPlayedWindow, preparePlayed } from './played-window.mjs';

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    screens: { type: 'string', default: '' },
    every: { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

/** The commands of the window that touch nothing outside. */
const HARMLESS_COMMANDS = ['core_request', 'core_follow', 'core_unfollow', 'terminal_join', 'terminal_drawn', 'terminal_leave', 'terminal_type'];
/** Messages to the core that are held back. */
const HELD_BACK = [
  '^(dialog|popOut|window|transcribe|leftoverProcesses|mobile|analytics|dev|diagnostics|handoff):',
  '^session:(spawn|readyTransient|kill|suspend|resume|reset|shellStart|reveal|copyFile|setTransient|inject)',
  '^shell:(open|show|exec)', '^agent:(summarize|probe)', '^app:', '^accounts:(?!list$)', '^boards:.*:(?!authStatus$)',
  '^updater:(check|install)', '^ssh:(?!list)', '^git:(commit$|push|pull|create|draft|discard|stage|prefetch)', '^language:set', '^gpuHealth:set',
  '^task:(delete|bulk|move|unarchive|switch|updateFrom|send|prSend|changesComment|create)', '^project:(create|delete|openByPath|relocate|ensure)', '^projectGroup:delete',
  '^workflow:(start|resume|pause|delete|create)', '^notification:', '^knowledgeGraph:(graphAnswer|rebuild|graphRefresh)',
  '^artifacts:(publish|new|import|send|delete|retake|snapshot|warmAgent)', '^(attachment|backlogAttachment):(open|remove|add)', '^backlog:(delete|bulk|promote|import(Execute|Check|Sources[ARU]))',
  '^browser:(clear|pane|popOut|capture)', '^clipboard:', '^swimlane:(delete|create)', '^boardConfig:(apply|export|set)', '^mcpServer:check',
].join('|');
/** A sign that takes longer than this counts as none. */
const LONGEST_MS = 1500;
/** The slowest text that changes by itself does so this often: the state of the Knowledge graph in the settings. */
const TICK_MS = 1700;
/** Every answer comes a little after two frames on a busy computer. */
const SLOW_FRAMES = 2.5;

/** Runs in the page: holds messages back, and watches for the first change after a press. */
function installWatch({ harmless, heldBack, longestMs, ticking }) {
  const { core } = window.__TAURI__;
  const ask = core.invoke;
  const watch = { held: [], pressedAt: null, sign: null, shownAt: null, isArmed: false, presses: 0, learns: false, ticking: new Set(ticking) };
  window.__firstSign = watch;
  const isHeld = new RegExp(heldBack);
  core.invoke = (command, members, ...rest) => {
    const name = command === 'core_request' ? members.name : command;
    const isHarmless = command === 'core_request' ? !isHeld.test(name) : harmless.includes(command);
    if (isHarmless) return ask(command, members, ...rest);
    watch.held.push(name);
    return new Promise(() => {});
  };

  const LOOKS = ['backgroundColor', 'color', 'opacity', 'transform', 'boxShadow', 'borderTopColor', 'outlineStyle', 'outlineColor', 'filter'];
  const lookOf = (element) => {
    const style = getComputedStyle(element);
    return LOOKS.map((name) => style[name]).join('|');
  };
  const isTip = (node) => {
    const element = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
    return element !== null && (element.closest('[role="tooltip"]') !== null || element.querySelector?.('[role="tooltip"]') !== null);
  };
  const isSeen = (change) => {
    if (change.type === 'childList') return [...change.addedNodes, ...change.removedNodes].some((node) => node.nodeType !== Node.COMMENT_NODE && !isTip(node));
    if (change.type === 'attributes' && /^(aria-describedby|id|tabindex|data-dioxus.*)$/.test(change.attributeName)) return false;
    return !isTip(change.target);
  };
  /** Where a text is, by names that are the same after the page was loaded again. */
  const placeOf = ({ target }) => {
    const parent = target.parentElement;
    return `${parent?.closest('[data-testid]')?.getAttribute('data-testid')} ${parent?.nodeName} ${parent?.getAttribute('class')}`;
  };
  const isText = ({ type }) => type === 'characterData';
  const note = (sign) => { watch.sign ??= { sign, at: performance.now() }; };
  new MutationObserver((changes) => {
    if (watch.learns) for (const change of changes.filter(isText)) watch.ticking.add(placeOf(change));
    if (watch.pressedAt === null || watch.sign) return;
    const change = changes.find((one) => isSeen(one) && !(isText(one) && watch.ticking.has(placeOf(one))));
    if (change) note(`${change.type}${change.attributeName ? ` ${change.attributeName}` : ''} of ${change.target.getAttribute?.('data-testid') ?? change.target.nodeName}`);
  }).observe(document, { attributes: true, childList: true, characterData: true, subtree: true });
  for (const type of ['pointerdown', 'keydown']) {
    window.addEventListener(type, (event) => {
      if (!watch.isArmed || !event.isTrusted) return;
      watch.isArmed = false;
      watch.pressedAt = event.timeStamp;
    }, true);
  }
  document.addEventListener('focusin', (event) => {
    if (watch.pressedAt !== null && event.target.matches('input, textarea, select, [contenteditable="true"]')) note('the caret');
  }, true);

  watch.arm = (element) => {
    Object.assign(watch, { held: [], pressedAt: null, sign: null, shownAt: null, isArmed: true });
    watch.presses += 1;
    const press = watch.presses;
    const watched = element ? [element, ...element.querySelectorAll('*')].slice(0, 12) : [];
    const before = watched.map(lookOf);
    const look = () => {
      // The next press has a watch of its own, and this one knows only what an earlier element looked like.
      if (watch.presses !== press) return;
      if (watch.pressedAt !== null && !watch.sign && watched.some((one, index) => one.isConnected && lookOf(one) !== before[index])) note('its look');
      if (watch.sign) requestAnimationFrame((now) => { if (watch.presses === press) watch.shownAt = now; });
      else if (watch.isArmed || performance.now() - watch.pressedAt < longestMs) requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  };
}

/** Runs in the page: what can be pressed now, each kind once. The element keeps a mark for the press. */
function findPressable({ known }) {
  const kinds = 'button, a[href], input, textarea, select, summary, [role="button"], [role="menuitem"], [role="menuitemradio"], [role="menuitemcheckbox"], [role="tab"], [role="option"], [role="switch"], [role="checkbox"], [role="radio"], [role="treeitem"], [data-task-id]';
  const plain = (text) => text.replace(/[0-9a-f]{8}-[0-9a-f-]{27}/g, '#').replace(/\d+/g, '#').trim().slice(0, 60);
  const seen = new Set(known);
  const found = [];
  for (const element of document.querySelectorAll(kinds)) {
    const box = element.getBoundingClientRect();
    if (box.width < 4 || box.height < 4) continue;
    const point = { x: box.left + Math.min(box.width / 2, 200), y: box.top + box.height / 2 };
    if (point.x < 0 || point.y < 0 || point.x > innerWidth || point.y > innerHeight) continue;
    const top = document.elementFromPoint(point.x, point.y);
    if (!top || !element.contains(top) || element.disabled || element.closest('[aria-disabled="true"]')) continue;
    const label = element.getAttribute('data-testid') ?? element.getAttribute('aria-label') ?? element.textContent;
    const name = `${element.tagName.toLowerCase()}${element.getAttribute('role') ? `[${element.getAttribute('role')}]` : ''} ${plain(label)}`;
    if (seen.has(name)) continue;
    seen.add(name);
    const mark = `press-${found.length}`;
    element.setAttribute('data-first-sign', mark);
    found.push({ name, point, mark });
  }
  return found;
}

function armOn({ mark }) {
  const element = mark ? document.querySelector(`[data-first-sign="${mark}"]`) : null;
  if (mark && !element) return false;
  window.__firstSign.arm(element);
  return true;
}

/** Names the texts that changed since `learns` was set, and those known before. */
function readTicking() {
  window.__firstSign.learns = false;
  return [...window.__firstSign.ticking];
}

function readWatch() {
  const { pressedAt, shownAt, sign, held } = window.__firstSign;
  return { milliseconds: shownAt === null ? null : shownAt - pressedAt, arrived: pressedAt !== null, sign: sign?.sign ?? null, held };
}

/** What is on the page, roughly, to see whether a press left the screen. */
function shapeOfPage() {
  const visible = [...document.querySelectorAll('[role="dialog"], [role="menu"], [role="listbox"], [data-testid$="-page"], [data-testid$="-dialog"], [data-testid^="settings-tab-"][aria-selected="true"]')]
    .filter((element) => element.getClientRects().length > 0);
  return visible.map((element) => element.getAttribute('data-testid') ?? element.getAttribute('role')).sort().join(',');
}

/** Of one menu. A list of 500 branches says no more than its first ones. */
const MOST_ENTRIES = 12;

const id = (name) => `[data-testid="${name}"]`;
const SETTINGS_TABS = [
  'general', 'theme', 'agent', 'git', 'browser', 'shortcuts', 'boardPrompts', 'accounts', 'board', 'task', 'changes', 'terminal', 'behavior',
  'performance', 'hotkeys', 'notifications', 'language', 'workflows', 'dictation', 'knowledgeGraph', 'mcpServer', 'browserAutomation', 'artifacts',
  'mobile', 'ssh', 'privacy', 'developer',
];
const RAIL = ['agent-monitor-button', 'knowledge-graph-button', 'usage-stats-button', 'app-rail-workflows', 'update-available-button', 'announcements-button'];

const SCREENS = [
  { name: 'board', way: [] },
  { name: 'new task', way: ['[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]'] },
  { name: 'task form', way: ['[data-swimlane-name="To Do"] [data-task-id]:nth-of-type(3)'] },
  { name: 'running task', way: [], opensRunning: true },
  { name: 'backlog', way: ['[data-testid="view-toggle-group"] [role="radio"]:nth-of-type(2), [data-testid="view-toggle-group"] button:nth-of-type(2)'] },
  ...RAIL.map((button) => ({ name: `rail ${button}`, way: [id(button)] })),
  ...SETTINGS_TABS.map((tab) => ({ name: `settings ${tab}`, way: [id('settings-button'), id(`settings-tab-${tab}`)] })),
];

const { programs, labels, seeded, out, logFile, freshHome, clear } = await preparePlayed(options);
const wanted = options.screens.split(',').filter(Boolean);
const rows = [];

for (const [place, program] of programs.entries()) {
  await inPlayedWindow({ program, home: freshHome(), seeded, hostProgram: null, logFile }, async ({ page, screen, refreshMs, startAgents, taskIds }) => {
    let ticking = [];
    const install = () => page.evaluate(installWatch, { harmless: HARMLESS_COMMANDS, heldBack: HELD_BACK, longestMs: LONGEST_MS, ticking });
    const waitForCards = () => page.waitFor((card) => document.querySelectorAll(card).length > 50, screen.card, { what: 'the board', timeoutMs: 60_000 });
    await install();
    const clickFirst = async (selector) => {
      const point = await page.waitFor((one) => {
        const element = [...document.querySelectorAll(one)].find((candidate) => candidate.getClientRects().length > 0);
        if (!element) return null;
        element.scrollIntoView({ block: 'nearest' });
        const box = element.getBoundingClientRect();
        return { x: box.left + Math.min(box.width / 2, 200), y: box.top + box.height / 2 };
      }, selector, { what: selector, timeoutMs: 5000 });
      await page.click(point);
      await sleep(400);
    };
    const enter = async ({ way, opensRunning }) => {
      await page.send('Page.reload');
      await sleep(800);
      await waitForCards();
      await sleep(1200);
      await install();
      if (opensRunning) {
        await startAgents(2);
        await sleep(500);
        await clickFirst(`[data-swimlane-name] [data-task-id="${taskIds[0]}"]`);
      }
      for (const selector of way) await clickFirst(selector);
      await sleep(400);
    };

    const known = new Set();
    for (const one of SCREENS.filter(({ name }) => wanted.length === 0 || wanted.some((part) => name.includes(part)))) {
      try {
        await enter(one);
        // Only now. On the way here the presses changed texts too.
        await page.evaluate(() => { window.__firstSign.learns = true; });
        await sleep(TICK_MS);
        ticking = await page.evaluate(readTicking);
      } catch (error) {
        console.log(`${one.name}: not reached, ${error.message}`);
        continue;
      }
      const shape = await page.evaluate(shapeOfPage);
      const press = async (next) => {
        known.add(next.name);
        await page.mouse('mouseMoved', next.point);
        await sleep(200);
        if (!await page.evaluate(armOn, next)) return null;
        await Promise.all([page.mouse('mousePressed', next.point, 1), page.mouse('mouseReleased', next.point)]);
        const pressed = Date.now();
        await sleep(450);
        let read = await page.evaluate(readWatch);
        while (read.milliseconds === null && Date.now() - pressed < LONGEST_MS) {
          await sleep(50);
          read = await page.evaluate(readWatch);
        }
        rows.push({ place, screen: one.name, name: next.name, frames: read.milliseconds === null ? null : read.milliseconds / refreshMs, ...read });
        return read;
      };
      /** Back to the screen as it was. False when it cannot be reached any more. */
      const goBack = async (read) => {
        if (read.held.length === 0 && await page.evaluate(shapeOfPage) === shape) return true;
        await page.press({ key: 'Escape', code: 'Escape', keyCode: 27 });
        await sleep(250);
        if (read.held.length === 0 && await page.evaluate(shapeOfPage) === shape) return true;
        return enter(one).then(() => true, (error) => {
          console.log(`${one.name}: not reached again, ${error.message}`);
          return false;
        });
      };
      for (let isThere = true; isThere;) {
        const next = (await page.evaluate(findPressable, { known: [...known] }))[0];
        if (!next) break;
        const read = await press(next);
        if (!read) continue;
        // The entries of a menu, each after the press that opens it again.
        for (let entries = 0; entries < MOST_ENTRIES && /menu|listbox/.test(await page.evaluate(shapeOfPage)); entries += 1) {
          const entry = (await page.evaluate(findPressable, { known: [...known] })).find(({ name }) => /\[(menuitem|option)/.test(name));
          const pressed = entry && await press({ ...entry, name: entry.name });
          if (!pressed || !await goBack(pressed)) break;
          const opener = (await page.evaluate(findPressable, { known: [] })).find(({ name }) => name === next.name);
          if (!opener) break;
          await page.click(opener.point);
          await sleep(300);
        }
        isThere = await goBack(read);
      }
      const mine = rows.filter((row) => row.place === place && row.screen === one.name);
      const times = mine.map(({ milliseconds }) => milliseconds).filter((time) => time !== null);
      console.log(`${one.name}: ${mine.length} presses${times.length > 0 ? `, middle ${format(median(times))} ms, slowest ${format(Math.max(...times))}` : ''}, ${mine.length - times.length} with no sign`);
      for (const row of mine.filter(({ frames }) => options.every || frames === null || frames > SLOW_FRAMES)) {
        console.log(`   ${row.milliseconds === null ? '   none' : format(row.milliseconds).padStart(7)}  ${row.name}  (${row.arrived ? row.sign ?? 'nothing changed' : 'the press never arrived'}${row.held.length > 0 ? `, held back: ${row.held.join(' ')}` : ''})`);
      }
    }
  });
}

fs.writeFileSync(path.join(out, 'first-sign.json'), JSON.stringify({ labels, rows }, null, 2));
clear();
console.log(`\nWritten to ${out}`);
