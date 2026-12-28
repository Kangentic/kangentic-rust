//! GitHub's ids for headings: `rehype-slug` over `github-slugger`.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::tree::{Node, PropertyValue};

/// Hexadecimal ranges, in order, of every character an id leaves out.
static DROPPED: LazyLock<Vec<(u32, u32)>> = LazyLock::new(|| {
    include_str!("slug-dropped.txt")
        .lines()
        .filter_map(|line| {
            let (start, end) = line.split_once(' ')?;
            Some((
                u32::from_str_radix(start, 16).ok()?,
                u32::from_str_radix(end, 16).ok()?,
            ))
        })
        .collect()
});

fn is_dropped(character: char) -> bool {
    let code = u32::from(character);
    let after = DROPPED.partition_point(|&(start, _)| start <= code);
    after
        .checked_sub(1)
        .and_then(|index| DROPPED.get(index))
        .is_some_and(|&(_, end)| code <= end)
}

fn slug(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|&character| !is_dropped(character))
        .map(|character| if character == ' ' { '-' } else { character })
        .collect()
}

/// The ids one document has given out, so that a second "Setup" becomes `setup-1`.
#[derive(Default)]
struct Slugger {
    occurrences: HashMap<String, u32>,
}

impl Slugger {
    fn slug(&mut self, text: &str) -> String {
        let original = slug(text);
        let mut result = original.clone();
        while self.occurrences.contains_key(&result) {
            let count = self.occurrences.entry(original.clone()).or_default();
            *count += 1;
            result = format!("{original}-{count}");
        }
        self.occurrences.insert(result.clone(), 0);
        result
    }
}

/// Gives every heading with no id of its own the id GitHub would.
pub(super) fn add_heading_ids(children: &mut [Node]) {
    visit(children, &mut Slugger::default());
}

fn visit(children: &mut [Node], slugger: &mut Slugger) {
    for child in children {
        let Node::Element(element) = child else {
            continue;
        };
        let is_heading = matches!(
            element.tag_name.as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        );
        let has_id =
            |value: &PropertyValue| !matches!(value, PropertyValue::Text(text) if text.is_empty());
        if is_heading && !element.properties.get("id").is_some_and(has_id) {
            let id = slugger.slug(&element.text_content());
            element
                .properties
                .insert("id".to_owned(), PropertyValue::Text(id));
        }
        visit(&mut element.children, slugger);
    }
}
