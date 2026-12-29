/**
 * Dictation in the real window of both apps, for `board-both.mjs --only dictation`: a person holds the key, speaks, and the
 * text comes to the field that has the keyboard.
 *
 * What is spoken is a recording. Chromium plays a file as its microphone, and each step looks that the only microphones the
 * page can see are Chromium's own before it presses anything. The real microphone is never opened. The models are those of
 * `scripts/smoke-dictation.mjs`. A model that is not there is downloaded by the app itself, into the home of the run, but only
 * those that `DOWNLOADED` names.
 */
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';
import { homeFolders } from '../../port-bench/programs.mjs';
import { callTools } from './agent.mjs';
import { openLink, pressWith, START, test, TITLE as TASK } from './artifacts.mjs';
import { keyOf } from './hand.mjs';
import { asked as askedSite, SITE, serve } from './site.mjs';

const CACHE = process.env.KANGENTIC_SPEECH_CACHE ?? path.join(os.tmpdir(), 'kangentic-dictation-smoke');
const KEY = 'Alt+Shift+Q';
const TITLE = '[data-testid="new-task-dialog"] input[placeholder="Task title"]';
const ENGLISH = 'wav/0.wav';
const GERMAN = 'nemotron-3.5-streaming/de.wav';
/** The app's names of the models, and their folders in the cache. */
const FOLDERS = {
  'streaming-zipformer-en': 'streaming-zipformer',
  'nemotron-streaming-0.6b-en': 'nemotron-streaming-en',
  'nemotron-3.5-streaming-0.6b': 'nemotron-3.5-streaming',
  'parakeet-tdt-0.6b-v3': 'parakeet-v3',
  'parakeet-unified-0.6b-en': 'parakeet-unified',
  'parakeet-tdt-0.6b-en': 'parakeet',
  'whisper-tiny-en': 'whisper-tiny',
  'moonshine-base-en': 'moonshine-base',
};
/** Small enough to download in each run. */
const DOWNLOADED = ['whisper-base-multi', 'moonshine-tiny-en'];

/** The file that stands for the microphone. It is read again for each recording, so a step puts its own clip there. */
const soundOf = (home) => path.join(path.dirname(home), 'spoken.wav');

/** The program with a file as its microphone. */
export function withRecordedSound(program, home) {
  const switches = ['--use-fake-device-for-media-stream', `--use-file-for-fake-audio-capture=${soundOf(home)}%noloop`];
  return {
    ...program,
    argumentsFor: (at, port) => (program.kind === 'port' ? program.argumentsFor(at, port) : [...switches, ...program.argumentsFor(at, port)]),
    environmentFor: (at, port) => {
      const environment = program.environmentFor(at, port);
      if (program.kind !== 'port') return environment;
      return { ...environment, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `${environment.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS} ${switches.join(' ')}` };
    },
  };
}

/** The port keeps them in its own data folder. */
const modelsOf = (program, home) => (program.kind === 'port'
  ? path.join(homeFolders(home).data, 'app-data', 'kangentic-rust', 'models')
  : path.join(homeFolders(home).user, 'AppData', 'Roaming', 'kangentic', 'models'));

/** Puts the models where the app keeps them. Links, so nothing is copied and the cache is only read. */
export function layOutModels(program, home) {
  const models = modelsOf(program, home);
  for (const [id, folder] of Object.entries(FOLDERS)) {
    fs.mkdirSync(path.join(models, id), { recursive: true });
    for (const file of fs.readdirSync(path.join(CACHE, folder))) {
      if (file.endsWith('.onnx') || file === 'tokens.txt') fs.linkSync(path.join(CACHE, folder, file), path.join(models, id, file));
    }
  }
  fs.copyFileSync(path.join(CACHE, ENGLISH), soundOf(home));
}

const isDownloaded = (program, home, id) => fs.readdirSync(path.join(modelsOf(program, home), id)).sort();

const secondsOf = (file) => {
  const bytes = fs.readFileSync(file);
  return (bytes.length - 44) / bytes.readUInt32LE(28);
};

