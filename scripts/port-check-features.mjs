// Which features Cargo turns on in each library from outside, for any choice of our crates, without building anything.
//
// Cargo decides it by the crates a command names with -p. Two commands that come to different features build the library
// twice, and with it every library above it. This works the features out from `cargo metadata`, the way Cargo's
// resolver "3" does: what runs on the computer that builds is apart from what is built, a target that is not built
// asks for nothing, and dev-dependencies count only for the crates that are named.
//
//   node scripts/port-check-features.mjs           fails when a library has other features in one of our crates than in another
//   node scripts/port-check-features.mjs --write   writes the lists of crates/port-tools/library-features again
//
// A feature that a crate of ours asks for stands in [workspace.dependencies], for all of them. What only libraries ask of
// each other stands in library-features, which the lowest of our crates depend on. The features on Windows and Linux count,
// where the crates are built for each pull request, and those of the page. A crate of crates/libraries knows nothing of ours, so when it is built alone it
// may come to other features. With a crate that uses it, it does not.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const NATIVE = 'x86_64-pc-windows-msvc';
export const LINUX = 'x86_64-unknown-linux-gnu';
export const PAGE = 'wasm32-unknown-unknown';
/** The computer that builds for a system. A page is looked at as Windows builds it. */
const builderOf = (triple) => (triple === LINUX ? LINUX : NATIVE);
const APP = 'kangentic-app';
const CORE = 'kangentic-core';

/** What Cargo says of a build for one system: the crates, and the conditions that hold there and on the computer that builds. */
export function readMetadata(root, triple) {
  const ask = (program, args) => execFileSync(program, args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'pipe'] });
  const metadata = JSON.parse(ask('cargo', ['metadata', '--format-version', '1', '--features', `${APP}/devtools`, ...[...new Set([triple, builderOf(triple)])].flatMap((one) => ['--filter-platform', one])]));
  const systemOf = (one) => ({ triple: one, conditions: new Set(ask('rustc', ['--print', 'cfg', '--target', one]).split(/\r?\n/).filter(Boolean)) });
  return { ...metadata, systems: { target: systemOf(triple), host: systemOf(builderOf(triple)) } };
}

/** Whether `cfg(all(unix, not(target_os = "macos")))`, or the name of a system, holds. No condition always does. */
export function holds(target, { triple, conditions }) {
  if (!target) return true;
  if (!target.startsWith('cfg(')) return target === triple;
  const tokens = target.match(/"[^"]*"|[A-Za-z_][\w-]*|[(),=]/g);
  let at = 0;
  const single = () => {
    const name = tokens[at++];
    if (tokens[at] === '(') {
      const parts = [];
      for (at += 1; tokens[at] !== ')';) {
        parts.push(single());
        if (tokens[at] === ',') at += 1;
      }
      at += 1;
      if (name === 'not') return !parts[0];
      return name === 'any' ? parts.some(Boolean) : parts.every(Boolean);
    }
    if (tokens[at] !== '=') return name === 'true' || conditions.has(name);
    at += 2;
    return conditions.has(`${name}=${tokens[at - 1]}`);
  };
  return single();
}

const numbers = (version) => version.split(/[-+]/)[0].split('.').map(Number);

/** Whether a version fits `1.2`, `^1.2`, `~1.2` or `=1.2.3`. It only has to tell apart versions that one crate uses side by side. */
export function fits(version, requirement) {
  const has = numbers(version);
  return requirement.split(',').every((part) => {
    const [, sign, wanted] = /^\s*([=^~<>]*)\s*(.*)$/.exec(part);
    if (/[<>*]/.test(sign + wanted)) return true;
    const asked = numbers(wanted);
    if (sign === '=') return asked.every((number, index) => has[index] === number);
    if (sign === '~') return asked.slice(0, 2).every((number, index) => has[index] === number);
    const first = asked.findIndex((number) => number > 0);
    return asked.slice(0, first + 1).every((number, index) => has[index] === number);
  });
}

