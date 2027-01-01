// What scripts/port-lines.mjs asks about the Rust code: which of it is there only for tests, which function a line belongs to,
// and which lines nothing runs. It reads text, like `cargo tools safety`, so it needs no build.
import path from 'node:path';
import { blank } from './port-safety.mjs';

/** Folders of a crate that hold no code of the app. */
const OUTSIDE = /(^|\/)(tests|examples|benches|fixtures)\//;

/** The offset after the `{ ... }` that opens at `open`. */
function afterBraces(code, open) {
  let depth = 0;
  for (let index = open; index < code.length; index += 1) {
    if (code[index] === '{') depth += 1;
    else if (code[index] === '}' && (depth -= 1) === 0) return index + 1;
  }
  return code.length;
}

/** The offset after the item that starts at `from`: its `;`, or the brace that closes it. A field, a variant or an argument ends at its comma. */
function afterItem(code, from) {
  const isItem = /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:fn|mod|use|struct|enum|union|impl|const|static|type|trait|unsafe|async|extern|macro_rules|let|return|if|for|while|loop|match)\b/.test(code.slice(from, from + 200));
  let depth = 0;
  for (let index = from; index < code.length; index += 1) {
    if (!isItem && depth === 0 && ',})'.includes(code[index])) return index;
    if ('(['.includes(code[index])) depth += 1;
    else if (')]'.includes(code[index])) depth -= 1;
    else if (depth === 0 && code[index] === ';') return index + 1;
    else if (depth === 0 && code[index] === '{') return afterBraces(code, index);
  }
  return code.length;
}

/** The parts of a list, split at its own commas. */
function partsOf(list) {
  const parts = [''];
  let depth = 0;
  for (const character of list) {
    if (character === '(') depth += 1;
    if (character === ')') depth -= 1;
    if (character === ',' && depth === 0) parts.push(''); else parts[parts.length - 1] += character;
  }
  return parts;
}

/** `cfg(test)` and `cfg(all(test, windows))`. Not `any(test, ...)` or `not(test)`, which a build for users can have too. */
function isForTests(condition) {
  if (/^\s*test\s*$/.test(condition)) return true;
  const all = /^\s*all\s*\(([\s\S]*)\)\s*$/.exec(condition);
  return all !== null && partsOf(all[1]).some(isForTests);
}

const lineOf = (text, offset) => text.slice(0, offset).split('\n').length;