/** A press would open the real microphone if the switches did not reach the browser. */
async function onlyRecorded(page) {
  await page.send('Browser.grantPermissions', { permissions: ['audioCapture'] });
  const labels = await page.evaluate(async () => (await navigator.mediaDevices.enumerateDevices()).filter((one) => one.kind === 'audioinput').map((one) => one.label));
  // The app has to allow the microphone by itself.
  await page.send('Browser.resetPermissions');
  if (labels.length === 0 || labels.some((label) => !/fake/i.test(label))) throw new Error(`the microphones are not Chromium's own: ${JSON.stringify(labels)}`);
}

async function withSettings(run, dictation) {
  const { page } = run;
  await run.giveBridge();
  await page.evaluate((given) => window.electronAPI.config.set(given), {
    dictation: { enabled: true, language: 'en', autoSubmit: false, releaseBufferMs: 250, engineMode: 'auto', modelId: null, liveModelId: null, ...dictation },
    hotkeyOverrides: { 'dictation.pushToTalk': KEY },
  });
  await sleep(500);
  await page.send('Page.reload');
  await sleep(1500);
  await page.evaluateWhenReady(() => document.querySelectorAll('[data-swimlane-name]').length > 0);
  await onlyRecorded(page);
  await run.giveBridge();
  // The page warms the model as soon as it knows the settings, and the recording must not wait for it. The slowest took 2.8 s.
  await sleep(3500);
}

const press = (page, type) => page.send('Input.dispatchKeyEvent', (({ keyCode, text, ...key }) => ({ ...key, type, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode }))(keyOf(KEY)));

/** Holds the key for as long as the clip is, and gives the text that came. */
async function speak(hand, run, clip, { longestMs = 60_000, hold = null } = {}) {
  const { page } = hand;
  const file = path.join(CACHE, clip);
  fs.copyFileSync(file, soundOf(run.home));
  await hand.newTask('');
  await page.evaluate((selector) => {
    const field = document.querySelector(selector);
    window.__spoken = [];
    const note = () => { if (window.__spoken.at(-1)?.text !== field.value) window.__spoken.push({ at: performance.now(), text: field.value }); };
    window.__look = setInterval(note, 10);
    // What is spoken before the microphone is open is lost, so the time to it is part of what a person gets.
    const times = { };
    window.__press = times;
    addEventListener('keydown', () => { times.key ??= performance.now(); }, true);
    const devices = navigator.mediaDevices;
    window.__open ??= devices.getUserMedia.bind(devices);
    devices.getUserMedia = async (wanted) => {
      window.__press.asked = performance.now();
      const stream = await window.__open(wanted);
      window.__press.open = performance.now();
      return stream;
    };
  }, TITLE);
  await press(page, 'rawKeyDown');
  await sleep(hold ?? secondsOf(file) * 1000 + 700);
  await press(page, 'keyUp');
  const released = await page.evaluate(() => performance.now());
  // The text stands once nothing has changed for two seconds.
  const deadline = Date.now() + longestMs;
  let last = '';
  let since = Date.now();
  while (Date.now() < deadline) {
    const now = await page.evaluate((selector) => document.querySelector(selector).value, TITLE);
    if (now !== last) { last = now; since = Date.now(); }
    if (Date.now() - since > (last === '' ? 15_000 : 2500)) break;
    await sleep(100);
  }
  const seen = await page.evaluate(() => { clearInterval(window.__look); return window.__spoken; });
  const times = await page.evaluate(() => window.__press);
  const after = (time) => (time === undefined ? 'never' : `${Math.round(time - times.key)} ms`);
  const during = seen.filter((one) => one.at < released && one.text !== '');
  // Times and what one could read meanwhile depend on the load of the computer, so they are only printed.
  console.log(`     ${JSON.stringify(last)}, ${during.length} texts while it was held, the last one ${Math.round((seen.at(-1)?.at ?? released) - released)} ms after`);
  console.log(`     the microphone was asked for ${after(times.asked)} after the key and open after ${after(times.open)}`);
  return { answers: { text: last, hadTextWhileHeld: during.length > 0 } };
}

