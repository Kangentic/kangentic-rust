/**
 * Proves that a file of screen tests in Rust can take the place of the one in TypeScript. Only then the old one goes. This script
 * goes with the last of them.
 *
 *   node scripts/port-spec/same-tests.mjs toast-behavior board-search          each names an old file and its new one
 *
 *   --rounds <n>    how often each plays on each app, 10 without it
 *   --workers <n>   at most 3, which is also the usual number
 *   --only <break>  plays only this broken page, to look at one that differs
 *   --move          deletes each old file whose pair is proven, and names the new one in every list that had it. A pair with a case
 *                   that no break makes fail stays, until `EXPLAINED` says why that is fine
 *
 * Both have the same cases, and all pass in every round, on the port and on the original. Then the port's page is broken in
 * several ways, and each time both fail the same cases. A case that no break makes fail is named, because nothing shows yet that
 * the new one looks at anything. `PORT_SPEC_PAGE` and `PORT_SPEC_ORIGINAL_PAGE` name pages that are built already.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { didNodeEnd, isEndedByNode, pageFor, panicOf, play, SCREEN_DATE } from '../port-spec.mjs';
import { allSpecs, fileOf, readGroups, specsNamed } from './files.mjs';
import { listCases, takeTurn } from './results.mjs';
import { isRust, playRust, rustProgram } from './rust-screens.mjs';
import { startServer } from './serve.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

const swallow = (kinds, isTaken) => `for (const kind of ${JSON.stringify(kinds)}) window.addEventListener(kind, (event) => {
  if ((${isTaken})(event)) { event.stopImmediatePropagation(); event.preventDefault(); }
}, true);`;

/** Lets nobody set an attribute. To take it away afterwards would make the page slow, and a case then fails by chance. */
const withoutAttributes = (names, isTaken) => `{
  const setAttribute = Element.prototype.setAttribute;
  const isTaken = ${isTaken};
  Element.prototype.setAttribute = function (name, value) {
    if (!${JSON.stringify(names)}.includes(name) || !isTaken(String(value))) setAttribute.call(this, name, value);
  };
}`;

const isOdd = '(value) => [...value].reduce((sum, letter) => sum + letter.charCodeAt(0), 0) % 2 === 1';

/** Ways to break a page. The app still starts on each, so that a case fails at what it looks at. */
export const BREAKS = {
  'no key arrives': swallow(['keydown', 'keyup'], '() => true'),
  'no click arrives': swallow(['click', 'dblclick', 'contextmenu'], '() => true'),
  'no pointer arrives': swallow(['pointerdown', 'pointermove', 'mousedown', 'mousemove', 'wheel'], '() => true'),
  'nobody can stop an event': `for (const name of ['stopPropagation', 'stopImmediatePropagation', 'preventDefault']) Event.prototype[name] = () => {};`,
  'half of the test ids are gone': withoutAttributes(['data-testid'], isOdd),
  'no labels and states': withoutAttributes(['aria-label', 'aria-checked', 'aria-selected', 'aria-expanded', 'aria-pressed'], '() => true'),
  'all is transparent and small': `document.addEventListener('DOMContentLoaded', () => {
  const style = document.createElement('style');
  style.textContent = '* { max-width: 300px !important; background: none !important; color: red !important; text-box: normal !important; }';
  document.head.append(style);
});`,
};

/** The old and the new file that a word names. */
export function pairOf(word, { specs, groups }) {
  const named = specsNamed(word, { specs, groups });
  const pair = { old: named.find((spec) => !isRust(spec)), new: named.find(isRust) };
  if (named.length !== 2 || !pair.old || !pair.new) throw new Error(`${word} names ${named.join(', ') || 'nothing'}, and not one old and one new file`);
  return pair;
}

/** What tells two lists of names apart. */
export function differentNames(old, now) {
  return [
    ...old.filter((name) => !now.includes(name)).map((name) => `only the old file has: ${name}`),
    ...now.filter((name) => !old.includes(name)).map((name) => `only the new file has: ${name}`),
  ];
}

/**
 * The cases that failed, by name. One that ran out of time is `timedOut` to Playwright, and one behind a `beforeAll` that failed is
 * `not-run`, where each in Rust makes that part anew.
 */
const failedOf = (cases) => new Set(cases.filter(({ status }) => status !== 'passed' && status !== 'skipped').map(({ name }) => name));

