// Measures Electron 0.74.0 and the Rust port in the same way, on this computer (Windows only).
//
//   npm run build
//   node scripts/port-bench.mjs --program electron-build
//   node scripts/port-bench.mjs --program electron-packaged:<exe> --program port:<exe>
//
//   --program <p>        electron-build, electron-packaged:<exe>, port:<exe> or port-empty:<exe>. Repeat it to compare
//   --runs <n>           measured starts per program after a warm-up (default 5)
//   --only <ids>         only these numbers, by id, separated by commas (`start` is always taken)
//   --allow-agents       let the port start mock agents. Only in the Windows VM (AGENTS.md)
//   --may-take-keyboard  go on with a program whose window comes to the front on each start, as a
//                        packaged Electron does. Only when nobody uses the computer
//   --answer-delay <ms>  make the mock agent answer late, to check the typing number
//   --size <label=path>  add the size of a file or folder. Repeat it
//   --cards <n>          tasks on the board (default 100)
//   --start              only the start, step by step: with the core running, without it, and the first
//                        start of a build, beside an empty page in the same window
//   --first-seconds      with --start: go on clicking for ten seconds after the first click
//   --cases <ids>        only these kinds of start: running, later, first, and ready, which is left out unless it is
//                        named: the core has a hidden window waiting, and says how much memory that holds
//   --quiet <percent>    before each start, wait up to a minute until everything else uses less than this
//   --out <folder>       where the table, results.json and the log go (default: the run folder)
//   --keep               keep the run folder
//
// Programs take turns, one window at a time, behind the others and without the keyboard. Every start
// gets the same copy of a throwaway home folder. Each number is the middle of the
// runs with the lowest and the highest beside it. It is rough when other programs used over 15% of the computer.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './port-bench/cdp.mjs';
import { measureOnce, NUMBERS } from './port-bench/measure.mjs';
import { format, median, partsTable, runOrder, startCell, summarizeRuns } from './port-bench/numbers.mjs';
import { describeProgram, liveDataFolders, refuseLiveFolder, repositoryRoot, stopRunningProgram } from './port-bench/programs.mjs';
import { cardsPerLane, copyHome, seedHome } from './port-bench/seed.mjs';
import { measureStart, NEXT_WINDOW_MS, partOfStart, START_CASES, START_PARTS, START_STEPS, startEntries, stopCore } from './port-bench/start.mjs';
import { displayRefreshRate, waitForQuiet } from './port-bench/system.mjs';

function fail(message) {
  console.error(message);
  process.exit(1);
}

/** Run a check, and end with one plain line when it throws. */
function orFail(check) {
  try {
    return check();
  } catch (error) {
    return fail(error.message);
  }
}

const { values: options } = orFail(() => parseArgs({
  options: {
    program: { type: 'string', multiple: true, default: [] },
    runs: { type: 'string', default: '5' },
    only: { type: 'string' },
    'allow-agents': { type: 'boolean', default: false },
    'may-take-keyboard': { type: 'boolean', default: false },
    'answer-delay': { type: 'string', default: '0' },
    size: { type: 'string', multiple: true, default: [] },
    cards: { type: 'string', default: '100' },
    start: { type: 'boolean', default: false },
    'first-seconds': { type: 'boolean', default: false },
    cases: { type: 'string' },
    quiet: { type: 'string' },
    out: { type: 'string' },
    keep: { type: 'boolean', default: false },
  },
}));

const only = options.only?.split(',') ?? null;
const unknown = only?.find((id) => !NUMBERS.some((number) => number.id === id));
if (unknown !== undefined) fail(`There is no number "${unknown}". The numbers: ${NUMBERS.map((number) => number.id).join(', ')}`);
const runs = Number(options.runs);
if (!Number.isInteger(runs) || runs < 1) fail('--runs has to be a whole number above 0');
if (!/^\d+$/.test(options['answer-delay'])) fail('--answer-delay has to be a whole number of milliseconds');
const cardCount = Number(options.cards);
orFail(() => cardsPerLane(cardCount));
const quietPercent = Number(options.quiet ?? '100');
if (!(quietPercent > 0)) fail('--quiet has to be a share of the computer in percent');
const caseIds = options.cases?.split(',') ?? null;
const unknownCase = caseIds?.find((id) => !START_CASES.some((one) => one.id === id));
if (unknownCase !== undefined) fail(`There is no kind of start "${unknownCase}". The kinds: ${START_CASES.map((one) => one.id).join(', ')}`);
if (!options.start && (caseIds || options.quiet !== undefined || options['first-seconds'])) fail('--cases, --quiet and --first-seconds work only with --start');
if (options.start && only) fail('--only does nothing with --start. Take kinds of start with --cases');
if (options.program.length === 0 && options.size.length === 0) fail('Name a program with --program, or a size with --size.');

