import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { affectedBy, changesALibrary, closest, cratesWith, owedAfter, toCountAgain } from '../../scripts/port-check-base.mjs';

const members = new Map([
  ['types', { folder: 'crates/types', dependsOn: [] }],
  ['core', { folder: 'crates/core', dependsOn: ['types'] }],
  ['core-tools', { folder: 'crates/core-tools', dependsOn: [] }],
  ['app', { folder: 'crates/app', dependsOn: ['core', 'core-tools'] }],
]);

describe('what the check looks at', () => {
  it('takes the changed crates and all that are built from them', () => {
    expect([...affectedBy({ changed: ['crates/core/src/lib.rs', 'docs/notes.md'], members })]).toEqual(['core', 'app']);
    expect([...affectedBy({ changed: ['docs/notes.md'], members })]).toEqual([]);
    expect(affectedBy({ changed: [], members, everything: true }).size).toBe(members.size);
  });

  it('takes the changed crates alone when the pull request checks the ones built from them', () => {
    const ofBranch = ['crates/types/src/lib.rs', 'crates/core/src/lib.rs'];
    const own = cratesWith(ofBranch, members);
    expect([...affectedBy({ changed: ofBranch, members, own })]).toEqual(['types', 'core']);
    expect([...affectedBy({ changed: ofBranch, members })]).toEqual(['types', 'core', 'app']);
    expect([...affectedBy({ changed: ['Cargo.toml'], members, everything: true, own })]).toEqual(['types', 'core']);
  });

  it('takes a crate of the branch again when one it is built from changed since the last pass', () => {
    const own = new Set(['types', 'core']);
    expect([...affectedBy({ changed: ['crates/types/src/lib.rs'], members, own })]).toEqual(['types', 'core']);
    // The same after a rebase that brought a new `types` for a branch that changed only `core`.
    expect([...affectedBy({ changed: ['crates/types/src/lib.rs'], members, own: new Set(['core']) })]).toEqual(['core']);
    expect([...affectedBy({ changed: ['crates/core-tools/src/lib.rs'], members, own: new Set(['core']) })]).toEqual([]);
  });

  it('takes a crate whose tests failed last time, also one that the branch did not change', () => {
    const own = new Set(['core']);
    expect([...affectedBy({ changed: ['crates/core/src/lib.rs'], members, own, owed: ['app', 'licenses'] })]).toEqual(['core', 'app']);
  });

  it('compares with the state that leaves fewer crates, and with main when both leave as many', () => {
    const main = { good: 'main', affected: new Set(['core', 'app']) };
    const last = { good: 'last', affected: new Set(['app']) };
    expect(closest([main, last]).good).toBe('last');
    expect(closest([last, main]).good).toBe('last');
    expect(closest([main, { ...last, affected: main.affected }]).good).toBe('main');
  });
});