/** What differs between what the two files say about one broken page, and what both noticed. */
export function compareBroken(old, now) {
  const [oldFailed, newFailed] = [failedOf(old), failedOf(now)];
  return {
    differences: [
      ...[...oldFailed].filter((name) => !newFailed.has(name)).map((name) => `only the old one fails: ${name}`),
      ...[...newFailed].filter((name) => !oldFailed.has(name)).map((name) => `only the new one fails: ${name}`),
    ],
    noticed: [...oldFailed].filter((name) => newFailed.has(name)),
  };
}

/** What stands in place of a broken page for a case that none of them makes fail. */
export const NO_BREAK = 'no break';

/**
 * What somebody looked at, with the reason why it is no difference: `{ spec, broken, text, why }`. `spec` is the new file, `broken` a name
 * in `BREAKS` and `text` the difference. For a case that no break makes fail, `broken` is `NO_BREAK` and `text` its name. Any other one
 * keeps the old file. An entry goes with the old file.
 */
const EXPLAINED = [];

/** Why a difference is none between the cases, or nothing. */
export function explained({ spec, broken, text }, known = EXPLAINED) {
  return known.find((one) => one.spec === spec && one.broken === broken && one.text === text)?.why ?? null;
}

/** What is wrong with one play of a file on a page that is whole. `names` are the cases it has. */
export function roundProblems(names, played) {
  const cases = played ?? [];
  const wrong = cases.flatMap((one) => {
    if (one.status !== 'passed') return [`${one.status}: ${one.name}: ${one.errors[0]?.split('\n')[0] ?? ''}`];
    // The page stands still after it, so "nothing changed" is true for the wrong reason.
    const panic = panicOf(one);
    return panic ? [`passed on a page whose program had ended: ${one.name}: ${panic.split('\n')[0]}`] : [];
  });
  return [...wrong, ...names.filter((name) => !cases.some((one) => one.name === name)).map((name) => `not played: ${name}`)];
}

/** The cases that no broken page made fail, by file, and how many that are. It also says when there is none. */
export function unnoticedLines(unnoticed, total) {
  const lines = [...unnoticed].flatMap(([spec, names]) => [...names].map((name) => `No break was noticed by ${spec}: ${name}`));
  return [...lines, `Cases that no break makes fail: ${lines.length} of ${total}`];
}

/** The lists that name a file of the screen tests, each with the words it uses. */
export function namesInLists({ old, new: now }) {
  return [
    ['tests/app/tests-plan.json', `"${fileOf(old)}#`, `"${fileOf(now)}#`],
    ['tests/app/checks.json', `"tests/${old}"`, `"tests/${now}"`],
    ['tests/app/specs-left-out.json', `"${old}"`, `"${now}"`],
    ['scripts/port-ci/seconds.json', `"${old}"`, `"${now}"`],
  ];
}

/** Deletes the old file, and names the new one wherever the old one was named. */
export function move(pair) {
  for (const [name, before, after] of namesInLists(pair)) {
    const file = path.join(ROOT, name);
    fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replaceAll(before, after));
  }
  fs.rmSync(path.join(ROOT, fileOf(pair.old)));
  console.log(`${fileOf(pair.new)} has taken the place of ${fileOf(pair.old)}`);
}

