// The first job of .github/workflows/rust-ci.yml. It says which of the others a pull request needs, and for which crates.
//
//   node scripts/port-ci/plan.mjs     reads what GitHub says of the run, and writes `jobs`, `crates` and `answer`
//
// There are three answers and no list of names or paths:
//   documents    only documents changed. The small checks, and nothing else.
//   crates       only files of crates changed. Clippy and tests for those and for what is built from them. The screens when the
//                page or the program that plays them is built from one of them, the container and end to end when the app is, or the
//                programs that play them.
//   everything   for all else, and for any doubt.
// No job asks the frozen Electron code for its answers again. The unit tests compare the Rust code with the saved ones every time, and
// `port-check.mjs --short` in Code Review asks again for those that a card changed.
//
// macOS is compiled only when a changed file has code of its own for it, because the account has 5 of those computers. The night does it
// each time, and plays the tests there too (rust-nightly.yml).
//
// Two states are known to be good: `main`, and what this pull request was when its check was green last. It is compared with both,
// and the one that leaves less counts. So one that only caught up plays what `main` brought. The last job reads `jobs` too, and a
// job of that list has to have passed.
//
// The whole check runs on `main` every night. When that finds what this let through, mend it here or take the choice out.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isEntrypoint } from '../lib/is-entrypoint.mjs';
import { affectedBy, changesALibrary, closest } from '../port-check-base.mjs';
import { needsMacos } from './macos.mjs';
import { APP, cratesOf, SCREEN_TESTS } from './steps.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

/** Always played: format, licenses, scripts and docs. */
const SMALL = ['checks'];
const OF_CRATES = ['lint', 'unit-tests-linux', 'unit-tests-windows', 'new-lines'];
const OF_MACOS = ['macos-check'];
/** Two kinds of tests play the page for canvases, and the same crate has the programs that play the screens and the whole app. */
const OF_PAGE = ['build-ui-page', 'build-ui-tests', 'build-app-pages', 'ui-tests'];
const OF_APP = ['build-app', 'build-app-pages', 'build-ui-tests', 'agent-tests', 'e2e-tests'];
export const JOBS = [...new Set([...SMALL, ...OF_CRATES, ...OF_MACOS, ...OF_PAGE, ...OF_APP])];

/** Text for people. In a folder of code it can be what a test reads, so there it is none. */
const isDocument = (file) => file.endsWith('.md') && !/^(?:crates|packages|scripts|src|tests)\//.test(file);

const crateOf = (file, crates) => crates.find(({ folder }) => file === folder || file.startsWith(`${folder}/`));

/**
 * What each crate reads outside its own folder, which Cargo does not know: a test helper of another crate that `#[path]` names, a
 * file that is compiled in, or a folder that a test walks. It is read from the paths in the source. `files` are all that Git knows.
 */
