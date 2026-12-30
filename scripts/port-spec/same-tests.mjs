/**
 * Proves that a file of screen tests in Rust can take the place of the one in TypeScript. Only then the old one goes. This script
 * goes with the last of them.
 *
 *   node scripts/port-spec/same-tests.mjs --move <run>      moves the files that a run on GitHub has proven. It plays nothing
 *   node scripts/port-spec/same-tests.mjs <names>           plays the proof here, to look at a few files. Each names an old file and its new one
 *
 *   --workers <n>   at most 3, which is also the usual number
 *   --only <break>  plays only this broken page, to look at one that differs
 *   --write <file>  for a part of the run on GitHub: writes what it found there, and ends with 0 also when files differ
 *   --join <folder> for the end of that run: makes one list of what the parts wrote, and ends with 0 only when each file is proven
 *
 * `/run-on-github` starts the proof there, with `proof` as what to run. Both files have the same cases, and all pass on the port and on
 * the original: three times in Rust, and once in TypeScript. Each case looks at as many things of each kind in both. Then the port's page is
 * broken in several ways, and each time both fail the same cases. A case that no break makes fail is named, because nothing shows yet that
 * the new one looks at anything. All that differs keeps the old file, until `EXPLAINED` says why it is fine.
 *
 * `--move` deletes each proven old file and names the new one in every list that had it. It leaves a file whose old or new text is not
 * the one that was proven. `PORT_SPEC_PAGE` and `PORT_SPEC_ORIGINAL_PAGE` name pages that are built already.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { didNodeEnd, isEndedByNode, pageFor, panicOf, play, SCREEN_DATE, VIEWER_SPEC } from '../port-spec.mjs';
import { allSpecs, fileOf, leftOutEntry, readGroups, readLeftOut } from './files.mjs';
import { fetchProof, joined, LIST, listLines, pairOf, runProblem, versionsOf, whyItStays } from './proof.mjs';
import { listCases, takeTurn } from './results.mjs';
import { isRust, playRust, rustProgram } from './rust-screens.mjs';
import { startServer } from './serve.mjs';
import { VITE_SPECS } from './vite-server.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/** How often the new file plays on each app. The old one has played there each night, so it plays once. */
const ROUNDS = 3;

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
/** And for one that does not look at the same number of things as before. */
export const COUNTS = 'assertions';

/**
 * Where a case looks at more or less than the old one did, by the kind of what it looks at. A case that failed is told as that, because
 * it did not come to its end.
 */
export function countProblems(old, now) {
  return (old ?? []).flatMap((before) => {
    const after = now?.find((one) => one.name === before.name);
    if (before.status !== 'passed' || after?.status !== 'passed') return [];
    if (!before.counted || !after.counted) return [`nobody counted what this case looks at: ${before.name}`];
    return [...new Set([...Object.keys(before.counted), ...Object.keys(after.counted)])].sort()
      .filter((kind) => before.counted[kind] !== after.counted[kind])
      .map((kind) => `${kind}: ${before.counted[kind] ?? 0} in the old file and ${after.counted[kind] ?? 0} in the new one: ${before.name}`);
  });
}

/**
 * What somebody looked at, with the reason why it is no difference: `{ spec, broken, text, why }`. `spec` is the new file, `broken` a name
 * in `BREAKS` and `text` the difference. For a case that no break makes fail, `broken` is `NO_BREAK` and `text` its name. For another number
 * of assertions it is `COUNTS`, and `text` has both numbers, so an entry ends when one of them changes. Any other difference keeps the
 * old file. An entry goes with the old file.
 */
