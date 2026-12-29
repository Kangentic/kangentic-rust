// The last job of .github/workflows/rust-ci.yml, which is the one check a merge needs. It says for each job how it ended, and is
// green only when all are that check the code. It needs no package and no compiler.
//
//   node scripts/port-ci/gate.mjs     reads NEEDS, the `needs` of the job as JSON, and CHOSEN and TESTED, each true or false
//
// GitHub counts a skipped job as passed. So this asks each job for its result, and a job that should have run and was skipped
// is red. A run by hand for a part of the check has another name (see the job), so it never passes for the whole one.
import { isEntrypoint } from '../lib/is-entrypoint.mjs';

/** Jobs that run on a push to `main` only. Neither says anything about the code, so one that failed turns its run red and not this. */
export const ONLY_ON_MAIN = ['tested-tree', 'libraries'];
/** Jobs that run when somebody asked for a part. */
export const ONLY_CHOSEN = ['chosen-linux', 'chosen-windows'];

/** `needs` is what GitHub says of the jobs before this one. Gives back a line for each, and whether all is well. */
export function judge(needs, { isChosen, isTested }) {
  const jobs = Object.entries(needs).map(([name, { result }]) => ({ name, result }));
  const isAsked = ({ name }) => ONLY_CHOSEN.includes(name);
  const whole = jobs.filter((job) => !isAsked(job) && !ONLY_ON_MAIN.includes(job.name));
  const asked = jobs.filter(isAsked);
  // A job nobody expected to run can still have failed.
  const isFine = ({ result }) => result === 'success' || result === 'skipped';
  const isGreen = isChosen
    ? asked.some(({ result }) => result === 'success') && asked.every(isFine)
    : whole.length > 0 && whole.every(({ result }) => result === 'success' || (isTested && result === 'skipped'));
  return { lines: jobs.map(({ name, result }) => `${name}: ${result}`), isGreen };
}

export function main({ NEEDS: needs = '{}', CHOSEN: chosen, TESTED: tested }) {
  const isChosen = chosen === 'true';
  const isTested = tested === 'true';
  const { lines, isGreen } = judge(JSON.parse(needs), { isChosen, isTested });
  console.log(lines.join('\n'));
  if (isChosen) console.log('Only the part that somebody asked for ran. This is not the check of a pull request.');
  if (isTested) console.log('The pull request behind this push tested the same files, so nothing ran again.');
  console.log(`Gate: ${isGreen ? 'passed' : 'failed'}`);
  return isGreen ? 0 : 1;
}

if (isEntrypoint(import.meta.url)) process.exitCode = main(process.env);
