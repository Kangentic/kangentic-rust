// Links the rows of tests/app/tests-plan.json with the tests that prove them, for port-tests-plan.mjs.
//
// A test in a row is `crates/<place>/<file>.rs#<name of the function>`, or `tests/app/<file>.spec.ts#<title>` for one that drives the
// app, or `crates/libraries/<part>/tests/page/<file>.spec.ts#<title>` for the page of one of our own parts. A screen test in Rust is
// `crates/port-tools/screen-tests/tests/screens/<file>.rs#<title>`, with or without its group, and one of the whole program the same below
// `tests/end_to_end/files/`. A program that checks the real window or browser is `<file>#<the sentence it says>`. All are read as text, so nothing has to be built.
import path from 'node:path';
import { blank } from './port-safety.mjs';
import { casesIn, RUST_FOLDERS } from './port-spec/rust-screens.mjs';

/** The levels whose rows need a test. */
export const HELD_LEVELS = ['logic', 'crate', 'markup', 'container', 'screen', 'whole-program'];

/** The levels where a program that checks the real window or browser can prove a row. */
const CHECKED_BY_PROGRAMS = ['screen', 'whole-program'];

/** The levels whose tests run on every computer. One with #[ignore] runs only when somebody starts the container. */
const RUNS_HERE = ['logic', 'crate', 'markup'];

const TEST = /#\[\s*(?:\w+\s*::\s*)*(?:test|rstest|test_case)\b/;

