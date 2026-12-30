/**
 * Proves that a file of demo tests in Rust can take the place of the one in TypeScript. Only then the old one goes. This script goes
 * with the last of them. It does for the demo what `scripts/port-spec/same-tests.mjs` does for the screens.
 *
 *   node demo/same-tests.mjs page-clock
 *
 *   --rounds <n>     how often the new one plays on each build, 3 without it. The old one plays once
 *   --only <break>   plays only this broken build, to look at one that differs. It can be given more than once
 *   --move           deletes each old file whose pair is proven
 *
 * Two of them can run at the same time over other files, because each has folders of its own.
 *
 * Both have the same cases. On `dist/demo` all pass, and on the original's `dist/demo-original` both fail the same ones, because
 * some cases were written for the Rust screens. Then the build is broken in several ways, and each time both fail the same cases. The
 * breaks change a word in a built file, so the frame still starts and a case fails at what it looks at. A case that no break makes
 * fail is named. One break stops each frame at its start, where no case has looked at anything yet, so it does not count for that.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { compareBroken, differentNames } from '../scripts/port-spec/same-tests.mjs';
import { demoTests, listRust, playRust, prepareRust } from './tests.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BUILDS = { port: path.join(ROOT, 'dist', 'demo'), original: path.join(ROOT, 'dist', 'demo-original') };
const BROKEN = path.join(ROOT, 'dist', `demo-broken-${process.pid}`);
const RESULTS = `demo-same-tests-${process.pid}`;
const WORKERS = 3;

const BOOT = /\/demo-boot-[^/]*\.js$/;
const SEED = /\/demo-(?:seed|preconfig)[^/]*\.js$/;
const PLAYER = /\/choreography[^/]*\.js$/;

/**
 * `changes` is a list of `[file, words, other words]`, and with no words the file is taken away. The words are those in the built file,
 * which has no spaces to spare. `files` are the new files that play it, and without it all do. A wait for something that never comes
 * takes its whole limit, so a break of that kind is for the files that look at the thing. `atStart` says that no case comes to its own
 * claims.
 */
export const BREAKS = {
  'a line in the console': { changes: [[BOOT, 'window.__demoBoot={', 'console.error("broken"),window.__demoBoot={']] },
  'every frame shows the error card': { atStart: true, changes: [[BOOT, 'if(E.length>0){E.forEach', 'E.push("It is broken");if(E.length>0){E.forEach']] },
  'the error card is nameless': {
    changes: [[BOOT, '"data-testid","demo-error"', '"data-testid","demo-other"']],
    files: ['demo_boot_contract.rs', 'frame_state.rs', 'frame_parameters.rs', 'recordings_loaded.rs', 'poster_frame.rs'],
  },
  'ready is told as an error': {
    changes: [[BOOT, 'type:"kangentic-demo-ready"', 'type:"kangentic-demo-error"']],
    files: ['site_embed.rs', 'host_messages.rs'],
  },
  'an error is told as ready': { changes: [[BOOT, 'type:"kangentic-demo-error"', 'type:"kangentic-demo-ready"']], files: ['site_embed.rs', 'demo_boot_contract.rs'] },
  'Escape is told in other words': { changes: [[BOOT, 'kangentic-demo-escape', 'kangentic-demo-other']], files: ['host_messages.rs'] },
  'nobody finds the veil': { changes: [[PLAYER, 'data-demo-veil', 'data-demo-other']], files: ['cuts.rs'] },
  'nobody finds the pointer': { changes: [[PLAYER, 'data-demo-cursor', 'data-demo-other']], files: ['pointer.rs'] },
  'no recording is there': {
    changes: [[/\/recordings\/[^/]*\.json$/]],
    files: ['command_terminals.rs', 'recorded_turns.rs', 'recordings_loaded.rs', 'resume.rs', 'session_clock.rs', 'short_recording_opening.rs', 'started_agents.rs', 'terminal_grids.rs'],
  },
  'the sweep marks nothing': { changes: [[BOOT, '="data-demo-foreign"', '="data-demo-other"']], files: ['extensions.rs'] },
  'a frame counts as touched': { changes: [[BOOT, 'setAttribute("data-demo-untouched","")', 'setAttribute("data-demo-other","")']], files: ['focus_outline.rs'] },
  'the clock is an hour late': { changes: [[BOOT, 'Date.UTC(2026,10,9,12,0,0)', 'Date.UTC(2026,10,9,13,0,0)']], files: ['frame_clock.rs', 'usage.rs'] },
  'nobody hears the scale': { changes: [[BOOT, 'kangentic-demo-scale', 'kangentic-demo-other']], files: ['pointer.rs', 'stage_page.rs'] },
};

/** They look at the list of scenes or at the recordings and open no page, so no broken build makes them fail. */
const LOOKS_AT_NO_PAGE = /^the registry carries |^every deep marker names a scene|^the sample install has a working session whose recording /;

