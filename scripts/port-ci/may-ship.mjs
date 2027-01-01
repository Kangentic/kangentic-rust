// The first job of .github/workflows/rust-installers.yml. An installer for users is built only from a commit of main on which
// everything passed: each level of the tests on each system, and the share of lines that they run. A trial needs none of it.
//
//   node scripts/port-ci/may-ship.mjs     reads WHOM (trial or users), SYSTEM, PACKAGES_OF, STARTS and what GitHub says of the run
//
// It asks for whole runs of exactly this commit. The green check of a pull request is not enough, because that plays only what the pull
// request could break. Whatever cannot be read, is not over or is not there is a no.
import { isEntrypoint } from '../lib/is-entrypoint.mjs';
import { annotate } from './annotate.mjs';

/** Both have to have passed. The second one has the tests on macOS and the limit of the lines. */
export const WHOLE_RUNS = ['rust-ci.yml', 'rust-nightly.yml'];
/** These play everything. The others leave out what a change cannot break. */
const PLAYS_ALL = ['schedule', 'workflow_dispatch'];

/** Why an installer for users may not be built from this commit. Empty when it may. */
export async function whyNot({ commit, ref, ask }) {
  if (!/^[0-9a-f]{40}$/.test(commit ?? '')) return ['nobody says which commit this is'];
  const reasons = ref === 'refs/heads/main' ? [] : [`${ref || 'no branch'} is not main`];
  for (const workflow of WHOLE_RUNS) {
    try {
      const { workflow_runs: runs } = await ask(`actions/workflows/${workflow}/runs?head_sha=${commit}&per_page=100`);
      const [newest] = runs.filter((run) => run.head_sha === commit && PLAYS_ALL.includes(run.event)).sort((one, other) => Date.parse(other.created_at) - Date.parse(one.created_at));
      if (!newest) reasons.push(`${workflow} never ran whole on ${commit.slice(0, 10)}. Start it on main by hand, and come back when it is green`);
      else if (newest.status !== 'completed') reasons.push(`${workflow} still runs (${newest.id})`);
      else if (newest.conclusion !== 'success') reasons.push(`${workflow} ended with ${newest.conclusion} (${newest.id})`);
    } catch (error) {
      reasons.push(`${workflow} could not be read: ${error instanceof Error ? error.message : error}`);
    }
  }
  return reasons;
}

/** Gives back the exit code. */
export async function decide({ whom, system = 'all', packagesOf = '', starts = 'none', commit, ref, ask, say = console.log }) {
  if (packagesOf && (whom !== 'trial' || !/^\d+$/.test(packagesOf))) {
    say(`No installer: only a trial takes the packages of an earlier run, by its number. It got ${JSON.stringify(packagesOf)} for ${JSON.stringify(whom)}.`);
    return 1;
  }
  // Such a run leaves the updates out, and an installer for users has to have shown them.
  if (starts !== 'none' && whom !== 'trial') {
    say(`No installer: only a trial measures starts. It got ${JSON.stringify(starts)} for ${JSON.stringify(whom)}.`);
    return 1;
  }
  // Without the packages of Windows every job that measures is left out, and the run would be green.
  if (starts !== 'none' && !['all', 'windows'].includes(system)) {
    say(`Nothing to measure: starts are measured on Windows, and this run is of ${JSON.stringify(system)}.`);
    return 1;
  }
  if (whom === 'trial') {
    say('A trial. Nobody asked whether the tests passed, so it is not for users.');
    return 0;
  }
  const reasons = whom === 'users' ? await whyNot({ commit, ref, ask }) : [`${JSON.stringify(whom)} is neither trial nor users`];
  if (reasons.length === 0) say(`For users: every level passed on ${commit}, and the lines held.`);
  else {
    say(`No installer:\n${reasons.join('\n')}`);
    annotate('No installer for users', reasons.join('\n'), { say });
  }
  return reasons.length === 0 ? 0 : 1;
}

const asker = ({ GITHUB_REPOSITORY: repository, GITHUB_TOKEN: token }) => async (place) => {
  const response = await fetch(`https://api.github.com/repos/${repository}/${place}`, {
    headers: { Accept: 'application/vnd.github+json', Authorization: `Bearer ${token}`, 'X-GitHub-Api-Version': '2022-11-28' },
    signal: AbortSignal.timeout(20_000),
  });
  if (!response.ok) throw new Error(`${place} answered ${response.status}`);
  return response.json();
};

if (isEntrypoint(import.meta.url)) {
  const { WHOM: whom, SYSTEM: system, PACKAGES_OF: packagesOf, STARTS: starts, GITHUB_SHA: commit, GITHUB_REF: ref } = process.env;
  process.exitCode = await decide({ whom, system, packagesOf, starts, commit, ref, ask: asker(process.env) });
}
