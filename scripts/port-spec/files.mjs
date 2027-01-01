/** Which test files a run plays, where they are, and which cases it leaves out. */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { isDevelopmentPage } from './build-page.mjs';
import { casesIn, isRust, partsOf, RUST_FOLDERS, RUST_PROGRAM, tierOf } from './rust-screens.mjs';

/**
 * Where the files of each kind are. In the rig, its lists and its results a file is `ui/<name>` or `e2e/<name>`, and
 * only these functions know its folder. One in Rust ends on `.rs`, and lies in `crates/port-tools/screen-tests/`.
 */
export const FOLDERS = { ui: 'tests/app/screens', e2e: 'tests/app/end-to-end' };
const TIERS = Object.keys(FOLDERS);

/** The file of a spec, from the root of the repository. */
export function fileOf(spec) {
  const [tier, name] = spec.split('/');
  if (isRust(spec)) return `${RUST_FOLDERS[tier]}/${name}`;
  return `${FOLDERS[tier]}/${name}`;
}

/** The spec a file on the disk is. */
export function specOf(file) {
  const folder = path.basename(path.dirname(file));
  const folders = isRust(file) ? RUST_FOLDERS : FOLDERS;
  const tier = TIERS.find((one) => path.posix.basename(folders[one]) === folder);
  if (!tier) throw new Error(`${file} is in no folder of the tests of the app`);
  return `${tier}/${path.basename(file)}`;
}

/** Every spec of the two tiers. */
export function allSpecs(root) {
  const inFolder = (tier, folder, ending) => fs.readdirSync(path.join(root, folder))
    .filter((name) => name.endsWith(ending))
    .sort()
    .map((name) => `${tier}/${name}`);
  return [
    ...TIERS.flatMap((tier) => inFolder(tier, RUST_FOLDERS[tier], '.rs')),
    ...TIERS.flatMap((tier) => inFolder(tier, FOLDERS[tier], '.spec.ts')),
  ];
}

/** A file for what 0.74.0 does not have, such as the window that waits for the core. Its name ends on `.rust.spec.ts` or `_rust_only.rs`, and `--original` passes over it. */
export const isRustOnly = (spec) => spec.endsWith('.rust.spec.ts') || spec.endsWith('_rust_only.rs');

/** These play the page that shows an agent's canvases, which is a program of its own and no part of the app's page. */
export const CANVAS_SPECS = ['ui/artifact-viewer-page.spec.ts', 'ui/artifact_viewer_page_rust_only.rs', 'ui/artifact_viewer_board_tab_rust_only.rs', 'ui/artifact_viewer_live_board_rust_only.rs'];

/** What the specs of a folder load beside themselves: its helpers and the stand-in core. A change of one is played again. */
export function helpersOf(root, tier) {
  return fs.readdirSync(path.join(root, FOLDERS[tier]), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && !entry.name.endsWith('.spec.ts'))
    .map((entry) => path.join(entry.parentPath, entry.name))
    .sort();
}

