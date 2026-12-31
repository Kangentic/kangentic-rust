import { describe, it, expect } from 'vitest';
import { JOBS as ALL_JOBS, lastGreen, planOf, readsOutside, wholeRun, withoutOwnLock } from '../../scripts/port-ci/plan.mjs';
import { macosSteps } from '../../scripts/port-ci/macos.mjs';
import { cratesOf } from '../../scripts/port-ci/steps.mjs';
import { closest } from '../../scripts/port-check-base.mjs';

// Which jobs of rust-ci.yml a pull request plays. A mistake here lets an untested change reach `main`. Tier: Unit.

/** What a change of code plays. A Mac compiles only when a changed file has code of its own for it. */
const JOBS = ALL_JOBS.filter((job) => job !== 'macos-check');

interface Dependency { name: string; path?: string; kind?: string; target?: string }
const on = (name: string, more: Partial<Dependency> = {}): Dependency => ({ name: `kangentic-${name}`, path: '/x', ...more });
const member = (name: string, folder: string, dependencies: Dependency[] = []) => ({ name: `kangentic-${name}`, manifest_path: `/work/${folder}/Cargo.toml`, dependencies, targets: [{ kind: ['lib'], name }] });

/** An app whose page is made of `board` and whose program is made of `git`, and what scripts and tests have beside it. */
const crates = cratesOf([
  member('app', 'crates/app', [on('board'), on('git', { target: 'cfg(not(target_family = "wasm"))' }), on('fixtures', { kind: 'dev' })]),
  member('board', 'crates/renderer/board', [on('types')]),
  member('git', 'crates/main/git', [on('types'), on('fixtures', { kind: 'dev' })]),
  member('jira', 'crates/main/jira', [on('types')]),
  member('gitlab', 'crates/main/gitlab', [on('types')]),
  member('registry', 'crates/main/registry', [on('jira'), on('gitlab')]),
  member('types', 'crates/shared/types'),
  member('fixtures', 'crates/tools/fixtures'),
  member('page', 'crates/tools/page', [on('app')]),
  member('host', 'crates/main/host', [on('types')]),
], '/work');

const sources: Record<string, string> = {
  'crates/app/tests/rules.rs': 'fn crates() -> PathBuf {\n    Path::new(env!("CARGO_MANIFEST_DIR"))\n        .join("..")\n}',
  'crates/app/src/live.rs': 'let workspace = include_str!("../../../Cargo.toml");',
  'crates/main/gitlab/src/lib.rs': '#[path = "../../jira/tests/client.rs"]\nmod client;',
  'crates/main/git/src/lib.rs': 'assert!(climbs(".."));\nlet other = "../../jira";\nlet none = include_str!("../gone.txt");',
  'crates/renderer/board/src/notes.rs': 'const NOTES: &str = include_str!("../../../../NOTES.md");',
  'crates/main/host/src/main.rs': '#[cfg(target_os = "macos")]\nmod mac;',
  'crates/main/gitlab/src/other.rs': 'if cfg!(not(windows)) {}',
  'crates/main/registry/src/lib.rs': '#[cfg(all(unix, not(test)))]\nmod posix;',
  'crates/renderer/board/src/window.rs': '#[cfg(webkit)]\nfn watch() {}',
  'crates/renderer/board/src/pages.rs': '#[cfg(any(own_browser, test))]\nmod in_chromium;',
  'crates/main/jira/src/lib.rs': '// It says macos and unix, and has no code for either.',
  'crates/main/git/fixtures/record.ts': "import { answers } from '../../jira/fixtures/answers';",
};
const files = [...Object.keys(sources), 'crates/main/jira/tests/client.rs', 'crates/main/jira/fixtures/answers.ts', 'Cargo.toml', 'NOTES.md', 'docs/index.md', 'README.md'];
const reads = readsOutside({ files, crates, read: (file: string) => sources[file] ?? '' });
const plan = (...changed: string[]) => planOf({ changed, crates, reads, read: (file: string) => sources[file] ?? '' });
const names = (affected: Set<string>): string[] => [...affected].map((name) => name.replace('kangentic-', '')).sort();

describe('what a crate reads outside itself', () => {
  it('is found in the paths of its source', () => {
    expect([...reads.get('kangentic-gitlab')!.crates]).toEqual(['kangentic-jira']);
    expect([...reads.get('kangentic-app')!.files]).toEqual(['Cargo.toml']);
    expect([...reads.get('kangentic-board')!.files]).toEqual(['NOTES.md']);
  });

  it('is a folder only when a path starts at the crate itself', () => {
    expect(reads.get('kangentic-app')!.readsFolder).toBe(true);
    expect(reads.get('kangentic-git')!.readsFolder).toBe(false);
  });
});

