//! How far each card slides when the order of a list changes.

use indexmap::IndexMap;

/// How far above or below its new place each card was, for those that moved. A card that came or left does not
/// slide, and neither does one with no height, which is not in the page.
pub fn slide_offsets(
    before: &[String],
    after: &[String],
    height_of: impl Fn(&str) -> Option<f64>,
    gap_px: f64,
) -> IndexMap<String, f64> {
    let heights: IndexMap<&str, f64> = after
        .iter()
        .filter(|id| before.contains(id))
        .filter_map(|id| Some((id.as_str(), height_of(id)?)))
        .collect();
    let tops = |order: &'_ [String]| {
        let mut tops = IndexMap::new();
        let mut top = 0.0;
        for id in order {
            if let Some((id, height)) = heights.get_key_value(id.as_str()) {
                tops.insert(*id, top);
                top += height + gap_px;
            }
        }
        tops
    };
    let old_tops = tops(before);
    let offsets = tops(after).into_iter().map(|(id, new_top)| {
        let old_top = old_tops.get(id).copied().unwrap_or(new_top);
        (id.to_owned(), old_top - new_top)
    });
    offsets.filter(|(_, offset)| *offset != 0.0).collect()
}