const programs = options.program.map((argument) => orFail(() => describeProgram(argument)));
if (programs.some((program) => program.kind === 'electron-packaged') && !options['may-take-keyboard']) {
  fail('A packaged Electron takes the keyboard on each start. Add --may-take-keyboard only when nobody uses the computer.');
}
if (options.start && programs.some((program) => program.isEmpty)) fail('--start measures an empty page by itself. Name only port:<exe>.');
const labels = programs.map((program, index) => {
  const earlier = programs.slice(0, index).filter((other) => other.label === program.label).length;
  return earlier === 0 ? program.label : `${program.label} (${earlier + 1})`;
});

const entries = options.start ? startEntries(programs.map((program, index) => ({ ...program, label: labels[index] })), caseIds) : [];
if (options.start && entries.length === 0) fail('None of these programs has a start of this kind. Only the port has a core that can run already.');

function sizeOf(target) {
  const stats = fs.statSync(target);
  if (!stats.isDirectory()) return stats.size;
  return fs.readdirSync(target).reduce((total, entry) => total + sizeOf(path.join(target, entry)), 0);
}

const sizes = options.size.map((argument) => {
  const separator = argument.indexOf('=');
  if (separator < 1) fail(`--size takes <label>=<path>, not "${argument}"`);
  return { label: argument.slice(0, separator), megabytes: orFail(() => sizeOf(argument.slice(separator + 1))) / 1024 / 1024 };
});

const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-bench-')));
refuseLiveFolder(work, liveDataFolders());
const out = options.out ? path.resolve(options.out) : work;
orFail(() => refuseLiveFolder(out, liveDataFolders()));
fs.mkdirSync(out, { recursive: true });
// Again on the real path, because a link can lead there.
orFail(() => refuseLiveFolder(fs.realpathSync(out), liveDataFolders()));
const home = path.join(work, 'home');
const template = path.join(work, 'template');
/** What the programs printed. A picture of the page is saved beside it when a number fails. */
const logFile = path.join(out, 'programs.log');

/** The browser's own folder after a program's warm-up, with the code it compiled. */
const profileOf = (index) => path.join(work, `profile-${index}`);

/**
 * Put the seeded home back, with the browser folder of the program's own warm-up. The seeded one was
 * made by Electron, so the port would start without a cache every time. A program that just closed can
 * hold a file for a moment.
 */
async function restoreHome(index) {
  const profile = path.join(home, 'user-data');
  fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  fs.cpSync(template, home, { recursive: true });
  if (fs.existsSync(profileOf(index))) {
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
    fs.cpSync(profileOf(index), profile, { recursive: true });
  }
  await sleep(500);
}

function cell(summary, reason, runCount) {
  if (!summary) return `not measured: ${reason ?? 'no run gave it'}`;
  return [
    `${format(summary.middle)} (${format(summary.lowest)} to ${format(summary.highest)})`,
    ...(summary.runs < runCount ? [`only ${summary.runs} of ${runCount} runs: ${reason ?? 'no value'}`] : []),
    ...(summary.slowPageRuns > 0 ? [`the page drew slowly in ${summary.slowPageRuns}`] : []),
    `other use ${summary.outsideMiddle.toFixed(0)}%`,
    ...(summary.rough ? ['rough'] : []),
  ].join(', ');
}

