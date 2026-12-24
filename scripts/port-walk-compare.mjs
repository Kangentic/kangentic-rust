// Compares what `scripts/port-walk.ts` recorded in the page of the original and in the port's.
//   node scripts/port-walk-compare.mjs <original.json> <port.json> [differences a walk, 1]
// Exits with 1 when a step differs. Reads the files `kangentic_browser_eval` saves, as text or as a quoted string.
import { readFileSync } from 'node:fs';

const [originalFile, portFile, mostText = '1'] = process.argv.slice(2);
if (!portFile) {
  console.error('node scripts/port-walk-compare.mjs <original.json> <port.json> [differences a walk]');
  process.exit(2);
}

const read = (file) => {
  let value = readFileSync(file, 'utf8');
  while (typeof value === 'string') value = JSON.parse(value);
  if (!Array.isArray(value?.walks)) throw new Error(`${file} is no recording of port-walk.ts`);
  return value;
};
const original = read(originalFile);
const port = read(portFile);
const most = Number(mostText);

if (String(original.window) !== String(port.window)) {
  console.log(`the windows differ, so the boxes will too: ${original.window} and ${port.window}`);
}

/** Where two lists of places part, in words. */
const parts = (what, one, other) => {
  const mine = (one ?? []).map((at) => original.pieces[at]);
  const theirs = (other ?? []).map((at) => port.pieces[at]);
  const at = mine.findIndex((piece, index) => piece !== theirs[index]);
  if (at < 0 && mine.length === theirs.length) return [];
  const place = at < 0 ? mine.length : at;
  const count = mine.filter((piece, index) => piece !== theirs[index]).length + Math.max(0, theirs.length - mine.length);
  return [`${what} ${place} of ${mine.length} and ${theirs.length}, ${count} differ\n      original: ${mine[place] ?? 'nothing'}\n      port:     ${theirs[place] ?? 'nothing'}`];
};
const same = (what, one, other) => (JSON.stringify(one) === JSON.stringify(other) ? [] : [`${what}\n      original: ${JSON.stringify(one)}\n      port:     ${JSON.stringify(other)}`]);

let looks = 0;
let different = 0;
const portWalks = new Map(port.walks.map((walk) => [walk.name, walk]));
for (const walk of original.walks) {
  const other = portWalks.get(walk.name);
  portWalks.delete(walk.name);
  const found = [];
  for (let index = 0; index < Math.max(walk.steps.length, other?.steps.length ?? 0); index += 1) {
    looks += 1;
    const [one, two] = [walk.steps[index] ?? {}, other?.steps[index] ?? {}];
    const says = [
      ...same('failed', one.failed, two.failed), ...same('heard', one.heard, two.heard), ...same('focus', one.focus, two.focus),
      ...parts('markup', one.markup, two.markup), ...parts('box', one.boxes, two.boxes),
    ];
    if (says.length === 0) continue;
    different += 1;
    const did = index === 0 ? 'as it is drawn' : JSON.stringify(walk.did[index - 1])?.slice(0, 120);
    found.push(`  step ${index}, ${did}\n    ${says.join('\n    ')}`);
  }
  // A step that fails on both sides tests nothing.
  const failed = walk.steps.find((step) => step.failed);
  if (failed) found.unshift(`  the original stopped: ${failed.failed}`);
  if (found.length > 0) console.log(`${walk.name}\n${found.slice(0, most + (failed ? 1 : 0)).join('\n')}${found.length > most ? `\n  and ${found.length - most} more` : ''}`);
  if (failed) different += 1;
}
for (const name of portWalks.keys()) {
  different += 1;
  console.log(`${name}: only the port has it`);
}
console.log(`${original.walks.length} walks, ${looks} looks, ${different} differ`);
process.exit(different > 0 ? 1 : 0);
