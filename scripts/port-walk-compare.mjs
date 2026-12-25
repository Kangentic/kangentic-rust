// Compares what `scripts/port-walk.ts` recorded in the page of the original and in the port's.
//   node scripts/port-walk-compare.mjs <original.json> <port.json> [differences a walk, 1]
// Exits with 1 when a step differs. Reads the files `kangentic_browser_eval` saves, as text or as a quoted string.
import { readFileSync } from 'node:fs';

const [originalFile, portFile, mostText = '1'] = process.argv.slice(2);
if (!portFile) {
  console.error('node scripts/port-walk-compare.mjs <original.json> <port.json> [differences a walk]');
  process.exit(2);
}

const RANDOM_ID = /[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g;
/** A random id, such as that of a new profile, is another one in each page. So each gets a number, in the order they come up in one walk. */
const numberIds = () => {
  const known = [];
  return (text) => text?.replace(RANDOM_ID, (id) => {
    if (!known.includes(id)) known.push(id);
    return `random-id-${known.indexOf(id) + 1}`;
  });
};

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

// React and Dioxus write some things in two ways that mean the same in a page, and those are no difference.
const YES_OR_NO = /^(disabled|checked|selected|readonly|required|multiple|autofocus|hidden|inert|open|novalidate)=true$/;
const evenAttribute = (attribute) => {
  if (YES_OR_NO.test(attribute)) return attribute.slice(0, -4);
  return attribute.startsWith('style=') ? `style=${attribute.slice(6).split('; ').sort().join('; ')}` : attribute;
};
/** React leaves an empty `style` where it took the last one away. */
const evenMarkup = (piece) => (piece?.startsWith('<') ? piece.split(' | ').filter((attribute) => attribute !== 'style=').map(evenAttribute).join(' | ') : piece);
/** A place or a size that is a tenth of a pixel off comes from rounding, and differs from run to run too. */
const evenBox = (piece, other) => {
  if (!piece || !other) return piece;
  const theirs = other.split(' ');
  const near = (value, index) => index > 1 && index < 6 && Math.abs(Number(value) - Number(theirs[index])) < 0.15;
  return piece.split(' ').map((value, index) => (near(value, index) ? theirs[index] : value)).join(' ');
};
/** An argument left out at the end is `null` in one page and missing in the other. */
const evenHeard = (value) => {
  if (Array.isArray(value)) {
    const all = value.map(evenHeard);
    while (all.length > 0 && all.at(-1) === null) all.pop();
    return all;
  }
  return value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, evenHeard(inner)])) : value;
};

/** Where two lists of places part, in words. */
const parts = (what, one, other, [ours, their]) => {
  const theirs = (other ?? []).map((at) => their(evenMarkup(port.pieces[at])));
  const mine = (one ?? []).map((at, index) => (what === 'box' ? evenBox(ours(original.pieces[at]), theirs[index]) : ours(evenMarkup(original.pieces[at]))));
  const at = mine.findIndex((piece, index) => piece !== theirs[index]);
  if (at < 0 && mine.length === theirs.length) return [];
  const place = at < 0 ? mine.length : at;
  const count = mine.filter((piece, index) => piece !== theirs[index]).length + Math.max(0, theirs.length - mine.length);
  return [`${what} ${place} of ${mine.length} and ${theirs.length}, ${count} differ\n      original: ${mine[place] ?? 'nothing'}\n      port:     ${theirs[place] ?? 'nothing'}`];
};
const same = (what, one, other, [ours, their]) => {
  const [mine, theirs] = [ours(JSON.stringify(one)), their(JSON.stringify(other))];
  return mine === theirs ? [] : [`${what}\n      original: ${mine}\n      port:     ${theirs}`];
};

let looks = 0;
let different = 0;
const portWalks = new Map(port.walks.map((walk) => [walk.name, walk]));
for (const walk of original.walks) {
  const other = portWalks.get(walk.name);
  portWalks.delete(walk.name);
  const found = [];
  const ids = [numberIds(), numberIds()];
  for (let index = 0; index < Math.max(walk.steps.length, other?.steps.length ?? 0); index += 1) {
    looks += 1;
    const [one, two] = [walk.steps[index] ?? {}, other?.steps[index] ?? {}];
    const says = [
      ...same('failed', one.failed, two.failed, ids), ...same('heard', evenHeard(one.heard), evenHeard(two.heard), ids), ...same('focus', one.focus, two.focus, ids),
      ...parts('markup', one.markup, two.markup, ids), ...parts('box', one.boxes, two.boxes, ids),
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
