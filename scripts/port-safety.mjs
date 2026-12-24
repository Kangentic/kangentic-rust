// Fails when a Rust test that runs on this computer can start or end a process, or opens a firewall prompt.
//
//   node scripts/port-safety.mjs
//
// port-check.mjs runs this before any test. A bug in such a test could end the user's real agents,
// so it carries #[ignore] and runs in the Windows VM (AGENTS.md). Starting `git` is allowed. A test that
// is harmless for another reason says why in a comment above it: `// runs-here: <why>`.
//
// Windows asks the user about the firewall when a new program listens on every network address. Every
// worktree builds a program of its own, so one such test covered the screen with seven prompts in a night.
// A test listens on 127.0.0.1.
//
// It reads text, not types. It follows a test into the free functions and the types it names, in its own
// crate and in the port crates that one depends on. A process behind a macro, an unusual API or a longer
// chain gets past it, so review still looks.
//
// It also fails on a test file that no program has, because nothing else says that its tests never run. Each program is
// linked by itself, so a crate has one: `autotests = false`, and `tests/main.rs` with a `mod` line for each file.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const STARTS = /\b\w*Command(?:Builder)?\s*::\s*new\s*\(|\b(?:CreateProcess(?:AsUser)?[AW]?|ShellExecute(?:Ex)?[AW]?|spawn_command|posix_spawnp?|execvp?e?)\s*\(/g;
const STARTS_GIT = /^[^(]*\(\s*"git(?:\.exe)?"\s*\)/;
const ENDS = /\b(?:TerminateProcess|TerminateJobObject|GenerateConsoleCtrlEvent)\s*\(|\b(?:libc|nix|signal)\s*::\s*(?:\w+\s*::\s*)*kill(?:pg)?\s*\(/;
// `Fence` of run-guard is the door that every end goes through. A function may keep it in a variable first.
const FENCE = /\bFence\s*::\s*(?:here|around)\s*\(/;
const ENDS_BY_FENCE = /\.\s*(?:end|end_held|hold_tree|signal|signal_group)\s*\(/;
// A trait's own `kill` is fine, and so is a fake's. These count only beside a library that has a real one.
const ENDS_BY_METHOD = /\.\s*(?:kill|kill_with|start_kill)\s*\(/;
// The strings count only in a test itself, because `"::"` is also what a Rust path is split at.
const EVERY_ADDRESS = /\b(?:UNSPECIFIED|INADDR_ANY)\b/;
const EVERY_ADDRESS_TEXT = /"(?:0\.0\.0\.0|\[::\]|::)(?::\d+)?"/;
const REAL_PROCESS_LIBRARY = /\b(?:sysinfo|portable_pty|OpenProcess)\b/;

/** The same text with comments, strings and characters blanked, so every offset still fits. */
export function blank(text) {
  const token = /\/\/[^\n]*|\/\*|(?<!\w)(?:br|cr|r)(#*)"|(?:(?<!\w)[bc])?"|'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/g;
  let result = '';
  let position = 0;
  const cover = (end) => {
    result += text.slice(position, end).replace(/[^\n]/g, ' ');
    position = end;
  };
  for (let match; (token.lastIndex = position, match = token.exec(text));) {
    result += text.slice(position, match.index);
    position = match.index;
    let end = token.lastIndex;
    if (match[0] === '/*') {
      for (let depth = 1; depth > 0 && end < text.length; end += 1) {
        if (text.startsWith('/*', end)) { depth += 1; end += 1; } else if (text.startsWith('*/', end)) { depth -= 1; end += 1; }
      }
    } else if (match[0].endsWith('"')) {
      if (match[1] !== undefined) {
        const close = text.indexOf(`"${match[1]}`, end);
        end = close === -1 ? text.length : close + 1 + match[1].length;
      } else {
        while (end < text.length && text[end] !== '"') end += text[end] === '\\' ? 2 : 1;
        end = Math.min(end + 1, text.length);
      }
    }
    cover(end);
  }
  return result + text.slice(position);
}

function closingBrace(code, open) {
  let depth = 0;
  for (let index = open; index < code.length; index += 1) {
    if (code[index] === '{') depth += 1;
    else if (code[index] === '}' && (depth -= 1) === 0) return index + 1;
  }
  return code.length;
}

/** `impl<T> Trait for System<T> where ...` gives `System`. */
function implementedType(header) {
  let rest = header.trimStart();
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

/** Every function in one file, with what a caller can reach through it. */
function functionsOf(file, text) {
  const code = blank(text);
  const impls = [...code.matchAll(/\bimpl\b([^{;]*)\{/g)].map((match) => {
    const open = match.index + match[0].length - 1;
    return { start: open, end: closingBrace(code, open), type: implementedType(match[1]) };
  });
  const endsByMethod = REAL_PROCESS_LIBRARY.test(code);
  return [...code.matchAll(/\bfn\s+(\w+)/g)].flatMap((match) => {
    let open = match.index;
    for (let depth = 0; open < code.length; open += 1) {
      if ('(['.includes(code[open])) depth += 1;
      else if (')]'.includes(code[open])) depth -= 1;
      else if (depth === 0 && '{;'.includes(code[open])) break;
    }
    if (code[open] !== '{') return [];
    const before = Math.max(...[';', '{', '}'].map((mark) => code.lastIndexOf(mark, match.index - 1))) + 1;
    const attributes = code.slice(before, match.index);
    const end = closingBrace(code, open);
    const body = code.slice(open, end);
    const starts = [...body.matchAll(STARTS)].some((call) => !STARTS_GIT.test(text.slice(open + call.index, end)));
    const isTest = /#\[\s*(?:\w+\s*::\s*)*(?:test|rstest|test_case)\b/.test(attributes);
    return [{
      file,
      name: match[1],
      line: text.slice(0, match.index).split('\n').length,
      type: impls.findLast((block) => block.start < match.index && match.index < block.end)?.type,
      body,
      isTest,
      isIgnored: /#\[\s*(?:ignore\b|cfg_attr\b[^\]]*\bignore\b)/.test(attributes),
      saysWhy: /\/\/\s*runs-here:\s*\S+\s+\S+\s+\S+/.test(text.slice(before, match.index)),
      listens: EVERY_ADDRESS.test(body) || (isTest && EVERY_ADDRESS_TEXT.test(text.slice(open, end))),
      direct: starts || ENDS.test(body) || (FENCE.test(body) && ENDS_BY_FENCE.test(body)) || (endsByMethod && ENDS_BY_METHOD.test(body)),
    }];
  });
}

/**
 * `crates` is `[{ name, dependsOn, onlyInTests, files: [{ file, text }] }]`. Returns the tests that have to change. What a crate
 * needs `onlyInTests` counts for its own tests, and no crate above it can reach that.
 */
export function findUnsafeTests(crates) {
  const reached = new Map();
  const functions = new Map(crates.map((crate) => [crate.name, crate.files.flatMap(({ file, text }) => functionsOf(file, text))]));
  const viaOf = (body, names) => {
    for (const type of names.types) if (new RegExp(`\\b${type}\\b`).test(body)) return type;
    for (const name of names.functions) if (new RegExp(`(?<![\\w.])${name}\\s*\\(`).test(body)) return name;
    return undefined;
  };
  const visit = (crate, inTests = false) => {
    if (!inTests && reached.has(crate.name)) return reached.get(crate.name);
    const names = { types: new Set(), functions: new Set() };
    if (!inTests) reached.set(crate.name, names);
    for (const dependency of crate.dependsOn) {
      if (!inTests && crate.onlyInTests?.includes(dependency)) continue;
      const other = crates.find((entry) => entry.name === dependency);
      if (!other) continue;
      const theirs = visit(other);
      theirs.types.forEach((type) => names.types.add(type));
      theirs.functions.forEach((name) => names.functions.add(name));
    }
    const own = functions.get(crate.name).filter((entry) => !entry.isTest && entry.name !== 'main');
    for (const entry of own) if (entry.direct) (entry.type ? names.types.add(entry.type) : names.functions.add(entry.name));
    for (let size = -1; size !== names.functions.size;) {
      size = names.functions.size;
      for (const entry of own) if (!entry.type && viaOf(entry.body, names)) names.functions.add(entry.name);
    }
    return names;
  };
  // Followed through the free functions of one crate only: a real server may listen everywhere when it is asked to.
  const listeners = (crate) => {
    const names = { types: new Set(), functions: new Set() };
    const own = functions.get(crate.name).filter((entry) => !entry.isTest && !entry.type && entry.name !== 'main');
    for (const entry of own) if (entry.listens) names.functions.add(entry.name);
    for (let size = -1; size !== names.functions.size;) {
      size = names.functions.size;
      for (const entry of own) if (viaOf(entry.body, names)) names.functions.add(entry.name);
    }
    return names;
  };
  return crates.flatMap((crate) => {
    const [names, everywhere] = [visit(crate, true), listeners(crate)];
    const tests = functions.get(crate.name).filter((entry) => entry.isTest && !entry.isIgnored && !entry.saysWhy);
    const report = (does, isDirect, through) => tests
      .map((entry) => ({ file: entry.file, line: entry.line, test: entry.name, does, via: isDirect(entry) ? 'its own code' : viaOf(entry.body, through) }))
      .filter((entry) => entry.via);
    return [
      ...report('start or end a process', (entry) => entry.direct, names),
      ...report('listen on every network address, which opens a firewall prompt', (entry) => entry.listens, everywhere),
    ];
  });
}

/**
 * The files that the `mod` lines of a file can mean, and whether its own `mod` lines are looked for beside that one. That is so for the root
 * of a program, for `mod.rs` and for a file that a `#[path]` names (`isRoot`). In `a/b.rs` a line means `a/b/name.rs`.
 */
function modulesOf(file, text, isRoot) {
  const code = blank(text);
  const folder = path.posix.dirname(file);
  const inline = [...code.matchAll(/\bmod\s+(\w+)\s*\{/g)].map((match) => ({ name: match[1], open: match.index, end: closingBrace(code, match.index + match[0].length - 1) }));
  return [...code.matchAll(/((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?\bmod\s+(\w+)\s*;/g)].flatMap((match) => {
    const around = inline.filter(({ open, end }) => open < match.index && match.index < end).map(({ name }) => name);
    const below = path.posix.join(isRoot ? folder : file.replace(/\.rs$/, ''), ...around);
    const given = /#\[path\s*=\s*"([^"]+)"\]/.exec(text.slice(match.index, match.index + match[1].length))?.[1];
    if (given) return [{ file: path.posix.join(around.length > 0 ? below : folder, given), isRoot: true }];
    return [{ file: `${below}/${match[2]}.rs`, isRoot: false }, { file: `${below}/${match[2]}/mod.rs`, isRoot: true }];
  });
}

/** The files below `tests/` that no test program has, and the crates with more programs than they need. */
export function findLostTests(crates) {
  const texts = new Map(crates.flatMap(({ files }) => files.map(({ file, text }) => [file, text])));
  const isTest = (file) => /\/tests\//.test(file) && !/\/src\//.test(file);
  const programsOf = new Map(crates.map(({ name, manifest = '', files }) => {
    const paths = [...manifest.matchAll(/^path\s*=\s*"(tests\/[^"]+)"/gm)].map((match) => match[1]);
    const isProgram = (inside) => (/^autotests\s*=\s*false/m.test(manifest) ? paths.includes(inside) : /^tests\/(?:[^/]+|[^/]+\/main)\.rs$/.test(inside));
    return [name, files.map(({ file }) => file).filter((file) => isTest(file) && isProgram(/\/(tests\/.+)$/.exec(file)[1]))];
  }));
  const reached = new Set();
  const visit = (file, isRoot) => {
    if (reached.has(file) || !texts.has(file)) return;
    reached.add(file);
    for (const module of modulesOf(file, texts.get(file), isRoot)) visit(module.file, module.isRoot);
  };
  for (const file of [...programsOf.values()].flat()) visit(file, true);
  // The code itself and an example can name a file below `tests/` too.
  for (const [file, text] of texts) if (!isTest(file) && text.includes('#[path')) for (const module of modulesOf(file, text, /\/(?:lib|main|mod)\.rs$/.test(file))) if (isTest(module.file)) visit(module.file, module.isRoot);
  return crates.flatMap(({ name, manifest = '', files }) => {
    const programs = programsOf.get(name);
    const paths = [...manifest.matchAll(/^path\s*=\s*"tests\/([^"]+)"/gm)];
    const lost = files.filter(({ file }) => isTest(file) && !reached.has(file));
    return [
      ...lost.map(({ file }) => `${file}: no test program has it, so its tests never run. Give it a \`mod\` line in tests/main.rs`),
      // One is for all tests, and one more for a test that changes something of the whole process.
      ...(paths.length === 0 && programs.length > 2 ? [`${name}: ${programs.length} test programs, each linked by itself. Make one of them: \`autotests = false\` and tests/main.rs, as in crates/main/config`] : []),
    ];
  });
}

/** The port crates a manifest names, and which of them only its tests use. */
export function dependenciesOf(manifest) {
  const [all, always] = [new Set(), new Set()];
  for (const section of manifest.split(/^(?=\[)/m)) {
    for (const [, name] of section.matchAll(/^\s*(kangentic-[\w-]+)\s*[.=]/gm)) {
      all.add(name);
      if (!/^\[(?:target\..*\.)?dev-dependencies/.test(section)) always.add(name);
    }
  }
  return { dependsOn: [...all], onlyInTests: [...all].filter((name) => !always.has(name)) };
}

/** The folder of every crate below `<root>/crates`, as `main/pty/host`. No crate lies inside another. */
export function crateFolders(root, below = '') {
  const inside = fs.readdirSync(path.join(root, 'crates', below), { withFileTypes: true });
  if (below !== '' && inside.some((entry) => entry.name === 'Cargo.toml')) return [below];
  return inside.filter((entry) => entry.isDirectory()).flatMap((entry) => crateFolders(root, path.posix.join(below, entry.name)));
}

/** Every crate under `<root>/crates`, in the shape `findUnsafeTests` takes. */
export function readCrates(root) {
  const folder = path.join(root, 'crates');
  return crateFolders(root).map((name) => {
    const manifest = fs.readFileSync(path.join(folder, name, 'Cargo.toml'), 'utf8');
    const files = ['src', 'tests', 'benches', 'examples'].flatMap((part) => {
      const inside = path.join(folder, name, part);
      if (!fs.existsSync(inside)) return [];
      return fs.readdirSync(inside, { recursive: true }).filter((file) => file.endsWith('.rs')).map((file) => path.join(inside, file));
    });
    return {
      name: /^\s*name\s*=\s*"([^"]+)"/m.exec(manifest)?.[1] ?? name,
      manifest,
      ...dependenciesOf(manifest),
      files: files.map((file) => ({ file: path.relative(root, file).replaceAll('\\', '/'), text: fs.readFileSync(file, 'utf8') })),
    };
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = path.resolve(process.argv[2] ?? path.join(path.dirname(fileURLToPath(import.meta.url)), '..'));
  const crates = readCrates(root);
  const lost = findLostTests(crates);
  for (const line of lost) console.error(`port-safety: ${line}`);
  if (lost.length > 0) process.exitCode = 1;
  const found = findUnsafeTests(crates);
  for (const { file, line, test, does, via } of found) console.error(`port-safety: ${file}:${line}: ${test} can ${does}, through ${via}`);
  if (found.length > 0) {
    console.error('port-safety: mark each one #[ignore = "needs the VM"], or give it a fake or 127.0.0.1. When it is harmless, say why above it: // runs-here: <why>');
    process.exit(1);
  }
  console.log('port-safety: no test that runs here starts or ends a process, or opens a firewall prompt');
}