/** What does not change between two questions about the same system. */
export function readGraph(metadata) {
  const packages = new Map(metadata.packages.map((entry) => [entry.id, entry]));
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const edges = new Map();
  for (const [id, entry] of packages) {
    const node = nodes.get(id);
    edges.set(id, !node ? [] : entry.dependencies.flatMap((dependency) => {
      const sides = ['target', 'host'].filter((side) => holds(dependency.target, metadata.systems[side]));
      if (sides.length === 0) return [];
      const found = node.deps
        .filter((one) => packages.get(one.pkg).name === dependency.name
          && one.dep_kinds.some((kind) => kind.kind === dependency.kind && kind.target === dependency.target))
        .filter((one, _, all) => all.length === 1 || fits(packages.get(one.pkg).version, dependency.req));
      return found.slice(0, 1).map((one) => ({
        to: one.pkg,
        // The name that the crate's own features call it by.
        name: dependency.rename ?? dependency.name,
        kind: dependency.kind ?? 'normal',
        sides,
        optional: dependency.optional,
        features: dependency.features,
        withDefault: dependency.uses_default_features,
      }));
    }));
  }
  const isMacro = (id) => packages.get(id).targets.some((target) => target.kind.includes('proc-macro'));
  return { triple: metadata.systems.target.triple, packages, edges, macros: new Set([...packages.keys()].filter(isMacro)), members: metadata.workspace_members };
}

/**
 * The features of every library for the crates `named`, by `<id> target` and `<id> host`. With `tests` the
 * dev-dependencies of those crates count. `asked` is what `--features` says, by the id of the crate.
 */
export function featuresFor(graph, named, { tests = false, asked = new Map() } = {}) {
  const units = new Map();
  const waiting = [];
  const unitOf = (id, side) => {
    const key = `${id} ${side}`;
    if (!units.has(key)) {
      units.set(key, { id, side, features: new Set(), taken: new Set(), later: new Map() });
      waiting.push(key);
    }
    return units.get(key);
  };
  const again = (unit) => waiting.push(`${unit.id} ${unit.side}`);
  function turnOn(unit, feature) {
    if (unit.features.has(feature)) return;
    const { features } = graph.packages.get(unit.id);
    if (!(feature in features)) return;
    unit.features.add(feature);
    again(unit);
    for (const value of features[feature]) apply(unit, value);
  }
  const take = (unit, name) => {
    if (unit.taken.has(name)) return;
    unit.taken.add(name);
    again(unit);
  };
  function apply(unit, value) {
    if (value.startsWith('dep:')) return take(unit, value.slice(4));
    const slash = value.indexOf('/');
    if (slash < 0) return turnOn(unit, value);
    const weak = value[slash - 1] === '?';
    const name = value.slice(0, weak ? slash - 1 : slash);
    if (!unit.later.has(name)) unit.later.set(name, new Set());
    unit.later.get(name).add(value.slice(slash + 1));
    if (!weak) {
      const optional = graph.edges.get(unit.id).some((edge) => edge.name === name && edge.optional);
      if (optional) {
        take(unit, name);
        turnOn(unit, name);
      }
    }
    return again(unit);
  }
  const isNamed = new Set(named);
  for (const id of named) {
    const unit = unitOf(id, 'target');
    turnOn(unit, 'default');
    for (const feature of asked.get(id) ?? []) apply(unit, feature);
  }
  while (waiting.length > 0) {
    const unit = units.get(waiting.pop());
    for (const edge of graph.edges.get(unit.id)) {
      if (edge.kind === 'dev' && !(tests && unit.side === 'target' && isNamed.has(unit.id))) continue;
      if (edge.optional && !unit.taken.has(edge.name)) continue;
      // A build script runs on the computer that builds, so the condition of what it uses is about that computer.
      if (!edge.sides.includes(edge.kind === 'build' ? 'host' : unit.side)) continue;
      const side = unit.side === 'host' || edge.kind === 'build' || graph.macros.has(edge.to) ? 'host' : 'target';
      const next = unitOf(edge.to, side);
      if (edge.withDefault) turnOn(next, 'default');
      for (const feature of [...edge.features, ...(unit.later.get(edge.name) ?? [])]) apply(next, feature);
    }
  }
  return new Map([...units].map(([key, unit]) => [key, [...unit.features].sort().join(',')]));
}

/**
 * What only a test may ask for, and --write leaves out. The `tests` of library-features turns it on for all tests alike.
 * `tauri/test` is not there, because most crates have no Tauri: each crate that has it asks for it in its dev-dependencies.
 */
export const ONLY_TESTS = { tokio: ['test-util'], rusqlite: ['hooks', 'wal'], tauri: ['test'] };

/**
 * What a library may have in one build and not in another. On Linux the app has no WebKit, and only a window in the examples of the
 * panes does. In our lists these would link the app with it, so the tests of that crate compile Tauri once more.
 */
