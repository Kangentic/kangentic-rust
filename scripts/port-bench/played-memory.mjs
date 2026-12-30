// What the memory of the port's page does under one kind of work, at many times the usual rate, so that hours pass in a
// minute. On this computer, with no agent: a script in the page plays them (`played-agents.mjs`).
//
//   node scripts/port-bench/played-memory.mjs --program port:<exe> --template <folder>
//
//   --program <p>      port:<exe>. Repeat it to compare
//   --template <dir>   the seeded home, as in played.mjs
//   --work <list>      none, news, output, windows (default all). Each has a start of its own
//   --agents <n>       busy agents (default 20)
//   --seconds <n>      how long each lasts (default 60)
//   --dump             also says which parts of the browser grew
//   --trace            also says what the page's thread did for three seconds of the work
//   --out <folder>     where results.json goes (default a new temporary folder)
//
// After the work it waits, still with busy agents, and then has the browser collect its garbage. What goes away then was
// waste, and what stays is held by somebody.
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { clickOn, installClock, waitUntilShown } from '../port-actions/press.mjs';
import { sleep } from './cdp.mjs';
import { inPlayedWindow, inTurns, preparePlayed } from './played-window.mjs';
import { tracePage } from './trace.mjs';

const MB = 1024 * 1024;
const SETTLE_MS = 8000;
const SAMPLES = 4;
const TASK_WINDOW = '[data-testid="task-detail-dialog"]';

const { values: options } = parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    template: { type: 'string' },
    work: { type: 'string', default: 'none,news,output,windows' },
    agents: { type: 'string', default: '20' },
    seconds: { type: 'string', default: '60' },
    dump: { type: 'boolean', default: false },
    trace: { type: 'boolean', default: false },
    out: { type: 'string' },
  },
});

/** The size of the memory of each WebAssembly program in the page. The browser collects garbage for this answer. */
async function programMemory(page) {
  const { result: kind } = await page.send('Runtime.evaluate', { expression: 'WebAssembly.Memory.prototype' });
  const { objects } = await page.send('Runtime.queryObjects', { prototypeObjectId: kind.objectId });
  const { result } = await page.send('Runtime.callFunctionOn', {
    objectId: objects.objectId, returnByValue: true, functionDeclaration: 'function () { return this.reduce((sum, memory) => sum + memory.buffer.byteLength, 0); }',
  });
  await page.send('Runtime.releaseObject', { objectId: objects.objectId });
  return result.value;
}

async function sampleOf({ page, openWindow }) {
  const { programParts } = openWindow()();
  const heap = await page.send('Runtime.getHeapUsage');
  const { metrics } = await page.send('Performance.getMetrics');
  const count = (name) => metrics.find((metric) => metric.name === name)?.value ?? 0;
  const of = (kind) => programParts.find((part) => part.kind === kind) ?? { privateBytes: 0, commitBytes: 0, count: 0 };
  return {
    page: of('page').privateBytes / MB, asked: of('page').commitBytes / MB, pages: of('page').count, graphics: of('graphics').privateBytes / MB,
    heap: heap.usedSize / MB, heapWhole: heap.totalSize / MB, embedder: (heap.embedderHeapUsedSize ?? 0) / MB, buffers: (heap.backingStorageSize ?? 0) / MB,
    nodes: count('Nodes'), listeners: count('JSEventListeners'),
  };
}

/** The megabytes of each part of the page's process, as the browser's own memory dump has them. */
async function dumpOf(page) {
  const complete = new Promise((resolve) => {
    const hear = (data) => {
      const message = JSON.parse(data.toString());
      if (message.method !== 'Tracing.tracingComplete') return;
      page.socket.off('message', hear);
      resolve(message.params.stream);
    };
    page.socket.on('message', hear);
  });
  await page.send('Tracing.start', { transferMode: 'ReturnAsStream', traceConfig: { includedCategories: ['disabled-by-default-memory-infra', '__metadata'], memoryDumpConfig: { triggers: [] } } });
  await page.send('Tracing.requestMemoryDump', { levelOfDetail: 'detailed' });
  await page.send('Tracing.end');
  const handle = await complete;
  let text = '';
  for (let isEnd = false; !isEnd;) {
    const { data, base64Encoded, eof } = await page.send('IO.read', { handle, size: 8 * MB });
    text += base64Encoded ? Buffer.from(data, 'base64').toString() : data;
    isEnd = eof;
  }
  await page.send('IO.close', { handle });
  const parts = {};
  for (const event of JSON.parse(text).traceEvents) {
    for (const [name, { attrs }] of Object.entries(event.args?.dumps?.allocators ?? {})) {
      const size = attrs?.effective_size ?? attrs?.size;
      // Two levels say which part it is, and a part of a part is counted in it already.
      if (!size || name.split('/').length > 3) continue;
      const key = `${event.pid} ${name.replace(/0x[0-9a-f]+/gi, '#')}`;
      parts[key] = (parts[key] ?? 0) + parseInt(size.value, 16) / MB;
    }
  }
  return parts;
}

