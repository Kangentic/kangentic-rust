/**
 * What the app asks of the computer and of its makers: to stay awake while an agent runs, the news from a feed on this
 * computer, and a look for an update. Each program tells by its own log when it holds the computer awake.
 */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';
import { makeHome, makeProject, openOnce, openProject, startProgram } from '../program.mjs';
import { until } from '../relay.mjs';
import { calm, report, reportEnds } from '../stored.mjs';
import { findToolServer, forgetToolServer, openToolServer, textOf } from '../tool-server.mjs';

const FEED = {
  announcements: [
    { id: 'for-all', title: 'For everyone', body: 'Some **news**.', links: [{ label: 'Read', url: 'https://example.invalid/news' }, { label: 'Unsafe', url: 'http://example.invalid/' }] },
    { id: 'with-parts', title: 'In parts', body: 'Two.', links: [], sections: [{ heading: 'One', body: 'First.' }, {}], priority: 5, publishedAt: '2026-01-02T03:04:05.000Z' },
    { id: 'other-system', title: 'Not here', body: 'x', links: [], platforms: ['darwin'] },
    { id: 'too-new', title: 'Not yet', body: 'x', links: [], minVersion: '99.0.0' },
    { id: 'over', title: 'Over', body: 'x', links: [], expiresAt: '2020-01-01T00:00:00.000Z' },
    { title: 'No id' },
  ],
};

function openFeed() {
  const asked = [];
  const server = http.createServer((request, response) => {
    asked.push(`${request.method} ${request.url}`);
    response.setHeader('content-type', 'application/json');
    response.end(JSON.stringify(FEED));
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => { resolve({ asked, url: `http://127.0.0.1:${server.address().port}/news.json`, close: () => server.close() }); });
  });
}

/** The boxes around the terminal that is shown, from the inside out, and the face it is drawn in. */
const measureTerminal = () => {
  const screen = [...document.querySelectorAll('.xterm-screen, [data-terminal-screen], canvas')].find((one) => one.getBoundingClientRect().width > 200);
  const boxes = [];
  for (let one = screen; one && one !== document.body; one = one.parentElement) {
    const { width, height } = one.getBoundingClientRect();
    boxes.push(`${one.tagName.toLowerCase()}.${String(one.className).split(' ').slice(0, 3).join('.')} ${width}x${height}`);
  }
  const viewport = screen?.closest('.xterm')?.querySelector('.xterm-viewport');
  const scrollbar = viewport ? viewport.offsetWidth - viewport.clientWidth : null;
  return { page: `${window.innerWidth}x${window.innerHeight} at ${window.devicePixelRatio}`, scrollbar, boxes: boxes.slice(0, 9) };
};

async function play(kind, home, folder, say) {
  forgetToolServer(folder);
  const feed = await openFeed();
  const said = {};
  // As a test the original asks for no news.
  const program = await startProgram(kind, home, { environment: { NODE_ENV: 'production', KANGENTIC_ANNOUNCEMENTS_URL: feed.url } });
  const ask = (group, method, ...given) => program.page.evaluate(
    ([name, call, values]) => Promise.resolve(window.electronAPI[name][call](...values)).then((value) => ({ value: value ?? null }), (error) => ({ refused: error.message })),
    [group, method, given],
  );
  try {
    const { id } = await openProject(program, folder);
    const tools = openToolServer(await findToolServer(folder));
    const holds = async () => textOf(await tools.call('kangentic_tail_logs', { limit: 2000 })).match(/\[STAY-AWAKE\] hold \w+/g) ?? [];
    const lanes = (await ask('swimlanes', 'list', id)).value;
    const lane = (name) => lanes.find((one) => one.name === name).id;
    const { value: task } = await ask('tasks', 'create', { title: 'Keeps it awake', description: '', swimlane_id: lane('To Do') }, id);
    said['awake: before an agent runs'] = await holds();
    await ask('tasks', 'move', { taskId: task.id, targetSwimlaneId: lane('Executing') }, id);
    await until('a running session', async () => (await ask('sessions', 'list')).value.some(({ status }) => status === 'running'));
    await sleep(3_000);
    said['awake: while an agent runs'] = await holds();
    say(`NOTE    ${kind}: the terminal ${JSON.stringify(await program.page.evaluate(measureTerminal))}`);
    await ask('config', 'set', { stayAwake: false });
    await sleep(1_500);
    said['awake: switched off'] = await holds();
    await ask('config', 'set', { stayAwake: true });
    await sleep(1_500);
    said['awake: switched on again'] = await holds();
    await ask('tasks', 'move', { taskId: task.id, targetSwimlaneId: lane('To Do') }, id);
    await until('the end of the session', async () => !(await ask('sessions', 'list')).value.some(({ status }) => status === 'running'));
    await sleep(3_000);
    said['awake: after the agent'] = await holds();

    // The first look comes ten seconds after the start.
    await until('the news', async () => (await ask('announcements', 'getHistory')).value?.length > 0, 30_000);
    said['news: what came'] = await ask('announcements', 'getHistory');
    said['news: how it was asked'] = feed.asked;
    said['news: read'] = [await ask('announcements', 'markRead', 'for-all'), await ask('announcements', 'markRead', 'nobody'), await ask('announcements', 'getHistory')];

    said['updates: the state'] = await ask('updater', 'getStatus');
    said['updates: a look'] = [await ask('updater', 'checkForUpdate', 'manual'), await ask('updater', 'getStatus')];
    said['updates: an install with nothing there'] = [await ask('updater', 'installUpdate'), await ask('updater', 'cancelInstall'), await ask('updater', 'getStatus')];
  } catch (error) {
    said['stopped at'] = error.message;
  } finally {
    await program.close();
    feed.close();
  }
  return said;
}

export async function checkSystem({ work, say, count }) {
  const base = path.join(work, 'system-base');
  const home = path.join(work, 'system-home');
  makeHome(home, { stayAwake: true, developer: { persistConsoleLogs: true } });
  const folder = makeProject(home, 'Harbor');
  await openOnce(home, folder);
  fs.cpSync(home, base, { recursive: true });
  const results = {};
  for (const kind of ['original', 'port']) {
    fs.rmSync(home, { recursive: true, force: true });
    fs.cpSync(base, home, { recursive: true });
    results[kind] = await play(kind, home, folder, say);
  }
  fs.writeFileSync(path.join(work, 'system.json'), JSON.stringify(results, null, 1));
  count(reportEnds('system', results));
  const { original, port } = results;
  for (const what of new Set([...Object.keys(original), ...Object.keys(port)])) count(report(`system: ${what}`, calm(original[what] ?? null), calm(port[what] ?? null)));
}