function buildTable(results) {
  const rows = [`| Number | Unit | ${labels.join(' | ')} |`, `|---|---|${labels.map(() => '---|').join('')}`];
  for (const number of NUMBERS) {
    if (only && number.id !== 'start' && !only.includes(number.id)) continue;
    const cells = results.map((runsOfProgram) => cell(
      summarizeRuns(runsOfProgram.map((run) => run.values[number.id]).filter(Boolean)),
      runsOfProgram.map((run) => run.skipped[number.id]).find(Boolean),
      runsOfProgram.length,
    ));
    rows.push(`| ${number.name} | ${number.unit} | ${cells.join(' | ')} |`);
  }
  return rows;
}

/** What each memory number is made of, by process. */
function buildPartTables(results) {
  return NUMBERS.filter((number) => number.id.startsWith('memory')).flatMap((number) => {
    const partsOf = (field) => results.map((runsOfProgram) => (
      runsOfProgram.map((run) => run.values[number.id]?.detail?.[field]).filter(Boolean)
    ));
    const own = partsOf('parts');
    if (own.every((runsOfProgram) => runsOfProgram.length === 0)) return [];
    const beside = partsOf('agentParts');
    const hasAgents = beside.flat(2).length > 0;
    return [
      '', number.name, '', ...partsTable(labels, own),
      ...(hasAgents ? ['', `${number.name}, the agents' side`, '', ...partsTable(labels, beside)] : []),
    ];
  });
}

const refreshRate = displayRefreshRate();
const computer = {
  processor: os.cpus()[0].model.trim(),
  logicalProcessors: os.cpus().length,
  memoryGigabytes: Math.round(os.totalmem() / 1024 ** 3),
  windows: os.release(),
  refreshRate,
  commit: execFileSync('git', ['-C', repositoryRoot, 'rev-parse', '--short', 'HEAD'], { encoding: 'utf8' }).trim(),
};
const results = (options.start ? entries : programs).map(() => []);

function buildStartTable() {
  const rows = [`| Step, ms after the start | ${entries.map((entry) => entry.label).join(' | ')} |`, `|---|${entries.map(() => '---|').join('')}`];
  const addRow = (name, valueOf) => {
    const cells = results.map((starts) => {
      const summary = summarizeRuns(starts.map((start) => ({ value: valueOf(start.steps), outsidePercent: start.outsidePercent })));
      return startCell(summary, starts.length);
    });
    rows.push(`| ${name} | ${cells.join(' | ')} |`);
  };
  rows.push(`| Starts | ${results.map((starts) => starts.length).join(' | ')} |`);
  for (const step of START_STEPS) addRow(step.name, (steps) => steps[step.id]);
  for (const part of START_PARTS) addRow(`Part: ${part.name}`, (steps) => partOfStart(steps, part));
  if (options['first-seconds']) {
    const addClicks = (name, valueOf) => rows.push(`| ${name} | ${results.map((starts) => {
      const values = starts.filter((start) => start.clicks?.clicks.length > 0)
        .map((start) => ({ value: valueOf(start.clicks), outsidePercent: start.outsidePercent }));
      return startCell(summarizeRuns(values), starts.length);
    }).join(' | ')} |`);
    addClicks('First ten seconds: the middle click', ({ clicks }) => median(clicks));
    addClicks('First ten seconds: the slowest click', ({ clicks }) => Math.max(...clicks));
    addClicks('First ten seconds: the longest gap between two frames', ({ longestGap }) => longestGap);
  }
  const other = results.map((starts) => summarizeRuns(starts.map((start) => ({ value: start.outsidePercent, outsidePercent: start.outsidePercent }))));
  rows.push(`| Other use of the computer, % | ${other.map((summary) => (summary ? `${format(summary.middle)} (${format(summary.lowest)} to ${format(summary.highest)})${summary.rough ? ', rough' : ''}` : '')).join(' | ')} |`);
  return rows;
}

/** Runs take minutes, so what there is gets saved after each one. */
function save() {
  const report = [
    ...(options.start ? buildStartTable() : programs.length > 0 ? [...buildTable(results), ...buildPartTables(results)] : []),
    ...(sizes.length > 0 ? ['', '| Size | MB |', '|---|---|', ...sizes.map((size) => `| ${size.label} | ${format(size.megabytes)} |`)] : []),
  ].join('\n');
  fs.writeFileSync(path.join(out, 'table.md'), `${report}\n`);
  fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify({ computer, cardCount, labels: options.start ? entries.map((entry) => entry.label) : labels, sizes, results }, null, 2));
  return report;
}

