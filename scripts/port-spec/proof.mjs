/**
 * The list that a proof of moved screen tests ends with: which new files are proven, and with which text of the old and the new file.
 * `same-tests.mjs` plays the files and moves those that this list calls proven. Both go with the last file in TypeScript.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileOf, helpersOf, specsNamed } from './files.mjs';
import { aroundEndToEnd, casesIn, isRust, partsOf, RUST_FOLDERS, tierOf } from './rust-screens.mjs';

const REPOSITORY = 'Kangentic/kangentic-rust';
/** The name of `.github/workflows/rust-part.yml`, and of the artifact that its last job keeps. */
export const WORKFLOW = 'Manual Run';
export const ARTIFACT = 'proof';
export const LIST = 'list.json';

/** The old and the new file that a word names, also when it is the name of the new one. */
export function pairOf(word, { specs, groups }) {
  // With its ending a name would be the new file alone.
  const named = specsNamed(word.replace(/\.rs$/, ''), { specs, groups });
  const pair = { old: named.find((spec) => !isRust(spec)), new: named.find(isRust) };
  if (named.length === 1 && pair.new) throw new Error(`${pair.new} has no old file beside it, so it has moved already`);
  if (named.length !== 2 || !pair.old || !pair.new) throw new Error(`${word} names ${named.join(', ') || 'nothing'}, and not one old and one new file`);
  return pair;
}

const asGit = (root, args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim();

/**
 * Which text the files of a pair have, as Git names it: the old one, the new one with its parts, the seeds that these take in, and for an end
 * to end file the helpers of both kinds, which hold most of what it waits for. Git gives a file the same name on Windows, where its lines can
 * end in another way.
 */
export function versionsOf(root, pair) {
  const parts = partsOf(root, path.posix.basename(pair.new, '.rs'), RUST_FOLDERS[tierOf(pair.new)]);
  const seeds = parts.flatMap((part) => [...fs.readFileSync(path.join(root, part), 'utf8').matchAll(/include_str!\(\s*"([^"]+)"/g)]
    .map((match) => path.posix.join(path.posix.dirname(part), match[1])));
  const helpers = tierOf(pair.new) === 'e2e' ? [...helpersOf(root, 'e2e'), ...aroundEndToEnd(root)] : [];
  const files = [fileOf(pair.old), ...parts, ...new Set(seeds), ...helpers.map((file) => path.relative(root, file).replaceAll('\\', '/')).sort()];
  const names = asGit(root, ['hash-object', '--', ...files]).split('\n');
  return Object.fromEntries(files.map((file, place) => [file, names[place].trim()]));
}

/**
 * Joins what the parts of a run wrote. `parts` has what each of them left, and one that ended early left nothing. So a file is proven only
 * when some part says that it played all of it and found nothing.
 */
export function joined({ root, pairs, parts, commit }) {
  const played = parts.flatMap(({ files }) => files);
  const files = pairs.map((pair) => {
    const found = played.find((one) => one.new === pair.new && one.old === pair.old);
    const base = { ...pair, versions: versionsOf(root, pair), cases: casesIn(fs.readFileSync(path.join(root, fileOf(pair.new)), 'utf8')).length };
    if (!found) return { ...base, verdict: 'not played', problems: [], unnoticed: [], leftOut: [], tried: 0, minutes: 0 };
    const { problems, unnoticed, leftOut, tried, minutes } = found;
    return { ...base, verdict: problems.length === 0 ? 'proven' : 'differs', problems, unnoticed, leftOut, tried, minutes };
  });
  return { commit, files };
}

/** The list as text. The names of a kind stand together, so that the last lines say it all. */
export function listLines({ files }) {
  const of = (verdict) => files.filter((one) => one.verdict === verdict);
  const tried = files.reduce((sum, one) => sum + one.tried, 0);
  const named = (kind) => files.flatMap((one) => one[kind].map((name) => `  ${one.new}: ${name}`));
  const [unnoticed, leftOut] = [named('unnoticed'), named('leftOut')];
  return [
    ...of('differs').flatMap((one) => ['', `${one.new} differs:`, ...one.problems.map((problem) => `  ${problem}`)]),
    '',
    'Minutes of cases, all plays of both files together:',
    ...files.map((one) => `  ${one.minutes.toFixed(1)}  ${one.new}, ${one.cases} cases`),
    '',
    ...(leftOut.length > 0 ? [`Cases that nobody plays against the port, so that no break was tried on them: ${leftOut.length}`, ...leftOut] : []),
    `Cases that no break makes fail: ${unnoticed.length} of ${tried}`,
    ...unnoticed,
    ...['proven', 'differs', 'not played'].flatMap((verdict) => [`${verdict}: ${of(verdict).length}`, ...of(verdict).map((one) => `  ${one.new}`)]),
  ];
}

/** Why nothing of a run can be taken, or nothing. A red run is fine, because one file that differs makes it red. */
export function runProblem({ status, workflowName, headSha }, list) {
  if (workflowName !== WORKFLOW) return `This is a run of "${workflowName}", and not of "${WORKFLOW}"`;
  if (status !== 'completed') return `The run is not over: ${status}`;
  if (list.commit !== headSha) return `The list is of commit ${list.commit}, and the run of ${headSha}`;
  return null;
}

/** Why a file stays that the list calls proven, or nothing. `here` are its versions in this checkout. */
export function whyItStays({ versions }, here) {
  const other = [...new Set([...Object.keys(versions), ...Object.keys(here)])].filter((file) => versions[file] !== here[file]);
  return other.length === 0 ? null : `not the version that was proven: ${other.join(', ')}`;
}

/** What GitHub says of a run, and the list it left. */
export function fetchProof(run) {
  const gh = (...args) => execFileSync('gh', ['run', ...args, '--repo', REPOSITORY], { encoding: 'utf8' });
  const about = JSON.parse(gh('view', run, '--json', 'status,workflowName,headSha'));
  // The list comes with the last job, so before that there is a better answer than that it is missing.
  const early = runProblem(about, { commit: about.headSha });
  if (early) throw new Error(early);
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'screen-proof-'));
  try {
    gh('download', run, '--name', ARTIFACT, '--dir', folder);
    return { about, list: JSON.parse(fs.readFileSync(path.join(folder, LIST), 'utf8')) };
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}
