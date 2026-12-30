// Breaks what landed in the last day, one place after the other, and names each break that no test noticed. The night does it, for one
// crate: a break costs a build and a run of its tests, so all of them would take weeks.
//
// A break nobody noticed is a hint and not a failure, because no test was promised for it. The job is red when nothing could be broken.

import { CORE } from './steps.mjs';

/** Files that hold only tests. A break in one says nothing. */
const IS_TEST = /(?:^|\/|_)tests?\.rs$|\/tests\//;
/** Code that calls the browser. Only the tests in a page run it, and a break is tried with the native ones. */
export const callsBrowser = (text) => /\b(?:web_sys|js_sys|wasm_bindgen|dioxus)\b/.test(text);
/** The day's largest files. */
const MOST_FILES = 3;
/** About an hour. In the first night 1810 lines had 402 breaks, and each took 20 seconds. A crate with slow tests takes longer. */
const LINES_A_NIGHT = 800;
const DAY = 24 * 60 * 60 * 1000;

/** The part of the breaks that this night makes, as port-box.mjs takes it. The next night makes the next part, when the files are the same. */
export function shareOfNight(lines, now) {
  const shares = Math.max(1, Math.ceil(lines / LINES_A_NIGHT));
  return shares === 1 ? [] : [`--shard=${Math.floor(now / DAY) % shares}/${shares}`];
}

/** The rows of `git log --numstat`, added up: file -> lines that came in. A file that was renamed is under no name of today. */
export function addedLines(numstat) {
  const added = new Map();
  for (const row of numstat.split('\n')) {
    const [count, , file] = row.trim().split('\t');
    if (file && /^\d+$/.test(count)) added.set(file, (added.get(file) ?? 0) + Number(count));
  }
  return added;
}

/**
 * The crate that grew most, and its files that did. A screen is left out, because its lines are shown by Playwright and not by its own tests, and so
 * are the app and its core, which take minutes to compile for each break. `canBreak` says whether a file is there and native tests run it. Nothing when
 * no other code landed.
 */
export function chooseFiles({ added, crates, canBreak }) {
  const mine = crates.filter(({ name, drawsScreens }) => !drawsScreens && name !== CORE).map(({ name, folder }) => {
    const files = [...added].filter(([file, count]) => count > 0 && file.startsWith(`${folder}/src/`) && file.endsWith('.rs') && !IS_TEST.test(file) && canBreak(file))
      .sort((one, other) => other[1] - one[1]);
    return { name, files: files.slice(0, MOST_FILES).map(([file]) => file), left: files.slice(MOST_FILES).map(([file]) => file), lines: files.reduce((sum, [, count]) => sum + count, 0) };
  }).filter(({ files }) => files.length > 0).sort((one, other) => other.lines - one.lines);
  return mine[0];
}

/** What the container found. port-box.mjs gives 2 for a break nobody noticed and for a run that never began, so its results decide. */
export function judge(status, results) {
  const wasPlayed = /^Breaks: \d+ noticed/m.test(results);
  const missed = results.split('\n').filter((row) => row.startsWith('not noticed  '));
  return { passed: wasPlayed && (status === 0 || (status === 2 && missed.length > 0)), missed };
}
