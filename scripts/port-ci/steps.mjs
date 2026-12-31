// The commands of each job of .github/workflows/rust-ci.yml. scripts/port-ci.mjs runs them.
//
// They are those of port-check.mjs, for all crates and not for what a branch changed.
import os from 'node:os';
import path from 'node:path';
import { formatCommands } from '../port-format.mjs';
import { isOfPage } from '../port-check-features.mjs';
import { REPO_TESTS } from '../port-check-scope.mjs';
import { parseShardArgument, planShards } from '../ui-shard-plan.mjs';

export const APP = 'kangentic-app';
/** The crate of the core process. */
export const CORE = 'kangentic-core';
/** The tests that start the app's program with mock agents. All of them are for the test container. */
export const RUNNING_AGENT = 'kangentic-running-agent';
/** The crates whose tests need the tools for developers in one build and none in another. */
export const WITH_TOOLS = [APP, CORE, RUNNING_AGENT];
/** The program that plays the screens in a browser. */
export const SCREEN_TESTS = 'kangentic-screen-tests';
const PAGE = 'wasm32-unknown-unknown';
const DENY = ['--', '-D', 'warnings'];
/** The arguments that build these with their tools for developers. */
export const withTools = (names) => [...names.flatMap((name) => ['-p', name]), '--features', names.map((name) => `${name}/devtools`).join(',')];

/** What every build of a job is made with. The caches for quick rebuilds and the debug information only fill the disk. */
export function buildEnvironment(environment = process.env, platform = process.platform) {
  return {
    CARGO_INCREMENTAL: '0',
    CARGO_PROFILE_DEV_DEBUG: '0',
    // Windows writes a .pdb beside each program even so, 1.9 GB for one group of crates.
    ...(platform === 'win32' ? { CARGO_PROFILE_DEV_STRIP: 'debuginfo' } : {}),
    // .cargo/config.toml asks for eight, which is for a computer with more processors.
    CARGO_BUILD_JOBS: String(os.availableParallelism()),
    CARGO_TERM_COLOR: 'never',
    ...environment,
  };
}

/** A condition of Cargo that is false for a page, in the forms our crates use. Another form counts as true. */
const NOT_IN_PAGE = /^cfg\((?:windows|unix|all\(unix, .*\)|target_os = "\w+"|not\(target_(?:family|arch) = "wasm(?:32)?"\))\)$/;

/** Whether Cargo looks into the docs of a crate for tests. One with `doctest = false` says that there is none. */
export const hasDocTests = ({ targets }) => targets.some(({ kind, doctest }) => kind.includes('lib') && doctest !== false);

/**
 * What plays the tests in the docs of these crates. `selected` chooses all of them. Cargo compiles each crate it is given here, also one
 * with `doctest = false`, so such a one is not given.
 */
export function docTestArguments(those, selected) {
  const names = those.every((one) => one.hasDocTests) ? selected : those.filter((one) => one.hasDocTests).flatMap(({ name }) => ['-p', name]);
  return ['test', ...names, '--doc', '--no-fail-fast'];
}

/** What the jobs have to know of each crate, from what `cargo metadata --no-deps` says. */
export function cratesOf(packages, root) {
  const base = `${root.replaceAll('\\', '/').replace(/\/$/, '')}/`;
  return packages.map((member) => ({
    name: member.name,
    folder: member.manifest_path.replaceAll('\\', '/').replace(base, '').replace(/\/Cargo\.toml$/, ''),
    drawsScreens: member.dependencies.some(({ name }) => name === 'dioxus' || name === 'kangentic-ui-kit'),
    runsInPage: isOfPage(member),
    dependsOn: member.dependencies.filter((one) => one.path).map(({ name }) => name),
    pageIsBuiltFrom: member.dependencies.filter((one) => one.path && one.kind !== 'dev' && !NOT_IN_PAGE.test(one.target ?? '')).map(({ name }) => name),
    hasDocTests: hasDocTests(member),
    examples: member.targets.filter((target) => target.kind.includes('example') && !target['required-features']).map(({ name }) => name),
    // Cargo builds one that asks for a feature too, when its crate has that feature by itself.
    otherExamples: member.targets.filter((target) => target.kind.includes('example') && target['required-features']).map(({ name }) => name),
    testPrograms: member.targets.filter(({ kind, test }) => test && !kind.includes('example')).length,
  }));
}

/**
 * The groups that the test jobs take, each a list of folders. A crate goes to the group with the longest folder that
 * holds it, and one that no folder holds goes to the last group. So a new crate is always in exactly one. The workflow says into how
 * many parts it cuts each of them.
 */
export const GROUPS = {
  screens: ['crates/app', 'crates/renderer', 'crates/libraries', 'crates/artifact-viewer', 'crates/devtools/screens', 'crates/port-tools'],
  core: [],
};

export function groupOf(folder, groups = GROUPS) {
  const names = Object.keys(groups);
  const holds = (outer) => folder === outer || folder.startsWith(`${outer}/`);
  const found = names.flatMap((name) => groups[name].filter(holds).map((outer) => ({ name, length: outer.length })))
    .sort((one, other) => other.length - one.length);
  return found[0]?.name ?? names.at(-1);
}