// Without this, Ctrl+C would leave the measured program and its mock agents running.
process.once('SIGINT', () => {
  console.error('Stopping: closing the program first');
  stopRunningProgram().finally(() => {
    stopCores();
    process.exit(130);
  });
});

const homeOf = (index) => path.join(work, `home-${index}`);

/** The cores of a start run outlive their windows, so each is asked to end. */
function stopCores() {
  entries.forEach((entry, index) => {
    if (entry.program.kind !== 'port' || entry.isEmpty || !fs.existsSync(homeOf(index))) return;
    try {
      stopCore(entry.now ?? entry.program, homeOf(index));
    } catch (error) {
      console.error(`The core of "${entry.label}" did not end: ${error.message.split('\n')[0]}`);
    }
  });
}

async function runStarts(seeded) {
  entries.forEach((_entry, index) => copyHome(template, homeOf(index)));
  for (const { round, program: index, warmUp } of runOrder(entries.length, runs)) {
    const entry = entries[index];
    if (quietPercent < 100) await waitForQuiet(quietPercent);
    const start = await measureStart(entry, homeOf(index), { count: seeded.count, round, warmUp, logFile, firstSeconds: options['first-seconds'] });
    if (start.tookForeground && !options['may-take-keyboard']) throw new Error(`${entry.label} takes the keyboard when it starts.`);
    console.log(`${warmUp ? 'warm-up' : `${round} of ${runs}`}, ${entry.label}: ${format(start.steps.board ?? start.steps.paint)} ms, other use ${start.outsidePercent.toFixed(0)}%${start.waited ? `, waited with ${start.waited.megabytes.toFixed(0)} / ${start.waited.askedMegabytes.toFixed(0)} MB` : ''}`);
    if (!warmUp) results[index].push(start);
    save();
    await sleep(entry.case.id === 'ready' ? NEXT_WINDOW_MS : 300);
  }
}

try {
  if (programs.length > 0) {
    fs.mkdirSync(home, { recursive: true });
    // The Electron build makes the board. The port reads what 0.74.0 wrote.
    console.log(`Making the board of ${cardCount} tasks`);
    const seeded = await seedHome(programs.find((program) => program.kind.startsWith('electron')) ?? describeProgram('electron-build'), home, logFile, cardCount);
    fs.cpSync(home, template, { recursive: true });
    if (options.start) await runStarts(seeded);
    for (const { round, program: index, warmUp } of options.start ? [] : runOrder(programs.length, runs)) {
      const program = programs[index];
      console.log(`${labels[index]}, ${warmUp ? 'warm-up' : `run ${round} of ${runs}`}`);
      await restoreHome(index);
      const result = await measureOnce(program, home, seeded, {
        refreshMs: 1000 / refreshRate,
        allowAgents: program.kind.startsWith('electron') || options['allow-agents'],
        // The warm-up only has to fill the file cache.
        only: warmUp ? ['start'] : only,
        environment: { PORT_BENCH_ANSWER_DELAY_MS: options['answer-delay'] },
        logFile,
        say: warmUp ? () => {} : (line) => console.log(line),
      });
      if (result.tookForeground && warmUp && !options['may-take-keyboard']) {
        throw new Error(`${labels[index]} takes the keyboard when it starts. Add --may-take-keyboard only when nobody uses the computer.`);
      }
      if (result.tookForeground) console.log('  its window took the foreground');
      if (warmUp && fs.existsSync(path.join(home, 'user-data'))) {
        fs.cpSync(path.join(home, 'user-data'), profileOf(index), { recursive: true });
      }
      if (result.endedByForce.length > 0) console.log(`  still running after it closed, ended: ${result.endedByForce.join(', ')}`);
      if (!warmUp) results[index].push(result);
      save();
    }
  }
} finally {
  stopCores();
  const report = save();
  console.log(`\n${report}\n`);
  if (options.keep || out === work) console.log(`Kept: ${work}`);
  else fs.rmSync(work, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}
