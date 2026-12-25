// Runs in the page of the original and in the port's, and is the same file for both: `window.measureSpeed(runs)` answers
// with the milliseconds of each case.
//
// A page nobody looks at gets no frames, so this counts the work itself: from the call until the page has nothing more
// to do, with its layout. The page is asked for its layout, and between the pieces of work a message is waited for, which
// a hidden page still gets at once. A piece shorter than IDLE is the waiting itself.
(() => {
  const IDLE = 0.3;
  const channel = new MessageChannel();
  const turn = () => new Promise((resolve) => { channel.port1.onmessage = resolve; channel.port2.postMessage(0); });
  const settle = async () => {
    let busy = 0;
    for (let quiet = 0; quiet < 30;) {
      const before = performance.now();
      await turn();
      document.body.offsetHeight;
      const took = performance.now() - before;
      if (took > IDLE) { busy += took; quiet = 0; } else quiet += 1;
    }
    return busy;
  };
  const timed = async (does) => {
    const before = performance.now();
    does();
    document.body.offsetHeight;
    return performance.now() - before + await settle();
  };
  const count = (selector) => document.querySelectorAll(`[data-drawn] ${selector}`).length;
  const CARDS = '[data-task-id]';
  // The input, the kind of screen, what says that it is there, and what then happens on it.
  const SCREENS = [
    ['board-100', 'board', CARDS, []],
    ['board-1000', 'board', CARDS, ['title', 'activity', 'search flow', 'search ']],
    ['table-5000', 'table', '[data-testid="row"]', []],
    ['markdown-long', 'markdown', 'li', []],
    ['markdown-many', 'markdown', 'li', []],
    ['conversation-1000', 'conversation', '[data-turn-uuid]', ['turn']],
  ];
  window.measureSpeed = async (runs, only = '') => {
    const { speed } = window;
    const times = {};
    const answers = {};
    const note = (name, time, answer) => { (times[name] ??= []).push(Number(time.toFixed(2))); (answers[name] ??= new Set()).add(answer); };
    for (const [input, kind, selector, changes] of SCREENS.filter(([input]) => input.includes(only))) {
      const text = await (await fetch(`/inputs/${input}.json`)).text();
      // The first run warms the page up.
      for (let run = -1; run < runs; run += 1) {
        speed.prepare(kind, text);
        await settle();
        const drawn = await timed(() => speed.draw('', ''));
        const answer = `${count(selector)} of ${document.querySelectorAll('[data-drawn] *').length}`;
        if (run >= 0) note(`draw ${input}`, drawn, answer);
        else times[`first ${input}`] = [Number(drawn.toFixed(2))];
        for (const change of changes) {
          const took = await timed(() => speed.change(change, ''));
          if (run >= 0) note(`${change.trim()} ${input}`, took, count(selector));
        }
        const cleared = await timed(() => speed.clear('', ''));
        if (run >= 0) note(`clear ${input}`, cleared, count(selector));
      }
    }
    return Object.entries(times).map(([name, all]) => {
      const sorted = all.toSorted((one, other) => one - other);
      const middle = sorted[Math.floor(sorted.length / 2)];
      return `${name} | ${middle} ms (${sorted[0]} to ${sorted.at(-1)}) | ${[...answers[name] ?? []].join(' or ')}`;
    }).join('\n');
  };

  // Where the time of the cases goes: the functions that ran most, by themselves and with what they called. It needs a
  // page built with `--names`, and the header the server sends.
  window.profileSpeed = async (only, runs = 5, count = 45) => {
    const profiler = new Profiler({ sampleInterval: 1, maxBufferSize: 200_000 });
    await window.measureSpeed(runs, only);
    const { frames, stacks, samples } = await profiler.stop();
    const [own, whole] = [new Map(), new Map()];
    const add = (map, name) => map.set(name, (map.get(name) ?? 0) + 1);
    for (const { stackId } of samples) {
      const names = [];
      for (let at = stackId; at !== undefined; at = stacks[at].parentId) names.push(frames[stacks[at].frameId].name || '(no name)');
      if (names.length > 0) add(own, names[0]);
      new Set(names).forEach((name) => add(whole, name));
    }
    const top = (map) => [...map].toSorted((one, other) => other[1] - one[1]).slice(0, count).map(([name, times]) => `${(times * 100 / samples.length).toFixed(1)}% ${name}`).join('\n');
    return `${samples.length} samples\n\nby itself\n${top(own)}\n\nwith what it calls\n${top(whole)}`;
  };
})();
