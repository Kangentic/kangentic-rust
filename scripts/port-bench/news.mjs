/**
 * How many messages a program sends its page about the agents. Each one wakes the page, however little is in it.
 *
 * The functions run in the page and use nothing from outside themselves. The counter hears everything a second time, so
 * nothing else is measured while it is there.
 */
import { sleep } from './cdp.mjs';

/** Electron sends one message for each of these, and the port one for each change of its list. */
const HEARD = ['onActivity', 'onEvent', 'onUsage', 'onStatus', 'onFirstOutput'];

/* global window, requestAnimationFrame */

async function startCounting({ heard }) {
  const count = { messages: 0, news: 0, inFrame: 0, mostInFrame: 0, framesWoken: 0, isOn: true, stop: () => {} };
  window.__portBenchNews = count;
  const came = (news) => {
    count.messages += 1;
    count.news += news;
    if (count.inFrame === 0) count.framesWoken += 1;
    count.inFrame += 1;
    count.mostInFrame = Math.max(count.mostInFrame, count.inFrame);
  };
  const nextFrame = () => {
    count.inFrame = 0;
    if (count.isOn) requestAnimationFrame(nextFrame);
  };
  requestAnimationFrame(nextFrame);
  const core = window.__TAURI__?.core;
  if (!core) {
    const ends = heard.filter((name) => typeof window.electronAPI.sessions[name] === 'function')
      .map((name) => window.electronAPI.sessions[name](() => came(1)));
    count.stop = () => { for (const end of ends) end(); };
    return;
  }
  const updates = new core.Channel();
  updates.onmessage = (text) => {
    const { change } = JSON.parse(text);
    // The first one is the whole state.
    if (change) came(Array.isArray(change.change) ? change.change.length : 1);
  };
  const number = await core.invoke('core_follow', { topic: 'app.push', updates });
  count.stop = () => { void core.invoke('core_unfollow', { number }); };
}

function stopCounting() {
  const { messages, news, mostInFrame, framesWoken, stop } = window.__portBenchNews;
  window.__portBenchNews.isOn = false;
  stop();
  return { messages, news, mostInFrame, framesWoken };
}

/** Counts for some time, and gives each number for a second. `mostInFrame` is the most messages between two frames. */
export async function countNews(page, milliseconds) {
  await page.evaluate(startCounting, { heard: HEARD });
  const startedAt = performance.now();
  await sleep(milliseconds);
  const { messages, news, mostInFrame, framesWoken } = await page.evaluate(stopCounting);
  const seconds = (performance.now() - startedAt) / 1000;
  return { messages: messages / seconds, news: news / seconds, framesWoken: framesWoken / seconds, mostInFrame };
}
