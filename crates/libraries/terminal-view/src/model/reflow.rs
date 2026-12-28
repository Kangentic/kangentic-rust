//! Where lines break again after the width changes.
//!
//! Follows `common/buffer/BufferReflow.ts` of xterm.js.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

use super::line::{Attributes, Line};

/// Copies cells between two lines of one group, which can be the same line.
pub(super) fn copy_cells(
    group: &mut [Line],
    source: (usize, usize),
    target: (usize, usize),
    count: usize,
    backwards: bool,
) {
    let ((source_line, source_column), (target_line, target_column)) = (source, target);
    for step in 0..count {
        let offset = if backwards { count - 1 - step } else { step };
        let (from, to) = (source_column + offset, target_column + offset);
        if source_line == target_line {
            group[target_line].copy_cell_within(from, to);
        } else if let Ok([source, target]) = group.get_disjoint_mut([source_line, target_line]) {
            target.copy_cell_from(source, from, to);
        }
    }
}

/// How much of a line in a wrapped group is text. The last cell is left out when it is empty only
/// because a wide character did not fit there.
pub(super) fn wrapped_len(group: &[Line], index: usize, columns: usize) -> usize {
    let line = &group[index];
    let Some(next) = group.get(index + 1) else {
        return line.trimmed_len();
    };
    let ends_empty = !line.has_content(columns - 1) && line.width(columns - 1) == 1;
    if ends_empty && next.width(0) == 2 {
        columns - 1
    } else {
        columns
    }
}

/// Joins a wrapped group into wider lines. Returns how many lines at its end are left empty.
pub(super) fn widen_group(group: &mut [Line], old_columns: usize, new_columns: usize) -> usize {
    let blank = Attributes::default();
    let mut target_line = 0;
    let mut target_column = wrapped_len(group, 0, old_columns);
    let mut source_line = 1;
    let mut source_column = 0;
    while source_line < group.len() {
        let source_len = wrapped_len(group, source_line, old_columns);
        let count = (source_len - source_column).min(new_columns - target_column);
        copy_cells(
            group,
            (source_line, source_column),
            (target_line, target_column),
            count,
            false,
        );
        target_column += count;
        if target_column == new_columns {
            target_line += 1;
            target_column = 0;
        }
        source_column += count;
        if source_column == source_len {
            source_line += 1;
            source_column = 0;
        }
        // A wide character cannot start in the last column, so it moves down.
        if target_column == 0
            && target_line != 0
            && group[target_line - 1].width(new_columns - 1) == 2
        {
            copy_cells(
                group,
                (target_line - 1, new_columns - 1),
                (target_line, 0),
                1,
                false,
            );
            target_column = 1;
            group[target_line - 1].set_blank(new_columns - 1, &blank);
        }
    }
    if let Some(line) = group.get_mut(target_line) {
        line.replace_cells(target_column, new_columns, &blank, false);
    }
    (1..group.len())
        .rev()
        .take_while(|&index| index > target_line || group[index].trimmed_len() == 0)
        .count()
}

/// The length of each line a wrapped group takes at a smaller width.
pub(super) fn narrow_lengths(group: &[Line], old_columns: usize, new_columns: usize) -> Vec<usize> {
    let needed: usize = (0..group.len())
        .map(|index| wrapped_len(group, index, old_columns))
        .sum();
    let mut lengths = Vec::new();
    let (mut source_column, mut source_line, mut available) = (0, 0, 0);
    while available < needed {
        if needed - available < new_columns {
            lengths.push(needed - available);
            break;
        }
        source_column += new_columns;
        let old_len = wrapped_len(group, source_line, old_columns);
        if source_column > old_len {
            source_column -= old_len;
            source_line += 1;
        }
        let ends_wide = group
            .get(source_line)
            .is_some_and(|line| line.width(source_column - 1) == 2);
        if ends_wide {
            source_column -= 1;
        }
        let length = if ends_wide {
            new_columns - 1
        } else {
            new_columns
        };
        lengths.push(length);
        available += length;
    }
    lengths
}
