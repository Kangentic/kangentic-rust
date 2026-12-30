/**
 * Proves that a file of screen tests in Rust can take the place of the one in TypeScript. Only then the old one goes. This script
 * goes with the last of them.
 *
 *   node scripts/port-spec/same-tests.mjs toast-behavior board-search          each names an old file and its new one
 *
 *   --rounds <n>    how often each plays on each app, 10 without it
 *   --workers <n>   at most 3, which is also the usual number
 *   --only <break>  plays only this broken page, to look at one that differs
 *   --move          deletes each old file whose pair is proven, and names the new one in every list that had it
 *
 * Both have the same cases, and all pass in every round, on the port and on the original. Then the port's page is broken in
 * several ways, and each time both fail the same cases. A case that no break makes fail is named, because nothing shows yet that
 * the new one looks at anything. `PORT_SPEC_PAGE` and `PORT_SPEC_ORIGINAL_PAGE` name pages that are built already.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { didNodeEnd, isEndedByNode, pageFor, play, SCREEN_DATE } from '../port-spec.mjs';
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

/** Differences on a broken page that somebody looked at, with what they come from. Any other one keeps the old file. */
const EXPLAINED = [
  {
    spec: 'ui/segmented_control.rs',
    broken: 'no labels and states',
    text: "only the old one fails: SegmentedControl on a fresh project > the Backlog count centers its digits' ink, which only an inner span can do",
    why: 'The old case passes too. What fails is the `afterEach` of its file, which looks at a page that this case does not use',
  },
];

/** Why a difference is none between the cases, or nothing. */
export function explained({ spec, broken, text }) {
  return EXPLAINED.find((one) => one.spec === spec && one.broken === broken && one.text === text)?.why ?? null;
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
            const played = cases.get(spec) ?? [{ name: 'all of it', status: 'failed', errors: ['not played'] }];
            for (const { name, status, errors } of played.filter((one) => one.status !== 'passed')) {
              count += 1;
              say(pair, `round ${round}, ${app}, ${spec}: ${status}: ${name}: ${errors[0]?.split('\n')[0] ?? ''}`);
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
    }
  } finally {
    endTurn();
  }
  if (wishes.move) pairs.filter((pair) => !open.has(pair.new)).forEach(move);
  return tell(problems);
}

function tell(problems) {
  for (const problem of problems) console.log(problem);
  console.log(problems.length === 0 ? 'Same tests: proven' : `Same tests: ${problems.length} differences`);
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
