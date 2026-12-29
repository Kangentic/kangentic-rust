// Whether each line of a part that stands in for a library is run by a test of that part itself. Most are in crates/libraries, and
// ELSEWHERE has the others.
//
//   node scripts/port-own-parts.mjs <parts>                    every line of them
//   node scripts/port-own-parts.mjs <parts> --changed [base]   what port-check.mjs asks: every line of a part in HELD, and of
//                                                              another part the lines changed since `base` (main)
//
// A part there stands in for a library, and nobody else tests it. So a line that only the test of a screen runs counts as open here,
// which is what sets this apart from `port-lines.mjs --check`. It runs the part's native tests and its page tests with counters
// (scripts/port-page-tests.mjs), joins the two, and fails on a line that neither ran and that tests/app/lines-not-run.json does not name.
// What the container counted last (`port-box.mjs lines`) is joined too, for each file that is still the same.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { changedHere, measure, rowsOf, stillTrue } from './port-lines.mjs';
import { codeOfApp, joinRuns, withoutListed } from './port-lines-code.mjs';
import { alone, pageTests, partsWithPages } from './port-page-tests.mjs';
import { readCrates } from './port-safety.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const KEPT = path.join(ROOT, 'dist', 'port-lines');
const LIST = path.join(ROOT, 'tests', 'app', 'lines-not-run.json');

/** The parts whose lines are all run. A part comes in here once it is, and never goes out again. */
export const HELD = ['charts', 'color-picker', 'diff-editor', 'drag', 'flow-canvas', 'git-core', 'glob', 'graph-view', 'i18n', 'markdown', 'mcp-server', 'page', 'pixelmatch', 'pty-host', 'terminal-view', 'virtual-list'];

/** Parts outside crates/libraries, and what the path of their code begins with. The rest of `pty-host` has an original in src/. */
export const ELSEWHERE = {
  'git-core': 'crates/main/git/core/',
  i18n: 'crates/shared/i18n/',
  'pty-host': 'crates/main/pty/host/src/system_terminals',
};

/**
 * Files of which only one system has anything, by the systems that do. On another one nobody asks for them, and `port-box.mjs lines` counts
 * those of Linux.
 */
export const ONLY_ON = {
  'crates/main/pty/host/src/system_terminals/conpty.rs': ['win32'],
  'crates/main/pty/host/src/system_terminals/console_library.rs': ['win32'],
  'crates/main/pty/host/src/system_terminals/posix.rs': ['linux', 'darwin'],
  'crates/main/pty/host/src/system_terminals/posix/spawned.rs': ['darwin'],
};

/** The parts that a changed file belongs to. */
export function partsOf(changed) {
  const inLibraries = changed.map((file) => /^crates\/libraries\/([^/]+)\//.exec(file)?.[1]).filter(Boolean);
  const elsewhere = Object.entries(ELSEWHERE).filter(([, start]) => changed.some((file) => file.startsWith(start))).map(([part]) => part);
  return [...new Set([...inLibraries, ...elsewhere])];
}

const filesOf = (name) => {
  const file = path.join(KEPT, `${name}.json`);
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')).files : {};
};

/**
 * What the runs of a part say about its own files: how many lines ran, and a row for each function with open ones. With `changed`, which
 * has the changed lines of each file, only those have a row.
 */
export function resultOf(files, runs, list, changed, system = process.platform) {
  const code = codeOfApp(files);
  const joined = joinRuns(code, runs.map((seen) => stillTrue(seen, code)));
  const { left } = withoutListed(joined, list.filter(({ file }) => code.has(file)));
  const isListed = (file, { name }) => ONLY_ON[file]?.includes(system) === false || list.some((row) => row.file === file && row.function === name);
  const isChanged = (file, { first, last }) => [...(changed.get(file) ?? [])].some((line) => line >= first && line <= last);
  const count = (of) => [...joined.values()].reduce((sum, one) => sum + of(one), 0);
  return {
    run: count(({ run }) => run.size),
    open: count(({ open }) => open.length),
    rows: [...left].flatMap(([file, lines]) => rowsOf(file, changed ? lines.filter(({ line }) => changed.get(file)?.has(line)) : lines)),
    // Neither build has it. It is for another system, and then the list says which, or nobody uses it.
    notSeen: [...joined].flatMap(([file, { notSeen }]) => notSeen.filter((one) => !isListed(file, one) && (!changed || isChanged(file, one))).map(({ name, first, last }) => `${file}: ${name}: ${first}-${last}`)),
  };
}

/** Whether the tests of the parts pass and leave no line open. */
export async function checkParts(parts, base) {
  const crates = readCrates(ROOT);
  const list = fs.existsSync(LIST) ? JSON.parse(fs.readFileSync(LIST, 'utf8')) : [];
  const changed = base ? changedHere(base) : undefined;
  let isDone = true;
  for (const part of parts) {
    const crate = crates.find(({ name }) => name === `kangentic-${part}`);
    if (!crate) throw new Error(`port-own-parts: ${part} is no part`);
    const files = crate.files.filter(({ file }) => file.startsWith(ELSEWHERE[part] ?? 'crates/libraries/'));
    // Without the last run, which may have had a test that is gone.
    fs.rmSync(path.join(KEPT, `part-${part}.json`), { force: true });
    const { passed } = await alone('port-lines', () => measure({ crates: [part], name: `part-${part}` }));
    const hasPages = partsWithPages().includes(part);
    const pagesPassed = !hasPages || await pageTests({ parts: [part] });
    const { run, open, rows, notSeen } = resultOf(files, [filesOf(`part-${part}`), filesOf('linux'), ...(hasPages ? [filesOf(`page-${part}`)] : [])], list, HELD.includes(part) ? undefined : changed);
    for (const row of rows) console.log(`no test of ${part} runs ${row}`);
    for (const row of notSeen) console.log(`neither the native build nor the page has ${row}`);
    console.log(`port-own-parts: ${part}: ${(Math.floor((1000 * run) / Math.max(1, run + open)) / 10).toFixed(1)}% of ${run + open} lines, ${open} open${passed && pagesPassed ? '' : ', and a test FAILED'}`);
    isDone &&= passed && pagesPassed && rows.length + notSeen.length === 0;
  }
  return isDone;
}

/** The words before one, and the word after it or `main`. Without that word there is nothing after it. */
export function splitAt(words, word) {
  const at = words.indexOf(word);
  return at === -1 ? [words, undefined] : [words.slice(0, at), words[at + 1] ?? 'main'];
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [words, base] = splitAt(process.argv.slice(2), '--changed');
  const parts = words.map((part) => part.replace(/^crates[\\/]libraries[\\/]/, '').replace(/[\\/]$/, ''));
  if (parts.length === 0) {
    console.error('node scripts/port-own-parts.mjs <parts> [--changed [base]], such as drag or charts');
    process.exitCode = 2;
  } else {
    try {
      process.exitCode = await checkParts(parts, base) ? 0 : 1;
    } catch (error) {
      console.error(error instanceof Error ? error.message : String(error));
      process.exitCode = 2;
    }
  }
}
