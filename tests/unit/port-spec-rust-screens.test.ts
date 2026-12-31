/**
 * The screen tests written in Rust, as `scripts/port-spec.mjs` sees them. A name that is read wrong is a case that nobody misses
 * when it does not run, and a proof that compares too little lets a test go whose new one checks less.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { chosenSpecs, otherCases, readArguments } from '../../scripts/port-spec.mjs';
import { breakOf } from '../../scripts/port-spec/page-bridge.mjs';
import { allSpecs, fileOf, isRustOnly, specOf, specsForTexts, specsNamed, textOf } from '../../scripts/port-spec/files.mjs';
import { listCases, openResults } from '../../scripts/port-spec/results.mjs';
import { casesIn, chromiumProgram, isRust, partsOf, RUST_FOLDERS, RUST_PROGRAM, RUST_SCREENS, rustTextKey } from '../../scripts/port-spec/rust-screens.mjs';
import { joined, listLines, pairOf, runProblem, versionsOf, whyItStays, WORKFLOW } from '../../scripts/port-spec/proof.mjs';
import {
  cannotProve, compareBroken, countProblems, COUNTS, differentNames, explained, judge, moveProven, namesInLists, NO_BREAK, readArguments as readProofArguments, renamed, roundProblems,
} from '../../scripts/port-spec/same-tests.mjs';
import { BREAKS } from '../../scripts/port-spec/breaks.mjs';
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
    expect(casesIn('pub const FILE: File = File::free(&[(\n    "one [alone]",\n    alone,\n)]);\n')).toEqual(['one [alone]']);
    expect(casesIn('pub const FILE: File = File::free(&[("short", short)]);\n')).toEqual(['short']);
    expect(casesIn('pub const FILE: File = File::free(&[("in a part", part::inner::short)]);\n')).toEqual(['in a part']);
    expect(casesIn('pub const FILE: File = File::free(&[(\n    "with more",\n    more,\n)])\n.with_tools();\n')).toEqual(['with more']);
    expect(casesIn('fn main() {}')).toEqual([]);
  });

  it.each([
    [RUST_SCREENS, '../screens.rs'],
    [RUST_FOLDERS.e2e, '../files.rs'],
  ])('reads as many names in each file of %s as its list has functions, and the program has a line for each file', (folder, program) => {
    const list = fs.readFileSync(path.join(ROOT, folder, program), 'utf8').replace(/\s+|,(?=\s*\))/g, '');
    const files = fs.readdirSync(path.join(ROOT, folder)).filter((name) => name.endsWith('.rs'));
    expect(files.length).toBeGreaterThan(0);
    for (const name of files) {
      const text = fs.readFileSync(path.join(ROOT, folder, name), 'utf8');
      const rows = /^pub const FILE[\s\S]*?\]\)(?:;|\r?\n\.\w+\(.*\);)$/m.exec(text)?.[0].match(/(?:^ {4}\(".*|^ {4}\(|&\[\(.*)$/gm) ?? [];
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
    for (const word of ['toast_behavior.rs', `${RUST_SCREENS}/toast_behavior.rs`]) expect(specsNamed(word, { specs, groups: new Map() })).toEqual([specs[1]]);
    for (const word of ['toast-behavior', specs[1]]) expect(pairOf(word, { specs, groups: new Map() })).toEqual({ old: specs[0], new: specs[1] });
    const whole = 'e2e/toast_behavior.rs';
    expect(specsNamed(`${RUST_FOLDERS.e2e}/toast_behavior.rs`, { specs: [...specs, whole], groups: new Map() })).toEqual([whole]);
    const own = ['ui/parts-tell-faults.rust.spec.ts', 'ui/parts_tell_faults_rust_only.rs'];
    for (const word of ['parts-tell-faults.rust', 'parts_tell_faults_rust_only', own[1]]) expect(pairOf(word, { specs: own, groups: new Map() })).toEqual({ old: own[0], new: own[1] });
    expect(() => pairOf('board-search', { specs, groups: new Map() })).toThrow('not one old and one new file');
    expect(() => pairOf('toast-behavior', { specs: [specs[1]], groups: new Map() })).toThrow('it has moved already');
  });

  it('knows the files on disk, and lists their cases without a build', () => {
    const specs = allSpecs(ROOT).filter(isRust);
    expect(specs).toContain('ui/segmented_control.rs');
    expect(listCases(ROOT, ['ui/segmented_control.rs']).get('ui/segmented_control.rs')).toHaveLength(10);
    // The folder for a virtual machine lists the files of both tiers too.
    expect(COPIED).toEqual(expect.arrayContaining(Object.values(RUST_FOLDERS)));
  });

  it('plays a file again when it, its seed, the base or the engine has changed, and not for another file', () => {
    const own = write(`${RUST_SCREENS}/toast.rs`, FILE);
    write(`${RUST_SCREENS}/board.rs`, FILE);
    write(`${RUST_SCREENS}/seeds/toast.js`, '1');
    write(`${RUST_SCREENS}/../screens.rs`, 'mod toast;');
    write(`${RUST_SCREENS}/../page.rs`, 'one');
    write(`${RUST_SCREENS}/../layout_change/watch.js`, 'one');
    write(`${RUST_SCREENS}/../demo/main.rs`, 'one');
    write('vendor/rustwright-core/src/lib.rs', 'one');
    write('vendor/rustwright-core/src/selector/parse.rs', 'one');
    write('crates/libraries/browser-page/src/page.rs', 'one');
    const first = rustTextKey(folder, own);
    write(`${RUST_SCREENS}/board.rs`, 'other');
    write(`${RUST_SCREENS}/../screens.rs`, 'mod toast; mod board;');
    write(`${RUST_SCREENS}/../demo/main.rs`, 'other');
    expect(rustTextKey(folder, own)).toBe(first);
    for (const name of [`${RUST_SCREENS}/toast.rs`, `${RUST_SCREENS}/seeds/toast.js`, `${RUST_SCREENS}/../page.rs`, `${RUST_SCREENS}/../layout_change/watch.js`, 'vendor/rustwright-core/src/lib.rs', 'vendor/rustwright-core/src/selector/parse.rs', 'crates/libraries/browser-page/src/page.rs']) {
      const before = rustTextKey(folder, own);
      write(name, 'changed');
      expect(rustTextKey(folder, own), name).not.toBe(before);
    }
    expect(rustTextKey(folder, path.join(folder, 'gone.rs'))).toBeNull();
  });

  it('plays a file again when a text has changed that it or the base takes in from another folder', () => {
    const own = write(`${RUST_SCREENS}/toast.rs`, 'const TOOLS: &str =\n    include_str!("../../fixtures/tools.json");\n');
    write(`${RUST_SCREENS}/../layout.rs`, 'const WATCH: &str = include_str!("layout/watch.js");\n');
    write(`${RUST_SCREENS}/../layout/watch.js`, '1');
    write(`${RUST_SCREENS}/../../fixtures/tools.json`, '[]');
    write(`${RUST_SCREENS}/../../fixtures/other.json`, '[]');
    for (const name of ['../layout/watch.js', '../../fixtures/tools.json']) {
      const before = rustTextKey(folder, own);
      write(`${RUST_SCREENS}/${name}`, 'changed');
      expect(rustTextKey(folder, own), name).not.toBe(before);
    }
    const before = rustTextKey(folder, own);
    write(`${RUST_SCREENS}/../../fixtures/other.json`, 'changed');
    expect(rustTextKey(folder, own)).toBe(before);
  });

  it('knows the parts of a file, and the other files that one of them takes something from', () => {
    const own = write(`${RUST_SCREENS}/toast.rs`, 'mod inner;\n');
    write(`${RUST_SCREENS}/toast/inner.rs`, 'use super::super::board::open;\nuse super::words;\n');
    write(`${RUST_SCREENS}/toast/inner/deep.rs`, '');
    write(`${RUST_SCREENS}/board.rs`, 'use super::{\n    list::{first, second},\n    toast::inner,\n};\n');
    write(`${RUST_SCREENS}/list.rs`, '');
    write(`${RUST_SCREENS}/board/card.rs`, '');
    write(`${RUST_SCREENS}/other.rs`, '');
    write(`${RUST_SCREENS}/seeds/board.js`, '1');
    const parts = partsOf(folder, 'toast');
    expect(parts.toSorted()).toEqual(['board.rs', 'board/card.rs', 'list.rs', 'toast.rs', 'toast/inner.rs', 'toast/inner/deep.rs'].map((name) => `${RUST_SCREENS}/${name}`));
    write(`${RUST_SCREENS}/../page.rs`, 'one');
    for (const name of [...parts, `${RUST_SCREENS}/seeds/board.js`]) {
      const before = rustTextKey(folder, own);
      write(name, `${fs.readFileSync(path.join(folder, name), 'utf8')}// more\n`);
      expect(rustTextKey(folder, own), name).not.toBe(before);
    }
    const before = rustTextKey(folder, own);
    write(`${RUST_SCREENS}/other.rs`, '// more\n');
    expect(rustTextKey(folder, own)).toBe(before);
  });

  it('plays an end to end file again when a helper of its program has changed, and a screen file not', () => {
    const files = RUST_FOLDERS.e2e;
    const program = path.posix.dirname(files);
    const own = write(`${files}/toast.rs`, 'use super::board::open;\n');
    const screen = write(`${RUST_SCREENS}/toast.rs`, FILE);
    write(`${files}/board.rs`, FILE);
    write(`${files}/other.rs`, FILE);
    write(`${program}/files.rs`, 'mod toast;');
    const helpers = [`${program}/sessions.rs`, `${program}/program/port.rs`];
    for (const name of helpers) write(name, 'one');
    for (const name of [...helpers, `${files}/board.rs`]) {
      const [before, ofScreen] = [rustTextKey(folder, own), rustTextKey(folder, screen)];
      write(name, `${fs.readFileSync(path.join(folder, name), 'utf8')}// more\n`);
      expect(rustTextKey(folder, own), name).not.toBe(before);
      expect(rustTextKey(folder, screen), name).toBe(ofScreen);
    }
    const before = rustTextKey(folder, own);
    write(`${program}/files.rs`, 'mod toast; mod other;');
    write(`${files}/other.rs`, 'other');
    expect(rustTextKey(folder, own)).toBe(before);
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
    write(`${RUST_SCREENS}/toast_behavior.rs`, 'mod closing;');
    write(`${RUST_SCREENS}/toast_behavior/closing.rs`, read());
    expect(textOf(folder, specs[0])).toBe(`mod closing;\n${read()}`);
  });

  describe('the proof that an old file can go', () => {
    const outcome = (name: string, status: string) => ({ name, status });

    it('names a case that only one of them has', () => {
      expect(differentNames(['a', 'b'], ['b', 'c'])).toEqual(['only the old file has: a', 'only the new file has: c']);
      expect(differentNames(['a'], ['a'])).toEqual([]);
    });

    it('takes a difference for explained only on the one page, in the one file and for the one case that was looked at', () => {
      const one = { spec: 'ui/toast_behavior.rs', broken: 'a task stays where it is', text: 'only the old one fails: opens' };
      const known = [{ ...one, why: 'its clean-up' }, { spec: one.spec, broken: NO_BREAK, text: 'opens', why: 'it reads a color' }];
      expect(Object.keys(BREAKS)).toContain(one.broken);
      expect(Object.keys(BREAKS)).not.toContain(NO_BREAK);
      expect(explained(one, known)).toBe('its clean-up');
      for (const other of [{ spec: 'ui/asana_auth.rs' }, { broken: 'no push arrives' }, { text: one.text.replace('old', 'new') }]) {
        expect(explained({ ...one, ...other }, known)).toBeNull();
      }
      expect(explained({ spec: one.spec, broken: NO_BREAK, text: 'opens' }, known)).toBe('it reads a color');
      expect(explained({ spec: one.spec, broken: NO_BREAK, text: 'closes' }, known)).toBeNull();
    });

    // A script that does not run takes the app's whole page with it. Then both files fail each case, and look as if they had noticed.
    describe('the broken pages', () => {
      type Members = { name?: string; topic?: string; updates?: Channel };
      type Channel = { onmessage: ((message: string) => void) | null };
      const breaks = BREAKS as Record<string, { page?: string; environment?: Record<string, string> }>;
      const onPages = Object.keys(breaks).filter((name) => breaks[name].page);

      /** A page of the port with the script of one break, as a run hands it over. `reached` has what came through to the core. */
      const brokenPage = (name: string, answers: Record<string, string> = {}, more = {}) => {
        const reached: string[] = [];
        const core = {
          invoke: (command: string, members: Members = {}): Promise<unknown> => {
            reached.push(members.name ?? command);
            return Promise.resolve(answers[members.name ?? command] ?? 'answered');
          },
        };
        const window = { __TAURI__: { core }, ...more };
        class Canvas {}
        class OffscreenCanvas {}
        const file = write('break.js', breaks[name].page!);
        vm.runInNewContext(breakOf({ PORT_SPEC_BREAK: file }), { window, CanvasRenderingContext2D: Canvas, OffscreenCanvasRenderingContext2D: OffscreenCanvas });
        const ask = (message: string) => core.invoke('core_request', { name: message });
        return { core, ask, reached, window, canvases: [new Canvas(), new OffscreenCanvas()] as { font?: string }[] };
      };

      /** A channel of the page, and what its listener has heard after these messages. */
      const listener = () => {
        const heard: string[] = [];
        const channel: Channel = { onmessage: (message) => heard.push(message) };
        return { channel, heard, send: (...messages: string[]) => messages.forEach((message) => channel.onmessage?.(message)) };
      };

      it.each(onPages)('lets all else through to the core: %s', async (name) => {
        const { ask, reached } = brokenPage(name);
        await expect(ask('board:get')).resolves.toBe('answered');
        expect(reached).toEqual(['board:get']);
      });

      it('leaves a page as it is when no break is asked for', () => {
        expect(breakOf({})).toBe('');
      });

      it('lets the page hear the state of the core, and no push after it', () => {
        const { core, reached } = brokenPage('no push arrives');
        const [pushes, others] = [listener(), listener()];
        void core.invoke('core_follow', { topic: 'app.push', updates: pushes.channel });
        void core.invoke('core_follow', { topic: 'another', updates: others.channel });
        pushes.send('state', 'push');
        others.send('one', 'two');
        expect(pushes.heard).toEqual(['state']);
        expect(others.heard).toEqual(['one', 'two']);
        expect(reached).toEqual(['core_follow', 'core_follow']);
      });

      it('shows nothing in a terminal, neither as it prints nor when somebody asks, and draws no font', async () => {
        const { core, ask, reached, canvases } = brokenPage('no terminal shows anything');
        const { channel, heard, send } = listener();
        await core.invoke('terminal_join', { updates: channel });
        send('output');
        expect(heard).toEqual([]);
        await expect(ask('session:getScrollback')).resolves.toBe('""');
        expect(reached).toEqual(['terminal_join']);
        for (const canvas of canvases) {
          canvas.font = '14px monospace';
          expect(canvas.font).toBe('10px sans-serif');
        }
      });

      it('loses what is typed, and keeps a task where it is', async () => {
        const typed = brokenPage('typed text is lost');
        await expect(typed.core.invoke('terminal_type')).resolves.toBeNull();
        expect(typed.reached).toEqual([]);
        const moved = brokenPage('a task stays where it is');
        await expect(moved.ask('task:move')).resolves.toBe('null');
        expect(moved.reached).toEqual([]);
      });

      it('forgets what a user sets, attaches or deletes, the language too', async () => {
        const settings = '{"displayLanguage":"de","theme":"dark"}';
        const given = { __kangenticWindowArguments: ['--kangentic-locale=de', '--other'] };
        const { ask, reached, window } = brokenPage('what a user sets, attaches or deletes is forgotten', { 'config:get': settings, 'config:getGlobal': settings }, given);
        for (const message of ['config:set', 'attachment:add', 'project:delete']) await expect(ask(message), message).resolves.toBe('null');
        expect(reached).toEqual([]);
        for (const message of ['config:get', 'config:getGlobal']) await expect(ask(message), message).resolves.toBe('{"displayLanguage":"en","theme":"dark"}');
        expect((window as typeof given).__kangenticWindowArguments).toEqual(['--other']);
      });

      it('ends a mock agent as it starts, and not one that is asked for its version, nor another program', () => {
        const { NODE_OPTIONS } = breaks['an agent ends at once'].environment!;
        const script = fs.readFileSync(NODE_OPTIONS.replace('--require=', ''), 'utf8');
        const exits = (...words: string[]) => {
          const codes: number[] = [];
          vm.runInNewContext(script, { process: { argv: ['node', ...words], exit: (code: number) => codes.push(code) } });
          return codes;
        };
        // The mocks of the repository, and what `recorder.rs` of the end to end tests writes around one.
        for (const agent of ['/work/tests/fixtures/mock-claude.js', 'C:\\Users\\dev\\tests\\fixtures\\mock-codex.js', '/work/data/recording-claude.js']) {
          expect(exits(agent, '--session-id', 'one'), agent).toEqual([1]);
          expect(exits(agent, '--version'), agent).toEqual([]);
        }
        expect(exits('/work/scripts/port-spec.mjs')).toEqual([]);
        expect(exits('/work/data/event-bridge.js')).toEqual([]);
        expect(exits()).toEqual([]);
      });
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

    const counting = (counted: Record<string, number> | undefined, status = 'passed') => [{ name: 'opens', status, counted }];

    it('names a case that looks at less than the old one, or at more, by the kind', () => {
      const old = counting({ toBeVisible: 2, value: 3 });
      expect(countProblems(old, counting({ value: 3, toBeVisible: 2 }))).toEqual([]);
      expect(countProblems(old, counting({ toBeVisible: 2, value: 1 }))).toEqual(['value: 3 in the old file and 1 in the new one: opens']);
      expect(countProblems(old, counting({ toBeVisible: 2, value: 3, poll: 1 }))).toEqual(['poll: 0 in the old file and 1 in the new one: opens']);
      expect(countProblems(old, counting({ 'not toBeVisible': 2, value: 3 }))).toHaveLength(2);
    });

    it('never takes a case for equal that nobody counted, and leaves one that failed to the round', () => {
      expect(countProblems(counting({}), counting(undefined))).toEqual(['nobody counted what this case looks at: opens']);
      expect(countProblems(counting(undefined), counting(undefined))).toHaveLength(1);
      expect(countProblems(counting({ value: 3 }), counting({ value: 1 }, 'failed'))).toEqual([]);
    });

    it('takes another number for explained only while both numbers stay', () => {
      const [text] = countProblems(counting({ value: 3 }), counting({ value: 1 }));
      const known = [{ spec: 'ui/a.rs', broken: COUNTS, text, why: 'two were the same' }];
      expect(explained({ spec: 'ui/a.rs', broken: COUNTS, text }, known)).toBe('two were the same');
      const [other] = countProblems(counting({ value: 3 }), counting({ value: 2 }));
      expect(explained({ spec: 'ui/a.rs', broken: COUNTS, text: other }, known)).toBeNull();
    });

    describe('from what each play answers', () => {
      const usualPair = { old: 'ui/a.spec.ts', new: 'ui/a.rs' };
      const pair = usualPair;
      type Played = { name: string; status: string; errors: string[]; counted: Record<string, number> };
      type Asked = { app: string; kind: 'old' | 'new'; broken: string | null };
      type Break = { page?: string; environment?: Record<string, string> };
      const played = (name: string, status = 'passed', counted = 1): Played => ({ name, status, errors: [], counted: { value: counted } });
      const breakOf = (given: Break | null) => Object.entries(BREAKS).find(([, one]) => one === given)?.[0] ?? null;

      /** Both cases pass on a whole page and fail on each broken one, but for what `answer` says. */
      const judged = async (answer: (asked: Asked, usual: Played[]) => Played[] | undefined, more = {}, pair = usualPair) => {
        const found = { ...pair, problems: [] as string[], unnoticed: [] as string[], leftOut: [] as string[], tried: 0 };
        const plays: string[] = [];
        await judge([pair], new Map([[pair.new, found]]), {
          names: new Map([[pair.old, ['one', 'two']], [pair.new, ['one', 'two']]]),
          leftOut: [],
          playOnce: async (app: string, kinds: ('old' | 'new')[], given: Break | null = null) => {
            const broken = breakOf(given);
            plays.push(`${app} ${kinds.join('+')}${broken === null ? '' : ' broken'}`);
            const usual = ['one', 'two'].map((name) => played(name, broken === null ? 'passed' : 'failed'));
            return new Map(kinds.map((kind) => [pair[kind], answer({ app, kind, broken }, usual)] as const).filter(([, cases]) => cases !== undefined));
          },
          tell: () => {},
          ...more,
        });
        return { ...found, plays };
      };

      it('plays the new file three times on each app, the old one once, and both on each broken page', async () => {
        const { problems, unnoticed, tried, plays } = await judged((_asked, usual) => usual);
        expect({ problems, unnoticed, tried }).toEqual({ problems: [], unnoticed: [], tried: 2 });
        expect(plays).toEqual([
          'port old+new', 'original old+new', 'port new', 'original new', 'port new', 'original new', ...Object.keys(BREAKS).map(() => 'port old+new broken'),
        ]);
      });

      it('says why each case failed where only one of the files noticed a break', async () => {
        const quiet = 'no push arrives';
        const said: string[] = [];
        await judged(({ kind, broken }, usual) => (
          broken === quiet ? [{ ...played('one', kind === 'new' ? 'failed' : 'passed'), errors: kind === 'new' ? ['no answer in 5000 ms'] : [] }, usual[1]] : usual
        ), { tell: (text: string) => said.push(text) });
        expect(said.filter((text) => text.includes('no answer'))).toEqual([`${quiet}, ui/a.rs: one: no answer in 5000 ms`]);
      });

      it('plays a file for the port alone never on the original', async () => {
        const own = { old: 'ui/a.rust.spec.ts', new: 'ui/a_rust_only.rs' };
        const { problems, unnoticed, plays } = await judged((_asked, usual) => usual, {}, own);
        expect({ problems, unnoticed }).toEqual({ problems: [], unnoticed: [] });
        expect(plays).toEqual(['port old+new', 'port new', 'port new', ...Object.keys(BREAKS).map(() => 'port old+new broken')]);
      });

      it('keeps a file whose case looks at less in any round', async () => {
        const { problems } = await judged(({ kind, broken }, usual) => (kind === 'new' && broken === null ? [played('one', 'passed', 0), usual[1]] : usual));
        expect(problems).toEqual(['assertions: value: 1 in the old file and 0 in the new one: one']);
      });

      it('keeps a file with a case that fails or looks at less in the last round only', async () => {
        let asked = 0;
        const { problems } = await judged(({ app, kind, broken }, usual) => {
          if (app !== 'original' || kind !== 'new' || broken !== null) return usual;
          asked += 1;
          return asked < 3 ? usual : [played('one', 'passed', 0), played('two', 'failed')];
        });
        expect(problems).toEqual(['round 3, original, ui/a.rs: failed: two: ', 'assertions: value: 1 in the old file and 0 in the new one: one']);
      });

      it('keeps a file whose old one fails on a whole page', async () => {
        const { problems } = await judged(({ app, kind, broken }, usual) => (app === 'port' && kind === 'old' && broken === null ? [usual[0], played('two', 'failed')] : usual));
        expect(problems).toEqual(['round 1, port, ui/a.spec.ts: failed: two: ']);
      });

      it('keeps a file whose case misses a broken page that the old one notices, until somebody has said why for that page', async () => {
        const quiet = 'no push arrives';
        const answer = ({ kind, broken }: Asked, usual: Played[]) => (broken === quiet && kind === 'new' ? [played('one'), usual[1]] : usual);
        const text = 'only the old one fails: one';
        const known = (broken: string) => ({ known: [{ spec: pair.new, broken, text, why: 'seen to fail' }] });
        expect((await judged(answer)).problems).toEqual([`${quiet}: ${text}`]);
        expect((await judged(answer, known(quiet))).problems).toEqual([]);
        expect((await judged(answer, known(Object.keys(BREAKS).find((name) => name !== quiet)!))).problems).toEqual([`${quiet}: ${text}`]);
      });

      it('keeps a file with a case that no break makes fail, until somebody has said why', async () => {
        const answer = ({ broken }: Asked, usual: Played[]) => (broken === null ? usual : [usual[0], played('two')]);
        expect(await judged(answer)).toMatchObject({ problems: ['no break makes this case fail: two'], unnoticed: ['two'] });
        expect(await judged(answer, { known: [{ spec: pair.new, broken: NO_BREAK, text: 'two', why: 'seen to fail' }] })).toMatchObject({ problems: [], unnoticed: ['two'] });
      });

      it('takes no file for equal that gave no answer on a broken page', async () => {
        const quiet = 'no push arrives';
        const nothingFails = (usual: Played[]) => usual.map(({ name }) => played(name));
        const gone = await judged(({ kind, broken }, usual) => (broken !== quiet ? usual : kind === 'old' ? undefined : nothingFails(usual)));
        expect(gone.problems).toEqual([`${quiet}, ui/a.spec.ts: not played: one`, `${quiet}, ui/a.spec.ts: not played: two`]);
        const halfway = await judged(({ kind, broken }, usual) => (broken !== quiet ? usual : kind === 'new' ? nothingFails(usual).slice(0, 1) : nothingFails(usual)));
        expect(halfway.problems).toEqual([`${quiet}, ui/a.rs: not played: two`]);
      });

      it('names a case that nobody plays against the port, and tries no break on it', async () => {
        const leftOut = [{ file: pair.old, case: 'two' }];
        const onPort = ({ app }: Asked, usual: Played[]) => (app === 'port' ? usual.slice(0, 1) : usual);
        expect(await judged(onPort, { leftOut })).toMatchObject({ problems: [], unnoticed: [], leftOut: ['two'], tried: 1 });
        // The original still plays it.
        const { problems } = await judged(({ app, broken }, usual) => (app === 'port' || broken !== null ? usual : [usual[0], played('two', 'failed')]), { leftOut });
        expect(problems).toContain('round 1, original, ui/a.rs: failed: two: ');
      });
    });

    it('says which file it cannot play', () => {
      expect(cannotProve({ old: 'e2e/sign-in.spec.ts', new: 'e2e/sign_in.rs' })).toBeNull();
      expect(cannotProve({ old: 'ui/artifact-viewer-page.spec.ts', new: 'ui/artifact_viewer_page.rs' })).toContain('whole program');
    });

    it('moves what a run has proven, and takes no file by its name', () => {
      expect(readProofArguments(['--move', '123'])).toMatchObject({ move: '123' });
      for (const words of [['--move'], ['--move', 'toast'], ['--move', '123', 'toast'], ['toast', '--move', '123'], ['--move', '123', '--write', 'x.json']]) {
        expect(() => readProofArguments(words), words.join(' ')).toThrow('--move takes');
      }
      expect(() => readProofArguments(['toast', '--rounds', '1'])).toThrow('There is no option');
      expect(readProofArguments(['devtools-page', '--devtools'])).toMatchObject({ words: ['devtools-page'], devtools: true });
      expect(() => readProofArguments([])).toThrow('Name a file');
    });

    describe('and its list', () => {
      const pair = { old: 'ui/toast-behavior.spec.ts', new: 'ui/toast_behavior.rs' };
      const other = { old: 'ui/board-search.spec.ts', new: 'ui/board_search.rs' };
      const part = (one: typeof pair, problems: string[] = []) => ({ files: [{ ...one, problems, unnoticed: [] as string[], leftOut: [] as string[], tried: 2, minutes: 1.5 }] });

      beforeEach(() => {
        write('tests/app/screens/toast-behavior.spec.ts', 'old');
        write('tests/app/screens/board-search.spec.ts', 'old');
        write(`${RUST_SCREENS}/toast_behavior.rs`, `${FILE}const SEED: &str = include_str!("seeds/toast.js");\n`);
        write(`${RUST_SCREENS}/board_search.rs`, FILE);
        write(`${RUST_SCREENS}/seeds/toast.js`, '1');
      });

      it('calls a file proven only when a part played it and found nothing', () => {
        const verdicts = (parts: ReturnType<typeof part>[]) => joined({ root: folder, pairs: [pair, other], parts, commit: 'c' }).files.map(({ verdict }) => verdict);
        expect(verdicts([part(pair), part(other)])).toEqual(['proven', 'proven']);
        expect(verdicts([part(pair), part(other, ['only the old one fails: a'])])).toEqual(['proven', 'differs']);
        // A part that ended early left nothing.
        expect(verdicts([part(pair)])).toEqual(['proven', 'not played']);
        expect(verdicts([])).toEqual(['not played', 'not played']);
      });

      it('names each file under its answer', () => {
        const lines = listLines(joined({ root: folder, pairs: [pair, other], parts: [part(other, ['round 1, port: a'])], commit: 'c' }));
        expect(lines).toContain('  round 1, port: a');
        // Nothing was tried on the file that no part played.
        expect(lines).toContain('Cases that no break makes fail: 0 of 2');
        expect(lines.join()).not.toContain('nobody plays');
        expect(lines.slice(-5)).toEqual(['proven: 0', 'differs: 1', '  ui/board_search.rs', 'not played: 1', '  ui/toast_behavior.rs']);
      });

      it('names the cases that nobody plays against the port beside those that no break makes fail', () => {
        const files = [{ ...part(pair).files[0], unnoticed: ['short'], leftOut: ['long'], tried: 1 }];
        const lines = listLines(joined({ root: folder, pairs: [pair], parts: [{ files }], commit: 'c' }));
        const start = lines.findIndex((line: string) => line.includes('nobody plays'));
        expect(lines.slice(start, start + 4)).toEqual([
          'Cases that nobody plays against the port, so that no break was tried on them: 1', '  ui/toast_behavior.rs: long',
          'Cases that no break makes fail: 1 of 1', '  ui/toast_behavior.rs: short',
        ]);
      });

      it('knows the old file, the new one with its parts and their seeds by their text', () => {
        // The path of a seed starts at the folder of the part that takes it in.
        write(`${RUST_SCREENS}/toast_behavior/inner.rs`, 'const SEED: &str = include_str!("../seeds/inner.js");\n');
        write(`${RUST_SCREENS}/seeds/inner.js`, '1');
        const before = versionsOf(folder, pair);
        expect(Object.keys(before)).toEqual([
          'tests/app/screens/toast-behavior.spec.ts', `${RUST_SCREENS}/toast_behavior.rs`, `${RUST_SCREENS}/toast_behavior/inner.rs`,
          `${RUST_SCREENS}/seeds/toast.js`, `${RUST_SCREENS}/seeds/inner.js`,
        ]);
        expect(whyItStays({ versions: before }, versionsOf(folder, pair))).toBeNull();
        for (const name of Object.keys(before)) {
          const text = fs.readFileSync(path.join(folder, name), 'utf8');
          write(name, `${text}// more\n`);
          expect(whyItStays({ versions: before }, versionsOf(folder, pair)), name).toBe(`not the version that was proven: ${name}`);
          write(name, text);
        }
      });

      it('knows an end to end file by the helpers of both kinds too', () => {
        const whole = { old: 'e2e/toast-behavior.spec.ts', new: 'e2e/toast_behavior.rs' };
        write('tests/app/end-to-end/toast-behavior.spec.ts', 'old');
        write('tests/app/end-to-end/helpers.ts', 'old');
        write(`${RUST_FOLDERS.e2e}/toast_behavior.rs`, FILE);
        write(`${RUST_FOLDERS.e2e}/other.rs`, FILE);
        write(`${RUST_FOLDERS.e2e}/../sessions.rs`, 'one');
        write(`${RUST_FOLDERS.e2e}/../program/port.rs`, 'one');
        write(`${RUST_FOLDERS.e2e}/../files.rs`, 'mod toast_behavior;');
        const before = versionsOf(folder, whole);
        write(`${RUST_FOLDERS.e2e}/other.rs`, 'other');
        write(`${RUST_FOLDERS.e2e}/../files.rs`, 'mod toast_behavior; mod other;');
        expect(whyItStays({ versions: before }, versionsOf(folder, whole))).toBeNull();
        for (const name of ['tests/app/end-to-end/helpers.ts', `${RUST_PROGRAM}/end_to_end/sessions.rs`, `${RUST_PROGRAM}/end_to_end/program/port.rs`]) {
          const text = fs.readFileSync(path.join(folder, name), 'utf8');
          write(name, `${text}// weaker\n`);
          expect(whyItStays({ versions: before }, versionsOf(folder, whole)), name).toBe(`not the version that was proven: ${name}`);
          write(name, text);
        }
      });

      it('lets a file move only with the text that was proven, and says why another one stays', () => {
        const { files } = joined({ root: folder, pairs: [pair, other], parts: [part(pair), part(other)], commit: 'c' });
        const pairFor = (spec: string) => [pair, other].find((one) => one.new === spec)!;
        const moving = (list: { files: typeof files }, find = pairFor) => {
          const moved: string[] = [];
          const said: string[] = [];
          const refused = moveProven(list, {
            pairFor: find, versionsHere: (one: typeof pair) => versionsOf(folder, one), moveOne: (one: typeof pair) => moved.push(one.new), say: (text: string) => said.push(text),
          });
          return { moved, said, refused };
        };
        expect(moving({ files })).toEqual({ moved: [pair.new, other.new], said: [], refused: 0 });
        write(`${RUST_SCREENS}/board_search.rs`, `${FILE}// one line more\n`);
        expect(moving({ files })).toEqual({ moved: [pair.new], said: [`${other.new} stays: not the version that was proven: ${RUST_SCREENS}/board_search.rs`], refused: 1 });
        // It never was proven, so nothing went wrong when it stays.
        expect(moving({ files: files.map((one) => ({ ...one, verdict: 'differs' })) })).toMatchObject({ moved: [], refused: 0 });
        expect(moving({ files }, () => { throw new Error('it has moved already'); })).toMatchObject({ moved: [], refused: 2 });
        expect(moving({ files: files.slice(0, 1) }, () => ({ ...pair, old: 'ui/toast.spec.ts' }))).toEqual({
          moved: [], said: [`${pair.new} stays: the old file is ui/toast.spec.ts, and ${pair.old} was proven`], refused: 1,
        });
      });

      it('is taken only from a run of the proof that is over, and of the commit it names', () => {
        const run = { status: 'completed', workflowName: WORKFLOW, headSha: 'c' };
        expect(runProblem(run, { commit: 'c' })).toBeNull();
        expect(runProblem({ ...run, status: 'in_progress' }, { commit: 'c' })).toContain('not over');
        expect(runProblem({ ...run, workflowName: 'Rust app' }, { commit: 'c' })).toContain('This is a run of');
        expect(runProblem(run, { commit: 'd' })).toContain('The list is of commit d');
        expect(fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'rust-part.yml'), 'utf8')).toMatch(new RegExp(`^name: ${WORKFLOW}$`, 'm'));
      });
    });

    it('puts the new name into every list', () => {
      const lists = namesInLists({ old: 'ui/toast-behavior.spec.ts', new: 'ui/toast_behavior.rs' });
      expect(lists).toContainEqual(['tests/app/tests-plan.json', '"tests/app/screens/toast-behavior.spec.ts#', `"${RUST_SCREENS}/toast_behavior.rs#`]);
      expect(lists).toContainEqual(['tests/app/checks.json', '"tests/ui/toast-behavior.spec.ts"', '"tests/ui/toast_behavior.rs"']);
      for (const name of ['tests/app/lines-not-run.json', '.claude/rules/test-value.md']) {
        expect(lists).toContainEqual([name, 'tests/app/screens/toast-behavior.spec.ts', `${RUST_SCREENS}/toast_behavior.rs`]);
      }
      for (const [name] of lists) expect(fs.existsSync(path.join(ROOT, name)), name).toBe(true);
    });

    it('names a case in the plan as the file in Rust does, without the backslash of a quote', () => {
      const row = (...tests: string[]) => JSON.stringify({ tests, level: 'screen' });
      expect(renamed(
        row("old.spec.ts#a file\\'s last change", 'old.spec.ts#a "word" and more', "other.spec.ts#a file\\'s"), '"old.spec.ts#', '"new.rs#',
      )).toBe(row("new.rs#a file's last change", 'new.rs#a "word" and more', "other.spec.ts#a file\\'s"));
      expect(renamed('["ui/old.spec.ts"]', '"ui/old.spec.ts"', '"ui/new.rs"')).toBe('["ui/new.rs"]');
    });
  });
});
