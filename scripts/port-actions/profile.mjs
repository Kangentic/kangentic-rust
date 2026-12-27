/**
 * Where the time of an action goes in the page: the browser's own processor profile between a press and its
 * result, and what the page asked the core for in that time. For leads, never for a number: both cost time.
 */

/**
 * Runs in the page: note every question to the core and when its answer came. Only the port has this link, and
 * its page asks through `window.__TAURI__.core.invoke` (`crates/ui-kit/src/link/window.rs`), looked up at each call.
 */
function watchCore() {
  const core = window.__TAURI__?.core;
  if (!core || window.__portActionsCalls) return;
  const calls = [];
  window.__portActionsCalls = calls;
  const invoke = (command, given, ...rest) => {
    const entry = { name: given?.name ?? command, sentAt: performance.now(), answeredAt: null };
    calls.push(entry);
    const answer = core.invoke(command, given, ...rest);
    const note = () => { entry.answeredAt = performance.now(); };
    answer.then(note, note);
    return answer;
  };
  // Tauri freezes what it puts there, so the page gets a copy that differs in this one function.
  Object.defineProperty(window, '__TAURI__', { value: { ...window.__TAURI__, core: { ...core, invoke } }, configurable: true, writable: true });
}

function readCalls() {
  return window.__portActionsCalls ?? [];
}

function nameOf({ callFrame: { functionName, url, lineNumber } }) {
  const place = lineNumber === undefined ? '' : `, line ${lineNumber + 1}`;
  return `${functionName || `(no name${place})`}${url ? ` ${url.split('/').at(-1).slice(0, 40)}` : ''}`;
}

/** Add up the samples inside one span of page time by the names `namesOf` gives for each, the largest first. */
function addUp(profile, fromMicros, toMicros, limit, namesOf) {
  const times = new Map();
  let at = profile.startTime;
  profile.samples.forEach((sample, index) => {
    at += profile.timeDeltas[index];
    if (at < fromMicros || at > toMicros) return;
    for (const name of namesOf(sample)) times.set(name, (times.get(name) ?? 0) + (profile.timeDeltas[index + 1] ?? 0) / 1000);
  });
  return [...times].sort((left, right) => right[1] - left[1]).slice(0, limit).map(([name, milliseconds]) => ({ name, milliseconds: Number(milliseconds.toFixed(1)) }));
}

/** The names of the profile's functions with their own time, the largest first, inside one span of page time. A function of
 *  the browser itself comes with the function of the port that called it. */
export function busiest(profile, fromMicros, toMicros, limit = 15) {
  const nodes = new Map(profile.nodes.map((node) => [node.id, node]));
  const callers = new Map(profile.nodes.flatMap((node) => (node.children ?? []).map((child) => [child, node.id])));
  const names = new Map(profile.nodes.map((node) => {
    let caller = node.callFrame.url ? undefined : callers.get(node.id);
    while (caller !== undefined && !nodes.get(caller).callFrame.functionName.includes('kangentic_')) caller = callers.get(caller);
    return [node.id, [`${nameOf(node)}${caller === undefined ? '' : ` < ${nodes.get(caller).callFrame.functionName}`}`]];
  }));
  return addUp(profile, fromMicros, toMicros, limit, (sample) => names.get(sample));
}

/** The same with the time of all that each one called. A function that calls itself counts once. Of a page in wasm only the
 *  port's own functions count, because the library's take every place of the list. */
export function busiestWithCallees(profile, fromMicros, toMicros, limit = 80) {
  const nodes = new Map(profile.nodes.map((node) => [node.id, node]));
  const callers = new Map(profile.nodes.flatMap((node) => (node.children ?? []).map((child) => [child, node.id])));
  const stacks = new Map();
  const stackOf = (sample) => {
    if (!stacks.has(sample)) {
      const names = new Set();
      for (let at = sample; at !== undefined; at = callers.get(at)) {
        const { functionName, url } = nodes.get(at).callFrame;
        if (!url.endsWith('.wasm') || functionName.includes('kangentic_')) names.add(nameOf(nodes.get(at)));
      }
      stacks.set(sample, names);
    }
    return stacks.get(sample);
  };
  return addUp(profile, fromMicros, toMicros, limit, stackOf);
}

/** The stretches of 4 ms and more in which the page's thread worked without a pause of 2 ms, with what filled each. */
export function busyStretches(profile, fromMicros, toMicros) {
  const idle = new Set(profile.nodes.filter(({ callFrame }) => callFrame.functionName === '(idle)').map(({ id }) => id));
  const stretches = [];
  let at = profile.startTime;
  profile.samples.forEach((sample, index) => {
    at += profile.timeDeltas[index];
    const until = at + (profile.timeDeltas[index + 1] ?? 0);
    if (idle.has(sample) || at < fromMicros || at > toMicros) return;
    const last = stretches.at(-1);
    if (last && at - last.to < 2000) last.to = until;
    else stretches.push({ from: at, to: until });
  });
  return stretches.filter(({ from, to }) => to - from >= 4000).map(({ from, to }) => ({
    from: (from - fromMicros) / 1000, for: (to - from) / 1000,
    own: busiest(profile, from, to, 10), whole: busiestWithCallees(profile, from, to, 40),
  }));
}

/** Follow the page from now on. `mark` keeps the span of one action, and `end` says what filled each. */
export async function followPage(page) {
  await page.evaluate(watchCore);
  await page.send('Profiler.enable');
  await page.send('Profiler.setSamplingInterval', { interval: 250 });
  // The profile counts from a clock of its own, so the page's clock is read right before it starts.
  const startedAt = await page.evaluate(() => performance.now());
  await page.send('Profiler.start');
  const marks = [];
  return {
    mark: (name, note) => {
      if (note?.pressedAt !== undefined) marks.push({ name, ...note });
    },
    end: async () => {
      const { profile } = await page.send('Profiler.stop');
      const calls = await page.evaluate(readCalls);
      const micros = (time) => profile.startTime + (time - startedAt) * 1000;
      return marks.map((mark) => ({
        ...mark,
        stretches: busyStretches(profile, micros(mark.pressedAt), micros(mark.shownAt)),
        busiest: busiest(profile, micros(mark.pressedAt), micros(mark.shownAt)),
        busiestWithCallees: busiestWithCallees(profile, micros(mark.pressedAt), micros(mark.shownAt)),
        calls: calls.filter((call) => call.sentAt >= mark.pressedAt && call.sentAt <= mark.shownAt).map((call) => ({
          name: call.name,
          sentAfter: Math.round(call.sentAt - mark.pressedAt),
          tookMs: call.answeredAt === null ? null : Number((call.answeredAt - call.sentAt).toFixed(1)),
        })),
      }));
    },
  };
}