describe('what a pull request plays', () => {
  it('is the small checks when only documents changed', () => {
    expect(plan('docs/index.md', 'README.md', '.claude/rules/new.md')).toMatchObject({ answer: 'documents', jobs: ['checks'] });
    expect(plan()).toMatchObject({ answer: 'documents' });
  });

  it('is everything when a document is compiled in, or lies where code does', () => {
    expect(plan('NOTES.md').answer).toBe('everything');
    expect(plan('tests/fixtures/sample.md').answer).toBe('everything');
    expect(plan('crates/main/git/tests/sample.md').answer).toBe('crates');
  });

  it.each(['Cargo.lock', 'Cargo.toml', '.github/workflows/rust-ci.yml', 'scripts/port-ci/plan.mjs', 'tests/app/screens/board.spec.ts', 'crates/gone/src/lib.rs', 'a-new-kind.xyz'])('is everything when %s changed', (file) => {
    const all = plan(file, 'docs/index.md', 'crates/main/git/src/lib.rs');
    expect(all).toMatchObject({ answer: 'everything', crates: [] });
    expect(all.jobs.filter((job) => job !== 'macos-check')).toEqual(JOBS);
    expect(all.affected.size).toBe(crates.length);
  });

  it('is the changed crate and all that is built from it', () => {
    const git = plan('crates/main/git/src/lib.rs', 'docs/index.md');
    expect(names(git.affected)).toEqual(['app', 'git', 'page']);
    expect(git.jobs).toEqual(['checks', 'lint', 'unit-tests-linux', 'unit-tests-windows', 'new-lines', 'build-app', 'build-app-pages', 'build-ui-tests', 'agent-tests', 'e2e-tests']);
  });

  it('plays the screens when the page is built from it', () => {
    expect(plan('crates/renderer/board/src/lib.rs').jobs).toEqual(expect.arrayContaining(['build-ui-page', 'build-ui-tests', 'build-app-pages', 'ui-tests']));
    expect(plan('crates/shared/types/src/lib.rs').jobs).toEqual(expect.arrayContaining(JOBS));
  });

  it('plays the screens when only a test of them in Rust changed', () => {
    const own = [...crates, member('screen-tests', 'crates/tools/screen-tests')];
    const { jobs } = planOf({ changed: ['crates/tools/screen-tests/tests/screens/toast.rs'], crates: own, reads: readsOutside({ files, crates: own, read: (file: string) => sources[file] ?? '' }) });
    expect(jobs).toEqual(expect.arrayContaining(['build-ui-page', 'build-ui-tests', 'ui-tests']));
  });

  it('plays the screens when the engine that plays them changed, and nothing of the app', () => {
    const own = [...crates, ...cratesOf([
      member('browser-page', 'crates/libraries/browser-page'),
      member('screen-tests', 'crates/tools/screen-tests', [on('browser-page', { kind: 'dev' })]),
    ], '/work')];
    const { jobs } = planOf({ changed: ['crates/libraries/browser-page/src/page.rs'], crates: own, reads: readsOutside({ files, crates: own, read: (file: string) => sources[file] ?? '' }) });
    expect(jobs).toEqual(expect.arrayContaining(['build-ui-page', 'build-ui-tests', 'ui-tests']));
    expect(jobs).not.toContain('e2e-tests');
  });

  it('takes in a crate that reads a file of the changed one, and the tests that walk all of them', () => {
    const jira = plan('crates/main/jira/tests/client.rs');
    expect(names(jira.affected)).toEqual(['app', 'git', 'gitlab', 'jira', 'page', 'registry']);
  });

  it('plays all levels for a crate that a script starts, because Cargo does not say which', () => {
    expect(plan('crates/main/host/src/main.rs').jobs).toEqual(expect.arrayContaining(JOBS));
    expect(plan('crates/tools/page/src/main.rs').jobs).toEqual(expect.arrayContaining(JOBS));
  });

  it('is everything outside a pull request', () => {
    expect(wholeRun('workflow_dispatch')).toMatchObject({ answer: 'everything', jobs: ALL_JOBS });
  });

  it('leaves out the new lines on main, which would be compared with itself', () => {
    for (const event of ['push', 'schedule']) expect(wholeRun(event), event).toMatchObject({ answer: 'everything', jobs: ALL_JOBS.filter((job) => job !== 'new-lines') });
  });

  it('compiles for macOS only when a changed file has code for it, or makes that job', () => {
    const asks = (...changed: string[]) => plan(...changed).jobs.includes('macos-check');
    for (const file of ['crates/main/host/src/main.rs', 'crates/main/registry/src/lib.rs', 'Cargo.lock', '.github/workflows/rust-ci.yml', '.github/actions/rust-setup/action.yml', 'scripts/port-ci/macos.mjs', 'crates/main/gitlab/src/other.rs', 'crates/renderer/board/src/window.rs', 'crates/renderer/board/src/pages.rs']) expect(asks(file), file).toBe(true);
    // The last one is gone, so nobody can read it.
    for (const file of ['crates/main/jira/src/lib.rs', 'crates/main/git/src/lib.rs', 'scripts/port-ci/plan.mjs', 'docs/index.md', 'crates/main/git/src/gone.rs']) expect(asks(file), file).toBe(false);
  });

  it('compiles for macOS once, and the app as a package has it whenever it is among the crates', () => {
    const isPackaged = (crateNames: string[]) => macosSteps(crateNames).map(({ args }) => args.join(' ').includes('--features kangentic-app/chromium-in-app,'));
    expect(isPackaged([])).toEqual([true]);
    expect(isPackaged(['kangentic-git', 'kangentic-app'])).toEqual([true]);
    expect(isPackaged(['kangentic-git'])).toEqual([false]);
  });

  it('counts the list of libraries only when a library in it moved', () => {
    const library = (version: string) => `[[package]]\nname = "serde"\nversion = "${version}"\nsource = "registry"\n\n`;
    const own = (...names: string[]) => `[[package]]\nname = "kangentic-git"\nversion = "0.1.0"\ndependencies = [${names.map((name) => `"${name}"`).join(', ')}]\n\n`;
    const left = (before: string, now: string) => withoutOwnLock(['Cargo.lock', 'crates/main/git/Cargo.toml'], (when: string) => (when === 'now' ? now : before));
    expect(left(library('1.0.0') + own(), library('1.0.0') + own('serde'))).toEqual(['crates/main/git/Cargo.toml']);
    expect(left(library('1.0.0') + own(), library('1.0.1') + own())).toContain('Cargo.lock');
    expect(left(own(), library('1.0.0') + own('serde'))).toContain('Cargo.lock');
    expect(left(library('1.0.0') + own('serde'), own())).toContain('Cargo.lock');
    // Both versions stay, and a library goes from one to the other.
    const user = (version: string) => `${library('1.0.0')}${library('2.0.0')}[[package]]\nname = "url"\nversion = "1.0.0"\nsource = "registry"\ndependencies = [\n "serde ${version}",\n]\n\n`;
    expect(left(user('1.0.0') + own(), user('2.0.0') + own())).toContain('Cargo.lock');
  });

  it('counts the list of libraries when it changed alone, because nothing else says what moved', () => {
    expect(withoutOwnLock(['Cargo.lock', 'docs/index.md'], () => '')).toContain('Cargo.lock');
    expect(withoutOwnLock(['docs/index.md'], () => { throw new Error('nobody asks'); })).toEqual(['docs/index.md']);
  });

  it('names at least one crate, because no name means all of them', () => {
    for (const { folder } of crates) expect(plan(`${folder}/src/lib.rs`).crates.length, folder).toBeGreaterThan(0);
  });

  it('is what leaves less, compared with main and with its own last green check', () => {
    const everything = plan('Cargo.lock');
    const little = plan('crates/main/git/src/lib.rs');
    expect(closest([everything, little])).toBe(little);
    expect(closest([little, plan('docs/index.md')]).answer).toBe('documents');
  });
});