const EXPLAINED = [
  [
    'ui/app.rs',
    'App Launch > status bar exists',
    'the status bar is not drawn',
  ],
  [
    'ui/app.rs',
    'Worktree Title Bar > no worktree badge for normal project path',
    'each project lies in a worktree',
  ],
  [
    'ui/app.rs',
    'Project Reorder > drag reorder persists to backend',
    'the core forgets the order of the projects',
  ],
  [
    'ui/board_gaps_columns.rs',
    'an applied personal board file is read again, and only for the open project',
    'no push of the core arrives',
  ],
  [
    'ui/board_gaps_columns.rs',
    'many columns scroll sideways and keep a readable width',
    'each column is 100 pixels wide',
  ],
  [
    'ui/board_gaps_columns.rs',
    'the app starts with the project panel at the saved width',
    'the core always says that the project panel is 260 pixels wide',
  ],
  [
    'ui/board_gaps_columns.rs',
    'with no width ever saved the project panel still has one',
    'the core always says that the project panel is 260 pixels wide',
  ],
  [
    'ui/board_gaps_columns.rs',
    'a panel saved as hidden is shown again at start, at the saved width',
    'the core always says that the project panel is 260 pixels wide',
  ],
  [
    'ui/board_keyboard_drag_intent.rs',
    'column wrappers are not Tab stops and only custom columns carry a grip',
    'Tab stops at each column',
  ],
  [
    'ui/board_pick_box.rs',
    'a box names the outermost elements it holds whole, fitted around them',
    'each element says that it is 7 pixels further right',
  ],
  [
    'ui/browser_annotations.rs',
    'the page layer, run in a real page > draws into a closed shadow root and reports what is on the page and in view',
    'each shadow root is open',
  ],
  [
    'ui/browser_annotations.rs',
    'the page layer, run in a real page > a click on a badge answers the armed call with its number, and the page never sees it',
    'nobody can stop an event, the plain page of the case included',
  ],
  [
    'ui/browser_annotations.rs',
    'the page layer, run in a real page > a Mark click picks the page element at the point, and the page sees no event',
    'the browser finds nothing at a point but the body',
  ],
  [
    'ui/browser_annotations.rs',
    'the page layer, run in a real page > a pick on a badge or under the hover outline finds the page element beneath, never Kangentic\'s own',
    'the browser finds nothing at a point but the body',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window > mounts the task\'s pane and registers its guest when the task\'s project is open',
    'the core is told another task for each pane',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window > mouse back and forward inside the page navigate the detached pane',
    'no button of the mouse in a pane arrives',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window > mounts the pane from the task\'s own row when the open board does not hold it',
    'the core is told another task for each pane',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window > loads a relayed link through a pane already showing a page, and ignores another owner\'s',
    'no link of another window arrives',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window > opens a relayed link as the first page of a pane with none',
    'no link of another window arrives',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window for a Command Terminal > loads a relayed link through the slot\'s pane, and ignores another slot\'s',
    'no link of another window arrives',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Browser window for a Command Terminal > opens a relayed link as the first page of a slot\'s pane with none, and keeps another slot\'s out of the store',
    'no link of another window arrives',
  ],
  [
    'ui/browser_pop_out_pane.rs',
    'Detached Changes window > waits for the board before saying a live task it does not hold has no changes',
    'the board answers at once that it holds no task',
  ],
  [
    'ui/card_pill_settings.rs',
    'at 125 percent scaling the meter stays even, and a long title and twenty labels stay inside the card',
    'each bar of the meter is a part of a pixel too wide',
  ],
  [
    'ui/collect_page_errors.rs',
    'collectPageErrors console handling > collects the monaco funnel console.error line',
    'each line of the console is an error that begins with the word of the editor once more',
  ],
  [
    'ui/collect_page_errors.rs',
    'collectPageErrors console handling > ignores console errors that are not the monaco funnel line',
    'each line of the console is an error that begins with the word of the editor once more',
  ],
  [
    'ui/collect_page_errors.rs',
    'collectPageErrors console handling > ignores the monaco tag at a non-error console level',
    'each line of the console is an error that begins with the word of the editor once more',
  ],
  [
    'ui/column_icon_catalog.rs',
    'column icons outside the core set > a project switch paints a non-core column icon on its first frame',
    'an icon comes a tenth of a second after its column',
  ],
].map(([spec, text, what]) => ({ spec, broken: NO_BREAK, text, why: `played on a page where ${what}. Both files fail in it, where it looks at that` }));

/** Why a difference is none between the cases, or nothing. */
export function explained({ spec, broken, text }, known = EXPLAINED) {
  return known.find((one) => one.spec === spec && one.broken === broken && one.text === text)?.why ?? null;
}

/** The cases that a play has no answer for. One that Playwright never reached has one, `not-run`. */
export function notPlayed(names, played) {
  return names.filter((name) => !played?.some((one) => one.name === name)).map((name) => `not played: ${name}`);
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
  return [...wrong, ...notPlayed(names, cases)];
}

