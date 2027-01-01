//! The bar above a text with too many characters that look like others, against the one monaco makes.

use kangentic_diff_editor::view::notices::banner::{Banner, CLASS, HEIGHT};
use kangentic_diff_editor::view::notices::unusual::{Found, Unusual};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

#[test]
fn puts_a_bar_above_a_text_with_too_many() {
    let finder = Unusual::new("en-US");
    for case in load(env!("CARGO_MANIFEST_DIR"), "banner") {
        let mut banner = Banner::default();
        let seen: Vec<Value> = case
            .argument::<Vec<Value>>(0)
            .iter()
            .map(|step| {
                match step[0].as_str() {
                    Some("look") => {
                        let count = usize::try_from(step[2].as_u64().unwrap()).unwrap();
                        let text = Text::new(&step[1].as_str().unwrap().repeat(count));
                        banner.see(match finder.find(&text) {
                            Found::All(_) => None,
                            Found::Many(many) => Some(many),
                        });
                    }
                    Some("replace") => banner.see_other_text(),
                    _ => banner.close(),
                }
                banner.shown().map_or(Value::Null, |many| {
                    let markup = format!(
                        "<div aria-label=\"{}\" class=\"{CLASS}\" tabindex=\"0\">{}</div>",
                        many.message(),
                        many.markup()
                    );
                    json!({ "markup": markup, "height": HEIGHT })
                })
            })
            .collect();
        case.assert_returns(&seen);
    }
}
