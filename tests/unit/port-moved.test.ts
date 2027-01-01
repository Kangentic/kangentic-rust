/** What `port-moved.mjs` takes for a move, and what it does not. */
import { describe, expect, it } from 'vitest';
import { compare } from '../../scripts/port-moved.mjs';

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
});