describe('what a failed check still owes', () => {
  const line = (rerun: string): string => `error: test failed, to rerun pass \`${rerun}\`\n`;
  const failed = (...reruns: string[]): string => `test result: FAILED. 248 passed; 1 failed\n\n${reruns.map(line).join('')}error: ${reruns.length} target${reruns.length > 1 ? 's' : ''} failed:\n${reruns.map((one) => `    \`${one}\`\n`).join('')}`;

  it('is the crates whose tests failed, when nothing else did', () => {
    expect(owedAfter([{ isTests: true, text: failed('-p app --bin app') }])).toEqual(['app']);
    expect(owedAfter([{ isTests: true, text: failed('-p app --bin app', '-p app --test window', '-p core --lib') }])).toEqual(['app', 'core']);
    expect(owedAfter([{ isTests: true, text: failed('-p app --bin app').replaceAll('\n', '\r\n') }])).toEqual(['app']);
  });

  it('keeps the crates when a step failed that says nothing about one', () => {
    const scripts = { label: 'unit tests of the scripts', isTests: false, runsAgain: true, text: ' FAIL  one.test.ts' };
    expect(owedAfter([scripts])).toEqual(['unit tests of the scripts']);
    expect(owedAfter([scripts, { label: 'tests', isTests: true, text: failed('-p app --bin app') }])).toEqual(['unit tests of the scripts', 'app']);
    expect(owedAfter([scripts, { label: 'type check', isTests: false, text: 'error[E0308]' }])).toBeUndefined();
  });

  it('keeps the crates when a behavior has no test or no test runs a new line', () => {
    const rows = { label: 'each row of the plan has its test', isTests: false, runsAgain: true, text: 'a row without a test' };
    const lines = { label: 'each new line is run by a test', isTests: false, runsAgain: true, text: 'port-lines: no test runs crates/core/src/lib.rs: read: 4' };
    expect(owedAfter([rows, lines])).toEqual([rows.label, lines.label]);
  });

  it('is the crates that failed while their lines were counted', () => {
    const text = `${failed('-p app --bin app')}== tests with counters: FAILED in 993 s\n== kept in dist/port-lines/win32.json: 900 files, from 23 programs\n`;
    expect(owedAfter([{ label: 'tests with counters, 2 crates with new lines', isTests: true, text }])).toEqual(['app']);
    const notBuilt = 'error: could not compile `app`\nport-lines: the tests do not compile. The reason is above\n';
    expect(owedAfter([{ label: 'tests with counters, 2 crates with new lines', isTests: true, text: notBuilt }])).toBeUndefined();
  });

  it('is everything when another step failed, the tests did not compile, or the list cannot be read', () => {
    expect(owedAfter([])).toBeUndefined();
    expect(owedAfter([{ isTests: true, text: failed('-p app --bin app') }, { isTests: false, text: failed('-p core --doc') }])).toBeUndefined();
    expect(owedAfter([{ isTests: true, text: 'error[E0308]: mismatched types\nerror: could not compile `app` (lib test)\n' }])).toBeUndefined();
    expect(owedAfter([{ isTests: true, text: 'error: 2 targets failed:\n    `-p app --bin app`\n' }])).toBeUndefined();
  });
});

describe('lines that no test ran yet', () => {
  const open = 'port-lines: no test runs crates/core/src/lib.rs: read: 4\n';

  it('are looked for in their own crate again and in the crates that use it', () => {
    expect(toCountAgain({ open, members, counted: [] })).toEqual(['core', 'app']);
  });

  it('are not looked for twice in one check, nor in a crate with a longer name', () => {
    expect(toCountAgain({ open, members, counted: ['core'] })).toEqual(['app']);
    expect(toCountAgain({ open: open.replace('core', 'core-tools'), members, counted: [] })).toEqual(['core-tools', 'app']);
    expect(toCountAgain({ open: '', members, counted: [] })).toEqual([]);
  });
});

describe('a change of the lock file', () => {
  const library = (name: string, version: string): string => `[[package]]\nname = "${name}"\nversion = "${version}"\nsource = "registry+index"\n\n`;
  const own = (...uses: string[]): string => `[[package]]\nname = "app"\nversion = "0.74.0"\ndependencies = [${uses.map((name) => `"${name}"`).join()}]\n\n`;
  const lock = library('serde', '1.0.0') + own('serde');

  it('reaches the other crates only when a library they may use changed', () => {
    expect(changesALibrary(lock, library('serde', '1.0.0') + library('url', '2.0.0') + own('serde', 'url'))).toBe(false);
    expect(changesALibrary(lock, lock.replaceAll('\n', '\r\n'))).toBe(false);
    expect(changesALibrary(lock, library('serde', '1.0.1') + own('serde'))).toBe(true);
    expect(changesALibrary(lock, own())).toBe(true);
    expect(changesALibrary(lock, lock.replace('source = "registry+index"\n', 'source = "registry+index"\ndependencies = [\n "url",\n]\n'))).toBe(true);
  });
});

// A review rests on it, and the script runs as soon as it is loaded. So its text is read.
describe('the short check of a review', () => {
  const script = fs.readFileSync(path.resolve(__dirname, '../../scripts/port-check.mjs'), 'utf8').replaceAll('\r\n', '\n');
  const END = "verdict(failures.length > 0 ? 'failed' : 'the short steps passed');";
  const [before, after] = script.split(END);

  it('plays the recordings, and ends before anything is remembered as a pass', () => {
    expect(after).toContain('rememberPass(root');
    expect(before).not.toContain('rememberPass(');
    expect(before).toMatch(/if \(onlyShort\) \{\n {2}playRecordings\(\);\n {2}others\(\);\n {2}explain\(\);\n {2}$/);
  });

  it('compiles no crate of the app', () => {
    const [open, guarded] = before.split('if (affected.size > 0 && !onlyShort) {\n');
    const rest = guarded.slice(guarded.indexOf('\n}\n'));
    const compiles = /'(?:clippy|build|test|check)', \.\.\./;
    expect(guarded).toMatch(compiles);
    expect(open + rest).not.toMatch(compiles);
  });
});
