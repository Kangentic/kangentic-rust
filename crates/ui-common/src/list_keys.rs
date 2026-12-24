//! Keys for the rows of a list, so a row keeps its focus and its tooltip when one before it goes.
//!
//! React only warns about two rows with one key. Dioxus panics in a debug build, so here each is unique.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;

/// A key for each name. The second row of a name has another key than its first.
pub(crate) fn unique_keys<'name>(names: impl IntoIterator<Item = &'name str>) -> Vec<String> {
    let mut times: HashMap<&str, usize> = HashMap::new();
    let key = |name| {
        let time = times.entry(name).or_default();
        *time += 1;
        format!("{time}:{name}")
    };
    names.into_iter().map(key).collect()
}

/// [`unique_keys`] for values that cannot be written as text. A value has the same key in every drawing.
pub(crate) fn use_value_keys<'value, Value: Clone + PartialEq + 'static>(
    values: impl IntoIterator<Item = &'value Value>,
) -> Vec<String> {
    let known = use_hook(|| Rc::new(RefCell::new(Vec::<Value>::new())));
    let mut known = known.borrow_mut();
    let mut place_of = |value: &Value| {
        let place = known.iter().position(|known| known == value);
        place.unwrap_or_else(|| {
            known.push(value.clone());
            known.len() - 1
        })
    };
    let places: Vec<String> = values
        .into_iter()
        .map(|value| place_of(value).to_string())
        .collect();
    unique_keys(places.iter().map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_of_a_name_have_two_keys() {
        assert_eq!(unique_keys(["a", "b", "a"]), ["1:a", "1:b", "2:a"]);
        assert_eq!(unique_keys(["1:a", "a"]), ["1:1:a", "1:a"]);
    }
}