const line = (sample) => Object.entries(sample).map(([name, value]) => `${name} ${value.toFixed(value < 100 ? 1 : 0)}`).join(', ');

const WORK = {
  none: async (played, until) => { await sleep(until - Date.now()); },
  news: async ({ page }, until) => {
    await page.evaluate(() => { window.__hurry = setInterval(window.__played.hurry.callTools, 50); });
    await sleep(until - Date.now());
    await page.evaluate(() => clearInterval(window.__hurry));
  },
  output: async ({ page }, until) => {
    await page.evaluate(() => { window.__hurry = setInterval(window.__played.hurry.print, 5); });
    await sleep(until - Date.now());
    await page.evaluate(() => clearInterval(window.__hurry));
  },
  windows: async ({ page, screen, taskIds }, until) => {
    let opened = 0;
    for (; Date.now() < until; opened += 1) {
      await clickOn(page, screen.cardOf(taskIds[opened % 5]));
      await waitUntilShown(page, { present: [TASK_WINDOW] }, 10_000);
      await sleep(250);
      await clickOn(page, `${TASK_WINDOW} [data-testid="task-detail-close"]`);
      await waitUntilShown(page, { gone: [TASK_WINDOW] }, 10_000);
    }
    return opened;
  },
};

function measure(opened, name) {
  return inPlayedWindow(opened, async (played) => {
    const { page, startAgents } = played;
    const samples = [];
    const take = async (when) => {
      const sample = await sampleOf(played);
      samples.push({ when, ...sample });
      console.log(`  ${when.padEnd(12)} ${line(sample)}`);
    };
    await page.evaluate(installClock, { holdMs: 0 });
    await startAgents(Number(options.agents));
    await sleep(SETTLE_MS);
    const programBefore = await programMemory(page);
    const partsBefore = options.dump ? await dumpOf(page) : null;
    await sleep(2000);
    await take('before');
    const told = await page.evaluate(() => window.__played.told);
    const from = Date.now();
    const wholeMs = Number(options.seconds) * 1000;
    const work = WORK[name](played, from + wholeMs);
    if (options.trace) console.log((await tracePage(page, 3000)).join('\n'));
    for (let index = 1; index < SAMPLES; index += 1) {
      await sleep(Math.max(0, from + (wholeMs * index) / SAMPLES - Date.now()));
      await take(`${((wholeMs * index) / SAMPLES / 1000).toFixed(0)} s`);
    }
    const count = await work;
    await take('at its end');
    await sleep(SETTLE_MS);
    await take('rested');
    const partsAfter = options.dump ? await dumpOf(page) : null;
    await page.send('HeapProfiler.collectGarbage');
    await sleep(3000);
    await take('collected');
    const programAfter = await programMemory(page);
    const news = await page.evaluate(() => window.__played.told) - told;
    console.log(`  the program's own memory ${(programBefore / MB).toFixed(1)} MB, then ${(programAfter / MB).toFixed(1)}. ${news} news${count === undefined ? '' : `, ${count} windows`}`);
    if (partsBefore) {
      const grown = Object.keys(partsAfter).map((part) => ({ part, was: partsBefore[part] ?? 0, is: partsAfter[part] }))
        .sort((left, right) => (right.is - right.was) - (left.is - left.was)).slice(0, 25);
      for (const { part, was, is } of grown) console.log(`    ${(is - was).toFixed(1).padStart(7)}  ${was.toFixed(1).padStart(7)} to ${is.toFixed(1).padStart(7)}  ${part}`);
    }
    return { name, samples, programBefore, programAfter, news, count, partsBefore, partsAfter };
  });
}

async function main() {
  const names = options.work.split(',');
  const unknown = names.find((name) => !WORK[name]);
  if (unknown) throw new Error(`There is no work "${unknown}". There are ${Object.keys(WORK).join(', ')}`);
  const { programs, labels, seeded, out, logFile, freshHome, clear } = await preparePlayed(options);
  const runs = programs.map(() => []);
  for (const name of names) {
    await inTurns(programs, 1, async (at) => {
      console.log(`${labels[at]}, ${name}`);
      runs[at].push(await measure({ program: programs[at], home: freshHome(), seeded, hostProgram: null, logFile }, name));
      fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify({ labels, runs }));
    });
  }
  console.log(`\nWritten to ${out}`);
  clear();
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
