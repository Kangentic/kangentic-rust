//! `src/shared/board/label-usage.ts`: how many cards carry each label.

use indexmap::IndexMap;

/// How often each label is used, in the order the labels were first seen.
pub type LabelCounts = IndexMap<String, u64>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LabelTally {
    pub counts: LabelCounts,
    /// The items that carry at least one label.
    pub labelled_items: u64,
}

/// Counts the labels of each item. An item may have no list at all.
#[must_use]
pub fn tally_label_usage<'items>(
    item_label_lists: impl IntoIterator<Item = Option<&'items [String]>>,
) -> LabelTally {
    let mut tally = LabelTally::default();
    for labels in item_label_lists.into_iter().flatten() {
        if labels.is_empty() {
            continue;
        }
        tally.labelled_items += 1;
        for label in labels {
            *tally.counts.entry(label.clone()).or_default() += 1;
        }
    }
    tally
}

/// How often the board uses each label: on the items given, on older ones already counted, and zero for a
/// label that only has a color.
#[must_use]
pub fn board_label_usage<'items>(
    item_label_lists: impl IntoIterator<Item = Option<&'items [String]>>,
    older_label_counts: &[(String, u64)],
    colored_labels: impl IntoIterator<Item = &'items str>,
) -> LabelCounts {
    let LabelTally { mut counts, .. } = tally_label_usage(item_label_lists);
    for (label, count) in older_label_counts {
        *counts.entry(label.clone()).or_default() += count;
    }
    for label in colored_labels {
        counts.entry(label.to_owned()).or_default();
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    type Lists = Vec<Option<Vec<String>>>;

    #[test]
    fn counts_the_labels() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "tally-label-usage") {
            let lists: Lists = case.argument(0);
            let tally = tally_label_usage(lists.iter().map(Option::as_deref));
            case.assert_returns(&(
                tally.counts.iter().collect::<Vec<_>>(),
                tally.labelled_items,
            ));
        }
    }

    #[test]
    fn adds_the_older_counts_and_the_colored_labels() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-label-usage") {
            let lists: Lists = case.argument(0);
            let older: Vec<(String, u64)> = case.argument(1);
            let colored: Vec<String> = case.argument(2);
            let usage = board_label_usage(
                lists.iter().map(Option::as_deref),
                &older,
                colored.iter().map(String::as_str),
            );
            case.assert_returns(&usage.iter().collect::<Vec<_>>());
        }
    }
}
