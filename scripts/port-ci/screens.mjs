// Which files each screen job and each end to end job plays, by the time they took. The cut is the one of scripts/ui-shard-plan.mjs.
//
// `seconds.json` has the time of each file, and of the tests of each crate. `port-ci.mjs seconds` writes it from what
// runs of port-spec.mjs left and from logs of GitHub. A file it does
// not know is weighed by its number of cases, so an old list costs balance and leaves out nothing.
import fs from 'node:fs';
import path from 'node:path';
import { allSpecs, fileOf, leftOutEntry, readGroups, readLeftOut, specsNamed } from '../port-spec/files.mjs';
import { casesIn, isRust } from '../port-spec/rust-screens.mjs';
import { countDeclaredTests, planShards, weighSpecs } from '../ui-shard-plan.mjs';

const SECONDS = path.join('scripts', 'port-ci', 'seconds.json');

/** Plays the page for canvases, which is another page than that of all other files. */
export const CANVAS_FILE = 'ui/artifact-viewer-page.spec.ts';

/** Every screen file with a case to play, as port-spec.mjs names it. */
export function screenSpecs(root) {
  const leftOut = readLeftOut(root);
  return allSpecs(root).filter((spec) => spec.startsWith('ui/') && !leftOutEntry(leftOut, spec, '*'));
}

/**
 * Whether the list of what is left out names every case of a file, one by one. Whatever such a file does, port-spec.mjs says `left out`
 * of each case. In doubt it is false: for a title that is put together, or a case that the list does not know.
 */
export function isLeftOutCaseByCase(leftOut, spec, source) {
  const titles = [...source.matchAll(/(?<![\w.])test(?:\.(?:only|fixme|skip|fail|slow))?\(\s*(['"`])((?:\\.|(?!\1)[^\\\n])*)\1/g)].map((match) => match[2].replace(/\\(.)/g, '$1'));
  const withoutTitle = [...source.matchAll(/(?<![\w.])test\((?!\s*['"`])/g)];
  if (titles.length === 0 || withoutTitle.length > 0) return false;
  const listed = new Set(leftOut.filter((entry) => entry.file === spec).map((entry) => entry.case.split(' > ').at(-1)));
  return titles.every((title) => !title.includes('${') && listed.has(title));
}

/** Every end to end file with a case to play. One whose cases are all left out would only fail for a minute, and nobody would see it. */
export function programSpecs(root) {
  const leftOut = readLeftOut(root);
  const hasCase = (spec) => !leftOutEntry(leftOut, spec, '*') && !isLeftOutCaseByCase(leftOut, spec, fs.readFileSync(path.join(root, fileOf(spec)), 'utf8'));
  return specsNamed('end-to-end', { specs: allSpecs(root), groups: readGroups(root) }).filter((spec) => spec.startsWith('e2e/') && hasCase(spec));
}

export const screenShards = (root, total) => shardsOf(root, screenSpecs(root), 'ui/', total);
export const programShards = (root, total) => shardsOf(root, programSpecs(root), 'e2e/', total);
/** The old files of a proof. Each is weighed with the time it took so far, and its new one takes about as long. */
export const proofShards = (root, specs, total) => shardsOf(root, [...new Set(specs)], 'e2e/', total);

/** What is known, by kind: `files` and `crates`. */
export function readSeconds(root) {
  const file = path.join(root, SECONDS);
  return { files: {}, crates: {}, ...(fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : {}) };
}

function shardsOf(root, specs, tier, total) {
  const known = readSeconds(root).files;
  const timings = { files: Object.fromEntries(Object.entries(known).filter(([spec]) => spec.startsWith(tier))) };
  const weighed = weighSpecs(specs, timings, (spec) => fs.readFileSync(path.join(root, fileOf(spec)), 'utf8'), (source, spec) => (isRust(spec) ? casesIn(source).length : countDeclaredTests(source)));
  return planShards(weighed, total);
}

/** The time of each file, from the lines of one `cases.jsonl` or several. A later line of a file counts. */
export function secondsFrom(texts) {
  const files = {};
  for (const line of texts.flatMap((text) => text.split('\n')).filter(Boolean)) {
    const { spec, cases } = JSON.parse(line);
    files[spec] = { seconds: Math.round(cases.reduce((total, one) => total + one.ms, 0) / 100) / 10, tests: cases.length };
  }
  return { files: Object.fromEntries(Object.entries(files).sort(([one], [other]) => (one < other ? -1 : 1))) };
}

const inOrder = (entries) => Object.fromEntries([...entries].sort(([one], [other]) => (one < other ? -1 : 1)));

/**
 * The time of each crate's tests, from the log of a whole run (`gh run view <run-id> --log`). Where several jobs
 * have one, the longest time counts. Cargo names the unit tests of a crate by the crate, and its other test programs come right after.
 */
export function secondsFromLog(text) {
  const crates = new Map();
  let job;
  let crate;
  let isWithTools = false;
  for (const line of text.split('\n')) {
    const said = line.replace(/^([^\t]*)\t[^\t]*\t\S+ /, (_, name) => {
      if (name !== job) [job, crate, isWithTools] = [name, undefined, false];
      return '';
    });
    if (said.startsWith('== tests of the app with its tools')) isWithTools = true;
    // The container plays other tests of the same programs.
    if (isWithTools || job?.startsWith('Container')) continue;
    crate = /Running unittests .*[\\/]deps[\\/](\w+)-[0-9a-f]+/.exec(said)?.[1].replaceAll('_', '-') ?? crate;
    const seconds = /^test result: .* finished in ([\d.]+)s/.exec(said)?.[1];
    if (seconds === undefined || crate === undefined) continue;
    if (!crates.has(crate)) crates.set(crate, new Map());
    crates.get(crate).set(job, (crates.get(crate).get(job) ?? 0) + Number(seconds));
  }
  const longest = [...crates].map(([name, times]) => [name, Math.round(Math.max(...times.values()) * 10) / 10]);
  return { crates: inOrder(longest) };
}

/** Takes `cases.jsonl` files and logs. What none of them speaks of stays as it was. */
export function writeSeconds(root, sources) {
  const texts = (isLog) => sources.filter((source) => source.endsWith('.log') === isLog).map((source) => fs.readFileSync(source, 'utf8'));
  const found = { ...secondsFrom(texts(false)), ...secondsFromLog(texts(true).join('\n')) };
  const seconds = readSeconds(root);
  for (const [kind, entries] of Object.entries(found)) if (Object.keys(entries).length > 0) seconds[kind] = entries;
  fs.writeFileSync(path.join(root, SECONDS), `${JSON.stringify(seconds, null, 1)}\n`);
  return Object.values(found).reduce((total, entries) => total + Object.keys(entries).length, 0);
}
