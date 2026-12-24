use kangentic_agent_launch::css::{closed_css_text, css_pieces, css_text, with_imports_read};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::{each_case, finish};

#[test]
fn takes_a_stylesheet_apart() {
    each_case("css-pieces", |case| {
        let pieces = css_pieces(&case.argument::<String>(0));
        let text = css_text(&pieces);
        case.assert_returns(
            &json!({ "closed": closed_css_text(&pieces), "pieces": pieces, "text": text }).sorted(),
        );
    });
}

#[test]
fn reads_the_imports_of_a_stylesheet() {
    each_case("with-imports-read", |case| {
        let mut asked: Vec<(String, String)> = Vec::new();
        let pieces = css_pieces(&case.argument::<String>(0));
        let read = with_imports_read(&pieces, async |address: &str, condition: &str| {
            asked.push((address.to_owned(), condition.to_owned()));
            match address {
                "missing.css" => Err("No such sheet"),
                _ => Ok(format!("[{address}]")),
            }
        });
        let read = finish(read);
        case.assert_result(&read.map(|pieces| json!({ "asked": asked, "pieces": pieces })));
    });
}

/// The members in the recording's order.
trait Sorted {
    fn sorted(self) -> Value;
}

impl Sorted for Value {
    fn sorted(mut self) -> Value {
        json!({ "pieces": self["pieces"].take(), "text": self["text"].take(), "closed": self["closed"].take() })
    }
}

proptest! {
    /// Written again and read again, a sheet says the same.
    #[test]
    fn reads_what_it_wrote(css in "[a-z{}();:'\"\\\\/* 🚀]{0,40}") {
        let text = css_text(&css_pieces(&css));
        prop_assert_eq!(css_text(&css_pieces(&text)), text);
    }
}
