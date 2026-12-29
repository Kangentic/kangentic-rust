/**
 * What an agent and a page may do to each other, for board-both.mjs: the cases of `tests/e2e/browser-*.spec.ts` that ask
 * Electron's own main process about a page and its windows, which the port does not have. Here the page tells what
 * happened to it, and Windows tells the titles of the program's windows.
 */
import { createRequire } from 'node:module';
import { sleep } from '../../port-bench/cdp.mjs';
import { programProcesses, readProcesses, windowsOf } from '../../port-bench/system.mjs';
import { asked, openPane, pane, read, START } from './browser.mjs';
import { SITE } from './site.mjs';

let windowText = null;
function titleOf(handle) {
  windowText ??= createRequire(import.meta.url)('koffi').load('user32.dll').func('int GetWindowTextW(intptr_t, _Out_ void *, int)');
  const text = Buffer.alloc(512);
  const length = windowText(handle, text, text.length / 2);
  return text.toString('utf16le', 0, length * 2);
}

/** The titles of the windows that this run's program shows, without the one of the board. */
function otherWindows({ running }) {
  const { program } = programProcesses(readProcesses(), running.root, running.options);
  const own = new Set(program.map((entry) => entry.pid));
  return windowsOf((pid) => own.has(pid)).map(titleOf).filter((title) => title !== '' && !title.startsWith('Kangentic')).sort();
}

const go = (address) => pane(`go to ${address}`, 'navigate', { url: `${SITE}${address}` });

/** Puts the keyboard in a field of the app itself, as a person who types there does, and keeps the keys that come. */
const typeInTheApp = (hand) => hand.page.evaluate(() => {
  let field = document.getElementById('trial-field');
  if (!field) {
    field = Object.assign(document.createElement('textarea'), { id: 'trial-field' });
    Object.assign(field.style, { position: 'fixed', left: '20px', top: '400px', zIndex: 9999 });
    document.body.append(field);
    window.trialKeys = [];
    document.addEventListener('keydown', (event) => { window.trialKeys.push(event.key); }, true);
  }
  field.focus();
});
const inTheApp = (hand) => hand.page.evaluate(() => ({ keys: window.trialKeys.slice(), hasKeyboard: document.activeElement?.id === 'trial-field' }));

export const PAGE_RULES = [
  ...START,
  ['a page in its pane', (hand, run) => openPane(hand, run, `${SITE}/keys`)],
  ['a key with nothing named stays out of the app', async (hand, run) => {
    await typeInTheApp(hand);
    const first = await asked([pane('a key', 'keypress', { keys: 'x' }), read('its keys', '#keys')])(hand, run);
    const app = await inTheApp(hand);
    const second = await asked([pane('into a field', 'keypress', { keys: 'x', selector: '#field' }), read('its keys', '#keys')])(hand, run);
    await sleep(800);
    const after = await inTheApp(hand);
    const third = await asked([pane('typed with nothing named', 'type', { text: 'yz' }), read('its keys', '#keys')])(hand, run);
    return { answers: { first: first.answers, app, second: second.answers, after, third: third.answers, end: await inTheApp(hand) } };
  }],
  ['typing is a keyboard', asked([
    pane('send', 'type', { selector: '#query', text: 'query\n' }), read('sent', '#sent'),
    pane('only digits', 'type', { selector: '#digits', text: 'a1b2' }), read('digits', '#kept'),
  ])],
  ['the other buttons', async (hand, run) => {
    const said = await asked([
      pane('right', 'click', { selector: '#target', button: 'right' }), pane('middle', 'click', { selector: '#link', button: 'middle' }), read('presses', '#presses'),
    ])(hand, run);
    await sleep(1500);
    return { answers: { ...said.answers, windows: otherWindows(run) } };
  }],
  ['two that match', asked([
    go('/modal'), pane('both', 'click', { selector: 'text="Save"' }), read('nothing yet', '#clicks'),
    pane('in the box', 'click', { selector: '[role=dialog] button:has-text("Save")' }), pane('a part', 'click', { selector: 'text*="Confirm"' }),
    pane('beside a hidden one', 'click', { selector: 'text="Delete"' }), pane('the first of both', 'click', { selector: 'text="Save"', strict: false }),
    read('clicks', '#clicks'), read('the box', '#modal'),
  ])],
  ['a box and a request after two pages', asked([
    pane('yes to all', 'handle_dialog', { accept: true, persist: true }), go('/second'), go('/'), pane('ask', 'click', { selector: '#ask' }), read('said', '#ask'),
    pane('requests', 'network', { urlContains: 'data.json' }), pane('boxes', 'handle_dialog', { accept: true, persist: true }),
  ])],
  ['a window of the page', async (hand, run) => {
    await asked([go('/opener')])(hand, run);
    const opened = await asked([pane('open', 'click', { selector: '#open' })])(hand, run);
    await sleep(3000);
    const windows = otherWindows(run);
    const during = await asked([read('told', '#told'), pane('is it there', 'click', { selector: '#look' }), read('there', '#there')])(hand, run);
    const shut = await asked([pane('close it', 'click', { selector: '#shut' })])(hand, run);
    await sleep(1500);
    const after = await asked([pane('is it there', 'click', { selector: '#look' }), read('there', '#there'), pane('a script', 'click', { selector: '#script' }), read('its answer', '#script')])(hand, run);
    await sleep(700);
    return { answers: { opened: opened.answers, windows, during: during.answers, shut: shut.answers, after: after.answers, left: otherWindows(run) } };
  }],
];
