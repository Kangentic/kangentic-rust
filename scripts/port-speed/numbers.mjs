// The arithmetic and the table of scripts/port-speed.mjs. No file and no process, so the unit tier runs it.
import { median } from '../port-bench/numbers.mjs';

const MARK = '@speed ';

/** The cases a program printed. Everything else it says goes past. */
export function readCases(output) {
  return output.split(/\r?\n/).filter((line) => line.startsWith(MARK)).map((line) => JSON.parse(line.slice(MARK.length)));
}

const spread = (values) => ({ middle: median(values), lowest: Math.min(...values), highest: Math.max(...values) });

/** One case over the runs of one program. The allocations and bytes are the same every time, but for a cache. */
function oneSide(runs) {
  if (runs.length === 0) return null;
  const last = runs[runs.length - 1];
  return {
    runs: runs.length,
    processor: spread(runs.map((run) => run.processor)),
    wall: spread(runs.map((run) => run.wall)),
    allocations: last.allocations ?? null,
    bytes: last.bytes ?? null,
    answers: [...new Set(runs.map((run) => run.answer))],
  };
}

/**
 * The cases of both programs side by side, in the order the port ran them. `original` and `port` hold one list of
 * cases per run. `times` is how many times the original's processor time the port's goes into, and `clearly` says that
 * even the port's worst run beat the original's best.
 */
export function compare(original, port) {
  const names = [...new Set([...port.flat(), ...original.flat()].map((one) => one.name))];
  return names.map((name) => {
    const [before, after] = [original, port].map((runs) => oneSide(runs.flat().filter((one) => one.name === name)));
    const both = before && after;
    const same = both ? before.answers.length === 1 && after.answers.length === 1 && before.answers[0] === after.answers[0] : null;
    return {
      name,
      original: before,
      port: after,
      times: both ? before.processor.middle / after.processor.middle : null,
      clearly: both ? after.processor.highest < before.processor.lowest : null,
      same,
    };
  });
}

/** Microseconds as a person reads them. */
export function time(microseconds) {
  if (microseconds < 1) return `${(microseconds * 1000).toFixed(0)} ns`;
  if (microseconds < 1000) return `${microseconds.toPrecision(3)} us`;
  if (microseconds < 1_000_000) return `${(microseconds / 1000).toPrecision(3)} ms`;
  return `${(microseconds / 1_000_000).toPrecision(3)} s`;
}

export function size(bytes) {
  if (bytes === null) return '';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toPrecision(3)} KB`;
  return `${(bytes / (1024 * 1024)).toPrecision(3)} MB`;
}

const shown = (side) => (side ? `${time(side.processor.middle)} (${time(side.processor.lowest)} to ${time(side.processor.highest)})` : 'not run');

/** The rows as a table for a results file. */
export function table(rows) {
  const lines = ['| Case | Original | Port | Faster | On the clock | Allocations | Bytes |', '| --- | --- | --- | --- | --- | --- | --- |'];
  for (const { name, original, port, times, clearly, same } of rows) {
    const faster = times === null ? '' : `${times.toPrecision(2).replace(/e\+?(\d+)/, (_all, power) => 'e' + power)} x${clearly || times < 1 ? '' : ', ranges overlap'}`;
    const wall = original && port ? `${time(original.wall.middle)}, ${time(port.wall.middle)}` : '';
    const bytes = [original, port].map((side) => size(side?.bytes ?? null)).filter(Boolean).join(', ');
    lines.push(`| ${name}${same === false ? ' **ANSWERS DIFFER**' : ''} | ${shown(original)} | ${shown(port)} | ${faster} | ${wall} | ${port?.allocations ?? ''} | ${bytes} |`);
  }
  return lines.join('\n');
}