async function put(hand) {
  if (!(await hand.has('[data-testid="new-task-dialog"]'))) return;
  await hand.key('Escape');
  await sleep(400);
  if (await hand.has('[data-base-dialog]')) await hand.pressNamed('[data-base-dialog]', 'Discard').catch(() => {});
  await sleep(300);
}

const says = (title, dictation, clip = ENGLISH, options) => [title, async (hand, run) => {
  await put(hand);
  await withSettings(run, dictation);
  return speak(run.hand, run, clip, options);
}];

const custom = (liveModelId, modelId, language = 'en') => ({ mode: 'custom', liveModelId, modelId, language });

/**
 * A server like OpenAI's, which keeps what it was asked. In 0.74.0 a press never passes its address on, so it hears nothing,
 * and the press ends with "No cloud endpoint configured".
 */
async function withServer(work) {
  const asked = [];
  const server = http.createServer((request, response) => {
    const parts = [];
    request.on('data', (part) => parts.push(part));
    request.on('end', () => {
      const body = Buffer.concat(parts);
      const words = body.toString('latin1');
      const fields = [...words.matchAll(/name="([^"]+)"(?:; filename="([^"]+)")?\r\n(?:Content-Type: ([^\r]+)\r\n)?\r\n/gi)]
        .map(([, name, file, type], at, all) => {
          const start = all[at].index + all[at][0].length;
          const value = words.slice(start, words.indexOf('\r\n--', start));
          return file ? `${name}: ${file} ${type} ${value.slice(0, 4)} at ${Buffer.from(value.slice(24, 28), 'latin1').readUInt32LE()} Hz` : `${name}: ${value}`;
        });
      asked.push({ method: request.method, url: request.url, key: request.headers.authorization, fields: fields.sort() });
      response.writeHead(200, { 'Content-Type': 'application/json' });
      response.end(JSON.stringify({ text: 'This is what the server heard.' }));
    });
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  try {
    const said = await work(server.address().port);
    return { answers: { ...said.answers, asked } };
  } finally {
    server.closeAllConnections();
    server.close();
  }
}

const cloud = (title, liveModelId) => [title, (hand, run) => withServer(async (port) => {
  await put(hand);
  await withSettings(run, { mode: 'custom', liveModelId, engineMode: 'remote', remote: { url: `http://127.0.0.1:${port}/v1`, apiKey: 'a-made-up-key', model: 'whisper-1' } });
  return speak(run.hand, run, ENGLISH);
})];

const downloads = (id, clip = ENGLISH) => [`${id}, which it downloads first`, async (hand, run) => {
  await put(hand);
  await withSettings(run, custom('none', id));
  const said = await speak(run.hand, run, clip, { longestMs: 240_000 });
  await put(run.hand);
  return { answers: { ...said.answers, files: isDownloaded(run.program, run.home, id) } };
}];

export const DICTATION = [
  ['what the computer has', async (hand, run) => {
    await withSettings(run, { mode: 'balanced' });
    const info = await run.page.evaluate(() => window.electronAPI.dictation.getInfo({ enabled: true, language: 'en', mode: 'balanced' }));
    return { answers: { info, microphone: await run.page.evaluate(() => window.electronAPI.dictation.requestMic()) } };
  }],
  says('Light', { mode: 'fast' }),
  says('Balanced', { mode: 'balanced' }),
  says('Best', { mode: 'accurate' }),
  says('Balanced in German', { mode: 'balanced', language: 'de' }, GERMAN),
  says('Best in German', { mode: 'accurate', language: 'de' }, GERMAN),
  says('the Zipformer alone', custom('streaming-zipformer-en', 'none')),
  says('Nemotron alone', custom('nemotron-streaming-0.6b-en', 'none')),
  says('Nemotron 3.5 alone, in German', custom('nemotron-3.5-streaming-0.6b', 'none', 'de'), GERMAN),
  says('Parakeet v3 alone, after the key', custom('none', 'parakeet-tdt-0.6b-v3')),
  says('Parakeet v2 while it is held', custom('parakeet-tdt-0.6b-en', 'none')),
  says('Parakeet unified', custom('none', 'parakeet-unified-0.6b-en')),
  says('Whisper tiny', custom('streaming-zipformer-en', 'whisper-tiny-en')),
  says('Moonshine base', custom('streaming-zipformer-en', 'moonshine-base-en')),
  ...DOWNLOADED.map((id) => downloads(id)),
  cloud('a server of the user', 'none'),
  cloud('a server of the user, with a model that shows text meanwhile', 'streaming-zipformer-en'),
  says('a model that the app no longer knows', custom('streaming-zipformer-en', 'gone-model')),
  says('a press that is too short', { mode: 'fast' }, ENGLISH, { hold: 60, longestMs: 8000 }),
  ['a microphone that was refused', async (hand, run) => {
    await put(hand);
    await withSettings(run, { mode: 'fast' });
    // As the browser answers when the system refuses. The debugger's own refusal does not reach Electron.
    await run.page.evaluate(() => { navigator.mediaDevices.getUserMedia = () => Promise.reject(new DOMException('Permission denied', 'NotAllowedError')); });
    return speak(run.hand, run, ENGLISH, { hold: 1500, longestMs: 6000 });
  }],
  ['the dialog put away', (hand, run) => put(run.hand)],
];

/** What stands in the field of the page, as it told the site. */
const heard = () => askedSite.filter((one) => one.startsWith('GET /heard?')).map((one) => decodeURIComponent(one.slice('GET /heard?'.length).trim()));

/**
 * Speaks while a page of the site has the keyboard. The key is an event of the app's page: over a page a person uses a button
 * of the mouse, which no debugger can press there. `session_check` has that button.
 */
const intoPage = (query) => async (hand, run) => {
  const file = path.join(CACHE, ENGLISH);
  fs.copyFileSync(file, soundOf(run.home));
  const opened = await openLink(`${SITE}/speak${query}`)(hand, run);
  askedSite.length = 0;
  const holds = await hand.page.evaluate(() => {
    const page = [...document.querySelectorAll('webview, [data-guest]')].find((one) => one.closest('[data-testid="artifact-live-link"]'));
    page?.focus();
    return page !== undefined && document.activeElement === page;
  });
  const send = (type) => hand.page.evaluate((name) => {
    (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent(name, { key: 'Q', code: 'KeyQ', altKey: true, shiftKey: true, bubbles: true, cancelable: true }));
  }, type);
  await send('keydown');
  await sleep(1200);
  const chip = await hand.page.evaluate(() => [...document.querySelectorAll('[data-testid^="dictation"]')].map((one) => one.dataset.testid));
  await sleep(secondsOf(file) * 1000);
  const during = heard().length;
  await send('keyup');
  await sleep(8000);
  return { answers: { ...opened.answers, holds, chip, hadTextWhileHeld: during > 0, text: heard().at(-1) ?? null } };
};

/** Speech into a page beside the app's own: the live page of a link, which shows with no agent, as the Browser pane does not. */
export const DICTATION_PAGE = [
  ...START,
  ['links with a field', async (hand, run) => {
    await serve();
    return { answers: await callTools(run, [['add', 'kangentic_update_task', { taskId: '1', addArtifacts: [{ url: `${SITE}/speak`, name: 'Speak' }, { url: `${SITE}/speak?word`, name: 'A word' }] }]]) };
  }],
  ['the settings', (hand, run) => withSettings(run, { mode: 'fast' })],
  ['the Artifacts view', async (hand, run) => {
    const { hand: now } = run;
    await now.press(`${await now.cardSelector(TASK)} button[aria-haspopup], ${await now.cardSelector(TASK)} [data-testid*="artifact"]`);
    await sleep(800);
    await pressWith(now, '[role="menu"] [role="menuitem"]', 'Edit artifacts');
    await now.there(test('artifacts-view'));
    await sleep(1500);
    if (await now.has(test('artifacts-intro-dismiss'))) await now.press(test('artifacts-intro-dismiss'));
    await sleep(500);
  }],
  ['into the field of a page', (hand, run) => intoPage('')(run.hand, run)],
  ['away from the page', async (hand, run) => { await run.hand.key('Escape'); await sleep(3500); }],
  ['not into a password', (hand, run) => intoPage('?word')(run.hand, run)],
];
