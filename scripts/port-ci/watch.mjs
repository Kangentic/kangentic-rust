// Waits for the checks of a pull request, or for the jobs of one run, and says only what changed:
//
//   node scripts/port-ci/watch.mjs pr 12
//   node scripts/port-ci/watch.mjs run 52488118085
//
// It ends on `Checks: green` with 0, on `Checks: red: <names>` with 1 as soon as one failed, and on `Checks: still running: <names>` with 8
// after nine minutes, which is less than a Bash call of an agent may take. Then start it again. `--to-the-end` waits for all of them
// after a red one too.
//
// `gh pr checks --watch` prints the whole table every time it looks, and an agent has to read all of it.
import { execFile } from 'node:child_process';
import { setTimeout as pause } from 'node:timers/promises';
import { isEntrypoint } from '../lib/is-entrypoint.mjs';

const REPOSITORY = ['--repo', 'Kangentic/kangentic-rust'];
const PASSED = new Set(['pass', 'skipping']);
/** The check that a merge needs. GitHub lists it only once all others are over, so a list without it is not whole. */
const GATE = 'Rust app';
const EVERY_MS = 20_000;
const MOST_MS = 9 * 60_000;

/** What `gh` answers as text. `gh pr checks` ends with an error while a check runs or is red, and its list is right all the same. */
const askGh = (args) => new Promise((resolve, reject) => {
  execFile('gh', [...args, ...REPOSITORY], { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 }, (error, text, complaint) => {
    if (error && text.trim() === '') reject(new Error(complaint.trim() || error.message));
    else resolve(text);
  });
});

const ofJob = ({ status, conclusion }) => {
  if (status !== 'completed') return 'pending';
  if (conclusion === 'success') return 'pass';
  return conclusion === 'skipped' ? 'skipping' : 'fail';
};

/** The checks as `{ name, state }`. An empty list is a push that GitHub has not begun with. */
export async function readChecks(kind, number, ask = askGh) {
  if (kind === 'run') {
    const { jobs, status } = JSON.parse(await ask(['run', 'view', number, '--json', 'jobs,status']));
    const rows = jobs.map((job) => ({ name: job.name, state: ofJob(job) }));
    // Jobs that wait for others are not in the list before their turn.
    return status === 'completed' ? rows : [...rows, { name: 'the run', state: 'pending' }];
  }
  try {
    const rows = JSON.parse(await ask(['pr', 'checks', number, '--json', 'name,bucket']));
    const checks = rows.map(({ name, bucket }) => ({ name, state: bucket === 'cancel' || (name === GATE && bucket === 'skipping') ? 'fail' : bucket }));
    return checks.some(({ name }) => name === GATE) ? checks : [...checks, { name: GATE, state: 'pending' }];
  } catch (error) {
    if (/no checks reported/.test(error.message)) return [];
    throw error;
  }
}

/** Waits, and gives back the last line and the number to end with. */
export async function watch(kind, number, { toTheEnd = false, ask = askGh, say = console.log, now = Date.now, wait = pause } = {}) {
  const until = now() + MOST_MS;
  const known = new Map();
  let failedToAsk = 0;
  for (;;) {
    let rows = null;
    try {
      rows = await readChecks(kind, number, ask);
      failedToAsk = 0;
    } catch (error) {
      failedToAsk += 1;
      if (failedToAsk === 3) throw error;
    }
    if (rows !== null) {
      for (const { name, state } of rows) {
        if (known.get(name) !== state && state !== 'pending' && state !== 'skipping') say(`${state}  ${name}`);
        known.set(name, state);
      }
      const red = rows.filter(({ state }) => state === 'fail').map(({ name }) => name);
      const open = rows.filter(({ state }) => state !== 'fail' && !PASSED.has(state)).map(({ name }) => name);
      const isOver = rows.length > 0 && open.length === 0;
      if (red.length > 0 && (isOver || !toTheEnd)) return { line: `Checks: red: ${red.join(', ')}`, status: 1 };
      if (isOver) return { line: 'Checks: green', status: 0 };
      if (now() >= until) return { line: `Checks: still running: ${open.join(', ') || 'none has begun'}`, status: 8 };
    }
    await wait(EVERY_MS);
  }
}

if (isEntrypoint(import.meta.url)) {
  const words = process.argv.slice(2);
  const [kind, number] = words.filter((word) => word !== '--to-the-end');
  if (!['pr', 'run'].includes(kind) || !/^\d+$/.test(number ?? '')) {
    console.error('Use: node scripts/port-ci/watch.mjs pr|run <number> [--to-the-end]');
    process.exitCode = 2;
  } else {
    try {
      const { line, status } = await watch(kind, number, { toTheEnd: words.includes('--to-the-end') });
      console.log(line);
      process.exitCode = status;
    } catch (error) {
      console.error(error instanceof Error ? error.message : String(error));
      process.exitCode = 2;
    }
  }
}