const MAY_DIFFER = { [LINUX]: { tauri: ['tauri-runtime-wry', 'webkit2gtk', 'webview2-com', 'wry', 'x11'] } };

const CARRIER = 'kangentic-library-features';
const CARRIER_FILE = 'crates/port-tools/library-features/Cargo.toml';
/** The systems, and the sections of that file which --write fills for each. The first one builds for the page too. */
const SECTIONS = { [NATIVE]: 'cfg(windows)', [LINUX]: 'cfg(target_os = "linux")', [PAGE]: 'cfg(target_family = "wasm")' };
/** What a message calls each. */
const NAMES = { [NATIVE]: 'core', [LINUX]: 'core on Linux', [PAGE]: 'page' };
const LIBRARIES = /[\\/]crates[\\/]libraries[\\/]/;

const splitKey = (key) => ({ id: key.slice(0, key.lastIndexOf(' ')), side: key.slice(key.lastIndexOf(' ') + 1) });

/** What of library-features is on, or undefined when nothing of these comes to it. */
const carried = (graph, features) => [...features].find(([key]) => graph.packages.get(splitKey(key).id).name === CARRIER)?.[1];
const reaches = (graph, id) => carried(graph, featuresFor(graph, [id])) !== undefined;
const isForTests = (graph, features) => carried(graph, features)?.split(',').includes('tests') ?? false;

/** It compiles in a folder of its own, for a commit in a new worktree too, and must not bring `tokio` and SQLite there. */
const REPO_TOOLS = 'kangentic-repo-tools';

/** Our crates that have to come to library-features and do not: `all` of the time, and in their `tests` to its feature of that name. */
export function without(graph, triple = NATIVE) {
  const ours = graph.members.map((id) => graph.packages.get(id))
    .filter((entry) => entry.name !== CARRIER && entry.name !== REPO_TOOLS && !LIBRARIES.test(entry.manifest_path) && (triple !== PAGE || isOfPage(entry)));
  const names = (list) => list.map(({ name }) => name);
  return {
    all: names(ours.filter(({ id }) => !reaches(graph, id))),
    tests: names(ours.filter(({ id }) => reaches(graph, id) && !isForTests(graph, featuresFor(graph, [id], { tests: true })))),
  };
}

/** Our crates that the system of this graph builds with library-features: all of them, or those that a page is made of. */
export function cratesOf(graph, triple) {
  const members = graph.members.filter((id) => reaches(graph, id));
  return triple === PAGE ? members.filter((id) => isOfPage(graph.packages.get(id))) : members;
}

/** Whether a page is made of this crate, among others. */
export const isOfPage = ({ dependencies }) => dependencies.some(({ name }) => name === 'dioxus' || name === 'kangentic-ui-kit' || name === 'wasm-bindgen');

/**
 * The builds to compare: each of these crates as it is and with its tests, the app and its core with their tools for developers, and the
 * tests of each crate in crates/libraries, which a check builds together with ours.
 */
export function buildsOf(graph, crates, triple) {
  const app = crates.find((id) => graph.packages.get(id).name === APP);
  const builds = [false, true].flatMap((tests) => crates.map((id) => ({ named: [id], tests })));
  if (!app) return builds;
  const withTools = crates.filter((id) => [APP, CORE].includes(graph.packages.get(id).name));
  const libraries = graph.members.map((id) => graph.packages.get(id))
    .filter((entry) => LIBRARIES.test(entry.manifest_path) && (triple !== PAGE || isOfPage(entry)));
  return [
    ...builds,
    ...[false, true].flatMap((tests) => withTools.map((id) => ({ named: [id], tests, asked: new Map([[id, ['devtools']]]) }))),
    ...libraries.map(({ id }) => ({ named: [id, app], tests: true })),
  ];
}

/**
 * Each library that has other features in one of these builds than in another: its key, and which crate comes to which
 * features. It may have two sets, one for what we ship and one for tests and previews.
 */
export function differing(graph, builds) {
  const shipped = new Map();
  const inTests = new Map();
  for (const { named, tests, asked } of builds) {
    const all = featuresFor(graph, named, { tests, asked });
    const part = isForTests(graph, all) ? inTests : shipped;
    for (const [key, every] of all) {
      const { name, source } = graph.packages.get(splitKey(key).id);
      if (source === null) continue;
      const free = MAY_DIFFER[graph.triple]?.[name] ?? [];
      const features = every.split(',').filter((one) => !free.includes(one)).join(',');
      if (!part.has(key)) part.set(key, new Map());
      const sets = part.get(key);
      if (!sets.has(features)) sets.set(features, new Set());
      sets.get(features).add(graph.packages.get(named[0]).name);
    }
  }
  return new Map([...inTests, ...shipped].filter(([, sets]) => sets.size > 1));
}