/** Every test of a Rust file: its name, its line, whether it only runs in the container, and the recording a macro plays for it. */
export function testsIn(text) {
  const code = blank(text);
  const lineOf = (offset) => text.slice(0, offset).split('\n').length;
  const tests = [...code.matchAll(/((?:#\[[^\]]*\]\s*)+)(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)/g)]
    .filter((match) => TEST.test(match[1]))
    .map((match) => ({ name: match[2], line: lineOf(match.index + match[0].length), isIgnored: /#\[\s*ignore\b/.test(match[1]) }));
  // `recorded! { name "recording", }` makes one test for each row.
  for (const match of code.matchAll(/^\s*recorded!\s*\{([^}]*)\}/gm)) {
    const from = match.index + match[0].indexOf('{') + 1;
    for (const made of text.slice(from, from + match[1].length).matchAll(/^\s*(\w+)\s+"([^"]+)"/gm)) {
      tests.push({ name: made[1], line: lineOf(from + made.index + made[0].length), isIgnored: false, recording: made[2] });
    }
  }
  return tests.sort((left, right) => left.line - right.line);
}

/** Every test of the port, as `file#name`. `crates` is what `readCrates` of port-safety.mjs gives. `isTwice`: two of that file have the name. */
export function testsOf(crates) {
  const tests = new Map();
  for (const { name: crate, files } of crates) {
    for (const { file, text } of files) {
      for (const test of testsIn(text)) {
        const key = `${file}#${test.name}`;
        tests.set(key, { ...test, crate, file, ...(tests.has(key) ? { isTwice: true } : {}) });
      }
    }
  }
  return tests;
}

/** The card that goes on with the rows that came to `main` before their test. */
export const LATER = 'test-rest';

/** Whether a row still lacks a test: it has none and gives no reason, or it does harm and a failure of it is open. */
export function lacksTest(row, levels = HELD_LEVELS) {
  if (!levels.includes(row.level)) return false;
  return (row.tests ?? []).length === 0 ? row.untested === undefined : Boolean(row.harm && row.open !== undefined);
}

/** Rows as they are, with a mark on each that lacks a test, and none on the others. */
export function markedLater(rows) {
  return rows.flatMap((row) => (lacksTest(row) === (row.waits !== undefined) ? [] : [{ id: row.id, waits: lacksTest(row) ? LATER : null }]));
}

const unescaped = (text) => text.replace(/\\(['"`])/g, '$1');

/** Whether a program says that sentence: whole words, and not only in a comment. */
function says(text, sentence) {
  const code = unescaped(text).split('\n').filter((line) => !/^\s*(\/\/|\*|\/\*|#)/.test(line)).join('\n');
  const isWord = (character) => /\w/.test(character ?? '');
  for (let at = code.indexOf(sentence); at !== -1; at = code.indexOf(sentence, at + 1)) {
    const [before, after] = [code[at - 1], code[at + sentence.length]];
    if (!(isWord(before) && isWord(sentence[0])) && !(isWord(after) && isWord(sentence.at(-1)))) return true;
  }
  return false;
}

/** The titles of a screen test in Rust: each whole name, and what is left of it without its groups. */
export function titlesOfRust(text) {
  return casesIn(text).flatMap((name) => name.split(' > ').map((_, index, parts) => parts.slice(index).join(' > ')));
}

/** Whether a row still names each test it had and has the same failures, and so only says that a test shows less than was thought. */
function onlyAdmits(row, before) {
  const isSame = JSON.stringify(row.failures) === JSON.stringify(before.failures);
  return isSame && before.tests.every((test) => row.tests?.includes(test));
}

/**
 * `titles` gives the titles of a file of tests/app, and `textOf` the text of any file, or nothing when there is no such file. `before` has the rows of
 * `main` where the branch began: a row that is new, or that lost its test since, cannot wait for one. One that still names all it had may say that they do not show every failure. None goes away without a word.
 */
export function problemsOfTests(rows, tests, { titles = () => undefined, textOf = () => undefined, levels = HELD_LEVELS, before } = {}) {
  const old = before && new Map(before.map((row) => [row.id, row]));
  return [...rows.flatMap((row) => {
    const problems = [];
    const say = (text) => problems.push(`${row.id}: ${text}`);
    const named = Array.isArray(row.tests) ? row.tests : [];
    const waits = row.waits === LATER && lacksTest(row, levels);
    if (row.waits !== undefined && !waits) say(row.waits === LATER ? `waits for ${LATER}, and lacks no test` : `waits is ${JSON.stringify(row.waits)}, and only ${LATER} is one`);
    if (waits && old && !old.has(row.id)) say('is new, so its test comes with it');
    else if (waits && old && !lacksTest(old.get(row.id), levels) && !onlyAdmits(row, old.get(row.id))) say('had its test before this branch, so it cannot wait for one');
    if (new Set(named).size < named.length) say('names a test twice');
    for (const test of named) {
      const [file, name] = [test.slice(0, test.indexOf('#')), test.slice(test.indexOf('#') + 1)];
      if (/^(tests\/app|crates\/libraries\/[^/]+\/tests\/page)\/.+\.spec\.ts#./.test(test)) {
        if (!titles(file)?.includes(name)) say(`there is no test ${test}`);
      } else if (Object.values(RUST_FOLDERS).some((folder) => file.startsWith(`${folder}/`))) {
        if (!titlesOfRust(textOf(file) ?? '').includes(name)) say(`there is no test ${test}`);
      } else if (CHECKED_BY_PROGRAMS.includes(row.level) && /^(crates|scripts|port)\/[^#]+\.((mjs|sh)#\S|rs#\S+\s)/.test(test)) {
        if (!says(textOf(file) ?? '', name)) say(`no check says ${test}`);
      } else if (!/^crates\/.+\.rs#\w+$/.test(test)) say(`${test} is not written as crates/<place>/<file>.rs#<name>`);
      else if (!tests.has(test)) say(`there is no test ${test}. When it only moved: node scripts/port-tests-plan.mjs mend`);
      else if (tests.get(test).isTwice) say(`two tests are ${test}. Give each its own name`);
    }
    if (RUNS_HERE.includes(row.level) && named.length > 0 && named.every((test) => tests.get(test)?.isIgnored)) say(`all its tests have #[ignore], so nothing proves it here. Its level is container, or it needs one that runs (${row.level})`);
    if (row.open !== undefined) {
      if (!Array.isArray(row.open) || row.open.length === 0 || row.open.some(({ kind, why }) => !row.failures?.some((failure) => failure.kind === kind) || !why?.trim())) say('open names failures of this row, each with its kind and why no test shows it');
      if (row.harm && levels.includes(row.level) && !waits) say(`does harm, so each of its failures needs a test: ${row.open?.map?.(({ why }) => why).join(' | ')}`);
      if (named.length === 0) say('open is for a row with a test. One without any has untested');
    }
    if (row.untested !== undefined) {
      if (typeof row.untested !== 'string' || !row.untested.trim()) say('untested says why no test can show it');
      if (row.harm) say('does harm, so it needs a test and never a reason to have none');
      if (named.length > 0) say('has a test, and says that it has none');
    } else if (named.length === 0 && levels.includes(row.level) && !waits) say(`no test proves it (${row.level})`);
    return problems;
  }), ...problemsOfGone(rows, before ?? [], levels)];
}

/** Rows that were there before and are not now. Joined with another one is fine, when that one names their tests. */
function problemsOfGone(rows, before, levels) {
  const ids = new Set(rows.map(({ id }) => id));
  const named = new Set(rows.flatMap(({ tests }) => tests ?? []));
  return before.filter(({ id }) => !ids.has(id)).flatMap((row) => {
    if (lacksTest(row, levels)) return [`${row.id}: is gone, and it still waited for a test. It goes when it has one`];
    const lost = (row.tests ?? []).filter((test) => !named.has(test));
    return lost.length > 0 || (row.tests ?? []).length === 0 ? [`${row.id}: is gone. A row that takes its place names its tests too${lost.length > 0 ? `: ${lost.join(', ')}` : ''}`] : [];
  });
}

/** The folder of a test's crate, and its file inside of it. */
const placeOf = (test) => /^(.+?)\/((?:src|tests|benches|examples)\/.+)#/.exec(test)?.slice(1) ?? [];

/**
 * Rows with the new place of each test that moved to another file of its crate, or with its whole crate. One that could be two is left, and
 * so is one that only a crate elsewhere has: that is another test with the same name.
 */
export function mended(rows, tests) {
  const byName = Map.groupBy([...tests.keys()], (test) => test.split('#')[1]);
  const open = [];
  const changed = rows.flatMap((row) => {
    let isChanged = false;
    const now = (row.tests ?? []).map((test) => {
      if (tests.has(test) || !/^crates\/.+\.rs#\w+$/.test(test)) return test;
      const [crate, inside] = placeOf(test);
      const same = (byName.get(test.split('#')[1]) ?? []).filter((other) => placeOf(other)[0] === crate || placeOf(other)[1] === inside);
      const before = test.split('/');
      const near = (other) => other.split('/').findIndex((part, index) => part !== before[index]);
      const best = same.toSorted((left, right) => near(right) - near(left));
      if (best.length === 0 || (best.length > 1 && near(best[0]) === near(best[1]))) {
        open.push(`${row.id}: ${test}`);
        return test;
      }
      isChanged = true;
      return best[0];
    });
    return isChanged ? [{ id: row.id, tests: [...new Set(now)] }] : [];
  });
  return { changed, open };
}

const wordsIn = (text) => new Set(text.toLowerCase().split(/[^a-z0-9]+/).filter((word) => word.length > 2).map((word) => word.replace(/(ies|es|s|ed|ing)$/, '')));

/**
 * The rows without a test, each with the crates that port its originals and the tests there whose names say something alike. A test
 * here is only a place to start reading. `sources` maps a crate to its originals.
 */
export function candidates(rows, tests, sources, most = 12) {
  const byCrate = Map.groupBy([...tests], ([, { crate }]) => crate);
  return rows.map((row) => {
    const crates = [...sources].map(([crate, files]) => ({ crate, shared: row.originals.filter((file) => files.has(file)).length }))
      .filter(({ shared }) => shared > 0).sort((left, right) => right.shared - left.shared).map(({ crate }) => crate);
    const wanted = wordsIn([row.id, row.behavior, ...row.failures.map(({ how }) => how)].join(' '));
    const stems = new Set(row.originals.map((file) => path.posix.basename(file).replace(/\.\w+$/, '').replaceAll('-', '_')));
    const scored = crates.flatMap((crate) => byCrate.get(crate) ?? []).map(([test, { name, file }]) => {
      const alike = [...wordsIn(`${name} ${path.posix.basename(file, '.rs')}`)].filter((word) => wanted.has(word)).length;
      return { test, score: alike + ([...stems].some((stem) => file.includes(stem)) ? 2 : 0) };
    });
    return { row, crates, tests: scored.filter(({ score }) => score > 1).sort((left, right) => right.score - left.score).slice(0, most).map(({ test }) => test) };
  });
}
