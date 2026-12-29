/**
 * The steps of board-both.mjs for terminals, agents and sessions, as far as no agent runs: the Agent Monitor, the Command
 * Terminal's panel, and the settings of agents, accounts, terminals and sessions.
 *
 *   node scripts/port-trials/board-both.mjs target/debug/kangentic-app.exe --only monitor,panel,agent-settings
 *   node scripts/port-trials/board-both.mjs target/debug/kangentic-app.exe --look agents-night,agents-light
 *
 * Outside the test container the port starts no program but Git, so it has no earlier conversations and names no shell of
 * WSL. Those and what a running agent shows are played by the end to end files in the test container, in both apps.
 */
import { sleep } from '../../port-bench/cdp.mjs';

const test = (id) => `[data-testid="${id}"]`;
const PANEL = test('command-terminal-panel');
const SETTINGS = test('settings-panel');
const press = (id, wait = 600) => async (hand) => { await hand.press(test(id)); await sleep(wait); };
const key = (combo, wait = 600) => async (hand) => { await hand.key(combo); await sleep(wait); };
const over = (selector) => async (hand) => { await hand.pointAt(selector); await sleep(1200); };
const away = async (hand) => { await hand.page.mouse('mouseMoved', { x: 3, y: 3 }); await sleep(300); };
const after = (first, work) => async (hand, run) => { await first(hand, run); await work(hand, run); };
const escape = key('Escape', 500);

/** Opens a page or closes it, whatever state the step before left. */
const shown = (combo, selector, isOpen) => async (hand) => {
  if (await hand.has(selector) !== isOpen) await hand.key(combo);
  await (isOpen ? hand.there(selector) : hand.gone(selector));
  await sleep(700);
  await away(hand);
};
const monitor = (isOpen) => shown('Mod+Shift+M', test('monitor-page'), isOpen);
const panel = (isOpen) => shown('Mod+Shift+P', PANEL, isOpen);
const settings = (isOpen) => shown('Mod+Shift+S', SETTINGS, isOpen);
const tab = (id) => async (hand) => { await settings(true)(hand); await hand.press(test(`settings-tab-${id}`)); await sleep(1500); await away(hand); };
const row = (id) => `[data-testid="setting-row-${id}"]`;
/** The switch of a setting. On most rows it carries the row's name itself. */
const flip = (id) => async (hand) => { await hand.press(`${row(id)}[role="switch"], ${row(id)} [role="switch"]`); await sleep(700); };
/** One of the choices beside a setting, by its place, so that it works in each language. */
const choice = (id, at) => async (hand) => { await hand.press(`${test(id)} button:nth-of-type(${at})`); await sleep(700); };

export const AGENT_GROUPS = {
  monitor: [
    ['the monitor by its key', monitor(true)],
    ['as a table', press('monitor-layout-table')],
    ['as a list', press('monitor-layout-list')],
    ['only what runs', press('monitor-live-only')],
    ['a text to look for', async (hand) => { await hand.press(test('monitor-text-filter')); await hand.write('zebra'); await sleep(600); }],
    ['no choice of projects without a session', async (hand) => ({ filter: await hand.has(test('monitor-project-filter')) })],
    ['closed by Escape', escape],
    ['as cards', async (hand) => { await monitor(true)(hand); await press('monitor-layout-cards')(hand); }],
    ['the monitor closed by its key', monitor(false)],
    ['from the rail', async (hand) => { await hand.press(test('agent-monitor-button')); await sleep(900); }],
    ['the panel does not open over it', async (hand) => { await hand.key('Mod+Shift+P'); await sleep(900); return { panel: await hand.has(PANEL) }; }],
    ['back to the board', press('app-rail-projects', 900)],
  ],
  panel: [
    ['the panel by its key', panel(true)],
    ['the rail folded', press('command-terminal-rail-toggle', 900)],
    ['and open again', press('command-terminal-rail-toggle', 900)],
    ['as large as the app', press('command-terminal-panel-maximize', 900)],
    ['as before, by its key', key('Mod+Shift+M', 900)],
    ['hidden by its button', async (hand) => { await panel(true)(hand); await press('command-terminal-panel-hide', 900)(hand); }],
    ['from the rail of the app', press('app-rail-command-terminal', 900)],
    ['a smaller app', async (_, run) => { await run.resize({ width: 964, height: 600 }); await sleep(1500); }],
    ['the size as before', async (_, run) => { await run.resize({ width: 1600, height: 1000 }); await sleep(1500); }],
    ['hidden by its key', panel(false)],
  ],
  'agent-settings': [
    ['the settings of sessions', tab('behavior')],
    ['no focus on what waits', flip('autoFocusIdleSession')],
    ['no agent again after a restart', flip('agent.autoResumeSessionsOnRestart')],
    ['leftovers stopped', flip('stopLeftoverProcesses')],
    ['the queue', tab('performance')],
    ['no limit', flip('agent.maxConcurrentSessionsEnabled')],
    ['a limit again', flip('agent.maxConcurrentSessionsEnabled')],
    ['no pause when idle', flip('agent.idleTimeoutEnabled')],
    ['a pause again', flip('agent.idleTimeoutEnabled')],
    ['the minutes of it', async (hand) => { await hand.replace(test('idle-timeout-minutes-value'), '7'); await hand.key('Enter'); await sleep(700); }],
    ['terminals', tab('terminal')],
    ['another cursor', choice('terminal-cursor-style-choice', 2)],
    ['a larger font', async (hand) => { await hand.replace(`${row('terminal.fontSize')} input`, '18'); await hand.key('Enter'); await sleep(700); }],
    ['a font too large', async (hand) => { await hand.replace(`${row('terminal.fontSize')} input`, '99'); await hand.key('Enter'); await sleep(700); }],
    ['the agent', tab('agent')],
    ['its choices', press('project-default-agent', 900)],
    ['another one by the keyboard', async (hand) => { await hand.key('ArrowDown'); await hand.key('ArrowDown'); await hand.key('Enter'); await sleep(900); }],
    ['how it may act', press('agent-permission-mode', 900)],
    ['closed by Escape', escape],
    ['accounts', tab('accounts')],
    ['the settings closed', settings(false)],
  ],
};