/** Our crates that ask a library for other features than most of ours do. */
function asking(graph, library) {
  const only = ONLY_TESTS[graph.packages.get(library).name] ?? [];
  const asks = graph.members.filter((id) => graph.packages.get(id).name !== CARRIER).flatMap((id) => graph.edges.get(id).filter(({ to }) => to === library)
    .map((edge) => ({ name: graph.packages.get(id).name, features: edge.features.filter((one) => !only.includes(one)).sort().join(',') })));
  const times = (features) => asks.filter((one) => one.features === features).length;
  const usual = asks.map(({ features }) => features).sort((a, b) => times(b) - times(a))[0];
  return [...new Set(asks.filter(({ features }) => features !== usual).map(({ name }) => name))];
}

/** Lines for people: the library, and who asks for something else. If none of ours does, the crates that come to another set. */
export function describe(graph, found) {
  return [...found].map(([key, sets]) => {
    const { id, side } = splitKey(key);
    const { name, version } = graph.packages.get(id);
    const [, ...fewer] = [...sets].sort((a, b) => b[1].size - a[1].size);
    const own = asking(graph, id);
    const who = own.length > 0 ? own : [...new Set(fewer.flatMap(([, crates]) => [...crates]))];
    // --write does not mend these, and the root must not have them.
    const forTests = (ONLY_TESTS[name] ?? []).filter((one) => new Set([...sets.keys()].map((features) => features.split(',').includes(one))).size > 1);
    if (forTests.length > 0) return `${name} ${version}: only some tests have ${forTests.join(', ')}. Ask for it under [dev-dependencies] in each crate whose tests lack it. Crates with it and without it: ${[...sets.values()].map((crates) => [...crates].slice(0, 4).join(', ')).join(' / ')}`;
    return `${name} ${version}${side === 'host' ? ' of build scripts and macros' : ''}: ${sets.size} sets. ${own.length > 0 ? 'Other features are asked for by' : 'Not as most'}: ${who.slice(0, 4).join(', ')}${who.length > 4 ? ` and ${who.length - 4} more` : ''}`;
  });
}

/**
 * What library-features has to ask for on one system: all features of each library that differs. One name can change
 * another, so it goes on until nothing new comes. `onlyInTests` of a library is what we would ship because of the list alone.
 */
export function wantedFeatures(metadata, triple) {
  const chosen = new Map();
  const before = new Map();
  const crates = cratesOf(readGraph(metadata), triple);
  const bare = structuredClone(metadata);
  // What is written by hand stays, and the lists that --write made go.
  const isByHand = ({ target }) => !Object.values(SECTIONS).includes(target);
  const own = bare.packages.find((one) => one.name === CARRIER);
  own.dependencies = own.dependencies.filter(isByHand);
  const { id } = own;
  const node = bare.resolve.nodes.find((one) => one.id === id);
  node.deps = node.deps.map((one) => ({ ...one, dep_kinds: one.dep_kinds.filter(isByHand) })).filter((one) => one.dep_kinds.length > 0);
  for (;;) {
    const data = structuredClone(bare);
    const carrier = data.packages.find((one) => one.id === id);
    const deps = new Map(node.deps.map((one) => [one.pkg, structuredClone(one)]));
    for (const [key, features] of chosen) {
      const { id: to, side } = splitKey(key);
      const kind = side === 'host' ? 'build' : null;
      const library = data.packages.find((one) => one.id === to);
      carrier.dependencies.push({ name: library.name, req: `=${library.version}`, kind, optional: false, uses_default_features: false, features: [...features], target: null });
      if (!deps.has(to)) deps.set(to, { name: library.name, pkg: to, dep_kinds: [] });
      deps.get(to).dep_kinds.push({ kind, target: null });
    }
    data.resolve.nodes = [...data.resolve.nodes.filter((node) => node.id !== id), { id, deps: [...deps.values()] }];
    const graph = readGraph(data);
    const builds = buildsOf(graph, crates, triple);
    if (before.size === 0) {
      for (const { named } of builds.filter(({ tests, asked }) => !tests && !asked)) {
        for (const [key, features] of featuresFor(graph, named)) before.set(key, new Set([...(before.get(key) ?? []), ...features.split(',')]));
      }
    }
    let grew = false;
    for (const [key, sets] of differing(graph, builds)) {
      const only = ONLY_TESTS[graph.packages.get(splitKey(key).id).name] ?? [];
      for (const feature of [...sets.keys()].flatMap((one) => one.split(',')).filter((one) => one && !only.includes(one))) {
        if (chosen.get(key)?.has(feature)) continue;
        if (!chosen.has(key)) chosen.set(key, new Set());
        chosen.get(key).add(feature);
        grew = true;
      }
    }
    if (!grew) {
      return new Map([...chosen].map(([key, features]) => [key, {
        library: data.packages.find((one) => one.id === splitKey(key).id),
        features: [...features].sort(),
        // No program or page came to these without the list.
        onlyInTests: before.has(key) ? [...features].filter((one) => !before.get(key).has(one)).sort() : [],
      }]));
    }
  }
}