export function readGroups(root) {
  const groups = JSON.parse(fs.readFileSync(path.join(root, 'tests', 'app', 'checks.json'), 'utf8'));
  return new Map(Object.entries(groups)
    .map(([name, { specs }]) => [name, (specs ?? []).map((spec) => spec.replace(/^tests\//, ''))]));
}

/**
 * The specs a word of the command line names: a group, `screens`, `end-to-end`, or a file with or without its folder and ending.
 * With the ending `.rs` it is the file in Rust alone, also while its old one is still there.
 */
export function specsNamed(word, { specs, groups }) {
  const tier = TIERS.find((one) => word === one || word === path.posix.basename(FOLDERS[one]));
  if (tier) return specs.filter((spec) => spec.startsWith(`${tier}/`));
  const group = groups.get(word);
  if (group) {
    if (group.length === 0) throw new Error(`${word} has no specs`);
    return group;
  }
  // A file keeps its name when it moves to Rust, but for the hyphens, which a module cannot have.
  // One for the port alone says so with another ending.
  const plain = (name) => name.replace(/(\.spec)?(\.ts)?$|\.rs$/, '').replace(/\.rust$/, '_rust_only').replaceAll('-', '_');
  const file = word.replaceAll('\\', '/');
  const wanted = plain(file.includes(`${RUST_PROGRAM}/`)
    ? specOf(file)
    : file.replace(/^(.*\/)?tests\//, '').replace(/^app\/screens\//, 'ui/').replace(/^app\/end-to-end\//, 'e2e/'));
  const found = specs.filter((spec) => {
    const name = plain(spec);
    return (name === wanted || name.endsWith(`/${wanted}`)) && (isRust(spec) || !file.endsWith('.rs'));
  });
  if (found.length === 0) throw new Error(`There is no group and no spec with the name ${word}`);
  return found;
}

/** The test ids a text holds. */
function testIds(text) {
  return [...text.matchAll(/data-testid(?:\^|\*|\$)?(?:=|": )\\?["']([\w:.-]{4,})/g)].map((match) => match[1]);
}

/**
 * The specs that look at something the changed Rust files draw, or that those files name. It finds what to play
 * first, and it is no proof that the rest still passes.
 */
export function specsForTexts(texts, { specs, read }) {
  const all = texts.join('\n');
  const ids = new Set(testIds(all));
  return specs.filter((spec) => {
    if (all.includes(path.posix.basename(spec))) return true;
    const text = read(spec);
    return testIds(text).some((id) => ids.has(id))
      || [...text.matchAll(/(?:getByTestId\('|get_by_test_id\(")([\w:.-]+)['"]\)/g)].some((match) => ids.has(match[1]));
  });
}

/** The text of a spec, and for one in Rust that of its parts too. */
export function textOf(root, spec) {
  const files = isRust(spec) ? partsOf(root, path.posix.basename(spec, '.rs'), RUST_FOLDERS[tierOf(spec)]) : [fileOf(spec)];
  return files.map((file) => fs.readFileSync(path.join(root, file), 'utf8')).join('\n');
}

export function changedSpecs(root, specs) {
  const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const base = git('merge-base', 'main', 'HEAD').trim();
  const changed = [
    ...git('diff', '--name-only', '--no-renames', '-z', base).split('\0'),
    ...git('ls-files', '--others', '--exclude-standard', '-z').split('\0'),
  ];
  const texts = [...new Set(changed)]
    .filter((file) => /^crates\/(?:[^/]+\/)+src\/.*\.rs$/.test(file) && fs.existsSync(path.join(root, file)))
    .map((file) => fs.readFileSync(path.join(root, file), 'utf8'));
  return specsForTexts(texts, { specs, read: (spec) => textOf(root, spec) });
}

/** The cases of a file in Rust, by the names in its list. */
export function rustCases(root, spec) {
  return casesIn(fs.readFileSync(path.join(root, fileOf(spec)), 'utf8'));
}

/**
 * The cases nobody plays against the port, each with its reason and with how its behavior is proven instead.
 * `case` is the whole name, or `*` for every case of the file.
 *
 * `"page": "ship"` is for a case that only the page of the app that ships cannot play, because it asks for what a build
 * for developers has. The original's own spec page is such a build. On a development page the case counts like any other.
 */
export function readLeftOut(root, environment = process.env) {
  const all = JSON.parse(fs.readFileSync(path.join(root, 'tests', 'app', 'specs-left-out.json'), 'utf8'));
  return isDevelopmentPage(environment) ? all.filter((entry) => entry.page !== 'ship') : all;
}

export function leftOutEntry(leftOut, spec, name) {
  return leftOut.find((entry) => entry.file === spec && (entry.case === '*' || entry.case === name));
}

/** What is wrong with the list. `casesOf` gives the names of a file's cases, or `null` for a file that is not there. */
export function leftOutProblems(leftOut, casesOf) {
  const problems = [];
  const seen = new Set();
  for (const entry of leftOut) {
    const label = `${entry.file}: ${entry.case}`;
    if (entry.page !== undefined && entry.page !== 'ship') problems.push(`${label} names a page nobody builds`);
    for (const part of ['file', 'case', 'reason', 'proof']) {
      if (typeof entry[part] !== 'string' || entry[part].trim() === '') problems.push(`${label} has no ${part}`);
    }
    if (/^(it )?(fails|failed|failing|flaky)\.?$/i.test((entry.reason ?? '').trim())) {
      problems.push(`${label}: that it fails is no reason`);
    }
    if (seen.has(label)) problems.push(`${label} stands there twice`);
    seen.add(label);
    const cases = casesOf(entry.file);
    if (cases === null) problems.push(`${entry.file} does not exist`);
    else if (entry.case !== '*' && !cases.includes(entry.case)) problems.push(`${label} is no case of that file`);
  }
  return problems;
}