export function readsOutside({ files, crates, read }) {
  const known = new Set(files);
  const folders = new Set(files.flatMap((file) => file.split('/').slice(0, -1).map((_, index, parts) => parts.slice(0, index + 1).join('/'))));
  const found = new Map(crates.map(({ name }) => [name, { crates: new Set(), files: new Set(), readsFolder: false }]));
  for (const file of files) {
    const own = /\.(?:rs|ts)$/.test(file) ? crateOf(file, crates) : undefined;
    if (!own) continue;
    for (const [, before, slash, relative] of read(file).matchAll(/(include\w*!\(\s*|path = |env!\("CARGO_MANIFEST_DIR"\)\)\s*\.join\()?["'](\/?)((?:\.\/)?\.\.(?:\/[^"'\\\n]*)?)["']/g)) {
      const here = path.posix.dirname(file);
      // A module inside a module has a folder of its own.
      const bases = slash === '' && (!before?.startsWith('env!') && (before || file.endsWith('.ts'))) ? [here, `${here}/${path.posix.basename(file, '.rs')}`] : [own.folder];
      const place = bases.map((base) => path.posix.normalize(`${base}/${relative}`).replace(/\/$/, ''))
        // An import of TypeScript has no ending.
        .flatMap((one) => (file.endsWith('.ts') ? [`${one}.ts`, one] : [one]))
        .find((one) => known.has(one) || folders.has(one) || one === '.');
      if (place === undefined) continue;
      const other = crateOf(place, crates);
      const outside = found.get(own.name);
      if (other && other !== own) outside.crates.add(other.name);
      else if (known.has(place)) outside.files.add(place);
      else if (!other && before?.startsWith('env!') && (place === '.' || crates.some(({ folder }) => folder.startsWith(`${place}/`)))) outside.readsFolder = true;
    }
  }
  return found;
}

/** All crates that a page of `names` is built from, those included. */
function builtFrom(names, crates, reads) {
  const all = new Map(crates.map((one) => [one.name, one]));
  const found = new Set();
  const waiting = [...names];
  while (waiting.length > 0) {
    const next = waiting.pop();
    if (found.has(next) || !all.has(next)) continue;
    found.add(next);
    waiting.push(...all.get(next).pageIsBuiltFrom, ...reads.get(next).crates);
  }
  return found;
}

/** No names in `crates` means all of them. */
const everything = (crates, why) => ({ answer: 'everything', why, jobs: JOBS, crates: [], affected: new Set(crates.map(({ name }) => name)) });

/** What a pull request needs whose `changed` files are all that differs from a good state. `read` gives nothing for a file that is gone. */
export function planOf({ changed, crates, reads, read = () => '' }) {
  const compiledIn = new Set([...reads.values()].flatMap(({ files }) => [...files]));
  const code = changed.filter((file) => !isDocument(file) || compiledIn.has(file));
  if (code.length === 0) return { answer: 'documents', why: `${changed.length} changed files, and all are documents`, jobs: SMALL, crates: [], affected: new Set() };
  const ofMacos = needsMacos(code, read) ? OF_MACOS : [];
  const outside = code.find((file) => !crateOf(file, crates));
  if (outside) return { ...everything(crates, `${outside} is in no crate`), jobs: JOBS.filter((job) => !OF_MACOS.includes(job) || ofMacos.includes(job)) };

  const members = new Map(crates.map(({ name, folder, dependsOn }) => [name, { folder, dependsOn: [...dependsOn, ...reads.get(name).crates] }]));
  const affected = affectedBy({ changed: code, members });
  const edited = new Set(code.map((file) => crateOf(file, crates).name));
  // The screen tests have a page of their own, which is built from the app.
  const page = builtFrom([APP, ...crates.filter(({ dependsOn }) => dependsOn.includes(APP)).map(({ name }) => name)], crates, reads);
  const playsScreens = affectedBy({ changed: code, members: new Map(crates.map(({ name, folder, dependsOn }) => [name, { folder, dependsOn }])) }).has(SCREEN_TESTS);
  // A crate that no other is built from is started by a script, and Cargo cannot say by which.
  const isStarted = [...edited].some((name) => !crates.some(({ dependsOn }) => dependsOn.includes(name)));
  const jobs = [...new Set([
    ...SMALL, ...OF_CRATES, ...ofMacos,
    ...(isStarted || playsScreens || [...edited].some((name) => page.has(name)) ? OF_PAGE : []),
    ...(isStarted || playsScreens || affected.has(APP) ? OF_APP : []),
  ])];
  // Only their own tests read the other crates, so nothing else is built from what they read.
  for (const [name, { readsFolder }] of reads) if (readsFolder) affected.add(name);
  return { answer: 'crates', why: `${edited.size} crates changed, and ${affected.size} of ${crates.length} are built from them or read them`, jobs, crates: [...affected], affected };
}

const git = (...args) => execFileSync('git', args, { cwd: ROOT, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
const list = (text) => text.split('\0').filter(Boolean);
/** Our own crates stand in `Cargo.lock` too. When only those changed, a `Cargo.toml` says which crate it is. Without one nobody does, so the list counts. */
export function withoutOwnLock(changed, lockIn) {
  if (!changed.includes('Cargo.lock') || !changed.some((file) => file.endsWith('Cargo.toml'))) return changed;
  const [before, now] = [lockIn('before'), lockIn('now')];
  // Both ways, because a new library counts here too.
  return changesALibrary(before, now) || changesALibrary(now, before) ? changed : changed.filter((file) => file !== 'Cargo.lock');
}
/** A renamed file is one that is gone and one that is new. */
const changedSince = (commit) => withoutOwnLock(list(git('diff', '--name-only', '--no-renames', '-z', commit, 'HEAD')), (when) => git('show', `${when === 'now' ? 'HEAD' : commit}:Cargo.lock`));

/** How the last job names the commit whose check was green. */
export const TESTED = /^tested-([0-9a-f]{40})$/;

/** The commit that GitHub made of this pull request and `main` when its check was green last. */
export async function lastGreen({ branch, headRepository, ask }) {
  const { workflow_runs: runs } = await ask(`actions/workflows/rust-ci.yml/runs?event=pull_request&status=success&per_page=20&branch=${encodeURIComponent(branch)}`);
  // Two forks can have a branch of the same name.
  for (const run of runs.filter((one) => one.head_branch === branch && one.head_repository?.full_name === headRepository)) {
    const { artifacts } = await ask(`actions/runs/${run.id}/artifacts?per_page=100`);
    const commit = artifacts.map(({ name }) => TESTED.exec(name)?.[1]).find(Boolean);
    if (commit) return commit;
  }
  return undefined;
}

const asker = ({ GITHUB_REPOSITORY: repository, GITHUB_TOKEN: token }) => async (place) => {
  const response = await fetch(`https://api.github.com/repos/${repository}/${place}`, {
    headers: { Accept: 'application/vnd.github+json', Authorization: `Bearer ${token}`, 'X-GitHub-Api-Version': '2022-11-28' },
    signal: AbortSignal.timeout(20_000),
  });
  if (!response.ok) throw new Error(`${place} answered ${response.status}`);
  return response.json();
};

async function planOfPull(environment, crates, reads, read) {
  // GitHub checks out what the merge would be. Its first parent is `main`.
  const parents = git('rev-parse', 'HEAD^@').trim().split('\n');
  if (parents.length !== 2) return everything(crates, 'this is not the merge that GitHub makes of a pull request');
  const plans = [{ ...planOf({ changed: changedSince(parents[0]), crates, reads, read }), since: 'main' }];
  try {
    const commit = await lastGreen({ branch: environment.HEAD_BRANCH, headRepository: environment.HEAD_REPOSITORY, ask: asker(environment) });
    if (commit) {
      git('fetch', '--quiet', '--no-tags', '--depth=1', 'origin', commit);
      plans.push({ ...planOf({ changed: changedSince(commit), crates, reads, read }), since: `its own last green check (${commit.slice(0, 10)})` });
    }
  } catch (error) {
    console.log(`Its last green check is not known, so only main counts: ${error instanceof Error ? error.message.split('\n')[0] : error}`);
  }
  for (const { since, answer, why } of plans) console.log(`Compared with ${since}: ${answer}. ${why}`);
  return closest(plans);
}

/**
 * What a run plays that is not of a pull request. On `main` itself no line is new, so that job would pass with nothing looked at. A run by hand
 * can be of a branch.
 */
export function wholeRun(event) {
  const all = everything([], 'only a pull request leaves out what it cannot break');
  return event === 'workflow_dispatch' ? all : { ...all, jobs: JOBS.filter((job) => job !== 'new-lines') };
}

async function plan(environment) {
  if (environment.TESTED === 'true') return { answer: 'nothing', why: 'the pull request behind this push tested the same files', jobs: [], crates: [] };
  if (environment.GITHUB_EVENT_NAME !== 'pull_request') return wholeRun(environment.GITHUB_EVENT_NAME);
  const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const crates = cratesOf(JSON.parse(metadata).packages, ROOT);
  const files = list(git('ls-files', '-z'));
  const known = new Set(files);
  const read = (file) => (known.has(file) ? fs.readFileSync(path.join(ROOT, file), 'utf8') : '');
  return planOfPull(environment, crates, readsOutside({ files, crates, read }), read);
}

if (isEntrypoint(import.meta.url)) {
  let decided;
  try {
    decided = await plan(process.env);
  } catch (error) {
    decided = everything([], `it could not be worked out: ${error instanceof Error ? error.message.split('\n')[0] : error}`);
  }
  console.log(`Plan: ${decided.answer}, because ${decided.why}\nJobs: ${decided.jobs.join(' ')}\nCrates: ${decided.crates.join(' ') || 'no choice of them'}`);
  if (process.env.GITHUB_OUTPUT) fs.appendFileSync(process.env.GITHUB_OUTPUT, `answer=${decided.answer}\njobs=${JSON.stringify(decided.jobs)}\ncrates=${decided.crates.join(' ')}\n`);
}
