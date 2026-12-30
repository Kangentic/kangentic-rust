import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { linesBelow, linesOf, tooLarge } from '../../scripts/port-crate-size.mjs';

describe('the size of a crate', () => {
  let root: string;

  beforeEach(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'crate-size-'));
    fs.mkdirSync(path.join(root, 'crates', 'one', 'src', 'inner'), { recursive: true });
    fs.writeFileSync(path.join(root, 'crates', 'one', 'Cargo.toml'), '[package]\nname = "one"\n');
    fs.writeFileSync(path.join(root, 'crates', 'one', 'src', 'lib.rs'), 'mod inner;\n\nfn one() {}\n');
    fs.writeFileSync(path.join(root, 'crates', 'one', 'src', 'inner', 'tests.rs'), '#[test]\nfn two() {}\n');
    fs.writeFileSync(path.join(root, 'crates', 'one', 'src', 'notes.txt'), 'a\nb\nc\n');
  });

  afterEach(() => fs.rmSync(root, { recursive: true, force: true }));

  it('counts every line of Rust below its source, tests too', () => {
    expect(linesBelow(path.join(root, 'crates', 'one', 'src'))).toBe(5);
  });

  it('counts what a crate has in its folder of tests, which its unit tests can take in', () => {
    const crate = path.join(root, 'crates', 'one');
    expect(linesOf(crate)).toBe(5);
    fs.mkdirSync(path.join(crate, 'tests'));
    fs.writeFileSync(path.join(crate, 'tests', 'rules.rs'), '#[test]\nfn three() {}\n');
    expect(linesOf(crate)).toBe(7);
  });

  it('lets a crate have as many lines as its limit, and not one more', () => {
    expect(tooLarge(root, { 'crates/one': 5 })).toEqual([]);
    expect(tooLarge(root, { 'crates/one': 4 })).toEqual([expect.stringContaining('crates/one has 5 lines of Rust, and 4 are allowed')]);
  });

  it('refuses a test program of its own, because Cargo then compiles the crate twice at once', () => {
    const crate = path.join(root, 'crates', 'one');
    const twice = [expect.stringContaining('so Cargo compiles it twice at once')];
    fs.mkdirSync(path.join(crate, 'tests'));
    expect(tooLarge(root, { 'crates/one': 5 })).toEqual(twice);
    fs.writeFileSync(path.join(crate, 'Cargo.toml'), '[package]\nname = "one"\nautotests = false\n');
    expect(tooLarge(root, { 'crates/one': 5 })).toEqual([]);
    fs.appendFileSync(path.join(crate, 'Cargo.toml'), '\n[[test]]\nname = "all"\npath = "tests/main.rs"\n');
    expect(tooLarge(root, { 'crates/one': 5 })).toEqual(twice);
  });

  it('fails for a crate that has moved, so that no limit is lost', () => {
    expect(tooLarge(root, { 'crates/gone': 5 })).toEqual([expect.stringContaining('crates/gone is not there')]);
  });
});
