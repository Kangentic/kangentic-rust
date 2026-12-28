// Brings all crates to the official conventions, as far as a command can. One step at a time, each on a clean tree:
//
//   node scripts/port-mechanical.mjs width          lines of 100 characters, the width of the Style Guide
//   node scripts/port-mechanical.mjs modules        `name/mod.rs` below src/ becomes `name.rs`, as the Reference advises
//   node scripts/port-mechanical.mjs dependencies   crates of the workspace, and libraries that more than one crate takes, stand
//                                                   once in the root's [workspace.dependencies]
//   node scripts/port-mechanical.mjs manifests      the order and form of each Cargo.toml, as the Style Guide has them
//
// It commits nothing, and prints what it left for a person. A second run changes nothing.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WIDTH = 100;
const RUSTFMT = `# The width is the default, 100. Git gives a checkout on Windows other line ends than the recordings and the scripts
# expect, so these stay the same on every system.
newline_style = "Unix"
`;
/** Two versions of a library that cannot be one. The panes and the window hand Tauri's own handles on, so they stay with its version. */
const APART = { windows: /^0\.62/ };

/** Files that name a mod.rs on purpose: the frozen original, history, and what moves the crates, with its tests. */
const KEEPS_NAMES = /^(?:src|port|node_modules)\/|^(?:scripts|tests\/unit)\/port-mechanical\./;

const DEPENDENCIES = /(?:^|\.)(?:dev-|build-)?dependencies$/;
const HEADER = /^\[\[?([^\]]+(?:'[^']*'[^\]]*)?)\]\]?\s*(?:#.*)?$/;

/** The file a `name/mod.rs` below src/ becomes, or undefined. `src/mod.rs` and one in tests/ or examples/ stay. */
export function movedModule(file) {
  const [, crate, inside] = /^(crates\/(?:[^/]+\/)+?)src\/(.+)\/mod\.rs$/.exec(file) ?? [];
  return crate && !/(?:^|\/)(?:tests|examples|fixtures)\//.test(crate) ? `${crate}src/${inside}.rs` : undefined;
}

/** Paths that Rust reads from the folder of their file, for a module that lies one folder higher now. */
export function rewriteModulePaths(file, moved, text) {
  const [from, to] = [path.posix.dirname(file), path.posix.dirname(moved)];
  return text.replace(/(#\[\s*path\s*=\s*"|\binclude(?:_str|_bytes)?!\s*\(\s*")([^"]+)(?=")/g, (all, head, found) => (
    `${head}${path.posix.relative(to, path.posix.join(from, found))}`));
}

/** The dependency tables of a manifest: each row with the lines it takes. */
function* rowsOf(lines) {
  let table = '';
  for (let at = 0; at < lines.length; at += 1) {
    const header = HEADER.exec(lines[at])?.[1];
    if (header !== undefined) {
      table = header;
      const [, above, name] = /^(.*dependencies)\.([\w-]+)$/.exec(table) ?? [];
      if (above && above !== 'workspace.dependencies') {
        let end = at + 1;
        while (end < lines.length && !HEADER.test(lines[end])) end += 1;
        yield { kind: 'section', name, first: at, last: end - 1 };
      }
      continue;
    }
    const name = /^([\w-]+)(?:\.workspace)?\s*=/.exec(lines[at])?.[1];
    if (!name || !DEPENDENCIES.test(table) || table === 'workspace.dependencies') continue;
    let last = at;
    const open = () => {
      const text = lines.slice(at, last + 1).join('\n').replace(/"[^"]*"/g, '');
      return (text.match(/[[{]/g) ?? []).length > (text.match(/[\]}]/g) ?? []).length;
    };
    while (open() && last + 1 < lines.length) last += 1;
    yield { kind: 'row', name, first: at, last };
    at = last;
  }
}

const valueOf = (text, key) => new RegExp(`(?:^|[{,\\s])${key}\\s*=\\s*(?:"([^"]*)"|(true|false))`, 'm').exec(text)?.slice(1).find((one) => one !== undefined);

/** What a manifest takes: name, version or path, and whether it leaves the default features out. */
export function dependenciesOf(text) {
  const lines = text.split('\n');
  return [...rowsOf(lines)].map(({ kind, name, first, last }) => {
    const row = lines.slice(first, last + 1).join('\n');
    const isWorkspace = kind === 'row' ? /^[\w-]+(?:\.workspace\s*=|\s*=\s*\{[^}]*\bworkspace\s*=)\s*true/.test(row) : /^workspace\s*=\s*true/m.test(row);
    const plain = kind === 'row' ? /^[\w-]+\s*=\s*"([^"]*)"/.exec(row)?.[1] : undefined;
    return { name, isWorkspace, version: plain ?? valueOf(row, 'version'), path: valueOf(row, 'path'), isBare: valueOf(row, 'default-features') === 'false' };
  });
}

