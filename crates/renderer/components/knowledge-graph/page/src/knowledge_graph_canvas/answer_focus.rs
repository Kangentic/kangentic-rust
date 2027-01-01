//! Where the camera goes once an answer is there: `answer-focus.ts`.

use std::collections::HashSet;

use indexmap::IndexSet;

/// The conversations of the tasks an answer is about, each once, in the order of its rows.
///
/// An answer lights all that is related, which is most of the map for a broad question. The rows are what it
/// names. `None` when none of them is on the map, and then the camera frames what is lit.
///
/// `scope` has the nodes that pass the map's filters, or `None` with no filter.
pub fn answer_focus_indices<'rows, Keys>(
    rows: impl IntoIterator<Item = Keys>,
    index_of: impl Fn(&str) -> Option<usize>,
    scope: Option<&IndexSet<usize>>,
) -> Option<Vec<usize>>
where
    Keys: IntoIterator<Item = &'rows String>,
{
    let mut seen = HashSet::new();
    let focus: Vec<_> = rows
        .into_iter()
        .flatten()
        .filter_map(|doc_key| index_of(doc_key))
        .filter(|index| scope.is_none_or(|scope| scope.contains(index)) && seen.insert(*index))
        .collect();
    (!focus.is_empty()).then_some(focus)
}
