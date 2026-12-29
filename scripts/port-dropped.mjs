// Fails when Rust code throws a result away and does not say why.
//
//   node scripts/port-dropped.mjs           fails on a place without a reason
//   node scripts/port-dropped.mjs --count   how many places there are, by kind
//   node scripts/port-dropped.mjs --table   each place: file:line, kind, code
//
// It looks for `let _ = call();`, `_ = call();`, `call().ok();`, `drop(it.send(..));` and an `Err` arm that does nothing. A place is
// fine when a comment says why: right above it, above a group of such lines, on its line, or inside the arm. It is fine without one
// when it is of a kind that is settled here (KINDS). A `// SAFETY:` comment says why a call is allowed, and not why its error may go.
//
// It reads text, not types. A kind is taken only when the same file shows what the value is. Whether a reason is true is for the
// review. Out of its reach are an error that becomes a default (`unwrap_or_default`, `if let Ok`), any other `drop(call())`, because
// work that goes on by itself is let go that way, and a result with a name that nobody reads, because a lock is held that way.
//
// Clippy has `let_underscore_must_use` and `unused_result_ok`. They read no comments, so each of these places would need an attribute
// of its own, the settled kinds too.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { blank, readCrates } from './port-safety.mjs';

const escaped = (name) => name.replace(/[$()*+.?[\\\]^{|}]/g, '\\$&');
/** The last name of `self.inner.answer`, or undefined when it ends in a call. */
const lastName = (receiver) => /(?:^|[.\s*&(:])([A-Za-z_]\w*|\d)\s*\)?$/.exec(receiver.trim())?.[1];
/** The type that begins at `start`, up to the comma, bracket or sign that ends it. */
function typeAt(code, start) {
  let depth = 0;
  for (let index = start; index < code.length; index += 1) {
    const sign = code[index];
    if ('<(['.includes(sign)) depth += 1;
    else if (sign === '>' && '-='.includes(code[index - 1])) continue;
    else if ('>)]'.includes(sign)) { if (depth === 0) return code.slice(start, index); depth -= 1; } else if (';={}'.includes(sign) || (sign === ',' && depth === 0)) return code.slice(start, index);
  }
  return code.slice(start);
}
/** The type of a field that has a number for a name. */
function typeOfField(code, start, number) {
  let at = start;
  for (let field = 0; field < number; field += 1) { at += typeAt(code, at).length; if (code[at] !== ',') return ''; at += 1; }
  return typeAt(code, at);
}
/** Whether the file declares that name with a type that matches. */
function isDeclared(code, name, type) {
  const isNumber = /^\d$/.test(name);
  const declared = isNumber ? /\bstruct\s+\w+(?:<[^>]*>)?\s*\(/g : new RegExp(`\\b${escaped(name)}\\s*:(?!:)`, 'g');
  return [...code.matchAll(declared)].some((match) => { const start = match.index + match[0].length; return new RegExp(type).test(isNumber ? typeOfField(code, start, Number(name)) : typeAt(code, start)); });
}
const isChannelEnd = (code, name, place) => new RegExp(`\\blet\\s*\\(\\s*${place === 0 ? `(?:mut\\s+)?${escaped(name)}\\s*,[^)]*` : `[^,)]*,\\s*(?:mut\\s+)?${escaped(name)}\\s*`}\\)[^;=]*=[^;]*\\b(?:channel|unbounded_channel|unbounded)\\b`).test(code);