const numbers = (version) => version.replace(/^[^\d]*/, '').split('.').map(Number);
/** Whether one version can stand for both: the first number that is not zero is the same. */
export function goTogether(left, right) {
  const [a, b] = [numbers(left), numbers(right)];
  const at = a.findIndex((one) => one !== 0);
  return a.slice(0, at + 1).every((one, index) => one === (b[index] ?? 0));
}
const isNarrower = (left, right) => (left.startsWith('=') !== right.startsWith('=') ? left.startsWith('=') : numbers(left).length !== numbers(right).length ? numbers(left).length > numbers(right).length
  : numbers(left).some((one, index) => one > numbers(right)[index] && numbers(left).slice(0, index).every((two, before) => two === numbers(right)[before])));

/**
 * What goes into the root: `there` are the entries it has, `manifests` pairs of a crate's folder and its text. A library that one
 * crate alone takes stays there. When one crate leaves the default features out, the root does, and the others ask for `default`.
 */
export function sharedDependencies(there, manifests) {
  const known = new Map(there.map((one) => [one.name, { ...one, isOld: true }]));
  const takers = new Map();
  for (const [folder, text] of manifests) {
    for (const one of dependenciesOf(text)) {
      if (one.path !== undefined) {
        const place = path.posix.normalize(path.posix.join(folder, one.path));
        if (!known.has(one.name)) known.set(one.name, { name: one.name, path: place, isBare: false });
        if (one.isBare) known.get(one.name).isBare = true;
      } else if (!one.isWorkspace && one.version !== undefined && !APART[one.name]?.test(one.version)) {
        takers.set(one.name, [...(takers.get(one.name) ?? []), { ...one, folder }]);
      }
    }
  }
  const apart = [];
  for (const [name, all] of takers) {
    if (new Set(all.map(({ folder }) => folder)).size < 2 && !known.has(name)) continue;
    const old = known.get(name);
    const versions = [...(old ? [old.version] : []), ...all.map(({ version }) => version)];
    const version = versions.reduce((best, one) => (isNarrower(one, best) ? one : best));
    if (versions.some((one) => !goTogether(one, version))) {
      apart.push(`${name}: ${[...new Set(versions)].join(' and ')}`);
      continue;
    }
    if (!old) known.set(name, { name, version, isBare: all.some(({ isBare }) => isBare) });
  }
  return { shared: known, apart };
}