function readArguments(given) {
  const wishes = { words: [], rounds: 10, workers: 3, only: null, move: false };
  for (let place = 0; place < given.length; place += 1) {
    const word = given[place];
    if (!word.startsWith('--')) wishes.words.push(word);
    else if (word === '--move') wishes.move = true;
    else if (word === '--only') wishes.only = given[place += 1];
    else if (word === '--rounds' || word === '--workers') wishes[word.slice(2)] = Number(given[place += 1]);
    else throw new Error(`There is no option ${word}`);
  }
  if (!Number.isInteger(wishes.rounds) || wishes.rounds < 0) throw new Error('--rounds is a number');
  if (![1, 2, 3].includes(wishes.workers)) throw new Error('--workers is 1, 2 or 3');
  if (wishes.only && !BREAKS[wishes.only]) throw new Error(`--only is one of: ${Object.keys(BREAKS).join(', ')}`);
  if (wishes.move && (wishes.rounds < 10 || wishes.only)) throw new Error('--move needs the whole proof: ten rounds and every broken page');
  if (wishes.words.length === 0) throw new Error('Name a file that is there in both kinds');
  return wishes;
}

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  const specs = allSpecs(ROOT);
  const pairs = wishes.words.map((word) => pairOf(word, { specs, groups: readGroups(ROOT) }));
  const all = pairs.flatMap((pair) => [pair.old, pair.new]);
  const names = listCases(ROOT, all);
  const problems = pairs.flatMap((pair) => differentNames(names.get(pair.old), names.get(pair.new)).map((text) => `${pair.new}: ${text}`));
  if (problems.length > 0) return tell(problems);

  /** The new files with something that differs or failed. The others are proven. */
  const open = new Set();
  const say = (pair, text) => {
    open.add(pair.new);
    problems.push(text);
  };

  const program = rustProgram(ROOT);
  const pages = {
    port: process.env.PORT_SPEC_PAGE ?? pageFor(false),
    original: process.env.PORT_SPEC_ORIGINAL_PAGE ?? pageFor(true),
  };
  const output = path.join(ROOT, 'dist', 'port-spec', 'same-tests');
  const endTurn = takeTurn(path.join(ROOT, 'dist', 'port-spec'));

  /** Plays all files once, and gives back the cases of each. */
  async function playOnce(app, script = null) {
    fs.rmSync(output, { recursive: true, force: true });
    fs.mkdirSync(output, { recursive: true });
    const before = script === null ? [] : [path.join(output, 'break.js')];
    if (before.length > 0) fs.writeFileSync(before[0], script);
    const server = await startServer({ folder: pages[app], core: app === 'port', before });
    const environment = {
      PLAYWRIGHT_VITE_PORT: String(server.port),
      PORT_SPEC_PROGRAM: app,
      PORT_SPEC_DATE: SCREEN_DATE,
      ...(script === null ? {} : { PORT_SPEC_QUICK: '1' }),
    };
    const { workers } = wishes;
    // A file that was played again has two lines, and the last one counts.
    const read = () => {
      const lines = fs.readFileSync(path.join(output, 'cases.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
      return new Map(lines.map(({ spec, cases }) => [spec, cases]));
    };
    try {
      await playRust({ root: ROOT, program, specs: all.filter(isRust), fileOf, output, workers, environment });
      const inNode = all.filter((spec) => !isRust(spec));
      await play({ files: inNode, output, workers, environment });
      const cases = read();
      const ended = inNode.filter((spec) => (script === null ? isEndedByNode : didNodeEnd)(cases.get(spec)));
      if (ended.length > 0) {
        console.log(`Node ended by itself, so these are played again: ${ended.join(', ')}`);
        await play({ files: ended, output, workers, environment });
      }
    } finally {
      await server.close();
    }
    return read();
  }

  try {
    for (let round = 1; round <= wishes.rounds; round += 1) {
      for (const app of ['port', 'original']) {
        const cases = await playOnce(app);
        let count = 0;
        for (const pair of pairs) {
          for (const spec of [pair.old, pair.new]) {
            for (const text of roundProblems(names.get(spec), cases.get(spec))) {
              count += 1;
              say(pair, `round ${round}, ${app}, ${spec}: ${text}`);
            }
          }
        }
        console.log(`Round ${round} on the ${app}: ${count} failed`);
      }
    }
    const unnoticed = new Map(pairs.map((pair) => [pair.new, new Set(names.get(pair.new))]));
    for (const [name, script] of Object.entries(BREAKS)) {
      if (wishes.only && wishes.only !== name) continue;
      const cases = await playOnce('port', script);
      for (const pair of pairs) {
        const { differences, noticed } = compareBroken(cases.get(pair.old), cases.get(pair.new));
        for (const one of noticed) unnoticed.get(pair.new).delete(one);
        for (const text of differences) {
          const why = explained({ spec: pair.new, broken: name, text });
          if (why) console.log(`${name}: ${pair.new}: ${text}. Explained: ${why}`);
          else say(pair, `${name}, ${pair.new}: ${text}`);
        }
        console.log(`${name}: ${pair.new}: both fail ${noticed.length} of ${cases.get(pair.new).length}, and differ in ${differences.length}`);
      }
    }
    if (!wishes.only) {
      const total = pairs.reduce((sum, pair) => sum + names.get(pair.new).length, 0);
      for (const line of unnoticedLines(unnoticed, total)) console.log(line);
      for (const pair of pairs) {
        const left = [...unnoticed.get(pair.new)].filter((name) => !explained({ spec: pair.new, broken: NO_BREAK, text: name }));
        for (const name of left) say(pair, `${pair.new}: nothing shows that this case looks at anything: ${name}`);
      }
    }
  } finally {
    endTurn();
  }
  if (wishes.move) pairs.filter((pair) => !open.has(pair.new)).forEach(move);
  return tell(problems, { isWhole: wishes.rounds > 0 && !wishes.only });
}

function tell(problems, { isWhole = true } = {}) {
  for (const problem of problems) console.log(problem);
  const good = isWhole ? 'proven' : 'no difference, and only a part was played';
  console.log(`Same tests: ${problems.length === 0 ? good : `${problems.length} differences`}`);
  return problems.length === 0 ? 0 : 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