/** The cases of a pair without an answer. Such a case has not failed, so it would look like one that noticed nothing. */
export function notPlayed(pair, wanted, before, after) {
  return [[pair.old, before], [pair.new, after]].flatMap(([file, played]) => wanted
    .filter((name) => !played.get(file)?.some((one) => one.name === name)).map((name) => `${file} has no answer for: ${name}`));
}

/** The cases that no broken build made fail, by file, and how many that are. It also says when there is none. */
function unnoticedLines(unnoticed, total) {
  const lines = [...unnoticed].flatMap(([spec, names]) => [...names].map((name) => `No break was noticed by ${spec}: ${name}`));
  return [...lines, `Cases that no break makes fail: ${lines.length} of ${total}`];
}

/** The old and the new file that a word names. */
function pairOf(word, { rust, typescript }) {
  const plain = word.replaceAll('_', '-');
  const pair = { old: `${plain}.spec.ts`, new: `${plain.replaceAll('-', '_')}.rs` };
  if (!typescript.includes(pair.old) || !rust.includes(pair.new)) throw new Error(`${word} is not there in both kinds`);
  return pair;
}

/** Copies the build and changes words in it. A break that finds no words would prove nothing, so it is an error. */
function breakBuild(changes) {
  fs.rmSync(BROKEN, { recursive: true, force: true });
  fs.cpSync(BUILDS.port, BROKEN, { recursive: true });
  const files = fs.readdirSync(BROKEN, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name));
  for (const [which, words, others] of changes) {
    const wanted = files.filter((file) => which.test(file.replaceAll('\\', '/')));
    if (words === undefined) {
      if (wanted.length === 0) throw new Error(`No file is like ${which}`);
      for (const file of wanted) fs.rmSync(file);
      continue;
    }
    const holding = wanted.filter((file) => fs.readFileSync(file, 'utf8').includes(words));
    if (holding.length === 0) throw new Error(`No file like ${which} has the words ${words}. It looked at ${wanted.join(', ') || 'none'}`);
    for (const file of holding) fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replaceAll(words, others));
  }
  return BROKEN;
}

/** Runs Playwright over the old files, and gives back the cases of each. */
function playTypescript(files, { build, isList = false }) {
  const output = path.join(ROOT, 'test-results', `${RESULTS}.json`);
  fs.rmSync(output, { force: true });
  const { stderr, stdout } = spawnSync(process.execPath, [
    path.join(ROOT, 'node_modules', 'playwright', 'cli.js'), 'test', '--config', path.join('demo', 'playwright.config.ts'), '--project=demo',
    '--reporter=json', '--retries=0', `--output=${path.join('test-results', `${RESULTS}-old`)}`, `--workers=${WORKERS}`, ...(isList ? ['--list'] : []), ...files,
  ], {
    cwd: ROOT, encoding: 'utf8', windowsHide: true, maxBuffer: 256 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, KANGENTIC_DEMO_DIST: build, PLAYWRIGHT_JSON_OUTPUT_FILE: output },
  });
  if (!fs.existsSync(output)) throw new Error(`Playwright wrote no results:\n${stdout}${stderr}`);
  const report = JSON.parse(fs.readFileSync(output, 'utf8'));
  if (report.errors.length > 0) throw new Error(report.errors.map(({ message }) => message).join('\n'));
  const played = new Map(files.map((file) => [file, []]));
  const read = (suite, file, groups) => {
    for (const { title, tests } of suite.specs ?? []) {
      const result = tests[0].results.at(-1);
      played.get(file).push({
        name: [...groups, title].join(' > '),
        status: result?.status ?? 'not-run',
        errors: (result?.errors ?? []).map(({ message }) => message ?? ''),
      });
    }
    for (const inner of suite.suites ?? []) read(inner, file, [...groups, inner.title]);
  };
  for (const suite of report.suites) read(suite, path.basename(suite.file), []);
  return played;
}

