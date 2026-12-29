/**
 * The Browser pane for board-both.mjs, in front of a site of this computer. `browser-tools` asks each `kangentic_browser_*`
 * tool the same in both apps. `panes` is what a page tries, and what stays of a sign-in.
 * Nothing is downloaded: Windows names the user's real folder for it, whatever the environment says.
 */
import path from 'node:path';
import fs from 'node:fs';
import { sleep } from '../../port-bench/cdp.mjs';
import { callTools, textOf } from './agent.mjs';
import { asked as asks, SITE, serve } from './site.mjs';

const TITLE = 'Looks at a page';
export const START = [
  ['a task that has a page', async (hand, run) => {
    await serve();
    await run.giveBridge();
    fs.writeFileSync(path.join(path.dirname(run.project), 'dropped.txt'), 'twelve bytes');
    await hand.page.evaluate(() => window.electronAPI.config.set({ browserAutomation: { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: false, restrictNavigationToLocalhost: false } }));
    await hand.createTask(TITLE);
    await hand.dragTo(TITLE, 'Planning');
    await hand.inColumn(TITLE, 'Planning');
  }],
];

// A tool finds the pane of a task by the task's whole id. An agent gets that id from its own session.
export const pane = (name, tool, given = {}, keep = undefined) => [name, `kangentic_browser_${tool}`, (kept, run) => ({ taskId: run.pane?.taskId ?? '1', ...(typeof given === 'function' ? given(kept, run) : given) }), keep];
export const asked = (calls) => async (hand, run) => {
  const answers = await callTools(run, calls);
  // The handle of a surface is a new one in each run, and so is how long a request took.
  const text = JSON.stringify(answers).replace(/\b(pane|lane)_[A-Za-z0-9_-]+/g, '$1_<handle>').replace(/(\\"(?:durationMs|webContentsId|bytes)\\": ?)[\d.]+/g, '$1<number>')
    .replace(/(\\"(?:ts|timestamp|matchedAt|startedAt)\\": ?)(\\"[^"\\]*\\"|[\d.]+)/g, '$1<time>');
  return { answers: JSON.parse(text) };
};

/**
 * A pane shows only for a task whose agent runs, and none runs here. So the page makes the pane by itself, with what the
 * app's own pane uses, and tells the core about it in the same words. What a person sees around it is played in the container.
 */
export async function openPane(hand, run, address = SITE) {
  await run.giveBridge();
  run.pane = await hand.page.evaluate(async ([title, src, isPort]) => {
    const bridge = window.electronAPI;
    const { id: projectId } = await bridge.projects.getCurrent();
    const { id: taskId } = (await bridge.tasks.list()).find((task) => task.title === title);
    const short = (id) => id.replace(/-/g, '').toLowerCase();
    const partition = `persist:kng-${short(projectId)}-${short(taskId)}`;
    const box = { x: 300, y: 120, width: 900, height: 640 };
    let guest;
    if (isPort) {
      const invoke = window.__TAURI__.core.invoke;
      const key = 9001;
      const opened = JSON.parse(await invoke('core_request', { name: 'pane.open', params: JSON.stringify({ key, src, partition, allowsPopups: true, hearsFrames: false }) }));
      const scale = devicePixelRatio;
      const bounds = Object.fromEntries(Object.entries(box).map(([name, value]) => [name, Math.round(value * scale)]));
      await invoke('pane_place', { pane: opened.pane, place: { bounds, cuts: [], isShown: true, takesInput: true } });
      guest = opened.guest;
    } else {
      const view = document.createElement('webview');
      view.id = 'trial-pane';
      Object.assign(view.style, { position: 'fixed', left: `${box.x}px`, top: `${box.y}px`, width: `${box.width}px`, height: `${box.height}px`, zIndex: 9999 });
      for (const [name, value] of Object.entries({ partition, src, allowpopups: 'true' })) view.setAttribute(name, value);
      const ready = new Promise((done) => { view.addEventListener('dom-ready', done, { once: true }); });
      document.body.append(view);
      await ready;
      guest = view.getWebContentsId();
    }
    await bridge.browser.registerPane({ sessionId: '11111111-2222-4333-8444-555555555555', taskId, projectId, webContentsId: guest, url: src, visibility: 'showing' });
    return { guest, taskId };
  }, [TITLE, address, run.program.kind === 'port']);
  await sleep(1500);
}

const OPEN = [['a page in its pane', (hand, run) => openPane(hand, run)]];

export const read = (name, selector) => pane(name, 'query_dom', { selector });

export const BROWSER_TOOLS = [
  ...START,
  ['no pane', asked([
    pane('list', 'list_panes'), pane('click', 'click', { selector: '#count' }), pane('go', 'navigate', { url: SITE }),
    ['open, with no task', 'kangentic_browser_open_pane', { url: SITE, purpose: 'for-user', reason: 'to see it' }],
    pane('close', 'close_pane'), pane('pop out', 'pop_out'), pane('dock', 'dock'),
  ])],
  ...OPEN,
  ['look', asked([
    pane('list', 'list_panes', {}, (kept, text) => { kept.handle = /pane_[A-Za-z0-9_-]+/.exec(text)?.[0]; }),
    pane('by its handle', 'query_dom', (kept) => ({ taskId: undefined, sessionId: kept.handle, selector: '#head' })),
    pane('a handle that is gone', 'query_dom', { taskId: undefined, sessionId: 'pane_gone', selector: '#head' }),
    read('an element', '#head'), read('one that is not there', '#none'), read('no selector', '>>'),
    read('by its text', 'text=First page'), read('by a part of it', 'text*=irst pa'), read('by its text in a scope', 'button:has-text("Twin")'),
    pane('with its box', 'query_dom', { selector: '#count', includeBox: true }),
    pane('to a file', 'query_dom', { selector: '#head', saveToFile: true }),
    pane('all', 'query_all', { selector: 'button', includeHtml: true }),
    pane('two of all', 'query_all', { selector: 'button', limit: 2 }),
    pane('a selector that is none', 'query_all', { selector: '>>' }),
    pane('a box', 'bounding_box', { selector: '#from' }), pane('a box of nothing', 'bounding_box', { selector: '#none' }),
    pane('console', 'console'), pane('its errors', 'console', { level: 'error' }),
    pane('requests', 'network'), pane('failed ones', 'network', { failedOnly: true }), pane('one', 'network', { urlContains: 'data.json' }),
    pane('wait', 'wait', { selector: '#head', domText: 'First' }), pane('wait in vain', 'wait', { selector: '#none', timeoutMs: 600 }), pane('wait for nothing', 'wait'),
  ])],
  ['pictures', asked([
    pane('png', 'screenshot', { format: 'png' }), pane('whole page', 'screenshot', { format: 'png', fullPage: true }),
    pane('to a file', 'screenshot', { format: 'png', saveToFile: true }), pane('jpeg', 'screenshot'),
    pane('small', 'screenshot', { maxBytes: 6000 }),
    pane('an element', 'screenshot_element', { selector: '#to' }), pane('nothing', 'screenshot_element', { selector: '#none' }),
  ])],
  ['act', asked([
    pane('click', 'click', { selector: '#count' }), read('pressed', '#count'),
    pane('two of them', 'click', { selector: '.twin' }), pane('the first of two', 'click', { selector: '.twin', strict: false }),
    pane('a point', 'click', { x: 20, y: 60 }), pane('a point of the picture', 'click', { x: 20, y: 60, coordSpace: 'image' }),
    pane('nothing named', 'click'), pane('right', 'click', { selector: '#count', button: 'right' }), pane('middle on a link', 'click', { selector: '#second', button: 'middle' }),
    pane('type', 'type', { selector: '#name', text: 'Ada' }), pane('type over it', 'type', { selector: '#name', text: 'Bob', clearFirst: true }),
    pane('send a form', 'type', { selector: '#q', text: 'query\n' }), read('sent', '#sent'),
    pane('a key', 'keypress', { selector: '#name', keys: 'Ctrl+Shift+K' }), read('its key', 'body[data-key]'),
    pane('no key', 'keypress', { keys: 'Nothing+K' }),
    pane('hover', 'hover', { selector: '#hover' }), read('hovered', '#hover'),
    pane('drag', 'drag', { fromSelector: '#from', toSelector: '#to' }), read('dragged', '#dragged'),
    pane('pick by value', 'select_option', { selector: '#pick', value: 'b' }), read('picked', '#picked'),
    pane('pick by label', 'select_option', { selector: '#pick', label: 'Apple' }), pane('pick by place', 'select_option', { selector: '#pick', index: 1 }),
    pane('pick nothing', 'select_option', { selector: '#pick' }), pane('no such option', 'select_option', { selector: '#pick', value: 'z' }),
    pane('pick in no list', 'select_option', { selector: '#head', value: 'a' }),
    pane('drop', 'drop_files', (kept, run) => ({ selector: '#drop', paths: [path.join(path.dirname(run.project), 'dropped.txt')] })), read('dropped', '#drop'),
    pane('scroll', 'scroll', { deltaY: 400 }), pane('scroll a box', 'scroll', { deltaY: 100, selector: '#box' }), pane('scroll by nothing', 'scroll'),
    pane('a dialog', 'click', { selector: '#ask' }), read('said no', '#ask'),
    pane('yes to the next', 'handle_dialog', { accept: true }), pane('the next', 'click', { selector: '#ask' }), read('said yes', '#ask'), pane('dialogs', 'handle_dialog'),
  ])],
  ['go', asked([
    pane('second', 'navigate', { url: `${SITE}/second` }), read('it', 'h1'), pane('back', 'history', { direction: 'back' }), pane('forward', 'history', { direction: 'forward' }),
    pane('forward again', 'history', { direction: 'forward' }), pane('no address', 'navigate', { url: 'nothing' }), pane('a file', 'navigate', { url: 'file:///C:/Windows/win.ini' }),
    pane('a port with nobody', 'navigate', { url: 'http://127.0.0.1:1/' }),
    pane('late', 'navigate', { url: `${SITE}/late` }), pane('until it came', 'wait', { domText: 'It came', timeoutMs: 5000 }),
    pane('one that stays', 'navigate', { url: `${SITE}/stay` }), pane('touch it', 'click', { selector: '#touch' }), pane('leave', 'navigate', { url: SITE }),
    pane('yes', 'handle_dialog', { accept: true }), pane('leave again', 'navigate', { url: SITE }),
  ])],
  ['sizes and slowness', asked([
    pane('wide', 'set_viewport', { width: 1280, height: 800 }), pane('its picture', 'screenshot', { format: 'png' }), pane('a detail', 'screenshot_element', { selector: '#to' }),
    pane('a phone', 'set_viewport', { width: 390, height: 844 }), pane('back to its own', 'set_viewport', { reset: true }), pane('no size', 'set_viewport', { width: 10 }),
    pane('slow', 'throttle', { network: 'slow-4g', cpuSlowdown: 2 }), pane('its requests', 'network', { limit: 1 }), pane('fast', 'throttle', { reset: true }), pane('nothing asked', 'throttle'),
  ])],
  ['no script yet', asked([pane('eval', 'eval', { expression: '1 + 1' })])],
  ['scripts', async (hand, run) => {
    await hand.page.evaluate(() => window.electronAPI.config.set({ browserAutomation: { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false } }));
    await sleep(500);
    return asked([
      pane('a number', 'eval', { expression: '1 + 1' }), pane('an object', 'eval', { expression: '({ a: [1, null, "x"], b: undefined })' }),
      pane('a promise', 'eval', { expression: 'new Promise((done) => setTimeout(() => done("later"), 100))' }), pane('it throws', 'eval', { expression: 'null.x' }),
      pane('an element', 'eval', { expression: 'document.body' }), pane('to a file', 'eval', { expression: 'document.title', saveToFile: true }),
      pane('who am I', 'eval', { expression: '[navigator.webdriver, navigator.language, devicePixelRatio, /Electron|Kangentic/i.test(navigator.userAgent)]' }),
    ])(hand, run);
  }],
  ['the rights, one by one', async (hand, run) => {
    const answers = {};
    for (const [name, change] of [['no acting', { allowInteraction: false }], ['no going', { allowNavigation: false }], ['only here', { restrictNavigationToLocalhost: true }], ['none at all', { enabled: false }]]) {
      await hand.page.evaluate((one) => window.electronAPI.config.set({ browserAutomation: { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: false, restrictNavigationToLocalhost: false, ...one } }), change);
      await sleep(400);
      const { answers: some } = await asked([pane('click', 'click', { selector: '#count' }), pane('go', 'navigate', { url: 'https://example.invalid/' }), read('read', '#head')])(hand, run);
      answers[name] = some;
    }
    await hand.page.evaluate(() => window.electronAPI.config.set({ browserAutomation: { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: false, restrictNavigationToLocalhost: false } }));
    return { answers };
  }],
  ['away', asked([pane('close', 'close_pane'), pane('close again', 'close_pane'), pane('list', 'list_panes')])],
];

/** What the page itself says, read with the tool of an agent, which needs no debugger of its own. */
const says = async (run, selector) => textOf((await callTools(run, [read('it', selector)])).it);
const go = (run, address) => callTools(run, [pane('go', 'navigate', { url: `${SITE}${address}` })]);
/** The paths that the site was asked for since the last look, with the names of the cookies that came along. */
const askedNow = () => asks.splice(0).filter((one) => !one.includes('favicon'));

export const PANES = [
  ...START,
  ['a hostile page', async (hand, run) => {
    askedNow();
    await openPane(hand, run, `${SITE}/hostile`);
    await sleep(2000);
    return { answers: { said: await says(run, '#said'), asked: askedNow() } };
  }],
  ['a sign-in with no new page after it', async (hand, run) => {
    await go(run, '/sign-in');
    await callTools(run, [pane('sign', 'click', { selector: '#sign' })]);
    askedNow();
    await sleep(700);
    return { answers: { said: await says(run, '#sign') } };
  }],
  ['it lasts when the app starts again', async (hand, run) => {
    await run.restart();
    askedNow();
    await openPane(run.hand, run, `${SITE}/second`);
    return { answers: { asked: askedNow() } };
  }],
];
