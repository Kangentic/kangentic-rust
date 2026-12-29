// The last job of .github/workflows/rust-ci.yml, which is the one check a merge needs. It says for each job how it ended, and is
// green only when all are that check the code. It needs no package and no compiler.
//
//   node scripts/port-ci/gate.mjs     reads NEEDS, the `needs` of the job as JSON, and CHOSEN, true or false
//
// GitHub counts a skipped job as passed. So this asks each job for its result. The first job, scripts/port-ci/plan.mjs, says which
// have to run. One of those that was skipped is red, and so is a run without that answer. A run by hand for a part of the check has another name (see the job), so it never passes for the whole one.
import { isEntrypoint } from '../lib/is-entrypoint.mjs';

/** The job that says which of the others run. */
export const PLAN = 'plan';
/** Runs on a push to `main`, and when somebody asked for the caches. It says nothing about the code, so on `main` its run is red and not this. */
export const ONLY_ON_MAIN = ['libraries', 'kept-pages', 'kept-image'];
/** Jobs that run when somebody asked for a part. */
export const ONLY_CHOSEN = ['chosen-linux', 'chosen-windows'];

/** The jobs that the first one asked for. Undefined when it did not say. */
function plannedIn(needs) {
  if (needs[PLAN]?.result !== 'success') return undefined;
  try {
    const jobs = JSON.parse(needs[PLAN].outputs.jobs);
    return Array.isArray(jobs) ? jobs : undefined;
  } catch {
    return undefined;
  }
}

/** `needs` is what GitHub says of the jobs before this one. Gives back a line for each, and whether all is well. */
export function judge(needs, { isChosen }) {
  const planned = plannedIn(needs);
  const jobs = Object.entries(needs).map(([name, { result }]) => ({ name, result }));
  const isAsked = ({ name }) => ONLY_CHOSEN.includes(name);
  const whole = jobs.filter((job) => !isAsked(job) && ![PLAN, ...ONLY_ON_MAIN].includes(job.name));
  const asked = jobs.filter((job) => isAsked(job) || ONLY_ON_MAIN.includes(job.name));
  // A job nobody expected to run can still have failed.
  const isFine = ({ result }) => result === 'success' || result === 'skipped';
  const isGreen = isChosen
    ? asked.some(({ result }) => result === 'success') && asked.every(isFine)
    : planned !== undefined
      && planned.every((name) => whole.some((job) => job.name === name))
      && whole.every((job) => (planned.includes(job.name) ? job.result === 'success' : isFine(job)));
  const lines = jobs.map(({ name, result }) => `${name}: ${result}${result === 'skipped' && planned?.includes(name) ? ', but it had to run' : ''}`);
  return { lines: planned ? lines : [...lines, 'Nobody said which jobs have to run.'], isGreen };
}

export function main({ NEEDS: needs = '{}', CHOSEN: chosen }) {
  const isChosen = chosen === 'true';
  const { lines, isGreen } = judge(JSON.parse(needs), { isChosen });
  console.log(lines.join('\n'));
  if (isChosen) console.log('Only the part that somebody asked for ran. This is not the check of a pull request.');
  console.log(`Gate: ${isGreen ? 'passed' : 'failed'}`);
  return isGreen ? 0 : 1;
}

if (isEntrypoint(import.meta.url)) process.exitCode = main(process.env);
