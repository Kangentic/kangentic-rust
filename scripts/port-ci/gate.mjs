// The last job of .github/workflows/rust-ci.yml, which is the one check a merge needs. It says for each job how it ended, and is
// green only when all are that check the code. It needs no package and no compiler.
//
//   node scripts/port-ci/gate.mjs     reads NEEDS, the `needs` of the job as JSON
//
// GitHub counts a skipped job as passed. So this asks each job for its result. The first job, scripts/port-ci/plan.mjs, says which
// have to run. One of those that was skipped is red, and so is a run without that answer.
import { isEntrypoint } from '../lib/is-entrypoint.mjs';

/** The job that says which of the others run. */
export const PLAN = 'plan';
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
export function judge(needs) {
  const planned = plannedIn(needs);
  const jobs = Object.entries(needs).map(([name, { result }]) => ({ name, result }));
  const others = jobs.filter(({ name }) => name !== PLAN);
  // A job nobody expected to run can still have failed.
  const isFine = ({ name, result }) => result === 'success' || (result === 'skipped' && !planned.includes(name));
  const isGreen = planned !== undefined && planned.every((name) => others.some((job) => job.name === name)) && others.every(isFine);
  const lines = jobs.map(({ name, result }) => `${name}: ${result}${result === 'skipped' && planned?.includes(name) ? ', but it had to run' : ''}`);
  return { lines: planned ? lines : [...lines, 'Nobody said which jobs have to run.'], isGreen };
}

export function main({ NEEDS: needs = '{}' }) {
  const { lines, isGreen } = judge(JSON.parse(needs));
  console.log(lines.join('\n'));
  console.log(`Gate: ${isGreen ? 'passed' : 'failed'}`);
  return isGreen ? 0 : 1;
}

if (isEntrypoint(import.meta.url)) process.exitCode = main(process.env);