/** A crate's manifest with each shared dependency taken from the workspace. A row that asks for more than the root gives stays. */
export function takeFromWorkspace(text, shared) {
  const lines = text.split('\n');
  for (const { kind, name, first, last } of [...rowsOf(lines)].reverse()) {
    const row = lines.slice(first, last + 1);
    const whole = row.join('\n');
    const [one] = dependenciesOf(kind === 'row' ? `[dependencies]\n${whole}` : whole);
    const root = shared.get(name);
    if (!root || one.isWorkspace || APART[name]?.test(one.version ?? '')) continue;
    if (one.version !== undefined && (root.version === undefined || !goTogether(one.version, root.version) || isNarrower(one.version, root.version))) continue;
    // Cargo takes the default features when the root does, whatever a crate says.
    if (one.isBare && !root.isBare) continue;
    // The root's features are all taken. So `default` is asked for only where the root leaves it out and this crate has it.
    const asksDefault = root.isBare && !one.isBare;
    if (kind === 'section') {
      const kept = row.filter((line) => !/^(?:path|default-features)\s*=/.test(line)).map((line) => (/^version\s*=/.test(line) ? 'workspace = true' : line));
      if (one.path !== undefined) kept.splice(1, 0, 'workspace = true');
      const said = asksDefault ? kept.map((line) => line.replace(/^features = \[/, 'features = ["default", ')) : kept;
      if (asksDefault && said.join() === kept.join()) said.splice(2, 0, 'features = ["default"]');
      lines.splice(first, row.length, ...said);
      continue;
    }
    const plain = /^[\w-]+\s*=\s*"/.test(whole);
    const inside = plain ? '' : /\{\s*([\s\S]*?),?\s*\}/.exec(whole)[1];
    let rest = inside.replace(/(?:^|,\s*)(?:version|path)\s*=\s*"[^"]*"/g, '').replace(/(?:^|,\s*)default-features\s*=\s*(?:true|false)/g, '').replace(/^\s*,\s*/, '').trim();
    if (asksDefault) rest = /\bfeatures\s*=\s*\[/.test(rest) ? rest.replace(/\bfeatures\s*=\s*\[(\s*)/, (all, space) => `features = [${space}"default",${space || ' '}`) : [rest, 'features = ["default"]'].filter(Boolean).join(', ');
    lines.splice(first, row.length, ...(rest === '' ? `${name}.workspace = true` : `${name} = { workspace = true, ${rest} }`).split('\n'));
  }
  return lines.join('\n');
}

/** The root's manifest with the new entries: the crates of the workspace, then the libraries that more than one crate takes. */
export function withShared(text, shared) {
  const fresh = [...shared.values()].filter(({ isOld }) => !isOld);
  const entry = ({ name, version, path: place, isBare }) => (isBare ? `${name} = { ${place ? `path = "${place}"` : `version = "${version}"`}, default-features = false }`
    : place ? `${name} = { path = "${place}" }` : `${name} = "${version}"`);
  const lines = text.split('\n');
  const start = lines.indexOf('[workspace.dependencies]');
  if (start === -1) throw new Error('the root has no [workspace.dependencies]');
  const add = (rows, isIn) => {
    if (rows.length === 0) return;
    let end = start + 1;
    while (end < lines.length && !(isIn(lines[end]))) end += 1;
    while (end < lines.length && lines[end] !== '') end += 1;
    let first = end;
    while (lines[first - 1] !== '' && first - 1 > start) first -= 1;
    lines.splice(first, end - first, ...sortRows([...lines.slice(first, end), ...rows]).lines);
  };
  add(fresh.filter((one) => one.path).map(entry), (line) => line.startsWith('kangentic-'));
  add(fresh.filter((one) => !one.path).map(entry), (line) => /^[\w-]+\s*=/.test(line) && !line.startsWith('kangentic-'));
  return lines.join('\n');
}

const keyOf = (line) => /^("[^"]+"|[\w-]+)(?:\.[\w-]+)?\s*=/.exec(line)?.[1];
/** The order of the Style Guide: `_` before all else, and numbers by their size. */
export function versionOrder(left, right) {
  const parts = (text) => text.match(/\d+|\D/g) ?? [];
  const rank = (one) => (one === undefined ? -2 : one === '_' ? -1 : /^\d/.test(one) ? 48 : one.codePointAt(0));
  const [a, b] = [parts(left), parts(right)];
  for (let at = 0; at < Math.max(a.length, b.length); at += 1) {
    if (a[at] === b[at]) continue;
    if (/^\d/.test(a[at] ?? '') && /^\d/.test(b[at] ?? '')) return Number(a[at]) - Number(b[at]) || a[at].length - b[at].length;
    return rank(a[at]) - rank(b[at]);
  }
  return 0;
}

/**
 * Sorts the rows of one group. A comment belongs to the row below it. One at the head of the group stays there, because most of
 * those are about all of it: when the row below it would move away, the group stays as it is and `isLeft` says so.
 */
export function sortRows(lines) {
  const blocks = [];
  let above = [];
  let depth = 0;
  for (const line of lines) {
    const bare = line.replace(/"[^"]*"/g, '').replace(/#.*/, '');
    if (depth === 0 && (line.startsWith('#') || line === '')) {
      above.push(line);
      continue;
    }
    if (depth === 0) {
      blocks.push({ above, lines: [line], key: keyOf(line) ?? '' });
      above = [];
    } else blocks.at(-1).lines.push(line);
    depth += (bare.match(/[[{]/g) ?? []).length - (bare.match(/[\]}]/g) ?? []).length;
  }
  if (blocks.length === 0) return { lines, isLeft: false };
  const head = blocks[0].above;
  const sorted = [...blocks].sort((left, right) => versionOrder(left.key, right.key));
  if (head.length > 0 && sorted[0] !== blocks[0]) return { lines, isLeft: true };
  return { lines: [...sorted.flatMap((block) => [...block.above, ...block.lines]), ...above], isLeft: false };
}

/** Name and version first, the description last, and the others in between by their names. */
function sortPackage(lines) {
  const place = (key) => ({ name: 0, version: 1, description: 3 }[key] ?? 2);
  const rows = lines.filter((line) => line !== '');
  if (rows.some((line) => line.startsWith('#') || keyOf(line) === undefined)) return undefined;
  const sorted = rows.sort((left, right) => place(keyOf(left)) - place(keyOf(right)) || versionOrder(keyOf(left), keyOf(right)));
  return [...sorted, ...lines.filter((line) => line === '')];
}

/** Arrays of words: on one line where they fit, else one word on each line, four spaces in. One with a comment inside stays. */
function formArrays(text) {
  return text.replace(/^([\w-]+(?:\.[\w-]+)? = (?:\{ [^[\]{}\n]*)?)\[([^[\]{}#]*)\]([^\n]*)$/gm, (all, head, inside, tail) => {
    const words = inside.split(',').map((word) => word.trim()).filter(Boolean);
    const flat = `${head}[${words.join(', ')}]${tail}`;
    if (flat.length <= WIDTH) return flat;
    // The Style Guide wants no inline table over several lines. The caller makes a table of its own of it.
    return head.includes('{') ? flat : `${head}[\n${words.map((word) => `    ${word},\n`).join('')}]${tail}`;
  });
}

/** An inline table that does not fit on a line becomes a table of its own, behind the one it stood in. */
function takeOutLongRows(sections) {
  return sections.flatMap((section) => {
    if (!DEPENDENCIES.test(section.name) || section.name === 'workspace.dependencies') return [section];
    const taken = [];
    const kept = [];
    let above = [];
    for (const line of section.lines) {
      const [, name, inside] = line.length > WIDTH ? /^([\w-]+) = \{ (.*) \}$/.exec(line) ?? [] : [];
      if (line.startsWith('#')) above.push(line);
      else if (name) {
        const keys = [...inside.matchAll(/([\w-]+) = (\[[^\]]*\]|"[^"]*"|\w+)/g)].map(([, key, value]) => `${key} = ${value}`);
        const order = ['version', 'workspace', 'path', 'default-features', 'optional', 'features'];
        keys.sort((left, right) => order.indexOf(keyOf(left)) - order.indexOf(keyOf(right)));
        // A comment at the head of the table can be about the rows that stay. Then it stays with them.
        const staysAbove = kept.length === 0 && above.length > 0 && section.lines.filter((one) => keyOf(one)).length > 1;
        if (staysAbove) kept.push(...above);
        taken.push({ name: `${section.name}.${name}`, header: `[${section.name}.${name}]`, above: staysAbove ? [] : above, lines: [...formArrays(keys.join('\n')).split('\n'), ''] });
        above = [];
      } else {
        kept.push(...above, line);
        above = [];
      }
    }
    kept.push(...above);
    const isEmpty = !kept.some((line) => keyOf(line));
    const notes = isEmpty ? kept.filter((line) => line.startsWith('#')) : [];
    if (isEmpty && taken.length > 0) {
      taken[0].above = [...section.above, ...notes, ...taken[0].above];
      return taken;
    }
    return [{ ...section, lines: kept }, ...taken];
  });
}

/** The order and form of one manifest. `left` gets each group that needs a person. */
export function formManifest(text, left = () => {}) {
  const sections = [{ name: '', header: undefined, above: [], lines: [] }];
  let above = [];
  for (const line of formArrays(text.replaceAll('\r\n', '\n').replace(/\n+$/, '\n')).split('\n')) {
    const name = HEADER.exec(line)?.[1];
    if (name === undefined) {
      sections.at(-1).lines.push(line);
      continue;
    }
    // Comments right above a header belong to it.
    const before = sections.at(-1).lines;
    while (before.length > 0 && before.at(-1).startsWith('#')) above.unshift(before.pop());
    sections.push({ name, header: line, above, lines: [] });
    above = [];
  }
  const formed = takeOutLongRows(sections).map((section) => {
    if (section.name === 'package') return { ...section, lines: sortPackage(section.lines) ?? section.lines };
    if (!DEPENDENCIES.test(section.name)) return section;
    const groups = [[]];
    for (const line of section.lines) {
      if (line === '') groups.push([]);
      else groups.at(-1).push(line);
    }
    const lines = groups.filter((group) => group.length > 0).flatMap((group) => {
      const sorted = sortRows(group);
      if (sorted.isLeft) left(`[${section.name}] has a comment over rows that are not in order: ${group[0]}`);
      return ['', ...sorted.lines];
    });
    return { ...section, lines: [...lines.slice(1), ''] };
  });
  const [head, ...others] = formed;
  const isRoot = others.some(({ name }) => name === 'workspace');
  const ordered = isRoot ? others : [...others.filter(({ name }) => name === 'package'), ...others.filter(({ name }) => name !== 'package')];
  const written = [...head.lines, ...ordered.flatMap((section) => [...section.above, section.header, ...section.lines])];
  return `${written.join('\n').replace(/\n{3,}/g, '\n\n').trim()}\n`;
}

function main() {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const at = (file) => path.join(root, file);
  const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 1 << 28 });
  const read = (file) => fs.readFileSync(at(file), 'utf8').replaceAll('\r\n', '\n');
  // sync-write-ok: a script that is run by hand
  const write = (file, text) => fs.writeFileSync(at(file), text);
  const run = (command, args) => {
    if (spawnSync(command, args, { cwd: root, stdio: ['ignore', 'ignore', 'inherit'], maxBuffer: 1 << 28 }).status !== 0) throw new Error(`${command} ${args[0]} failed`);
  };
  const format = () => run(process.execPath, ['scripts/port-format.mjs']);
  const manifests = () => git('ls-files', 'crates/**/Cargo.toml').split('\n').filter(Boolean);
  const steps = {
    width() {
      write('rustfmt.toml', RUSTFMT);
      format();
    },
    modules() {
      const all = git('ls-files').split('\n').filter(Boolean);
      const moves = all.map((file) => [file, movedModule(file)]).filter(([, to]) => to !== undefined);
      const taken = moves.filter(([, to]) => all.includes(to));
      if (taken.length > 0) throw new Error(`these are there already: ${taken.map(([, to]) => to).join(', ')}`);
      for (const [file, to] of moves) {
        const text = read(file);
        git('mv', file, to);
        const now = rewriteModulePaths(file, to, text);
        if (now !== text) write(to, now);
      }
      // Whoever names one of them by its place: with `crates/`, without it, or from the top of its crate.
      const names = new Map(moves.flatMap(([file, to]) => [[file, to], [file.slice('crates/'.length), to.slice('crates/'.length)]]));
      for (const file of git('ls-files').split('\n').filter((name) => /\.(?:rs|ts|mjs|js|md|toml|json)$/.test(name) && !KEEPS_NAMES.test(name))) {
        const text = fs.readFileSync(at(file), 'utf8');
        if (!text.includes('mod.rs')) continue;
        let now = text.replace(/(?<![\w./-])[\w./-]+\/mod\.rs/g, (found) => names.get(found) ?? found);
        const crate = /^(crates\/(?:[^/]+\/)+?)(?:src|tests|examples|fixtures)\//.exec(file)?.[1];
        if (crate) now = now.replace(/(?<![\w./-])src\/[\w./-]+\/mod\.rs/g, (found) => names.get(crate + found)?.slice(crate.length) ?? found);
        if (now !== text) write(file, now);
        for (const line of now.split('\n')) if (/(?<!\b(?:tests|examples)\/[\w/-]*)\bmod\.rs/.test(line)) console.log(`${file}: ${line.trim().slice(0, 140)}`);
      }
      console.log(`port-mechanical: ${moves.length} modules have their own name. The lines above still say mod.rs`);
      format();
    },
    dependencies() {
      const files = manifests();
      const rootText = read('Cargo.toml');
      const there = dependenciesOf(rootText.slice(rootText.indexOf('[workspace.dependencies]')).split(/\n\[/)[0].replace('[workspace.dependencies]', '[dependencies]'));
      const { shared, apart } = sharedDependencies(there, files.map((file) => [path.posix.dirname(file), read(file)]));
      for (const words of apart) console.log(`not one version: ${words}`);
      write('Cargo.toml', withShared(rootText, shared));
      for (const file of files) write(file, takeFromWorkspace(read(file), shared));
    },
    manifests() {
      for (const file of ['Cargo.toml', ...manifests()]) write(file, formManifest(read(file), (words) => console.log(`${file}: ${words}`)));
    },
  };
  const step = process.argv[2];
  if (!Object.hasOwn(steps, step ?? '') || process.argv.length > 3) throw new Error(`name one step: ${Object.keys(steps).join(', ')}`);
  if (git('status', '--porcelain').trim() !== '') throw new Error('the tree has changes. Commit them first');
  steps[step]();
  // It fails here when a manifest is wrong, and the lock file must not change.
  run('cargo', ['metadata', '--format-version', '1', '--offline', '--locked']);
  console.log(`port-mechanical: ${step} is done and not committed`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main();
  } catch (error) {
    console.error(`port-mechanical: ${error.message}`);
    process.exitCode = 1;
  }
}
