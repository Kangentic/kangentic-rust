/**
 * What `stand-in.rs` wrote down, and how much of a start it explains. No page, process or file access but the log, so the
 * unit tier can run it.
 */
import fs from 'node:fs';

/**
 * The longest wait on purpose between a shell's start and the command typed into it (`TYPE_AFTER`). Electron always
 * takes all of it. The port ends it when the shell says that it reads.
 */
const TYPING_WAIT_MS = 100;

/** Every event of the log from `offset` on, and where the next reading starts. A line that is still being written waits. */
export function readCalls(file, offset = 0) {
  if (!fs.existsSync(file)) return { events: [], end: 0 };
  const bytes = fs.readFileSync(file).subarray(offset);
  const whole = bytes.subarray(0, bytes.lastIndexOf(10) + 1);
  return { events: whole.toString('utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)), end: offset + whole.length };
}

/**
 * The stretches of time that belong to a program the app started, as `{ from, to, what }`. A shell counts while it
 * starts, and from a typed line until the agent starts. An agent counts until it drew. Every other program counts whole.
 * One that still runs has no end yet. `isBeside` marks a git that no start waits for: the status of a folder, and
 * all that begins after the shell did.
 */
export function outsideTimes(events) {
  const shellAt = events.find(({ event, program }) => event === 'start' && program === 'bash')?.at ?? Infinity;
  const times = [];
  const open = new Map();
  const typed = [];
  for (const { at, event, pid, program, args } of events) {
    const what = [program, ...args].join(' ');
    if (event === 'start') {
      if (program === 'claude' && typed.length > 0) times.push({ from: typed.shift().at, to: at, what: 'the shell runs the line' });
      open.set(pid, { from: at, what, isBeside: program === 'git' && (at > shellAt || args.includes('--no-optional-locks')) });
    } else if (event === 'line') {
      typed.push({ at, pid });
    } else if (open.has(pid)) {
      times.push({ ...open.get(pid), to: at });
      open.delete(pid);
    }
  }
  return [...times, ...[...open.values()].map((time) => ({ ...time, to: Infinity }))].sort((left, right) => left.from - right.from);
}

/** How much of `[from, to]` the times cover. Two that overlap count once. */
export function covered(times, from, to) {
  let total = 0;
  let reached = from;
  for (const time of [...times].sort((left, right) => left.from - right.from)) {
    const start = Math.max(reached, time.from);
    const end = Math.min(to, time.to);
    if (end <= start) continue;
    total += end - start;
    reached = end;
  }
  return total;
}

/** The wait on purpose of each shell, before the line that is typed into it. */
function typingWaits(events) {
  return events.filter(({ event }) => event === 'line').flatMap(({ at, pid }) => {
    const drew = events.findLast((one) => one.event === 'drew' && one.pid === pid && one.at <= at);
    return drew ? [{ from: Math.max(drew.at, at - TYPING_WAIT_MS), to: at }] : [];
  });
}

/**
 * The parts of one start: the whole, what was not the app, the wait on purpose, what is left for the app, and the
 * programs. With `isMany` it is the start of many, where a later one waits for git after the first one has its shell.
 * A wait beside a program that runs is the program's time, so nothing is taken from the app twice.
 */
export function partsOf(events, from, whole, { isMany = false } = {}) {
  const to = from + whole;
  const during = events.filter(({ at }) => at >= from && at <= to);
  const times = outsideTimes(events);
  const programs = times.filter(({ isBeside, what }) => !isBeside || (isMany && !what.includes('--no-optional-locks')));
  const outside = covered(programs, from, to);
  const wait = covered([...programs, ...typingWaits(during)], from, to) - outside;
  return {
    whole, outside, wait, own: Math.max(0, whole - outside - wait),
    programs: during.filter(({ event }) => event === 'start').length,
    beside: times.filter((time) => time.isBeside && time.from >= from && time.from <= to).length,
    git: during.filter(({ event, program }) => event === 'start' && program === 'git').length,
  };
}

/** The start step by step, for a reader: when each thing happened after the press. */
export function storyOf(events, from, seen) {
  const steps = [
    ...outsideTimes(events).filter(({ from: at }) => at >= from).map(({ from: at, to, what, isBeside }) => ({ at: at - from, for: to === Infinity ? null : to - at, what: `${isBeside ? '(beside) ' : ''}${what}` })),
    ...events.filter(({ at, event }) => at >= from && ['line', 'drew'].includes(event)).map(({ at, event, program }) => ({ at: at - from, for: 0, what: `${program}: ${event}` })),
    ...Object.entries(seen).map(([name, at]) => ({ at, for: 0, what: `page: ${name}` })),
  ];
  return steps.sort((left, right) => left.at - right.at)
    .map((step) => `${step.at.toFixed(1)} ${step.for === null ? '(still runs)' : step.for > 0 ? `+${step.for.toFixed(1)}` : ''} ${step.what.slice(0, 160)}`);
}