/** The tip of each control in a part of the page that has one. */
export const tips = (name, within, count) => Array.from({ length: count }, (_, at) => [`tip of ${name} ${at + 1}`, async (hand) => {
  const point = await hand.page.evaluate(({ selector, place }) => {
    const all = [...document.querySelectorAll(selector)].flatMap((one) => [...one.querySelectorAll('button, [role="switch"], a')])
      .filter((one) => one.getClientRects().length > 0);
    const box = all[place]?.getBoundingClientRect();
    return box ? { x: box.x + box.width / 2, y: box.y + box.height / 2 } : null;
  }, { selector: within, place: at });
  if (!point) return false;
  await away(hand);
  await hand.page.mouse('mouseMoved', point);
  await sleep(1200);
  return undefined;
}]);

const LOOKS = [
  ['the monitor with no agent', monitor(true)],
  ...tips('monitor, control', test('monitor-toolbar'), 9),
  ['the monitor as a table', after(away, async (hand) => { await press('monitor-layout-table')(hand); await away(hand); })],
  ['the monitor as a list', after(press('monitor-layout-list'), away)],
  ['the monitor finds nothing', async (hand) => { await hand.press(test('monitor-text-filter')); await hand.write('zebra'); await sleep(700); }],
  ['the panel with nothing in it', async (hand) => { await monitor(false)(hand); await panel(true)(hand); }],
  ...tips('panel, control', PANEL, 9),
  ['the rail folded', after(escape, async (hand) => { await panel(true)(hand); await press('command-terminal-rail-toggle', 900)(hand); await away(hand); })],
  ['the panel as large as the app', async (hand) => { await press('command-terminal-rail-toggle', 900)(hand); await press('command-terminal-panel-maximize', 900)(hand); await away(hand); }],
  ['the settings of agents', async (hand) => { await press('command-terminal-panel-maximize', 900)(hand); await panel(false)(hand); await tab('agent')(hand); }],
  ['the agents to choose from', press('project-default-agent', 900)],
  ['how an agent may act', after(escape, async (hand) => { await tab('agent')(hand); await press('agent-permission-mode', 900)(hand); })],
  ['the settings of accounts', after(escape, tab('accounts'))],
  ...tips('accounts, control', test('accounts-tab'), 8),
  ['the settings of terminals', tab('terminal')],
  ['a font too large', async (hand) => { await hand.replace(`${row('terminal.fontSize')} input`, '99'); await sleep(700); }],
  ['the settings of sessions', tab('behavior')],
  ['what leftovers are', over(row('stopLeftoverProcesses'))],
  ['the queue and the pause', tab('performance')],
];

/** Added to the passes of looks.mjs, whose theme, language and size they take. */
export const agentPasses = (passes) => Object.fromEntries(Object.entries(passes).filter(([, pass]) => !pass.looks)
  .map(([name, pass]) => [`agents-${name}`, { ...pass, looks: LOOKS, seed: 'seed' }]));
