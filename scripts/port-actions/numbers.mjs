/**
 * What the numbers of `scripts/port-actions.mjs` mean: whether the goal of its kind is met
 * (`meetsGoal`), how large the gap is, and the table. No file, process or page access, so the unit tier runs it.
 */
import { format, median, summarizeRuns } from '../port-bench/numbers.mjs';

/** What takes less than this for one action is left alone. */
const NOBODY_FEELS_MS = 1;
/** The goal of a drag in the first table of the goals, and so of every other movement. */
const DROPPED_GOAL_PERCENT = 0.2;

/**
 * The kinds of number.
 * `action` is what somebody feels, in ms: at least twice as fast as Electron, or within two frames. Never slower.
 * `call` is a program's question until its answer, in ms: at least twice as fast. No frame of the screen is in it.
 * `frames` is the share of frames dropped: at most half of Electron's, or the goal of a drag.
 * `cost` is what the app costs while it runs: at most half of Electron's.
 * `fact` helps to read another number, and has no goal of its own.
 */
const UNITS = { action: 'ms', call: 'ms', frames: '% dropped', cost: '', fact: '' };

/** Whether the port reaches the goal. Null when one of the two was not measured. */
export function meetsGoal(kind, electron, port, refreshMs) {
  if (kind === 'fact' || !Number.isFinite(electron) || !Number.isFinite(port)) return null;
  if (kind === 'call') return port < NOBODY_FEELS_MS || port <= electron / 2;
  if (kind === 'action') {
    // Both ends of a time fall on frames, so a gap below one frame says nothing.
    if (port > electron + refreshMs) return false;
    return port <= electron / 2 || port <= refreshMs * 2;
  }
  if (kind === 'frames') return port <= DROPPED_GOAL_PERCENT || port <= electron / 2;
  return port <= electron / 2;
}

/** Whether an action misses its goal by less than one frame, which one frame earlier or later decides. */
export function missesByAFrame(kind, electron, port, refreshMs) {
  return kind === 'action' && meetsGoal(kind, electron, port, refreshMs) === false
    && port <= electron + refreshMs && port - Math.max(electron / 2, refreshMs * 2) < refreshMs;
}

/** How many times Electron's number the port's is. Zero in both is the same, and zero in Electron alone has no ratio. */
export function ratioOf(electron, port) {
  if (!Number.isFinite(electron) || !Number.isFinite(port)) return null;
  if (electron === 0) return port === 0 ? 1 : Infinity;
  return port / electron;
}

/** One number over the runs of a program, with how many runs there were and how long after it the page still changed. */
function summaryOf(runs, name) {
  const samples = runs.map((run) => run.numbers[name]).filter(Boolean);
  const summary = summarizeRuns(samples);
  if (!summary) return null;
  const late = samples.filter((sample) => Number.isFinite(sample.settledMs)).map((sample) => sample.settledMs - sample.value);
  return { ...summary, runsMade: runs.length, lateMs: late.length > 0 ? median(late) : null };
}

/** Every number of both programs side by side, the largest gap first. What was not measured comes last. */
export function compareRuns(electronRuns, portRuns, refreshMs) {
  const names = new Map();
  for (const run of [...electronRuns, ...portRuns]) {
    for (const [name, number] of Object.entries(run.numbers)) if (!names.has(name)) names.set(name, number);
  }
  const rows = [...names].map(([name, { kind, row, unit }]) => {
    const electron = summaryOf(electronRuns, name);
    const port = summaryOf(portRuns, name);
    const ratio = ratioOf(electron?.middle, port?.middle);
    const judged = [kind, electron?.middle, port?.middle, refreshMs];
    return { name, row, kind, unit: unit ?? UNITS[kind], electron, port, ratio, met: meetsGoal(...judged), isNear: missesByAFrame(...judged) };
  });
  const gap = ({ ratio }) => Math.min(ratio ?? -1, Number.MAX_VALUE);
  return rows.sort((left, right) => gap(right) - gap(left));
}

function cell(summary, unit) {
  if (!summary) return 'not measured';
  const { middle, lowest, highest, runs, runsMade, slowPageRuns } = summary;
  return [
    `${format(middle)} (${format(lowest)} to ${format(highest)})${unit ? ` ${unit}` : ''}`,
    ...(runs < runsMade ? [`only ${runs} of ${runsMade} runs`] : []),
    ...(slowPageRuns > 0 ? [`the page drew slowly in ${slowPageRuns}`] : []),
  ].join(', ');
}

const ratioText = (ratio) => (ratio === null ? '' : ratio === Infinity ? 'Electron has 0' : ratio.toFixed(2));

/** What else used the computer: the middle of the runs, and the highest. */
const otherUse = (summary) => (Number.isFinite(summary?.outsideHighest) ? `${summary.outsideMiddle.toFixed(0)} (${summary.outsideHighest.toFixed(0)})` : '');

/** The rows as a table in Markdown. */
export function buildTable(rows) {
  return [
    '| Action | Electron | Port | Port / Electron | Goal | Other use in %, Electron | Port |',
    '|---|---|---|---|---|---|---|',
    ...rows.map(({ name, unit, electron, port, ratio, met, isNear }) => (
      `| ${name} | ${cell(electron, unit)} | ${cell(port, unit)} | ${ratioText(ratio)} | ${met === null ? '' : met ? 'met' : isNear ? 'missed by under a frame' : 'missed'} | ${otherUse(electron)} | ${otherUse(port)} |`
    )),
  ];
}

/** The rows whose page still changed more than two frames after the end of the time, which may have come too early. */
export function lateChanges(rows, refreshMs) {
  const late = (summary) => (summary?.lateMs > refreshMs * 2 ? `${format(summary.lateMs)} ms` : 'no');
  return rows
    .filter(({ electron, port }) => [electron, port].some((summary) => late(summary) !== 'no'))
    .map(({ name, electron, port }) => `- ${name}: Electron ${late(electron)}, port ${late(port)}`);
}

/** What has no number, in how many runs of a program, and why. */
export function skippedRows(label, runs) {
  const reasons = new Map();
  for (const { skipped } of runs) for (const [name, why] of Object.entries(skipped)) reasons.set(name, [...(reasons.get(name) ?? []), why]);
  return [...reasons].map(([name, whys]) => `- ${label}, ${name}, ${whys.length} of ${runs.length} runs: ${whys[0].split('\n')[0]}`);
}

/** What holding the page's thread added to each number, for the proof that a probe sees the page. */
export function heldTable(freeRuns, heldRuns, holdMs) {
  const rows = [`| Action | Free | Held ${holdMs} ms | Added |`, '|---|---|---|---|'];
  for (const { name, kind, electron: free, port: held } of compareRuns(freeRuns, heldRuns, 0)) {
    if ((kind === 'action' || kind === 'call') && free && held) {
      rows.push(`| ${name} | ${format(free.middle)} | ${format(held.middle)} | ${format(held.middle - free.middle)} |`);
    }
  }
  return rows;
}