/** Why this proof cannot play a file, or nothing. */
export function cannotProve({ old }) {
  if (old === VIEWER_SPEC) return 'it plays the page for canvases, and this proof has only the page of the app';
  return VITE_SPECS.has(old) ? 'it needs the dev server of the original, and this proof has only its built page' : null;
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

/**
 * A list with the new name in place of the old one. A row of the plan goes on with the name of a case, and has it as the source of the old
 * file writes it, with `\'` for a quote. A file in Rust gives the name itself.
 */
export function renamed(text, before, after) {
  if (!before.endsWith('#')) return text.replaceAll(before, after);
  return text.split(before).map((part, index) => {
    if (index === 0) return part;
    const [name] = /^(?:[^"\\]|\\.)*/.exec(part);
    const said = JSON.parse(`"${name}"`).replace(/\\(['"`])/g, '$1');
    return after + JSON.stringify(said).slice(1, -1) + part.slice(name.length);
  }).join('');
}

/** Deletes the old file, and names the new one wherever the old one was named. */
export function move(pair) {
  for (const [name, before, after] of namesInLists(pair)) {
    const file = path.join(ROOT, name);
    fs.writeFileSync(file, renamed(fs.readFileSync(file, 'utf8'), before, after));
  }
  fs.rmSync(path.join(ROOT, fileOf(pair.old)));
  console.log(`${fileOf(pair.new)} has taken the place of ${fileOf(pair.old)}`);
}

export function readArguments(given) {
  const wishes = { words: [], workers: 3, only: null, write: null, join: null, move: null };
  for (let place = 0; place < given.length; place += 1) {
    const word = given[place];
    if (!word.startsWith('--')) wishes.words.push(word);
    else if (word === '--workers') wishes.workers = Number(given[place += 1]);
    else if (['--only', '--write', '--join', '--move'].includes(word)) wishes[word.slice(2)] = given[place += 1] ?? '';
    else throw new Error(`There is no option ${word}`);
  }
  if (wishes.move !== null) {
    if (!/^\d+$/.test(wishes.move)) throw new Error('--move takes the number of a run on GitHub that has proven the files');
    if (given.length > 2) throw new Error('--move takes nothing else. It moves what the run has proven, and no file by its name');
    return wishes;
  }
  if (![1, 2, 3].includes(wishes.workers)) throw new Error('--workers is 1, 2 or 3');
  if (wishes.only !== null && !BREAKS[wishes.only]) throw new Error(`--only is one of: ${Object.keys(BREAKS).join(', ')}`);
  if (wishes.write !== null && wishes.only !== null) throw new Error('--only plays a part of the proof, and nothing is proven by that');
  if (wishes.write === '' || wishes.join === '') throw new Error('--write takes a file, and --join a folder');
  if (wishes.words.length === 0) throw new Error('Name a file that is there in both kinds');
  return wishes;
}

const say = ({ problems }, text) => {
  if (!problems.includes(text)) problems.push(text);
};

/**
 * Has both files of each pair played, and writes down in `found` what differs, by the new file. `names` has the cases of each file, and
 * `playOnce(app, kinds, script)` gives back what each file answered. `leftOut` are the cases that nobody plays against the port, because they
 * cannot pass there in either file. They play on the original alone, so no broken page is tried on them, and they are named.
 */
export async function judge(pairs, found, { names, leftOut, playOnce, only = null, known = EXPLAINED, tell = console.log }) {
  const sayUnlessExplained = (pair, broken, text) => {
    const why = explained({ spec: pair.new, broken, text }, known);
    if (why) tell(`${pair.new}: ${text}. Explained: ${why}`);
    else say(found.get(pair.new), `${broken === NO_BREAK ? 'no break makes this case fail' : broken}: ${text}`);
  };
  const isPlayedOn = (app, pair, name) => app === 'original' || !leftOutEntry(leftOut, pair.old, name);
  const wantedOn = (app, pair, spec) => names.get(spec).filter((name) => isPlayedOn(app, pair, name));
  const casesOn = (app, pair, cases) => cases?.filter((one) => isPlayedOn(app, pair, one.name));

  const first = {};
  for (let round = 1; only === null && round <= ROUNDS; round += 1) {
    for (const app of ['port', 'original']) {
      const kinds = round === 1 ? ['old', 'new'] : ['new'];
      const cases = await playOnce(app, kinds);
      if (round === 1) first[app] = cases;
      let count = 0;
      for (const pair of pairs) {
        for (const kind of kinds) {
          for (const text of roundProblems(wantedOn(app, pair, pair[kind]), casesOn(app, pair, cases.get(pair[kind])))) {
            count += 1;
            say(found.get(pair.new), `round ${round}, ${app}, ${pair[kind]}: ${text}`);
          }
        }
        const old = casesOn(app, pair, first[app].get(pair.old));
        for (const text of countProblems(old, cases.get(pair.new))) sayUnlessExplained(pair, COUNTS, text);
      }
      tell(`Round ${round} on the ${app}: ${count} failed`);
    }
  }

  const unnoticed = new Map(pairs.map((pair) => [pair.new, new Set(wantedOn('port', pair, pair.new))]));
  for (const [name, script] of Object.entries(BREAKS)) {
    if (only !== null && only !== name) continue;
    const cases = await playOnce('port', ['old', 'new'], script);
    for (const pair of pairs) {
      const [old, now] = [pair.old, pair.new].map((spec) => casesOn('port', pair, cases.get(spec)) ?? []);
      // A file with no answer has no failed case either, and would look like one that noticed nothing.
      for (const [spec, played] of [[pair.old, old], [pair.new, now]]) {
        for (const text of notPlayed(wantedOn('port', pair, spec), played)) say(found.get(pair.new), `${name}, ${spec}: ${text}`);
      }
      const { differences, noticed } = compareBroken(old, now);
      for (const one of noticed) unnoticed.get(pair.new).delete(one);
      for (const text of differences) sayUnlessExplained(pair, name, text);
      tell(`${name}: ${pair.new}: both fail ${noticed.length} of ${now.length}, and differ in ${differences.length}`);
    }
  }
  if (only !== null) return;
  for (const pair of pairs) {
    const wanted = wantedOn('port', pair, pair.new);
    const left = [...unnoticed.get(pair.new)];
    Object.assign(found.get(pair.new), { unnoticed: left, tried: wanted.length, leftOut: names.get(pair.new).filter((name) => !wanted.includes(name)) });
    for (const text of left) sayUnlessExplained(pair, NO_BREAK, text);
  }
}

/** Plays the pairs, and gives back what it found of each: `{ old, new, problems, unnoticed, leftOut, tried, minutes }`. `tried` is on how many cases
 * the broken pages were tried. */
async function prove(pairs, { workers, only }) {
  const found = new Map(pairs.map((pair) => [pair.new, { ...pair, problems: [], unnoticed: [], leftOut: [], tried: 0, ms: 0 }]));

  for (const pair of pairs) {
    const why = cannotProve(pair);
    if (why) say(found.get(pair.new), `cannot be proven here, because ${why}`);
  }
  let playable = pairs.filter((pair) => !cannotProve(pair));
  const names = playable.length > 0 ? listCases(ROOT, playable.flatMap((pair) => [pair.old, pair.new])) : new Map();
  for (const pair of playable) for (const text of differentNames(names.get(pair.old), names.get(pair.new))) say(found.get(pair.new), text);
  playable = playable.filter((pair) => found.get(pair.new).problems.length === 0);

  if (playable.length > 0) {
    const program = rustProgram(ROOT);
    const pages = {
      port: process.env.PORT_SPEC_PAGE ?? pageFor(false),
      original: process.env.PORT_SPEC_ORIGINAL_PAGE ?? pageFor(true),
    };
    const output = path.join(ROOT, 'dist', 'port-spec', 'same-tests');
    const endTurn = takeTurn(path.join(ROOT, 'dist', 'port-spec'));

    /** Plays the files of these kinds once, and gives back the cases of each. */
    const playOnce = async (app, kinds, script = null) => {
      fs.rmSync(output, { recursive: true, force: true });
      fs.mkdirSync(output, { recursive: true });
      const before = script === null ? [] : [path.join(output, 'break.js')];
      if (before.length > 0) fs.writeFileSync(before[0], script);
      const server = await startServer({ folder: pages[app], core: app === 'port', before });
      const environment = {
        PLAYWRIGHT_VITE_PORT: String(server.port),
        PORT_SPEC_PROGRAM: app,
        PORT_SPEC_DATE: SCREEN_DATE,
        PORT_SPEC_COUNT: '1',
        ...(script === null ? {} : { PORT_SPEC_QUICK: '1' }),
      };
      // A file that was played again has two lines, and the last one counts.
      const read = () => {
        const lines = fs.readFileSync(path.join(output, 'cases.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
        return new Map(lines.map(({ spec, cases }) => [spec, cases]));
      };
      try {
        if (kinds.includes('new')) await playRust({ root: ROOT, program, specs: playable.map((pair) => pair.new), fileOf, output, workers, environment });
        if (kinds.includes('old')) {
          const inNode = playable.map((pair) => pair.old);
          await play({ files: inNode, output, workers, environment });
          const cases = read();
          const ended = inNode.filter((spec) => (script === null ? isEndedByNode : didNodeEnd)(cases.get(spec)));
          if (ended.length > 0) {
            console.log(`Node ended by itself, so these are played again: ${ended.join(', ')}`);
            await play({ files: ended, output, workers, environment });
          }
        }
      } finally {
        await server.close();
      }
      const cases = read();
      for (const pair of playable) for (const kind of kinds) for (const one of cases.get(pair[kind]) ?? []) found.get(pair.new).ms += one.ms;
      return cases;
    };

    try {
      await judge(playable, found, { names, leftOut: readLeftOut(ROOT), playOnce, only });
    } finally {
      endTurn();
    }
  }
  return [...found.values()].map(({ ms, ...one }) => ({ ...one, minutes: Math.round(ms / 6_000) / 10 }));
}

/** Joins what the parts of a run left in a folder. A part that ended early left nothing there. */
function join(pairs, folder) {
  const written = fs.existsSync(folder) ? fs.readdirSync(folder, { recursive: true }).filter((name) => name.endsWith('.json') && path.basename(name) !== LIST) : [];
  const parts = written.map((name) => JSON.parse(fs.readFileSync(path.join(folder, name), 'utf8')));
  const list = joined({ root: ROOT, pairs, parts, commit: process.env.GITHUB_SHA ?? null });
  fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(path.join(folder, LIST), `${JSON.stringify(list, null, 1)}\n`);
  return list;
}

/** Moves what a list calls proven, and says why any other file stays. Gives back how many proven ones it had to leave. */
export function moveProven(list, { pairFor, versionsHere, moveOne = move, say = console.log }) {
  let refused = 0;
  for (const one of list.files) {
    if (one.verdict !== 'proven') {
      say(`${one.new} stays: the run says "${one.verdict}"`);
      continue;
    }
    let why;
    let pair;
    try {
      pair = pairFor(one.new);
      why = pair.old === one.old ? whyItStays(one, versionsHere(pair)) : `the old file is ${pair.old}, and ${one.old} was proven`;
    } catch (error) {
      why = error.message;
    }
    if (why) {
      refused += 1;
      say(`${one.new} stays: ${why}`);
    } else moveOne(pair);
  }
  return refused;
}

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  const known = { specs: allSpecs(ROOT), groups: readGroups(ROOT) };
  if (wishes.move !== null) {
    const { about, list } = fetchProof(wishes.move);
    const problem = runProblem(about, list);
    if (problem) throw new Error(problem);
    const refused = moveProven(list, { pairFor: (spec) => pairOf(spec, known), versionsHere: (pair) => versionsOf(ROOT, pair) });
    console.log(refused === 0 ? 'Same tests: moved' : `Same tests: ${refused} proven files are not moved`);
    return refused === 0 ? 0 : 1;
  }

  const pairs = wishes.words.map((word) => pairOf(word, known));
  if (wishes.join !== null) {
    const list = join(pairs, wishes.join);
    for (const line of listLines(list)) console.log(line);
    return list.files.every(({ verdict }) => verdict === 'proven') ? 0 : 1;
  }
  const files = await prove(pairs, wishes);
  if (wishes.write !== null) {
    fs.mkdirSync(path.dirname(path.resolve(wishes.write)), { recursive: true });
    fs.writeFileSync(wishes.write, JSON.stringify({ files }));
    return 0;
  }
  const problems = files.flatMap((one) => one.problems.map((text) => `${one.new}: ${text}`));
  for (const problem of problems) console.log(problem);
  const good = wishes.only === null ? 'proven' : 'no difference, and only a part was played';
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