/** What needs no reason at its place, because this is the reason for all of them. `is` gets the call, its file and its crate. */
export const KINDS = [
  {
    name: 'the other end has gone',
    why: 'A send on a channel fails only when nobody listens any more, and then nobody misses it.',
    is: ({ call, code }) => {
      const receiver = /^([^;{}]*?)\s*\.\s*send\s*\(\s*[^)\s]/.exec(call)?.[1];
      const name = receiver && lastName(receiver);
      if (!name || !/\)\s*(?:\.\s*await\s*)?$/.test(call)) return false;
      return isDeclared(code, name, '\\b(?:Unbounded|Sync)?Sender\\s*<') || isChannelEnd(code, name, 0);
    },
  },
  {
    name: 'a wait that ends either way',
    why: 'A receiver gives an error when the sender is dropped. The wait is over then too.',
    is: ({ call, code }) => {
      const name = /^([\w.\s]+?)\s*\.\s*await$/.exec(call)?.[1];
      const last = name && lastName(name);
      return Boolean(last) && (isDeclared(code, last, '\\bReceiver\\s*<') || isChannelEnd(code, last, 1));
    },
  },
  {
    name: 'set once',
    why: 'A cell that is set already keeps its first value, which is what `OnceLock` and `OnceCell` are taken for.',
    is: ({ call, code }) => {
      const name = lastName(/^([^;{}()]*?)\s*\.\s*set\s*\(/.exec(call)?.[1] ?? '');
      return Boolean(name) && isDeclared(code, name, '\\bOnce(?:Lock|Cell)\\s*<');
    },
  },
  {
    name: 'written to a text in memory',
    why: 'Writing to a `String` cannot fail.',
    is: ({ call, code }) => /^write(?:ln)?\s*!/.test(call) && /\bfmt\s*::\s*(?:\w+\s*::\s*)*(?:\{[^}]*)?\bWrite\b/.test(code) && !/\bio\s*::\s*(?:\{[^}]*)?\bWrite\b/.test(code),
  },
  {
    name: 'a style, class or attribute',
    why: 'The browser refuses one only for a name that is no name, and these are constants. What is drawn goes on without it.',
    is: ({ call, inPage }) => inPage && (/\.\s*(?:set_property|set_property_with_priority|remove_property|set_attribute|remove_attribute|toggle_attribute|toggle_attribute_with_force)\s*\(/.test(call)
      || /\bclass(?:_l|L)ist\s*(?:\(\s*\))?\s*\.\s*(?:add|remove|toggle)\w*\s*\(/.test(call)) && !/\.\s*await\b/.test(call),
  },
  {
    name: 'focus, selection and pointer',
    why: 'It fails for an element that has left the page or a pointer that was let go meanwhile.',
    is: ({ call, inPage }) => inPage && /\.\s*(?:focus|focus_with_options|blur|set_selection_range\w*|set_pointer_capture|release_pointer_capture)\s*\([^;{}]*\)$/.test(call),
  },
  {
    name: 'a listener, an observer or a timer',
    why: 'The browser takes every function, and taking away one that is not there does nothing.',
    is: ({ call, inPage }) => inPage && /\.\s*(?:(?:add|remove)_event_listener_with_\w+|observe_with_options|(?:request|cancel)_animation_frame|set_timeout_with_\w+)\s*\([^;{}]*\)$/.test(call),
  },
  {
    name: 'given back to the system',
    why: 'Windows refuses it only for a handle or a window that is gone already.',
    is: ({ call }) => /^(?:unsafe\s*\{\s*)?(?:CloseHandle|FreeLibrary|DeleteObject|DestroyWindow|KillTimer|UnhookWindowsHookEx|WTSUnRegisterSessionNotification|UnregisterSuspendResumeNotification)\s*\(/.test(call),
  },
];

/** Where the expression that begins at `start` ends: at its `;`, or before the bracket that closes what it is in. A block ends only there. */
function endOf(code, start, isBlock = false) {
  let depth = 0;
  for (let index = start; index < code.length; index += 1) {
    if ('([{'.includes(code[index])) depth += 1;
    else if (')]}'.includes(code[index])) { if (depth === 0) return index; depth -= 1; } else if (code[index] === ';' && depth === 0 && !isBlock) return index;
  }
  return code.length;
}

/** Where the statement that ends at `end` begins. */
function startOf(code, end) {
  let depth = 0;
  for (let index = end - 1; index >= 0; index -= 1) {
    if (')]'.includes(code[index])) depth += 1;
    else if (code[index] === '}') { if (depth === 0) return index + 1; depth += 1; } else if ('([{'.includes(code[index])) { if (depth === 0) return index + 1; depth -= 1; } else if (code[index] === ';' && depth === 0) return index + 1;
  }
  return 0;
}

/** Whether a sign stands in the text outside of every bracket. */
function hasOutside(code, sign) {
  let depth = 0;
  for (let index = 0; index < code.length; index += 1) {
    if ('([{'.includes(code[index])) depth += 1;
    else if (')]}'.includes(code[index])) depth -= 1;
    else if (depth === 0 && sign.test(code.slice(Math.max(0, index - 1), index + 2))) return true;
  }
  return false;
}
const GIVES = /^[^=!<>+\-*/|&]=[^=>]$/;

/** Ranges of `#[cfg(test)] mod name { ... }`, and the names of the modules that are files. */
function testModules(code) {
  const ranges = [];
  const files = [];
  for (const match of code.matchAll(/#\[cfg\((?:test|all\(\s*test\b[^\]]*)\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])/g)) {
    if (match[2] === ';') files.push(match[1]);
    else ranges.push([match.index, endOf(code, match.index + match[0].length, true)]);
  }
  return { ranges, files };
}

/** Whether this is an error that goes. A name, a tuple of names and a hook that is called for its order are none. */
function isDrop(call) {
  if (/^use_\w+\s*\(/.test(call)) return false;
  return /[\w>)]\s*\(/.test(call) || /\w\s*!\s*[([{]/.test(call) || /\.\s*await\b/.test(call);
}

/** Every place of one file, with its line, kind, and whether a comment gives a reason. */
export function findDrops({ file, text, inPage = false }) {
  const code = blank(text);
  const { ranges } = testModules(code);
  const places = [];
  const add = (start, end, call) => {
    if (ranges.some(([from, to]) => from <= start && start < to)) return;
    places.push({ start, end, call: call.replace(/\s+/g, ' ').trim(), shown: text.slice(start, end).replace(/\/\/[^\n]*/g, '').replace(/\s+/g, ' ').trim() });
  };
  for (const match of code.matchAll(/\blet\s+_\s*(?::[^=;]+)?=(?!=)|(?<=[;{}]\s*)_\s*=(?![=>])/g)) {
    const from = match.index + match[0].length;
    const end = endOf(code, from);
    const call = code.slice(from, end);
    // `_ = work => ...` is an arm of `select!`, and a `?` hands the error on.
    if (hasOutside(call, /=>$/) || /\?\s*$/.test(call)) continue;
    if (isDrop(call.trim())) add(match.index, end, call);
  }
  for (const match of code.matchAll(/\.\s*ok\s*\(\s*\)\s*;/g)) {
    let begin = startOf(code, match.index);
    // `unsafe { call() }.ok();`
    if (code.slice(begin, match.index).trim() === '') begin = startOf(code, startOf(code, begin - 1) - 1);
    const statement = code.slice(begin, match.index);
    const start = begin + /^\s*/.exec(statement)[0].length;
    // One that gets a name, is handed on or is given back is asked later.
    if (/^\s*(?:let|return|break)\b/.test(statement) || hasOutside(statement, GIVES)) continue;
    add(start, match.index + match[0].length - 1, statement);
  }
  for (const match of code.matchAll(/(?<=(?:[;{}]|=>)\s*)drop\s*\(/g)) {
    const from = match.index + match[0].length;
    const end = endOf(code, from);
    const call = code.slice(from, end);
    if (/\.\s*send\s*\([^;]*\)\s*$/.test(call)) add(match.index, end + 1, call);
  }
  for (const match of code.matchAll(/\bErr\s*\(\s*(?:_\w*|\.\.)\s*\)\s*(?:if\b[^{};]*?)?=>\s*(?:\{\s*\}|\(\s*\))/g)) add(match.index, match.index + match[0].length, 'Err(_) => {}');
  places.sort((left, right) => left.start - right.start);

  const lines = text.split('\n');
  const starts = [0];
  for (const line of lines) starts.push(starts.at(-1) + line.length + 1);
  const lineOf = (offset) => { let low = 0; let high = lines.length - 1; while (low < high) { const middle = (low + high + 1) >> 1; if (starts[middle] <= offset) low = middle; else high = middle - 1; } return low; };
  const isComment = (line) => /^\s*\/\/(?!\/)/.test(lines[line] ?? '');
  const saysWhy = (words) => { const own = words.join(' ').split(/\bSAFETY:/)[0].replaceAll('//', '').trim(); return own.split(/\s+/).length > 1; };
  const above = (line) => { const words = []; for (let at = line; isComment(at); at -= 1) words.unshift(lines[at].trim()); return words; };
  const byLastLine = new Map();
  return places.map(({ start, end, call, shown }) => {
    const [first, last] = [lineOf(start), lineOf(end)];
    let line = first - 1;
    while (/^\s*#\[/.test(lines[line] ?? '')) line -= 1;
    const covered = text.slice(start, starts[last + 1]);
    const inside = [...covered.matchAll(/\/\/[^\n]*/g)].filter(({ 0: words, index }) => code.slice(start + index, start + index + words.length).trim() === '').map(([words]) => words);
    const group = isComment(line) ? undefined : byLastLine.get(line);
    const hasReason = saysWhy(above(line)) || saysWhy(inside) || (group?.hasReason ?? false);
    byLastLine.set(last, { hasReason });
    const kind = KINDS.find(({ is }) => is({ call, code, inPage }))?.name;
    return { file, line: first + 1, shown, kind, hasReason };
  });
}

const isTestFile = (file) => /\/(?:tests|testing|recordings|fixtures|examples|benches)\/|(?:\/|_)tests?\.rs$|\/testing\.rs$/.test(file);

/** Every place in the code that people run. The programs that only build and check the port are left out. */
export function findAllDrops(crates) {
  return crates.filter(({ files }) => !files[0]?.file.startsWith('crates/port-tools/')).flatMap(({ manifest = '', files }) => {
    const sources = files.filter(({ file }) => /\/src\//.test(file) && !isTestFile(file));
    const ofTests = new Set(sources.flatMap(({ file, text }) => {
      const below = /\/(?:lib|main|mod)\.rs$/.test(file) ? path.posix.dirname(file) : file.replace(/\.rs$/, '');
      return testModules(blank(text)).files.map((name) => `${below}/${name}`);
    }));
    const inPage = /^(?:web-sys|dioxus)\b/m.test(manifest);
    return sources.filter(({ file }) => ![...ofTests].some((name) => file === `${name}.rs` || file.startsWith(`${name}/`)))
      .flatMap((source) => findDrops({ ...source, inPage }));
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const all = findAllDrops(readCrates(root));
  const silent = all.filter(({ kind, hasReason }) => !kind && !hasReason);
  const place = ({ file, line, shown }) => `${file}:${line}: ${shown.slice(0, 120)}`;
  if (process.argv.includes('--table')) for (const one of all) console.log(`${one.kind ?? (one.hasReason ? 'a reason beside it' : 'NO REASON')} | ${place(one)}`);
  else if (process.argv.includes('--count')) {
    const counts = new Map();
    for (const { kind, hasReason } of all) { const name = kind ?? (hasReason ? 'a reason beside it' : 'no reason'); counts.set(name, (counts.get(name) ?? 0) + 1); }
    for (const [name, count] of [...counts].sort((left, right) => right[1] - left[1])) console.log(`${String(count).padStart(5)}  ${name}`);
    console.log(`${String(all.length).padStart(5)}  in all`);
  } else if (silent.length > 0) {
    for (const one of silent) console.error(`port-dropped: ${place(one)}`);
    console.error(`port-dropped: ${silent.length} ${silent.length === 1 ? 'place throws' : 'places throw'} a result away without a word. Report the error, hand it on, or say in a comment right above why it may go`);
    process.exit(1);
  } else console.log(`port-dropped: each of the ${all.length} results that are thrown away has its reason`);
}
