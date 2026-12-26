/**
 * Where a page spends its time, from a processor profile of the browser. The page has to keep the names of its
 * functions: `cargo run -p kangentic-app -- screens --names`.
 */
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
