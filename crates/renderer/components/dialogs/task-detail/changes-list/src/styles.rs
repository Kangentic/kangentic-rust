//! The `style` of an element as React writes it.

use dioxus::prelude::Attribute;

/// A length: no unit after a zero.
pub fn pixels(length: f64) -> String {
    if length == 0.0 {
        "0".to_owned()
    } else {
        format!("{length}px")
    }
}

/// The styles that have a value, each an attribute of its own. A changed `style` that is one text would keep what it
/// leaves out, and `rsx!` writes one with no value as an empty one.
pub fn styles<const COUNT: usize>(
    styles: [(&'static str, Option<String>); COUNT],
) -> Vec<Attribute> {
    let given = styles
        .into_iter()
        .filter_map(|(name, value)| Some(Attribute::new(name, value?, Some("style"), false)));
    let mut given: Vec<_> = given.collect();
    // Dioxus compares two lists of attributes in the order of their names.
    given.sort_by_key(|style| style.name);
    given
}
