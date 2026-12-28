//! The numbers of a control sequence.
//!
//! Follows `common/parser/Params.ts` of xterm.js, limits included.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

/// More numbers than this are dropped, and so are more parts. Parts are counted over the whole sequence.
const MAX: usize = 32;
/// A part with no digits, as in `4:`.
const EMPTY_PART: i32 = -1;

/// The numbers, each with the parts that follow it after a colon. The first one is there from the start.
#[derive(Clone, Debug)]
pub struct Parameters {
    values: [i32; MAX],
    len: usize,
    parts: [i32; MAX],
    parts_len: usize,
    /// Where the parts of each number are in `parts`.
    parts_of: [(u8, u8); MAX],
    is_in_part: bool,
    drops_digits: bool,
    drops_part_digits: bool,
}

impl Parameters {
    pub(super) const fn new() -> Self {
        Self {
            values: [0; MAX],
            len: 1,
            parts: [0; MAX],
            parts_len: 0,
            parts_of: [(0, 0); MAX],
            is_in_part: false,
            drops_digits: false,
            drops_part_digits: false,
        }
    }

    /// Goes back to one 0. What the lists hold past their lengths is never read.
    pub(super) const fn clear(&mut self) {
        self.values[0] = 0;
        self.len = 1;
        self.parts_len = 0;
        self.parts_of[0] = (0, 0);
        self.is_in_part = false;
        self.drops_digits = false;
        self.drops_part_digits = false;
    }

    pub(super) fn add_value(&mut self) {
        self.is_in_part = false;
        if self.len >= MAX {
            self.drops_digits = true;
            return;
        }
        let from = self.parts_len as u8;
        self.values[self.len] = 0;
        self.parts_of[self.len] = (from, from);
        self.len += 1;
    }

    pub(super) fn add_part(&mut self) {
        self.is_in_part = true;
        if self.drops_digits || self.parts_len >= MAX {
            self.drops_part_digits = true;
            return;
        }
        self.parts[self.parts_len] = EMPTY_PART;
        self.parts_len += 1;
        self.parts_of[self.len - 1].1 += 1;
    }

    /// A number stops at the largest one an `i32` holds.
    pub(super) fn add_digit(&mut self, digit: u8) {
        if self.drops_digits || (self.is_in_part && self.drops_part_digits) {
            return;
        }
        let number = if self.is_in_part {
            &mut self.parts[self.parts_len - 1]
        } else {
            &mut self.values[self.len - 1]
        };
        *number = (*number)
            .max(0)
            .saturating_mul(10)
            .saturating_add(i32::from(digit));
    }

    pub(in crate::model) const fn len(&self) -> usize {
        self.len
    }

    /// The number at an index, and 0 where there is none.
    pub(in crate::model) fn get(&self, index: usize) -> u32 {
        // Only a part can be below zero.
        self.values[..self.len]
            .get(index)
            .map_or(0, |value| value.unsigned_abs())
    }

    /// The parts of a number. One with no digits is below zero.
    pub(in crate::model) fn parts(&self, index: usize) -> &[i32] {
        let (from, to) = self.parts_of[..self.len]
            .get(index)
            .copied()
            .unwrap_or((0, 0));
        self.parts.get(from.into()..to.into()).unwrap_or(&[])
    }

    pub(in crate::model) fn first(&self) -> u32 {
        self.get(0)
    }

    /// The first number as a count, where none and 0 both mean 1.
    pub(in crate::model) fn count(&self) -> i32 {
        self.values[0].max(1)
    }

    pub(in crate::model) fn all(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.len).map(|index| self.get(index))
    }
}