describe('the last green check of a pull request', () => {
  const commit = 'a'.repeat(40);
  const run = (id: number, more = {}) => ({ id, head_branch: 'fix/one', head_repository: { full_name: 'us/repo' }, ...more });
  const asking = (runs: object[], artifacts: Record<number, string[]>) => async (place: string) => (place.includes('/artifacts')
    ? { artifacts: (artifacts[Number(/runs\/(\d+)/.exec(place)![1])] ?? []).map((name) => ({ name })) }
    : { workflow_runs: runs });
  const find = (runs: object[], artifacts: Record<number, string[]>) => lastGreen({ branch: 'fix/one', headRepository: 'us/repo', ask: asking(runs, artifacts) });

  it('is the newest that left its commit', async () => {
    expect(await find([run(3), run(2), run(1)], { 3: ['page'], 2: ['page', `tested-${commit}`], 1: [`tested-${'b'.repeat(40)}`] })).toBe(commit);
    expect(await find([], {})).toBeUndefined();
  });

  it('is never one of another branch or another fork, and never another word', async () => {
    expect(await find([run(1, { head_repository: { full_name: 'other/repo' } }), run(2, { head_branch: 'fix/two' }), run(3, { head_repository: null })], { 1: [`tested-${commit}`], 2: [`tested-${commit}`], 3: [`tested-${commit}`] })).toBeUndefined();
    expect(await find([run(1)], { 1: [`tested-${commit} --upload-pack=x`, 'tested-main'] })).toBeUndefined();
  });
});
