//! What the widths of characters say of a font, against recordings of monaco's own.

use std::collections::HashMap;

use kangentic_diff_editor::view::text::font::{Look, Platform, font_of, measured, with_fallback};
use kangentic_port_fixtures::load;
use serde_json::json;

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn reads_a_font_from_its_widths_as_monaco_does() {
    for case in load(FOLDER, "font-widths") {
        let usual: f64 = case.argument(0);
        let others: HashMap<String, f64> = case.argument(1);
        let widths: Vec<f64> = measured()
            .map(|(character, look)| {
                let look = match look {
                    Look::Regular => "",
                    Look::Italic => "i",
                    Look::Bold => "b",
                };
                let width = others.get(&format!("{look}{character}"));
                width.copied().unwrap_or(usual)
            })
            .collect();
        let font = font_of(&widths, Platform::Windows);
        case.assert_returns(&json!({
            "half": font.half, "full": font.full, "space": font.space, "digit": font.digit,
            "isMonospace": font.is_monospace, "dot": font.space_signs.dot,
            "halfArrow": font.space_signs.half_arrow,
            "eachByItself": font.space_signs.each_by_itself,
        }));
        let space_width = (!font.is_monospace).then_some(font.space);
        assert_eq!(font.space_signs.space_width, space_width);
    }
}

#[test]
fn puts_the_fonts_of_the_system_behind_the_wanted_one_as_monaco_does() {
    for (recording, agent) in [
        ("windows", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"),
        ("mac", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"),
        ("linux", "Mozilla/5.0 (X11; Linux x86_64)"),
    ] {
        let platform = Platform::of(agent);
        assert_eq!(font_of(&[], platform).is_linux, recording == "linux");
        for case in load(FOLDER, &format!("font-families-{recording}")) {
            case.assert_returns(&with_fallback(&case.argument::<String>(0), platform));
        }
    }
}
