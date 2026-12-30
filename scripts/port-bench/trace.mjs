/**
 * What a page's thread does by the browser's own names: scripts, styles, layout, paint and the rest. A processor profile
 * knows only functions, and half of a busy page's work is in none.
 */
import { sleep } from './cdp.mjs';

const CATEGORIES = ['devtools.timeline', 'disabled-by-default-devtools.timeline', 'toplevel', 'blink', 'cc'];

/** Milliseconds by name on the thread that draws the page, each without what runs inside it. */
export function byName(events) {
  const thread = events.find((event) => event.name === 'thread_name' && event.args.name === 'CrRendererMain' && events.some((other) => other.pid === event.pid && other.name === 'FunctionCall'));
  if (!thread) return [];
  const spans = events.filter((event) => event.ph === 'X' && event.pid === thread.pid && event.tid === thread.tid)
    .sort((left, right) => left.ts - right.ts || (right.dur ?? 0) - (left.dur ?? 0));
  const own = new Map();
  const open = [];
  const add = (name, microseconds, count) => {
    const row = own.get(name) ?? { milliseconds: 0, count: 0 };
    own.set(name, { milliseconds: row.milliseconds + microseconds / 1000, count: row.count + count });
  };
  for (const { name, ts, dur = 0 } of spans) {
    while (open.length > 0 && open.at(-1).end <= ts) open.pop();
    if (open.length > 0) add(open.at(-1).name, -dur, 0);
    add(name, dur, 1);
    open.push({ name, end: ts + dur });
  }
  return [...own].map(([name, row]) => ({ name, ...row })).sort((left, right) => right.milliseconds - left.milliseconds);
}

/** What the browser notes down while `work` runs. */
export async function recordTrace(page, traceConfig, work) {
  const complete = new Promise((resolve) => {
    const hear = (data) => {
      const message = JSON.parse(data.toString());
      if (message.method !== 'Tracing.tracingComplete') return;
      page.socket.off('message', hear);
      resolve(message.params.stream);
    };
    page.socket.on('message', hear);
  });
  await page.send('Tracing.start', { transferMode: 'ReturnAsStream', traceConfig });
  await work();
  await page.send('Tracing.end');
  const handle = await complete;
  let text = '';
  for (let isEnd = false; !isEnd;) {
    const { data, base64Encoded, eof } = await page.send('IO.read', { handle, size: 8 * 1024 * 1024 });
    text += base64Encoded ? Buffer.from(data, 'base64').toString() : data;
    isEnd = eof;
  }
  await page.send('IO.close', { handle });
  return JSON.parse(text).traceEvents;
}

/** Traces the page for a while, as lines to read. */
export async function tracePage(page, milliseconds) {
  const rows = byName(await recordTrace(page, { includedCategories: CATEGORIES }, () => sleep(milliseconds)));
  return ['what the page\'s thread did, ms a second and times a second', ...rows.slice(0, 40).map(({ name, milliseconds: spent, count }) => (
    `${(spent / milliseconds * 1000).toFixed(1).padStart(8)} ${(count / milliseconds * 1000).toFixed(0).padStart(6)}  ${name}`
  ))];
}
