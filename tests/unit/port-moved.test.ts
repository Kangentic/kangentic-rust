/** What `port-moved.mjs` takes for a move, and what it does not. */
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { compare } from '../../scripts/port-moved.mjs';

const SCRIPT = path.resolve(__dirname, '../../scripts/port-moved.mjs');

const BEFORE = `
//! Where a card goes.
use crate::cards::{Card, Lane};
mod rows;

pub(crate) fn place(card: &Card) -> usize {
    crate::rows::first(card, 2)
}

#[test]
fn a_card_goes_first() {
    assert_eq!(place(&Card::default()), 0);
}
`;

describe('port-moved', () => {
  it('takes new paths, imports, visibility, comments and line breaks for a move', () => {
    const after = [
      `//! Where a card goes, in a crate of its own.
use kangentic_cards::Card;

pub fn place(card: &Card) -> usize {
    super::lanes::rows::first(
        card, 2)
}
`,
      '#[test]\nfn a_card_goes_first() {\n    assert_eq!(kangentic_lanes::place(&Card::default()), 0);\n}\n',
    ];
    expect(compare([BEFORE], after)).toMatchObject({ onlyBefore: 0, onlyAfter: 0, testsBefore: 1, testsAfter: 1, rest: [] });
  });

  it('shows one changed number', () => {
    const { rest } = compare([BEFORE], [BEFORE.replace('card, 2', 'card, 3')]);
    expect(rest).toEqual([['first(card,2)', -1], ['first(card,3)', 1]]);
  });

  it('shows another type in front of a name, and a space in a text', () => {
    for (const [old, now] of [['crate::Card::default()', 'crate::Lane::default()'], ['"Open task"', '"Opentask"']]) {
      expect(compare([`fn a() { ${old}; }`], [`fn a() { ${now}; }`]), now).toMatchObject({ onlyBefore: 1, onlyAfter: 1 });
    }
    expect(compare(['fn a() { crate::cards::Card::default("a b", 1); }'], ['fn a() {\n    super::Card::default(\n        "a b", 1);\n}']).rest).toEqual([]);
  });

  it('shows a test that got lost', () => {
    const found = compare([BEFORE], [BEFORE.slice(0, BEFORE.indexOf('#[test]'))]);
    expect(found).toMatchObject({ testsBefore: 1, testsAfter: 0, onlyAfter: 0 });
    expect(found.onlyBefore).toBeGreaterThan(0);
  });

  // It starts git a few times, which takes seconds while other builds run.
  it('reads each moved file of a commit from git, also the one after text outside ASCII', { timeout: 60_000 }, () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'port-moved-'));
    const git = (...args: string[]) => execFileSync('git', ['-C', root, '-c', 'user.name=dev', '-c', 'user.email=dev@example.com', ...args]);
    const write = (file: string, text: string) => {
      fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
      fs.writeFileSync(path.join(root, file), text);
    };
    try {
      git('init', '--quiet');
      git('config', 'core.autocrlf', 'false');
      write('crates/one/src/a.rs', 'fn greet() -> &str {\n    "Grüße, 世界"\n}\n');
      write('crates/one/src/b.rs', '#[test]\nfn two() {\n    assert_eq!(count(), 2);\n}\n');
      git('add', '--all');
      git('commit', '--quiet', '-m', 'one');
      git('mv', 'crates/one', 'crates/two');
      write('crates/two/src/b.rs', '#[test]\nfn two() {\n    assert_eq!(count(), 3);\n}\n');
      git('add', '--all');
      git('commit', '--quiet', '-m', 'move');

      const said = spawnSync(process.execPath, [SCRIPT, 'HEAD', '--show'], { cwd: root, encoding: 'utf8' });
      expect(said.stdout.trim().split('\n').slice(1), said.stderr).toEqual([
        '  4 pieces, 1 only before, 1 only after, tests 1 -> 1',
        '  -1 assert_eq!(count(),2)',
        '  +1 assert_eq!(count(),3)',
      ]);
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });
});
