/**
 * The arithmetic of scripts/port-bench.mjs. No file, process or page access, so the unit tier runs it.
 */

/** Above this share of the computer used by other programs, a number is rough. */
const ROUGH_OUTSIDE_PERCENT = 15;

/** The middle value. With an even count, the mean of the two in the middle. */
export function median(values) {
  if (values.length === 0) return null;
  const sorted = [...values].sort((left, right) => left - right);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

/**
 * One number over its runs: the middle value, the lowest and highest, the outside use, and in how many
 * runs the page drew too slowly. `samples` holds `{ value, outsidePercent, slowPage }`. One noisy run marks the number rough, because the
 * middle value can be that run.
 */
export function summarizeRuns(samples) {
  const measured = samples.filter((sample) => Number.isFinite(sample.value));
  if (measured.length === 0) return null;
  const values = measured.map((sample) => sample.value);
  const outside = measured.map((sample) => sample.outsidePercent).filter(Number.isFinite);
  const highestOutside = outside.length > 0 ? Math.max(...outside) : null;
  return {
    runs: measured.length,
    middle: median(values),
    lowest: Math.min(...values),
    highest: Math.max(...values),
    outsideMiddle: median(outside),
    outsideHighest: highestOutside,
    slowPageRuns: measured.filter((sample) => sample.slowPage).length,
    rough: highestOutside === null || highestOutside > ROUGH_OUTSIDE_PERCENT,
  };
}

export const format = (value) => (value >= 100 ? value.toFixed(0) : value.toFixed(1));

/** One cell of the start table. Empty for a step the program does not have. `startCount` is how many starts were made. */
export function startCell(summary, startCount) {
  if (!summary) return '';
  const spread = `${format(summary.middle)} (${format(summary.lowest)} to ${format(summary.highest)})`;
  return summary.runs < startCount ? `${spread}, only ${summary.runs} of ${startCount} starts` : spread;
}

/**
 * The order of the starts. Programs alternate, and every other round is reversed, so no program
 * always runs right after the same one. Round 0 warms up and is thrown away.
 */
export function runOrder(programCount, runs) {
  const order = [];
  for (let round = 0; round <= runs; round += 1) {
    const programs = Array.from({ length: programCount }, (_unused, index) => index);
    if (round % 2 === 1) programs.reverse();
    for (const program of programs) order.push({ round, program, warmUp: round === 0 });
  }
  return order;
}

/**
 * When each step of a start was done, in milliseconds after the program was started. The program's own
 * steps are times of day. The page counts from the moment it began to load, which it gives as one too.
 */
export function startSteps({ spawnedAt, marks, page, shown }) {
  const steps = { started: 0 };
  for (const [step, at] of Object.entries(marks)) steps[step] = at - spawnedAt;
  steps.page = page.origin - spawnedAt;
  for (const [step, after] of Object.entries(page.steps)) steps[step] = page.origin + after - spawnedAt;
  // The port says itself when its board is on the screen. For Electron the script looks.
  if (shown.board) steps.board ??= shown.board - spawnedAt;
  for (const step of ['window', 'click', 'all-cards']) if (shown[step]) steps[step] = shown[step] - spawnedAt;
  return steps;
}

/**
 * What a list of animation frame times says about dropped frames. A frame that took more than 1.6
 * refreshes was late, as in scripts/drag-perf-rig.mjs, and each whole refresh it covered beyond its
 * own was dropped.
 */
export function summarizeFrames(frameTimes, refreshMs) {
  const gaps = frameTimes.slice(1).map((time, index) => time - frameTimes[index]);
  if (gaps.length === 0) return null;
  const late = gaps.filter((gap) => gap > refreshMs * 1.6);
  const dropped = late.reduce((total, gap) => total + Math.round(gap / refreshMs) - 1, 0);
  return {
    frames: gaps.length,
    dropped,
    usualGapMs: median(gaps),
    longestGapMs: Math.max(...gaps),
  };
}

/** The dropped frames of several summaries together, as a share of all frames there should have been. */
export function droppedShare(summaries) {
  const frames = summaries.reduce((total, summary) => total + summary.frames, 0);
  const dropped = summaries.reduce((total, summary) => total + summary.dropped, 0);
  return (dropped / (frames + dropped)) * 100;
}

/** Whether a page draws at the display's rate. A page Chromium has slowed down gives false numbers. */
export function drawsAtFullRate(usualGapMs, refreshMs) {
  return Number.isFinite(usualGapMs) && Math.abs(usualGapMs - refreshMs) <= refreshMs * 0.15;
}

const CONSOLE_HOSTS = ['conhost.exe', 'openconsole.exe'];
/** What a browser calls its processes, and what they are. */
const BROWSER_KINDS = { 'gpu-process': 'graphics', renderer: 'page', 'crashpad-handler': 'crash handler' };
/** The first word after the port's program. Without one it is the window. */
const PORT_KINDS = {
  core: 'core', terminals: 'terminal host', 'search-worker': 'search worker', 'embed-worker': 'embedding worker',
  'dictation-worker': 'dictation worker',
};

/**
 * What a process is, by its name and what it was started with. Electron starts its pty host, its search and the other
 * workers in the same way, so they are one kind here.
 */
export function kindOfProcess(name, commandLine) {
  if (CONSOLE_HOSTS.includes(name)) return 'console host';
  const type = /--type=([\w-]+)/.exec(commandLine)?.[1];
  if (type === 'utility') {
    const service = /--utility-sub-type=([\w.]+)/.exec(commandLine)?.[1] ?? '';
    return service === 'node.mojom.NodeService' ? 'worker' : `helper: ${service.split('.')[0] || 'unknown'}`;
  }
  if (type) return BROWSER_KINDS[type] ?? type;
  // The second name of each is the one in the test container.
  if (['kangentic_chromium_pane.exe', 'chrome', 'chrome-headless-shell'].includes(name)) return 'browser';
  if (['electron.exe', 'electron'].includes(name)) return 'main process';
  if (['git.exe', 'git'].includes(name)) return 'git';
  const [, word = ''] = /^(?:"[^"]*"|\S+)\s*(\S*)/.exec(commandLine) ?? [];
  return PORT_KINDS[word] ?? 'window';
}

/** The memory of processes by kind, the largest first. */
export function partsByKind(processes, kindOf) {
  const parts = new Map();
  for (const entry of processes) {
    const kind = kindOf(entry);
    const part = parts.get(kind) ?? { kind, count: 0, privateBytes: 0, commitBytes: 0, threads: 0, cores: 0 };
    part.count += 1;
    for (const field of ['privateBytes', 'commitBytes', 'threads']) part[field] += entry[field];
    part.cores += entry.cores ?? 0;
    parts.set(kind, part);
  }
  return [...parts.values()].sort((left, right) => right.privateBytes - left.privateBytes);
}

/**
 * One table of parts: a row for each kind, and a cell for each program with its private working set, its commit, how
 * many processes and the processor cores they kept busy. `programs` holds a list of runs for each program, and a run is a list of parts. The middle of the runs.
 */
export function partsTable(labels, programs) {
  const kinds = [...new Set(programs.flat(2).map((part) => part.kind))];
  const megabytes = (bytes) => format(bytes / 1024 / 1024);
  const cellOf = (runs, pick) => {
    const found = runs.map(pick);
    if (found.every((part) => part.count === 0)) return '';
    const middle = (field) => median(found.map((part) => part[field]));
    const cores = middle('cores');
    const used = cores >= 0.005 ? `, ${cores.toFixed(2)} cores` : '';
    return `${megabytes(middle('privateBytes'))} / ${megabytes(middle('commitBytes'))} (${middle('count')})${used}`;
  };
  const together = (parts) => parts.reduce((sum, part) => ({
    count: sum.count + part.count, privateBytes: sum.privateBytes + part.privateBytes, commitBytes: sum.commitBytes + part.commitBytes,
    cores: sum.cores + part.cores,
  }), { count: 0, privateBytes: 0, commitBytes: 0, cores: 0 });
  const row = (name, pickOf) => `| ${name} | ${programs.map((runs) => (runs.length === 0 ? '' : cellOf(runs, pickOf))).join(' | ')} |`;
  return [
    `| MB in memory / asked for (processes) | ${labels.join(' | ')} |`,
    `|---|${labels.map(() => '---|').join('')}`,
    ...kinds.map((kind) => row(kind, (parts) => parts.find((part) => part.kind === kind) ?? { count: 0, privateBytes: 0, commitBytes: 0, cores: 0 })),
    row('together', together),
  ];
}

/** A number has to be this much higher, in part and in itself, before it counts as one that grows. */
const GROWS_BY_SHARE = 0.05;
const GROWS_BY = 2;

/**
 * Whether a number of a long run still grows. The first quarter warms up. After it each quarter has to be higher than the
 * one before, by its middle, so one high moment or a level that is reached late says nothing.
 */
export function growthOf(samples, name) {
  const work = samples.filter(({ phase }) => phase === 'work');
  const quarters = [0, 1, 2, 3].map((quarter) => {
    const those = work.slice(Math.floor((work.length * quarter) / 4), Math.floor((work.length * (quarter + 1)) / 4));
    return median(those.map(({ values }) => values[name] ?? 0));
  });
  const [, second, third, last] = quarters;
  const hours = ((work.at(-1)?.minute ?? 0) - (work[0]?.minute ?? 0)) / 60;
  const added = last - second;
  return {
    quarters,
    quiet: samples.find(({ phase }) => phase === 'quiet')?.values[name] ?? null,
    // The middles of the second and the last quarter are half of the run apart.
    perHour: hours > 0 ? added / (hours / 2) : 0,
    // A run of a few minutes has a quarter without a sample.
    grows: !quarters.includes(null) && second < third && third < last && added > GROWS_BY && added > second * GROWS_BY_SHARE,
  };
}

/** Every number of a long run, the ones that grow first. */
export function growthTable(samples) {
  const names = [...new Set(samples.flatMap(({ values }) => Object.keys(values)))].sort();
  const rows = names.map((name) => ({ name, ...growthOf(samples, name) }))
    .sort((left, right) => Number(right.grows) - Number(left.grows));
  return [
    '| Number | First quarter | Second | Third | Last | More in an hour | Agents paused | Grows |',
    '|---|---|---|---|---|---|---|---|',
    ...rows.map(({ name, quarters, quiet, perHour, grows }) => (
      `| ${name} | ${quarters.map((middle) => (middle === null ? '' : format(middle))).join(' | ')} | ${format(perHour)} | ${quiet === null ? '' : format(quiet)} | ${grows ? 'yes' : 'no'} |`
    )),
  ];
}

/**
 * How many terminals do not show the last line their agent wrote. `notes` is what each agent wrote down of itself, and
 * `pictures` the number in the last line of each terminal. Two agents can be at the same number, so each is taken once.
 */
export function lostPictures(notes, pictures, count) {
  const left = [...pictures];
  let lost = Math.max(0, count - notes.length);
  for (const { step, rows } of notes) {
    // The agent leaves the last row empty.
    const at = left.indexOf(step + rows - 1);
    if (at === -1) lost += 1;
    else left.splice(at, 1);
  }
  return { lost };
}

/** What a window may do with many busy agents: a key shows within 33 ms, a drag drops less than 1% of its frames, no output is lost. */
const LADDER_LIMITS = { key: 33, dropped: 1, lost: 0 };

/** Whether a step of the ladder passes. One with a number missing does not. */
export function passesStep({ key, dropped, lost, failed }) {
  return !failed && key <= LADDER_LIMITS.key && dropped < LADDER_LIMITS.dropped && lost === LADDER_LIMITS.lost;
}

/** The numbers that differ most from round to round, so their lowest and highest stand beside the middle. */
const SPREAD_OF = ['key', 'key90', 'dropped', 'longestFrame'];

/**
 * One step over its rounds: the middle of each number, with `spread` for the ones above. A picture lost in any round
 * is lost, and a page that drew slowly in any round is marked. A round that failed says why, and the others still count.
 */
export function middleStep(rounds) {
  if (rounds.length === 1) return rounds[0];
  const good = rounds.filter(({ failed }) => !failed);
  const failed = rounds.find((row) => row.failed)?.failed;
  const taken = (field) => good.map((row) => row[field]).filter(Number.isFinite);
  const fields = [...new Set(good.flatMap(Object.keys))].filter((field) => taken(field).length > 0);
  const step = Object.fromEntries(fields.map((field) => [field, median(taken(field))]));
  const lost = taken('lost');
  return {
    ...step,
    agents: rounds[0].agents,
    rounds: good.length,
    ...(lost.length > 0 ? { lost: Math.max(...lost) } : {}),
    ...(good.some(({ slowPage }) => slowPage) ? { slowPage: true } : {}),
    spread: Object.fromEntries(SPREAD_OF.filter((field) => taken(field).length > 0)
      .map((field) => [field, { lowest: Math.min(...taken(field)), highest: Math.max(...taken(field)) }])),
    ...(failed ? { failed: `${rounds.length - good.length} of ${rounds.length} rounds: ${failed}` } : {}),
  };
}

const spreadText = ({ spread }, field) => (spread?.[field] ? ` [${format(spread[field].lowest)} to ${format(spread[field].highest)}]` : '');

export const LADDER_COLUMNS = [
  { name: 'Agents', of: ({ agents }) => String(agents) },
  { name: 'Passes', of: (row) => (row.failed ? `no: ${row.failed}` : `${passesStep(row) ? 'yes' : 'no'}${row.slowPage ? ', the page drew slowly' : ''}`) },
  { name: 'Key to letter, ms', of: (row) => `${format(row.key)}${spreadText(row, 'key')}` },
  { name: '9 of 10 keys, ms', of: (row) => `${format(row.key90)}${spreadText(row, 'key90')}` },
  { name: 'Frames dropped in a drag, %', of: (row) => `${format(row.dropped)}${spreadText(row, 'dropped')}` },
  { name: 'Longest frame, ms', of: (row) => `${format(row.longestFrame)}${spreadText(row, 'longestFrame')}` },
  { name: 'Pictures lost', of: ({ lost }) => String(lost) },
  { name: 'Redraws a second (slowest agent)', of: ({ redraws, slowestRedraws }) => `${format(redraws)} (${format(slowestRedraws)})` },
  { name: 'News to the page a second (messages)', of: ({ news, newsMessages }) => `${format(news)} (${format(newsMessages)})` },
  { name: 'Most messages in a frame', of: ({ mostInFrame }) => format(mostInFrame) },
  { name: 'Program, cores', of: ({ programCores }) => programCores.toFixed(2) },
  { name: 'Agents, cores', of: ({ agentCores }) => agentCores.toFixed(2) },
  { name: 'Whole container, cores', of: ({ containerCores }) => containerCores.toFixed(2) },
  { name: 'Held up by its limit, %', of: ({ heldUpShare }) => format(heldUpShare) },
  { name: 'Program, MB', of: ({ programMegabytes }) => format(programMegabytes) },
  { name: 'Agents, MB', of: ({ agentMegabytes }) => format(agentMegabytes) },
  { name: 'Whole container, MB', of: ({ containerMegabytes }) => format(containerMegabytes) },
];

/** One step as cells. A number that was not taken is an empty cell. */
export function ladderRow(row) {
  return LADDER_COLUMNS.map(({ of }) => {
    try {
      return of(row);
    } catch {
      return '';
    }
  });
}

export function ladderTable(results) {
  return [
    `| Program | ${LADDER_COLUMNS.map(({ name }) => name).join(' | ')} |`,
    `|---|${LADDER_COLUMNS.map(() => '---|').join('')}`,
    ...results.flatMap(({ label, rows }) => rows.map((row) => `| ${label} | ${ladderRow(row).join(' | ')} |`)),
  ];
}