export function cratesIn(group, crates, groups = GROUPS) {
  if (!Object.hasOwn(groups, group)) throw new Error(`There is no group ${group}. There are ${Object.keys(groups).join(', ')}`);
  return crates.filter(({ folder }) => groupOf(folder, groups) === group);
}

/** The crates of each group. */
export const groupsOf = (crates) => Object.keys(GROUPS).map((group) => cratesIn(group, crates));

/** The tests of the app with its tools for developers. They need another build of the app, so they are a job of their own. */
export const TOOLS_GROUP = 'tools';

const average = (numbers) => (numbers.length === 0 ? 1 : numbers.reduce((total, one) => total + one, 0) / numbers.length);

/** The entries of one part such as `2/3`, cut by seconds. One that `known` does not have weighs as much as the average. */
export function partOf(names, part, known = {}, more = () => 0) {
  const { shardIndex, shardTotal } = parseShardArgument(part);
  const usual = average(Object.values(known));
  return planShards(names.map((name) => ({ file: name, seconds: (known[name] ?? usual) + more(name) })), shardTotal)[shardIndex - 1].files;
}

/** What linking one test program takes on Windows, where it takes longest. */
const LINK_SECONDS = 4;

/** The crates of one part of a group. The whole group is cut, so a pull request that plays few crates cuts them the same way. */
export function cratesInPart(crates, part, known) {
  const programs = new Map(crates.map(({ name, testPrograms }) => [name, testPrograms ?? 0]));
  const names = new Set(partOf(crates.map(({ name }) => name), part, known, (name) => programs.get(name) * LINK_SECONDS));
  return crates.filter(({ name }) => names.has(name));
}

