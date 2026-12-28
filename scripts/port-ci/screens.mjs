// Which screen tests each screen job plays, by the time they took. The cut is the one of scripts/ui-shard-plan.mjs.
//
// `seconds.json` has the time of each file. `port-ci.mjs seconds` writes it from what runs of port-spec.mjs left. A file it does
// not know is weighed by its number of cases, so an old list costs balance and leaves out nothing.
import fs from 'node:fs';
import path from 'node:path';
import { allSpecs, fileOf, leftOutEntry, readLeftOut } from '../port-spec/files.mjs';
import { planShards, weighSpecs } from '../ui-shard-plan.mjs';

const SECONDS = path.join('scripts', 'port-ci', 'seconds.json');

/** Builds a page of its own with Cargo. So the job that builds the app's pages plays it, and the screen jobs need no compiler. */
export const BUILDS_ITS_PAGE = 'ui/artifact-viewer-page.spec.ts';

/** Every other screen file with a case to play, as port-spec.mjs names it. */
export function screenSpecs(root) {
  const leftOut = readLeftOut(root);
  return allSpecs(root).filter((spec) => spec.startsWith('ui/') && spec !== BUILDS_ITS_PAGE && !leftOutEntry(leftOut, spec, '*'));
}

export function screenShards(root, total) {
  const file = path.join(root, SECONDS);
  const timings = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : { files: {} };
  const weighed = weighSpecs(screenSpecs(root), timings, (spec) => fs.readFileSync(path.join(root, fileOf(spec)), 'utf8'));
  return planShards(weighed, total);
}

/** The time of each file, from the lines of one `cases.jsonl` or several. A later line of a file counts. */
export function secondsFrom(texts) {
  const files = {};
  for (const line of texts.flatMap((text) => text.split('\n')).filter(Boolean)) {
    const { spec, cases } = JSON.parse(line);
    if (!spec.startsWith('ui/')) continue;
    files[spec] = { seconds: Math.round(cases.reduce((total, one) => total + one.ms, 0) / 100) / 10, tests: cases.length };
  }
  return { files: Object.fromEntries(Object.entries(files).sort(([one], [other]) => (one < other ? -1 : 1))) };
}

export function writeSeconds(root, sources) {
  const seconds = secondsFrom(sources.map((source) => fs.readFileSync(source, 'utf8')));
  fs.writeFileSync(path.join(root, SECONDS), `${JSON.stringify(seconds, null, 1)}\n`);
  return Object.keys(seconds.files).length;
}