/** The parts of a file that only tests have, as `[first line, last line]`, and the files such a part names with `mod`. */
export function testParts(text) {
  const code = blank(text);
  if (/^\s*#!\[cfg\(\s*test\s*\)\]/m.test(code)) return { lines: [[1, Infinity]], modules: modulesIn(text, code, 0, code.length) };
  const lines = [];
  const modules = [];
  for (const match of code.matchAll(/#\[cfg\(([^\]]*)\)\]/g)) {
    if (!isForTests(match[1])) continue;
    let from = match.index + match[0].length;
    for (let more; (more = /^\s*#\[[^\]]*\]/.exec(code.slice(from)));) from += more[0].length;
    const end = afterItem(code, from);
    lines.push([lineOf(text, match.index), lineOf(text, end)]);
    modules.push(...modulesIn(text, code, match.index, end));
  }
  return { lines, modules };
}

/** `mod name;` between two offsets, with the file a `#[path]` above it names. */
function modulesIn(text, code, from, to) {
  return [...code.slice(from, to).matchAll(/((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?\bmod\s+(\w+)\s*;/g)].map((match) => {
    const attributes = text.slice(from + match.index, from + match.index + match[1].length);
    return { name: match[2], file: /#\[path\s*=\s*"([^"]+)"\]/.exec(attributes)?.[1] };
  });
}

/** The files a module can be in. `mod` in `a/b.rs` means `a/b/name.rs`, and in `lib.rs`, `main.rs` or `mod.rs` a file beside it. */
function filesOfModule(file, { name, file: given }) {
  const folder = path.posix.dirname(file);
  if (given) return [path.posix.normalize(path.posix.join(folder, given))];
  const stem = path.posix.basename(file, '.rs');
  const inside = ['lib', 'main', 'mod'].includes(stem) ? folder : path.posix.join(folder, stem);
  return [`${inside}/${name}.rs`, `${inside}/${name}/mod.rs`];
}

/**
 * Of `[{ file, text }]`, the code a test should run: `file` to `{ text, isTest(line) }`. Files only tests have are left out.
 */
export function codeOfApp(files) {
  const all = new Map(files.map(({ file, text }) => [file, text]));
  const parts = new Map([...all].map(([file, text]) => [file, testParts(text)]));
  const forTests = new Set();
  const take = (file, modules) => {
    for (const module of modules) {
      for (const inside of filesOfModule(file, module)) {
        if (!all.has(inside) || forTests.has(inside)) continue;
        forTests.add(inside);
        const text = all.get(inside);
        take(inside, modulesIn(text, blank(text), 0, text.length));
      }
    }
  };
  for (const [file, { modules }] of parts) take(file, modules);
  return new Map([...all].filter(([file]) => !forTests.has(file) && !OUTSIDE.test(file) && parts.get(file).lines[0]?.[1] !== Infinity)
    .map(([file, text]) => [file, { text, isTest: (line) => parts.get(file).lines.some(([first, last]) => line >= first && line <= last) }]));
}

/** `impl<T> Trait for System<T>` gives `System`, and `trait Files` gives `Files`. */
function typeOf(header) {
  const trait = /^\s*trait\s+(\w+)/.exec(header);
  if (trait) return trait[1];
  let rest = header.replace(/^\s*impl/, '').trimStart();
  if (rest.startsWith('<')) {
    let depth = 0;
    let index = 0;
    do {
      if (rest[index] === '<') depth += 1;
      else if (rest[index] === '>' && rest[index - 1] !== '-') depth -= 1;
      index += 1;
    } while (depth > 0 && index < rest.length);
    rest = rest.slice(index);
  }
  const target = rest.split(/\bwhere\b/)[0].split(/\bfor\b/).pop();
  return /^[\s&]*(?:mut\s+|dyn\s+)?(?:\w+\s*::\s*)*(\w+)/.exec(target)?.[1];
}

/**
 * The body of an `impl Debug` that lists its own fields and decides nothing, which is all that `derive(Debug)` writes. The counters
 * leave out what is derived, so this goes too. One that reckons or picks something stays, such as one that shows only the names of headers.
 */
const LISTS_FIELDS = /^\w+\s*\.debug_(?:struct|tuple)\([^()]*(?:\(\$?\w+\))?\)(?:\s*\.field\([\s,]*&self(?:\.\w+)+\s*,?\s*\))*\s*\.finish(?:_non_exhaustive)?\(\)$|^\w+\.write_str\(\s*\)$/;

/** Every function with a body: its name as `Type::name`, its lines, and the lines of the body. The outer one comes first. */
export function functionsIn(text) {
  const code = blank(text);
  const starts = [0];
  for (let index = code.indexOf('\n'); index !== -1; index = code.indexOf('\n', index + 1)) starts.push(index + 1);
  const line = (offset) => {
    let [low, high] = [0, starts.length - 1];
    while (low < high) {
      const middle = Math.ceil((low + high) / 2);
      if (starts[middle] <= offset) low = middle; else high = middle - 1;
    }
    return low + 1;
  };
  const blocks = [...code.matchAll(/\b(?:impl|trait)\b[^{;]*\{/g)].map((match) => {
    const open = match.index + match[0].length - 1;
    return { open, end: afterBraces(code, open), type: typeOf(match[0].slice(0, -1)), isDebug: /\bDebug\s+for\b/.test(match[0]) };
  });
  const macros = [...code.matchAll(/\bmacro_rules!\s*\w+\s*\{/g)].map((match) => [match.index, afterBraces(code, match.index + match[0].length - 1)]);
  return [...code.matchAll(/\bfn\s+(\w+)/g)].flatMap((match) => {
    if (macros.some(([from, to]) => from < match.index && match.index < to)) return [];
    let open = match.index;
    for (let depth = 0; open < code.length; open += 1) {
      if ('(['.includes(code[open])) depth += 1;
      else if (')]'.includes(code[open])) depth -= 1;
      else if (depth === 0 && '{;'.includes(code[open])) break;
    }
    if (code[open] !== '{') return [];
    const end = afterBraces(code, open);
    const block = blocks.findLast((one) => one.open < match.index && match.index < one.end);
    const body = code.slice(open + 1, end - 1).trim();
    return [{ name: block?.type ? `${block.type}::${match[1]}` : match[1], first: line(match.index), last: line(end - 1), isEmpty: body === '', listsFields: block?.isDebug === true && LISTS_FIELDS.test(body) }];
  });
}

/** What a line outside of every function is called. */
export const NO_FUNCTION = '(no function)';

/** The innermost function around a line. */
export const functionAt = (functions, line) => functions.findLast(({ first, last }) => line >= first && line <= last)?.name ?? NO_FUNCTION;

/** `DA:` lines of an lcov file: the path of each file to `line -> how often it ran`. */
export function readLcov(text) {
  const files = new Map();
  let lines;
  for (const row of text.split('\n')) {
    if (row.startsWith('SF:')) {
      const file = row.slice(3).trim();
      lines = files.get(file) ?? new Map();
      files.set(file, lines);
    } else if (row.startsWith('DA:')) {
      const [line, count] = row.slice(3).split(',').map(Number);
      lines.set(line, Math.max(lines.get(line) ?? 0, count));
    }
  }
  return files;
}

/** `[1, 2, 3, 7]` as `1-3,7`, and back. */
export function asRanges(lines) {
  const ranges = [];
  for (const line of [...lines].sort((left, right) => left - right)) {
    const last = ranges.at(-1);
    if (last && last[1] === line - 1) last[1] = line; else ranges.push([line, line]);
  }
  return ranges.map(([first, last]) => (first === last ? `${first}` : `${first}-${last}`)).join(',');
}
export const fromRanges = (text) => text.split(',').filter(Boolean).flatMap((range) => {
  const [first, last = first] = range.split('-').map(Number);
  return Array.from({ length: last - first + 1 }, (_, index) => first + index);
});

/**
 * Joins what each run saw. `code` is from `codeOfApp`, and `runs` holds, for each run, `file -> { run, open }` as sets of lines, for
 * files that are the same now. A line counts as run when one run ran it.
 *
 * Gives for each file `{ run, open: [{ line, name }], notSeen: [{ name, first, last }], names }`. No run compiled what is in `notSeen`: it is
 * for another system, or for the page alone. `names` has every function of the file.
 */
export function joinRuns(code, runs) {
  return new Map([...code].map(([file, { text, isTest }]) => {
    const functions = functionsIn(text);
    const printers = functions.filter(({ listsFields }) => listsFields);
    const isCounted = (line) => !isTest(line) && !printers.some(({ first, last }) => line >= first && line <= last);
    const run = new Set();
    const open = new Set();
    for (const seen of runs.map((files) => files.get(file)).filter(Boolean)) {
      for (const line of seen.run) if (isCounted(line)) run.add(line);
      for (const line of seen.open) if (isCounted(line)) open.add(line);
    }
    for (const line of run) open.delete(line);
    const known = [...run, ...open];
    const notSeen = functions.filter(({ first, last, isEmpty, listsFields }) => !isEmpty && !listsFields && !isTest(first) && !known.some((line) => line >= first && line <= last));
    return [file, { run, open: [...open].sort((left, right) => left - right).map((line) => ({ line, name: functionAt(functions, line) })), notSeen, names: new Set([NO_FUNCTION, ...functions.map(({ name }) => name)]) }];
  }));
}

export const KINDS = ['container', 'other-system', 'page', 'cannot-happen', 'library'];

/**
 * Holds the lines nothing runs against the list of `tests/app/lines-not-run.json`: `{ file, function, most, kind, reason }`. `most` is how many
 * lines of that function may be open, so a new one beside them is found. `function: '*'` speaks for a whole file whose functions all have the
 * same reason, and counts all of its open lines but those of a function with an entry of its own. Gives what is left, and what is wrong
 * with the list.
 */
export function withoutListed(joined, list) {
  const problems = [];
  const left = new Map();
  const listed = new Map(list.map((entry) => [`${entry.file} ${entry.function}`, entry]));
  for (const entry of list) {
    const where = `${entry.file}: ${entry.function}`;
    if (!KINDS.includes(entry.kind)) problems.push(`${where}: kind is one of ${KINDS.join(', ')}`);
    if (!entry.reason?.trim()) problems.push(`${where}: it needs a reason`);
    if (!Number.isInteger(entry.most) || entry.most < 1) problems.push(`${where}: most is how many lines may be open`);
    if (!joined.has(entry.file)) problems.push(`${where}: there is no such file with code of the app`);
    else if (entry.function !== '*' && !joined.get(entry.file).names.has(entry.function)) problems.push(`${where}: there is no such function`);
  }
  if (listed.size < list.length) problems.push('a function is in the list twice');
  for (const [file, { open }] of joined) {
    const byName = Map.groupBy(open, ({ name }) => name);
    const entryOf = (name) => listed.get(`${file} ${name}`);
    const tooMany = [...byName].filter(([name, lines]) => entryOf(name) && lines.length > entryOf(name).most).flatMap(([, lines]) => lines);
    const unlisted = [...byName].filter(([name]) => !entryOf(name)).flatMap(([, lines]) => lines);
    const kept = [...tooMany, ...(unlisted.length > (entryOf('*')?.most ?? 0) ? unlisted : [])].sort((left, right) => left.line - right.line);
    if (kept.length > 0) left.set(file, kept);
  }
  return { left, problems };
}

/** So many lines in a row that stood elsewhere before are moved. Fewer, such as `return None;`, can be there by chance. */
const MOVED_LINES = 5;
/** A line without what a move changes in it: the way to a name, and who may see it. A space in a text counts. */
const withoutPlace = (line) => line.replace(/\b(?:crate|super|self|kangentic_\w+)::(?:(?:super|[a-z_][a-z0-9_]*)::)*/g, '').replace(/\bpub(?:\([^)]*\))?\s+/g, '').replace(/('"'|"(?:[^"\\]|\\.)*")|\s+/g, (_, words) => words ?? '');
/** Lines as one text, because a way that got longer breaks them anew. */
const asOne = (lines) => lines.map(withoutPlace).join('').replace(/,(?=[)\]}])/g, '');
const blocksOf = (lines) => {
  const told = lines.map(withoutPlace).map((text, index) => ({ text, index })).filter(({ text }) => text !== '');
  return Array.from({ length: Math.max(0, told.length - MOVED_LINES + 1) }, (_, first) => {
    const block = told.slice(first, first + MOVED_LINES);
    return { text: block.map(({ text }) => text).join('\n'), first: block[0].index, last: block.at(-1).index };
  });
};

/** The new or changed lines of each file in the output of `git diff --unified=0`. One that only moved is neither. */
export function changedLines(diff) {
  const files = new Map();
  const parts = [];
  let lines;
  let part;
  for (const row of diff.split('\n')) {
    // Inside a part each row begins with its sign, so a removed line that begins with `-- ` is no head of a file.
    if (part && part.left[row[0]] > 0) {
      part.left[row[0]] -= 1;
      part[row[0]].push(row.slice(1).replace(/\r$/, ''));
      continue;
    }
    const file = /^\+\+\+ (?:b\/)?(.+?)\t?\r?$/.exec(row)?.[1];
    if (file) {
      lines = new Set();
      if (file !== '/dev/null') files.set(file, lines);
    }
    const [, gone = '1', first, count = '1'] = /^@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(row) ?? [];
    if (first) {
      part = { lines, first: Number(first), left: { '-': Number(gone), '+': Number(count) }, '-': [], '+': [] };
      parts.push(part);
      for (let line = part.first; line < part.first + Number(count); line += 1) lines.add(line);
    }
  }
  const isSame = (one) => one['-'].length > 0 && asOne(one['-']) === asOne(one['+']);
  const gone = new Map();
  for (const { text } of parts.filter((one) => !isSame(one)).flatMap((one) => blocksOf(one['-']))) gone.set(text, (gone.get(text) ?? 0) + 1);
  // What went away once came back once. A second copy of it is new.
  const cameBack = ({ text }) => gone.get(text) > 0 && gone.set(text, gone.get(text) - 1);
  for (const one of parts) {
    const old = isSame(one) ? [{ first: 0, last: one['+'].length - 1 }] : blocksOf(one['+']).filter(cameBack);
    for (const { first, last } of old) for (let index = first; index <= last; index += 1) one.lines.delete(one.first + index);
  }
  return files;
}
