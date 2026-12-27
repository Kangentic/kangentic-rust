/**
 * Where a page spends its time, from a processor profile of the browser. The page has to keep the names of its
 * functions: `cargo run -p kangentic-app -- screens --names`.
 */
/* global window, document, performance, queueMicrotask, TextDecoder */
import { sleep } from './cdp.mjs';

const SAMPLE_EVERY_MICROSECONDS = 250;
/** What the browser calls the time in which the page does nothing. */
const RESTS = new Set(['(idle)', '(root)', '(program)']);

/** `kangentic_ui_board::card::draw` out of the name the compiler gave the function. */
export function readableName(name) {
  const legacy = /^_ZN(.+)E$/.exec(name);
  if (!legacy) return name;
  const parts = [];
  let rest = legacy[1];
  for (let length = /^\d+/.exec(rest); length; length = /^\d+/.exec(rest)) {
    const start = length[0].length;
    parts.push(rest.slice(start, start + Number(length[0])));
    rest = rest.slice(start + Number(length[0]));
  }
  if (/^h[0-9a-f]{16}$/.test(parts.at(-1) ?? '')) parts.pop();
  const signs = { LT: '<', GT: '>', RF: '&', BP: '*', C: ',', LP: '(', RP: ')', u20: ' ', u7b: '{', u7d: '}', u5b: '[', u5d: ']', u27: "'", u3b: ';', u2b: '+', u3d: '=', u22: '"' };
  return parts.join('::').replace(/\$([A-Za-z0-9]+?)\$/g, (all, sign) => signs[sign] ?? all).replaceAll('..', '::').replace(/(^|::)_</g, '$1<');
}

/**
 * Milliseconds by function: in the function itself, and in it with all it calls. A function that calls itself counts
 * once.
 */
export function whereTimeWent({ nodes, samples, timeDeltas }) {
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const parents = new Map(nodes.flatMap((node) => (node.children ?? []).map((child) => [child, node.id])));
  const own = new Map();
  samples.forEach((id, index) => own.set(id, (own.get(id) ?? 0) + timeDeltas[index] / 1000));
  const itself = new Map();
  const withCalls = new Map();
  let busyMs = 0;
  for (const [id, milliseconds] of own) {
    const name = readableName(byId.get(id).callFrame.functionName) || '(no name)';
    if (RESTS.has(name)) continue;
    busyMs += milliseconds;
    itself.set(name, (itself.get(name) ?? 0) + milliseconds);
    const above = new Set();
    for (let at = id; at !== undefined; at = parents.get(at)) above.add(readableName(byId.get(at).callFrame.functionName) || '(no name)');
    for (const one of above) if (!RESTS.has(one)) withCalls.set(one, (withCalls.get(one) ?? 0) + milliseconds);
  }
  const sorted = (map) => [...map].sort((left, right) => right[1] - left[1]);
  return { busyMs, itself: sorted(itself), withCalls: sorted(withCalls) };
}

/** Profiles the page for a while, as lines to read. */
export async function profilePage(page, milliseconds) {
  await page.send('Profiler.enable');
  await page.send('Profiler.setSamplingInterval', { interval: SAMPLE_EVERY_MICROSECONDS });
  await page.send('Profiler.start');
  await sleep(milliseconds);
  const { profile } = await page.send('Profiler.stop');
  await page.send('Profiler.disable');
  const { busyMs, itself, withCalls } = whereTimeWent(profile);
  const lines = (list, most) => list.slice(0, most).map(([name, spent]) => `${spent.toFixed(1).padStart(9)}  ${name.slice(0, 200)}`);
  return [
    `The page worked ${busyMs.toFixed(0)} of ${milliseconds} ms`,
    'in the function itself, ms', ...lines(itself, 40),
    'with all it calls, ms', ...lines(withCalls, 120),
  ];
}

/**
 * Notes in the page what happens between a key and its letter: what is sent, what comes, and each drawn frame.
 * `window.__portBench.endNotes` puts the page back, because the drags after it are timed too.
 */
function noteKeys() {
  const notes = [];
  window.__portBench.notes = notes;
  const note = (what, from = performance.now(), to = from) => { if (notes.length < 20_000) notes.push({ what, from, to }); };
  const heardKey = (event) => { note('key', event.timeStamp, performance.now()); };
  window.addEventListener('keydown', heardKey, true);
  const { send } = this;
  this.send = (text) => {
    note(`says ${/"command":"([a-z_]+)"/.exec(text)?.[1]}`);
    send.call(this, text);
  };
  const hears = this.onmessage;
  this.onmessage = (event) => {
    const from = performance.now();
    hears.call(this, event);
    const isOutput = typeof event.data !== 'string';
    const text = isOutput ? new TextDecoder().decode(event.data) : event.data;
    const holdsBlock = isOutput && text.includes('48;2;');
    note(`${isOutput ? 'output of' : 'hears'} ${text.length}${holdsBlock ? ', with the letter' : ''}`, from, performance.now());
  };
  const ask = window.requestAnimationFrame;
  window.requestAnimationFrame = (callback) => {
    const asked = performance.now();
    return ask((now) => {
      const from = performance.now();
      const { result } = window.__portBench;
      callback(now);
      notes.push({ what: 'frame', from, to: performance.now(), now, asked });
      queueMicrotask(() => {
        if (window.__portBench.result && window.__portBench.result !== result) note('shown');
      });
    });
  };
  window.__portBench.endNotes = () => {
    window.removeEventListener('keydown', heardKey, true);
    // The page has none of its own there: the socket's own one shows again.
    delete this.send;
    this.onmessage = hears;
    window.requestAnimationFrame = ask;
  };
}

/** The way of eight keys, as lines to read. `timeKeys` presses them. */
export async function followKeys(page, timeKeys) {
  const { result: sockets } = await page.send('Runtime.evaluate', { expression: 'WebSocket.prototype' });
  const { objects } = await page.send('Runtime.queryObjects', { prototypeObjectId: sockets.objectId });
  const { result: socket } = await page.send('Runtime.callFunctionOn', { objectId: objects.objectId, functionDeclaration: 'function () { return this[0]; }' });
  await page.send('Runtime.callFunctionOn', { objectId: socket.objectId, functionDeclaration: noteKeys.toString() });
  try {
    await timeKeys();
  } finally {
    await page.evaluate(() => window.__portBench.endNotes());
  }
  const notes = await page.evaluate(() => window.__portBench.notes);
  const keys = notes.filter(({ what }) => what === 'key').slice(-9, -1);
  return keys.flatMap((key) => {
    const shown = notes.find(({ what, from }) => what === 'shown' && from > key.from);
    const between = notes.filter(({ from }) => from >= key.from && from <= (shown?.from ?? key.from + 150));
    const at = (time) => (time - key.from).toFixed(1);
    return ['a key', ...between.sort((left, right) => left.from - right.from).map(({ what, from, to, now, asked }) => (
      `${at(from).padStart(7)} for ${(to - from).toFixed(1).padStart(4)}  ${what}${now === undefined ? '' : ` of ${at(now)}, asked at ${at(asked)}`}`
    ))];
  });
}