/** All features of a library that these turn on in it. */
function closure(library, features) {
  const on = new Set();
  const open = [...features];
  while (open.length > 0) {
    const feature = open.pop();
    if (on.has(feature) || !(feature in library.features)) continue;
    on.add(feature);
    open.push(...library.features[feature].filter((one) => !/[:/]/.test(one)));
  }
  return on;
}

/** The fewest of these features that turn on all of them, beside those that are on already. */
function fewest(library, features, already = []) {
  let left = features.filter((one) => !closure(library, already).has(one));
  for (const one of left) {
    const without = left.filter((other) => other !== one);
    if (closure(library, [...already, ...without]).has(one)) left = without;
  }
  return left;
}

/** What [workspace.dependencies] says of each library, by its name. */
function readRoot(root) {
  const text = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8');
  const lines = text.slice(text.indexOf('[workspace.dependencies]'), text.indexOf('[workspace.lints')).matchAll(/^([\w-]+) = ("[^"]+"|\{[^}]*\})/gm);
  return new Map([...lines].filter(([, , value]) => !value.includes('path =')).map(([, name, value]) => [name, {
    version: /^"([^"]+)"/.exec(value)?.[1] ?? /version = "([^"]+)"/.exec(value)[1],
    features: [...(/default-features = false/.test(value) ? [] : ['default']), ...[.../features = \[([^\]]*)\]/.exec(value)?.[1].matchAll(/"([^"]+)"/g) ?? []].map((one) => one[1])],
  }]));
}

/** Lower versions first, by their numbers. */
function byVersion(first, second) {
  const [a, b] = [numbers(first), numbers(second)];
  const at = a.findIndex((number, index) => number !== b[index]);
  return at < 0 ? 0 : a[at] - b[at];
}

/** The sections of library-features for one system, as TOML. A library has the same name in all of them. */
function sections(wanted, target, inRoot, several) {
  const listOf = (side) => [...wanted].filter(([key]) => splitKey(key).side === side).map(([, library]) => library)
    .sort((a, b) => (a.library.name < b.library.name ? -1 : a.library.name > b.library.name ? 1 : byVersion(a.library.version, b.library.version)));
  return [['dependencies', listOf('target')], ['build-dependencies', listOf('host')]].map(([kind, list]) => {
    const rows = list.map(({ library, features }) => {
      const { name, version } = library;
      const [major, minor] = numbers(version);
      const short = major > 0 ? `${major}` : `0.${minor}`;
      const shared = inRoot.get(name);
      const isShared = shared && !several.has(name) && fits(version, shared.version);
      const left = fewest(library, features, isShared ? shared.features : []);
      if (isShared && left.length === 0) return `${name}.workspace = true`;
      const key = several.has(name) ? `${name}-${short.replace('.', '-')}` : name;
      const from = isShared ? 'workspace = true' : `${several.has(name) ? `package = "${name}", ` : ''}version = "${short}", default-features = false`;
      const line = `${key} = { ${from}, features = [${left.map((one) => `"${one}"`).join(', ')}] }`;
      if (line.length <= 120) return line;
      const lines = [];
      for (const feature of left) {
        if (lines.length === 0 || lines.at(-1).length + feature.length + 5 > 110) lines.push('   ');
        lines[lines.length - 1] += ` "${feature}",`;
      }
      return `${key} = { ${from}, features = [\n${lines.join('\n')}\n] }`;
    });
    return rows.length > 0 ? `[target.'${target}'.${kind}]\n${rows.join('\n')}` : undefined;
  }).filter(Boolean);
}

const MARK = '# Everything below is written by `node scripts/port-check-features.mjs --write`.';

/** The text of library-features: what is written by hand in `old`, and the lists of all systems. */
export function carrierText(old, wanted, inRoot) {
  const [head, ...rest] = old.split(MARK);
  if (rest.length !== 1) throw new Error(`${CARRIER_FILE} has to have this line once: ${MARK}`);
  // Build scripts run on the computer that builds, so what they need for a page is in the list of that system.
  const [native, ...others] = wanted.map((one) => ({ ...one, libraries: new Map(one.libraries) }));
  for (const { target, libraries } of others) {
    if (target !== SECTIONS[PAGE]) continue;
    for (const [key, { library, features }] of libraries) {
      if (splitKey(key).side !== 'host') continue;
      libraries.delete(key);
      native.libraries.set(key, { library, features: [...new Set([...(native.libraries.get(key)?.features ?? []), ...features])].sort() });
    }
  }
  const versions = new Map();
  for (const { library } of [native, ...others].flatMap(({ libraries }) => [...libraries.values()])) versions.set(library.name, (versions.get(library.name) ?? new Set()).add(library.version));
  const several = new Set([...versions].filter(([, all]) => all.size > 1).map(([name]) => name));
  const lists = [native, ...others].flatMap(({ target, libraries }) => sections(libraries, target, inRoot, several));
  return `${head}${MARK}\n\n${lists.join('\n\n')}\n`;
}

function main(root, isToWrite) {
  const systems = Object.entries(SECTIONS).map(([triple, target]) => ({ triple, target, metadata: readMetadata(root, triple) }));
  const file = path.join(root, CARRIER_FILE);
  const committed = fs.readFileSync(file, 'utf8');
  const wanted = systems.map(({ triple, target, metadata }) => ({ triple, target, libraries: wantedFeatures(metadata, triple) }));
  const text = carrierText(committed, wanted, readRoot(root));
  if (isToWrite) {
    fs.writeFileSync(file, text);
    console.log(`port-check-features: wrote ${CARRIER_FILE}`);
    const added = wanted.flatMap(({ triple, libraries }) => [...libraries].filter(([key, { onlyInTests }]) => splitKey(key).side === 'target' && onlyInTests.length > 0)
      .map(([, { library, onlyInTests }]) => `  ${NAMES[triple]}: ${library.name} ${library.version}: ${onlyInTests.join(', ')}`));
    if (added.length > 0) console.log(`Only tests asked for these, and now what we ship has them too. One that changes what a library does belongs in ONLY_TESTS:\n${added.join('\n')}`);
    return 0;
  }
  let failed = 0;
  const lacks = systems.map(({ triple, metadata }) => without(readGraph(metadata), triple));
  const lacking = { all: [...new Set(lacks.flatMap(({ all }) => all))], tests: [...new Set(lacks.flatMap(({ tests }) => tests))] };
  if (lacking.all.length > 0) console.error(`port-check-features: take ${CARRIER}.workspace = true under [dependencies] in ${lacking.all.join(', ')}`);
  if (lacking.tests.length > 0) console.error(`port-check-features: take kangentic-port-fixtures, or ${CARRIER} with features = ["tests"], under [dev-dependencies] in ${lacking.tests.join(', ')}`);
  if (lacking.all.length + lacking.tests.length > 0) return 1;
  for (const { triple, metadata } of systems) {
    const graph = readGraph(metadata);
    const found = differing(graph, buildsOf(graph, cratesOf(graph, triple), triple));
    for (const line of describe(graph, found)) console.error(`port-check-features: ${NAMES[triple]}: ${line}`);
    failed += found.size;
  }
  if (failed > 0) {
    console.error('port-check-features: each of these is compiled again when another crate is built. Move a feature that a crate of ours asks for to [workspace.dependencies]. If that is done, run: node scripts/port-check-features.mjs --write');
    return 1;
  }
  if (text !== committed) {
    console.error(`port-check-features: ${CARRIER_FILE} is not what the libraries need now. Run: node scripts/port-check-features.mjs --write`);
    return 1;
  }
  console.log('port-check-features: on Windows, on Linux and in the page every library has one set of features, whichever of our crates are built');
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'), process.argv.includes('--write'));
}