/** The crates a person named: by name, with or without `kangentic-`, or by folder. */
export function namedCrates(words, crates) {
  if (words.length === 0) throw new Error('Name at least one crate');
  return words.map((word) => {
    const found = crates.find(({ name, folder }) => [name, name.replace(/^kangentic-/, ''), folder, folder.replace(/^crates\//, '')].includes(word));
    if (!found) throw new Error(`There is no crate ${word}`);
    return found;
  });
}

/** The programs that the end to end tests start. */
export const PROGRAMS = [APP, 'kangentic-box-window', 'kangentic-agent-core', 'kangentic-remote-host-program'];

const cargo = (label, args, more = {}) => ({ label, command: 'cargo', args, ...more });
const node = (label, args, more = {}) => ({ label, command: 'node', args, ...more });
const chosen = (crates) => crates.flatMap(({ name }) => ['-p', name]);

/**
 * port-record.mjs refuses a recording that holds the home folder of its computer. The ones on GitHub and in the test container
 * are called what the recordings call a made-up user, so they get another. A recording that did read the real one differs from its
 * file, so it still fails.
 */
const NOBODY = path.join(os.tmpdir(), 'port-ci-nobody');

/**
 * The recordings of the original, played again. Several at once, because each is a short program on one processor.
 *
 * On Windows only, where they were made: 30 of 120 come out differently on Linux, because the original does something else there or
 * reads a file that a recording has no answer for. The tests of the crates compare with the files on both systems.
 */
export function recordingSteps(crates, hasRecorder, platform = process.platform) {
  if (platform !== 'win32') return [];
  return crates.map(({ folder }) => `${folder}/fixtures/record.ts`).filter(hasRecorder)
    .map((file) => node(`recordings of ${file.slice('crates/'.length, -'/fixtures/record.ts'.length)}`, ['scripts/port-record.mjs', file, '--check'], { besideOthers: true, environment: { HOME: NOBODY, USERPROFILE: NOBODY } }));
}

/**
 * The examples that a test may start. Those of a screen crate are pages. Cargo builds a name in every crate that is asked for, screens
 * too, and all of them would be written to one file at once. So one that two of them have is left out, and no test can rely on it.
 */
export function examplesToBuild(those) {
  const all = those.flatMap(({ examples, otherExamples = [] }) => [...examples, ...otherExamples]);
  const isAlone = (name) => all.indexOf(name) === all.lastIndexOf(name);
  return those.filter(({ drawsScreens }) => !drawsScreens).flatMap(({ examples }) => examples.filter(isAlone));
}

/** `--keep-going`, so one crate that does not compile hides no other. */
export function testSteps(those) {
  if (those.length === 0) throw new Error('There is no crate to test');
  const names = chosen(those);
  const examples = examplesToBuild(those);
  const tools = WITH_TOOLS.filter((name) => those.some((one) => one.name === name));
  return [
    cargo('compile', ['build', ...names, '--tests', '--keep-going'], { stopsTheRest: true }),
    ...(examples.length > 0 ? [cargo('examples a test may start', ['build', ...names, ...examples.flatMap((name) => ['--example', name])])] : []),
    cargo('tests', ['test', ...names, '--tests', '--no-fail-fast']),
    ...(those.some((one) => one.hasDocTests) ? [cargo('tests in the docs', docTestArguments(those, names))] : []),
    ...(tools.length > 0 ? toolsSteps(tools) : []),
  ];
}

export const toolsSteps = (names = WITH_TOOLS) => [cargo('tests of the app with its tools for developers', ['test', ...withTools(names), '--tests', '--no-fail-fast'])];

/** The two jobs of clippy: the programs, and the page they show. */
export const CLIPPY_PARTS = ['programs', 'page'];

/** `those` are all crates, or the ones a change can break. Without a part it is both. */
export function clippySteps(crates, those = crates, part = undefined) {
  const screens = those.filter(({ drawsScreens }) => drawsScreens);
  const inPage = those.filter(({ drawsScreens, runsInPage }) => drawsScreens || runsInPage);
  const hasApp = those.some(({ name }) => name === APP);
  const tools = WITH_TOOLS.filter((name) => those.some((one) => one.name === name));
  const programs = [
    cargo('clippy', ['clippy', ...(those === crates ? ['--workspace'] : chosen(those)), '--all-targets', '--keep-going', ...DENY]),
    ...(tools.length > 0 ? [cargo('clippy for the app with its tools for developers', ['clippy', ...withTools(tools), '--all-targets', ...DENY])] : []),
  ];
  const page = [
    ...(inPage.length > 0 ? [cargo('clippy for the page', ['clippy', ...chosen(inPage), '--target', PAGE, '--keep-going', ...DENY])] : []),
    ...(screens.length > 0 ? [cargo('clippy for the example pages', ['clippy', ...chosen(screens), '--target', PAGE, '--examples', '--keep-going', ...DENY])] : []),
    ...(hasApp ? [cargo('clippy for the page with its tools for developers', ['clippy', ...withTools([APP]), '--target', PAGE, ...DENY])] : []),
  ];
  if (part !== undefined && !CLIPPY_PARTS.includes(part)) throw new Error(`Clippy has the parts ${CLIPPY_PARTS.join(' and ')}, and not ${part}`);
  return [...(part === 'page' ? [] : programs), ...(part === 'programs' ? [] : page)];
}

/** Clippy for a few crates. The whole of it looks at the page too. */
export const clippyOf = (those) => [cargo('clippy', ['clippy', ...chosen(those), '--all-targets', '--keep-going', ...DENY])];

/** Some tests write commits in a folder of their own. A fresh computer has no name for them, and Git refuses to make one up. */
const COMMITTER = { GIT_AUTHOR_NAME: 'Dev', GIT_AUTHOR_EMAIL: 'dev@example.com', GIT_COMMITTER_NAME: 'Dev', GIT_COMMITTER_EMAIL: 'dev@example.com' };

/**
 * The npm package of the phone app says what crates/protocol says. The crate's own tests hold it against the recordings and the list of
 * types, and these hold the package against both. So a change of one side alone fails, in the tests of the crate or here.
 *
 * Its recordings come out the same on every system, so they are played beside the other checks.
 */
export function protocolSteps() {
  return [
    node('the package of the phone answers as recorded', ['scripts/port-record.mjs', 'crates/protocol/fixtures/record.ts', '--check'], { environment: { HOME: NOBODY, USERPROFILE: NOBODY } }),
    node('the package of the phone has the types of the crate', ['scripts/port-protocol-types.mjs', '--check']),
    node('type check of the package of the phone', ['node_modules/typescript/bin/tsc', '--noEmit', '-p', 'packages/protocol/tsconfig.build.json']),
    node('unit tests of the package of the phone', ['node_modules/vitest/vitest.mjs', 'run', 'tests/unit/protocol/', '--testTimeout=60000', '--reporter=dot']),
  ];
}

/** What needs no build of the crates. `unitTests` are the names of the files in tests/unit. */
export function checkSteps(crates, unitTests) {
  const tests = unitTests.filter((file) => file.endsWith('.test.ts') && REPO_TESTS.some((name) => file.startsWith(name)));
  return [
    cargo('no test that runs here starts or ends a process', ['tools', 'safety']),
    cargo('no crates use each other in a circle', ['tools', 'circles']),
    node('no result is thrown away without a reason', ['scripts/port-dropped.mjs']),
    node('the crates that have to stay small are small', ['scripts/port-crate-size.mjs']),
    ...formatCommands(crates.map(({ name }) => name), { check: true }).map(({ label, args }) => cargo(label, args)),
    node('one set of features for each library', ['scripts/port-check-features.mjs']),
    cargo('licenses', ['tools', 'licenses']),
    node('coverage claims', ['scripts/port-coverage.mjs', '--check']),
    cargo('the pages of docs/ name what is there', ['tools', 'docs']),
    ...protocolSteps(),
    // A checkout on GitHub has no branch called main, only the one of the server.
    node('each row of the plan has its test', ['scripts/port-tests-plan.mjs', 'check', 'origin/main']),
    node('unit tests of the scripts, rules, docs and workflows', [
      'node_modules/vitest/vitest.mjs', 'run', ...tests.map((file) => `tests/unit/${file}`), '--testTimeout=60000', '--reporter=dot',
    ], { environment: COMMITTER }),
  ];
}
