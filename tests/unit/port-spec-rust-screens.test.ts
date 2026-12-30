/**
 * The screen tests written in Rust, as `scripts/port-spec.mjs` sees them. A name that is read wrong is a case that nobody misses
 * when it does not run, and a proof that compares too little lets a test go whose new one checks less.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { chosenSpecs, otherCases, readArguments } from '../../scripts/port-spec.mjs';
import { allSpecs, fileOf, isRustOnly, specOf, specsForTexts, specsNamed } from '../../scripts/port-spec/files.mjs';
import { listCases, openResults } from '../../scripts/port-spec/results.mjs';
import { casesIn, chromiumProgram, isRust, RUST_SCREENS, rustTextKey } from '../../scripts/port-spec/rust-screens.mjs';
import { BREAKS, compareBroken, differentNames, explained, namesInLists, NO_BREAK, pairOf, roundProblems, unnoticedLines } from '../../scripts/port-spec/same-tests.mjs';
import { COPIED } from '../../scripts/port-spec/vm-folder.mjs';

const ROOT = path.resolve(__dirname, '..', '..');

const FILE = `//! A screen.
use crate::runner::File;

pub const FILE: File = File::free(&[
    ("short", short),
    (
        "a group > a name with (brackets, ) and \\"quotes\\", and the option's word",
        long_name,
    ),
]);

fn short() {
    let pair = ("no case", short);
}
`;

describe('screen tests in Rust', () => {
  let folder: string;

  const write = (name: string, text: string) => {
    const file = path.join(folder, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text);
    return file;
  };

  beforeEach(() => {
    folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-spec-rust-'));
  });

  afterEach(() => {
    fs.rmSync(folder, { recursive: true, force: true });
  });

  it('reads the names of the cases from the list, and nothing below it', () => {
    expect(casesIn(FILE)).toEqual(['short', 'a group > a name with (brackets, ) and "quotes", and the option\'s word']);
    expect(casesIn(FILE.replace('free', 'in_order'))).toHaveLength(2);
    expect(casesIn('fn main() {}')).toEqual([]);
  });

  it('reads as many names in each file as its list has functions, and the program has a line for each file', () => {
    const list = fs.readFileSync(path.join(ROOT, RUST_SCREENS, '..', 'screens.rs'), 'utf8').replace(/\s+|,(?=\s*\))/g, '');
    const files = fs.readdirSync(path.join(ROOT, RUST_SCREENS)).filter((name) => name.endsWith('.rs'));
    expect(files.length).toBeGreaterThan(0);
    for (const name of files) {
      const text = fs.readFileSync(path.join(ROOT, RUST_SCREENS, name), 'utf8');
      const rows = /^pub const FILE[\s\S]*?^\]\);/m.exec(text)?.[0].match(/(?:^ {4}\(".*|^ {4}\()$/gm) ?? [];
      expect(casesIn(text), name).toHaveLength(rows.length);
      expect(rows.length, name).toBeGreaterThan(0);
      expect(list).toContain(`("${name.slice(0, -3)}",&${name.slice(0, -3)}::FILE)`);
    }
  });

  it('has a name for each file, and a file for each name', () => {
    expect(fileOf('ui/toast_behavior.rs')).toBe(`${RUST_SCREENS}/toast_behavior.rs`);
    expect(specOf(`${RUST_SCREENS}/toast_behavior.rs`)).toBe('ui/toast_behavior.rs');
    expect(isRust('ui/toast_behavior.rs')).toBe(true);
    expect(isRust('ui/toast-behavior.spec.ts')).toBe(false);
    expect(isRustOnly('ui/toast_behavior_rust_only.rs')).toBe(true);
    expect(isRustOnly('ui/toast_behavior.rs')).toBe(false);
  });

  it('finds the old and the new file by one word, written with either line', () => {
    const specs = ['ui/toast-behavior.spec.ts', 'ui/toast_behavior.rs', 'ui/board-search.spec.ts'];
    for (const word of ['toast-behavior', 'toast_behavior']) expect(specsNamed(word, { specs, groups: new Map() })).toEqual(specs.slice(0, 2));
    expect(pairOf('toast-behavior', { specs, groups: new Map() })).toEqual({ old: specs[0], new: specs[1] });
    expect(() => pairOf('board-search', { specs, groups: new Map() })).toThrow('not one old and one new file');
  });

  it('knows the files on disk, and lists their cases without a build', () => {
    const specs = allSpecs(ROOT).filter(isRust);
    expect(specs).toContain('ui/segmented_control.rs');
    expect(listCases(ROOT, ['ui/segmented_control.rs']).get('ui/segmented_control.rs')).toHaveLength(10);
    expect(COPIED).toContain(RUST_SCREENS);
  });

  it('plays a file again when it, its seed, the base or the engine has changed, and not for another file', () => {
    const own = write(`${RUST_SCREENS}/toast.rs`, FILE);
    write(`${RUST_SCREENS}/board.rs`, FILE);
    write(`${RUST_SCREENS}/seeds/toast.js`, '1');
    write(`${RUST_SCREENS}/../screens.rs`, 'mod toast;');
    write(`${RUST_SCREENS}/../page.rs`, 'one');
    write('vendor/rustwright-core/src/lib.rs', 'one');
    write('vendor/rustwright-core/src/selector/parse.rs', 'one');
    write('crates/libraries/browser-page/src/page.rs', 'one');
    const first = rustTextKey(folder, own);
    write(`${RUST_SCREENS}/board.rs`, 'other');
    write(`${RUST_SCREENS}/../screens.rs`, 'mod toast; mod board;');
    expect(rustTextKey(folder, own)).toBe(first);
    for (const name of [`${RUST_SCREENS}/toast.rs`, `${RUST_SCREENS}/seeds/toast.js`, `${RUST_SCREENS}/../page.rs`, 'vendor/rustwright-core/src/lib.rs', 'vendor/rustwright-core/src/selector/parse.rs', 'crates/libraries/browser-page/src/page.rs']) {
      const before = rustTextKey(folder, own);
      write(name, 'changed');
      expect(rustTextKey(folder, own), name).not.toBe(before);
    }
    expect(rustTextKey(folder, path.join(folder, 'gone.rs'))).toBeNull();
  });

  it('counts a file as played only while its seed is the one it was played with', () => {
    const own = write(`${RUST_SCREENS}/toast.rs`, FILE);
    write(`${RUST_SCREENS}/seeds/toast.js`, '1');
    write(`${RUST_SCREENS}/../page.rs`, 'one');
    write('vendor/rustwright-core/src/lib.rs', 'one');
    write('crates/libraries/browser-page/src/page.rs', 'one');
    const results = openResults(path.join(folder, 'results'));
    write('results/cases.jsonl', `${JSON.stringify({ spec: 'ui/toast.rs', text: rustTextKey(folder, own), cases: [] })}\n`);
    results.reload();
    expect(results.isPlayed(folder, 'ui/toast.rs')).toBe(true);
    write(`${RUST_SCREENS}/seeds/toast.js`, '2');
    expect(results.isPlayed(folder, 'ui/toast.rs')).toBe(false);
  });

  it('stays out of a run in WebKit, which its engine does not speak with', () => {
    const specs = ['ui/board-search.spec.ts', 'ui/toast_behavior.rs'];
    const chosen = (...words: string[]) => chosenSpecs(readArguments(words), { specs, groups: new Map(), changed: () => [] });
    expect(chosen('--all', '--webkit')).toEqual([specs[0]]);
    expect(chosen('--all')).toEqual(specs);
    expect(() => chosen('toast_behavior', '--webkit')).toThrow('Only Chromium plays ui/toast_behavior.rs');
  });

  it('sees that the program is older than a file, by a case that only one of them has', () => {
    const played = [{ name: 'a' }, { name: 'gone' }];
    expect(otherCases(['a', 'new'], played)).toEqual(['new', 'gone']);
    expect(otherCases(['a', 'gone'], played)).toEqual([]);
  });

  it('takes the Chromium that Playwright installed, and says how to get one', () => {
    let answer: string;
    try {
      answer = chromiumProgram(ROOT);
    } catch (error) {
      answer = (error as Error).message;
    }
    expect(answer).toMatch(/chromium_headless_shell|npx playwright install chromium$/);
  });

  it('finds the file that looks for a test id a change has touched', () => {
    const specs = ['ui/toast_behavior.rs'];
    const read = () => 'page.get_by_test_id("toast-close").click();';
    expect(specsForTexts(['rsx! { button { "data-testid": "toast-close" } }'], { specs, read })).toEqual(specs);
    expect(specsForTexts(['rsx! { button { "data-testid": "toast-open" } }'], { specs, read })).toEqual([]);
  });

  describe('the proof that an old file can go', () => {
    const outcome = (name: string, status: string) => ({ name, status });

    it('names a case that only one of them has', () => {
      expect(differentNames(['a', 'b'], ['b', 'c'])).toEqual(['only the old file has: a', 'only the new file has: c']);
      expect(differentNames(['a'], ['a'])).toEqual([]);
    });

    it('takes a difference for explained only on the one page, in the one file and for the one case that was looked at', () => {
      const one = { spec: 'ui/toast_behavior.rs', broken: 'no labels and states', text: 'only the old one fails: opens' };
      const known = [{ ...one, why: 'its clean-up' }, { spec: one.spec, broken: NO_BREAK, text: 'opens', why: 'it reads a color' }];
      expect(Object.keys(BREAKS)).toContain(one.broken);
      expect(Object.keys(BREAKS)).not.toContain(NO_BREAK);
      expect(explained(one, known)).toBe('its clean-up');
      for (const other of [{ spec: 'ui/asana_auth.rs' }, { broken: 'no key arrives' }, { text: one.text.replace('old', 'new') }]) {
        expect(explained({ ...one, ...other }, known)).toBeNull();
      }
      expect(explained({ spec: one.spec, broken: NO_BREAK, text: 'opens' }, known)).toBe('it reads a color');
      expect(explained({ spec: one.spec, broken: NO_BREAK, text: 'closes' }, known)).toBeNull();
    });

    it('takes a round for good only when each case was played, passed, and had a page that still ran', () => {
      const passed = { name: 'a', status: 'passed', errors: [] };
      expect(roundProblems(['a'], [passed])).toEqual([]);
      expect(roundProblems(['a', 'b'], [passed])).toEqual(['not played: b']);
      expect(roundProblems(['a'], undefined)).toEqual(['not played: a']);
      expect(roundProblems(['a'], [{ ...passed, status: 'timedOut', errors: ['too late\nat line 3'] }])).toEqual(['timedOut: a: too late']);
      expect(roundProblems(['a'], [{ ...passed, pageErrors: ['RuntimeError: unreachable\nat x'] }])).toEqual([
        'passed on a page whose program had ended: a: RuntimeError: unreachable',
      ]);
    });

    it('names a case that only one of them fails on a broken page', () => {
      const old = [outcome('a', 'failed'), outcome('b', 'failed'), outcome('c', 'passed')];
      const now = [outcome('a', 'failed'), outcome('b', 'passed'), outcome('c', 'failed')];
      expect(compareBroken(old, now)).toEqual({ differences: ['only the old one fails: b', 'only the new one fails: c'], noticed: ['a'] });
    });

    it('takes a case that Playwright never reached for one that failed', () => {
      expect(compareBroken([outcome('a', 'not-run')], [outcome('a', 'failed')])).toEqual({ differences: [], noticed: ['a'] });
    });

    it('takes a case that ran out of time for one that failed, and one left out for none', () => {
      expect(compareBroken([outcome('a', 'timedOut')], [outcome('a', 'failed')])).toEqual({ differences: [], noticed: ['a'] });
      expect(compareBroken([outcome('a', 'skipped')], [outcome('a', 'passed')])).toEqual({ differences: [], noticed: [] });
    });

    it('lists the cases that no broken page made fail, and says so when there is none', () => {
      const left = new Map([['ui/one.rs', new Set(['a', 'b'])], ['ui/two.rs', new Set<string>()]]);
      expect(unnoticedLines(left, 5)).toEqual(['No break was noticed by ui/one.rs: a', 'No break was noticed by ui/one.rs: b', 'Cases that no break makes fail: 2 of 5']);
      expect(unnoticedLines(new Map([['ui/two.rs', new Set<string>()]]), 3)).toEqual(['Cases that no break makes fail: 0 of 3']);
    });

    it('puts the new name into every list', () => {
      const lists = namesInLists({ old: 'ui/toast-behavior.spec.ts', new: 'ui/toast_behavior.rs' });
      expect(lists).toContainEqual(['tests/app/tests-plan.json', '"tests/app/screens/toast-behavior.spec.ts#', `"${RUST_SCREENS}/toast_behavior.rs#`]);
      expect(lists).toContainEqual(['tests/app/checks.json', '"tests/ui/toast-behavior.spec.ts"', '"tests/ui/toast_behavior.rs"']);
      for (const [name] of lists) expect(fs.existsSync(path.join(ROOT, name)), name).toBe(true);
    });
  });
});