function readArguments(given) {
  const wishes = { words: [], rounds: 3, only: [], move: false };
  for (let place = 0; place < given.length; place += 1) {
    const word = given[place];
    if (!word.startsWith('--')) wishes.words.push(word);
    else if (word === '--move') wishes.move = true;
    else if (word === '--only') wishes.only.push(given[place += 1]);
    else if (word === '--rounds') wishes.rounds = Number(given[place += 1]);
    else throw new Error(`There is no option ${word}`);
  }
  if (!Number.isInteger(wishes.rounds) || wishes.rounds < 0) throw new Error('--rounds is a number');
  if (wishes.only.some((name) => !BREAKS[name])) throw new Error(`--only is one of: ${Object.keys(BREAKS).join(', ')}`);
  if (wishes.move && (wishes.rounds < 3 || wishes.only.length > 0)) throw new Error('--move needs the whole proof: three rounds and every broken build');
  if (wishes.words.length === 0) throw new Error('Name a file that is there in both kinds');
  return wishes;
}

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  for (const [app, build] of Object.entries(BUILDS)) {
    // Without it all cases fail in both kinds, which would look like the same answer.
    if (!fs.existsSync(path.join(build, 'index.html'))) throw new Error(`The build of the ${app} is not in ${path.relative(ROOT, build)}. demo/README.md says how to make it`);
  }
  const all = demoTests();
  const pairs = wishes.words.map((word) => pairOf(word, all));
  const [old, now] = [pairs.map((pair) => pair.old), pairs.map((pair) => pair.new)];
  const prepared = await prepareRust(RESULTS);
  const names = listRust(prepared);
  const oldNames = playTypescript(old, { build: BUILDS.port, isList: true });

  /** The new files with something that differs. The others are proven. */
  const open = new Set();
  const problems = [];
  const say = (pair, text) => {
    open.add(pair.new);
    problems.push(`${pair.new}: ${text}`);
  };
  for (const pair of pairs) {
    for (const text of differentNames(oldNames.get(pair.old).map(({ name }) => name), names.get(pair.new))) say(pair, text);
  }
  if (problems.length > 0) return tell(problems, wishes);

  const firstLine = ({ name, status, errors }) => `${status}: ${name}: ${errors[0]?.split('\n')[0] ?? ''}`;
  for (const [app, build] of Object.entries(BUILDS)) {
    if (wishes.rounds === 0) break;
    const started = Date.now();
    const before = playTypescript(old, { build });
    console.log(`The old ones on the ${app}: ${Math.round((Date.now() - started) / 1000)} s`);
    for (const pair of pairs) if (app === 'port') for (const one of before.get(pair.old)) if (one.status !== 'passed') say(pair, `the old one on the port: ${firstLine(one)}`);
    for (let round = 1; round <= wishes.rounds; round += 1) {
      const began = Date.now();
      const after = playRust(prepared, now, { build, workers: WORKERS });
      console.log(`Round ${round} on the ${app}: ${Math.round((Date.now() - began) / 1000)} s`);
      for (const pair of pairs) {
        const { differences, noticed } = compareBroken(before.get(pair.old), after.get(pair.new));
        const why = after.get(pair.new).filter(({ status }) => status !== 'passed').map(firstLine);
        console.log(`Round ${round} on the ${app}, ${pair.new}: ${why.length} failed, ${noticed.length} of them in both`);
        for (const text of [...notPlayed(pair, names.get(pair.new), before, after), ...differences]) say(pair, `round ${round} on the ${app}: ${text}`);
        if (why.length === names.get(pair.new).length) say(pair, `round ${round} on the ${app}: no case passed`);
        if (differences.length > 0 || app === 'port') for (const text of why) say(pair, `round ${round} on the ${app}: ${text}`);
      }
    }
  }

  const unnoticed = new Map(pairs.map((pair) => [pair.new, new Set(names.get(pair.new).filter((name) => !LOOKS_AT_NO_PAGE.test(name)))]));
  for (const [name, { changes, files, atStart }] of Object.entries(BREAKS)) {
    if (wishes.only.length > 0 && !wishes.only.includes(name)) continue;
    const playing = pairs.filter((pair) => !files || files.includes(pair.new));
    if (playing.length === 0) continue;
    const build = breakBuild(changes);
    const before = playTypescript(playing.map((pair) => pair.old), { build });
    const after = playRust(prepared, playing.map((pair) => pair.new), { build, workers: WORKERS });
    for (const pair of playing) {
      const { differences, noticed } = compareBroken(before.get(pair.old), after.get(pair.new));
      if (!atStart) for (const one of noticed) unnoticed.get(pair.new).delete(one);
      for (const text of [...notPlayed(pair, names.get(pair.new), before, after), ...differences]) say(pair, `${name}: ${text}`);
      console.log(`${name}, ${pair.new}: both fail ${noticed.length} of ${names.get(pair.new).length}, and differ in ${differences.length}`);
    }
  }
  fs.rmSync(BROKEN, { recursive: true, force: true });
  if (wishes.only.length === 0) {
    const total = pairs.reduce((sum, pair) => sum + names.get(pair.new).length, 0);
    for (const line of unnoticedLines(unnoticed, total)) console.log(line);
    for (const pair of pairs) if (unnoticed.get(pair.new).size > 0) say(pair, `no break makes ${unnoticed.get(pair.new).size} cases fail`);
  }
  if (wishes.move) {
    for (const pair of pairs.filter((one) => !open.has(one.new))) {
      fs.rmSync(path.join(ROOT, 'tests', 'demo', pair.old));
      console.log(`${pair.new} has taken the place of ${pair.old}`);
    }
  }
  return tell(problems, wishes);
}

function tell(problems, { rounds, only }) {
  for (const problem of problems) console.log(problem);
  const good = rounds >= 3 && only.length === 0 ? 'proven' : 'no difference, and only a part was played';
  console.log(`Same demo tests: ${problems.length === 0 ? good : `${problems.length} differences`}`);
  return problems.length === 0 ? 0 : 1;
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
