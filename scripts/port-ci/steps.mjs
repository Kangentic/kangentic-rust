// The commands of each job of .github/workflows/rust-ci.yml. scripts/port-ci.mjs runs them.
//
// They are those of port-check.mjs, for all crates and not for what a branch changed.
import os from 'node:os';
import path from 'node:path';
import { formatCommands } from '../port-format.mjs';
import { isOfPage } from '../port-check-features.mjs';
import { REPO_TESTS } from '../port-check-scope.mjs';

export const APP = 'kangentic-app';
const PAGE = 'wasm32-unknown-unknown';
const DENY = ['--', '-D', 'warnings'];
const WITH_TOOLS = ['-p', APP, '--features', 'devtools'];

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

/** The unit tests that read the workflows. port-check.mjs leaves them out, because few branches change one. */
export const WORKFLOW_TESTS = ['ci-', 'release-workflow-gates', 'scheduled-workflows', 'test-value-budget', 'tested-tree', 'ui-shard-plan'];

/** A condition of Cargo that is false for a page, in the forms our crates use. Another form counts as true. */
const NOT_IN_PAGE = /^cfg\((?:windows|unix|all\(unix, .*\)|target_os = "\w+"|not\(target_(?:family|arch) = "wasm(?:32)?"\))\)$/;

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
    hasLibrary: member.targets.some(({ kind }) => kind.includes('lib')),
    examples: member.targets.filter((target) => target.kind.includes('example') && !target['required-features']).map(({ name }) => name),
  }));
}

/**
 * The groups that the test jobs take, each a list of folders. A crate goes to the group with the longest folder that
 * holds it, and one that no folder holds goes to the last group. So a new crate is always in exactly one.
 *
 * Two, because more win little: nearly every crate needs the same ones below it, and each job compiles those anew. By the
 * seconds of the compiler the two are about equal.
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

/** Plays the recordings of all crates. The other group has more tests. */
export const PLAYS_RECORDINGS = 'screens';

/** The crates of each group. */
export const groupsOf = (crates) => Object.keys(GROUPS).map((group) => cratesIn(group, crates));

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

/** `--keep-going`, so one crate that does not compile hides no other. */
export function testSteps(those) {
  if (those.length === 0) throw new Error('There is no crate to test');
  const names = chosen(those);
  // The examples of a screen crate are pages, and all of them would be written to the same file.
  const examples = those.filter(({ drawsScreens }) => !drawsScreens).flatMap((crate) => crate.examples);
  const hasApp = those.some(({ name }) => name === APP);
  return [
    cargo('compile', ['build', ...names, '--tests', '--keep-going'], { stopsTheRest: true }),
    ...(examples.length > 0 ? [cargo('examples a test may start', ['build', ...names, ...examples.flatMap((name) => ['--example', name])])] : []),
    cargo('tests', ['test', ...names, '--tests', '--no-fail-fast']),
    ...(those.some(({ hasLibrary }) => hasLibrary) ? [cargo('tests in the docs', ['test', ...names, '--doc', '--no-fail-fast'])] : []),
    ...(hasApp ? [cargo('tests of the app with its tools for developers', ['test', ...WITH_TOOLS, '--tests', '--no-fail-fast'])] : []),
  ];
}

/** `those` are all crates, or the ones a change can break. */
export function clippySteps(crates, those = crates) {
  const screens = those.filter(({ drawsScreens }) => drawsScreens);
  const inPage = those.filter(({ drawsScreens, runsInPage }) => drawsScreens || runsInPage);
  const hasApp = those.some(({ name }) => name === APP);
  return [
    cargo('clippy', ['clippy', ...(those === crates ? ['--workspace'] : chosen(those)), '--all-targets', '--keep-going', ...DENY]),
    ...(hasApp ? [cargo('clippy for the app with its tools for developers', ['clippy', ...WITH_TOOLS, '--all-targets', ...DENY])] : []),
    ...(inPage.length > 0 ? [cargo('clippy for the page', ['clippy', ...chosen(inPage), '--target', PAGE, '--keep-going', ...DENY])] : []),
    ...(screens.length > 0 ? [cargo('clippy for the example pages', ['clippy', ...chosen(screens), '--target', PAGE, '--examples', '--keep-going', ...DENY])] : []),
    ...(hasApp ? [cargo('clippy for the page with its tools for developers', ['clippy', ...WITH_TOOLS, '--target', PAGE, ...DENY])] : []),
  ];
}

/** Clippy for a few crates. The whole of it looks at the page too. */
export const clippyOf = (those) => [cargo('clippy', ['clippy', ...chosen(those), '--all-targets', '--keep-going', ...DENY])];

/** Some tests write commits in a folder of their own. A fresh computer has no name for them, and Git refuses to make one up. */
const COMMITTER = { GIT_AUTHOR_NAME: 'Dev', GIT_AUTHOR_EMAIL: 'dev@example.com', GIT_COMMITTER_NAME: 'Dev', GIT_COMMITTER_EMAIL: 'dev@example.com' };

/** What needs no build of the crates. `unitTests` are the names of the files in tests/unit. */
export function checkSteps(crates, unitTests) {
  const wanted = [...REPO_TESTS, ...WORKFLOW_TESTS];
  const tests = unitTests.filter((file) => file.endsWith('.test.ts') && wanted.some((name) => file.startsWith(name)));
  return [
    node('no test that runs here starts or ends a process', ['scripts/port-safety.mjs']),
    ...formatCommands(crates.map(({ name }) => name), { check: true }).map(({ label, args }) => cargo(label, args)),
    node('one set of features for each library', ['scripts/port-check-features.mjs']),
    node('licenses', ['scripts/port-licenses.mjs']),
    node('coverage claims', ['scripts/port-coverage.mjs', '--check']),
    node('the pages of docs/ name what is there', ['scripts/port-docs.mjs']),
    // A checkout on GitHub has no branch called main, only the one of the server.
    node('each row of the plan has its test', ['scripts/port-tests-plan.mjs', 'check', 'origin/main']),
    node('unit tests of the scripts, rules, docs and workflows', [
      'node_modules/vitest/vitest.mjs', 'run', ...tests.map((file) => `tests/unit/${file}`), '--testTimeout=60000', '--reporter=dot',
    ], { environment: COMMITTER }),
  ];
}
