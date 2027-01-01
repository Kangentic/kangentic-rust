//! The script the artifact server puts into every board's page.
//!
//! It runs inside a page an agent wrote, in a sandboxed frame, so it stays JavaScript. It tells the viewer
//! how high the page is, which color fills it and when it has painted. A board out of view may load with no
//! boxes, and then nothing tells its page when it gets them, so the script looks again by itself. While someone
//! plays the board, it passes on what the frame would swallow: Escape, the mouse's back button, a zoom and a
//! pan. With a tool on, the viewer takes the clicks. It asks the script to press what lies under one, and the
//! script answers whether there was something to press.

/// The text of the original, with a line break after each statement. `__TARGET__` stands for the origin.
const REPORTER: &str = include_str!("scripts/board-height-reporter.js");
const GESTURES: &str = include_str!("scripts/board-gestures.js");

/// The origin as a string in a script, with nothing in it that could end the script.
fn script_string(text: &str) -> String {
    let written = serde_json::Value::from(text).to_string();
    let mut escaped = String::with_capacity(written.len());
    for character in written.chars() {
        // JSON already writes the control characters as escapes.
        if matches!(character, '<' | '>' | '\u{2028}' | '\u{2029}') {
            escaped.push_str(&format!("\\u{:04x}", u32::from(character)));
        } else {
            escaped.push(character);
        }
    }
    escaped
}

/// The script element for a board framed by a page of `origin`. `gestures` is off for a picture, which
/// nobody plays.
#[must_use]
pub fn board_height_reporter(origin: &str, gestures: bool) -> String {
    let lines = REPORTER
        .lines()
        .chain(GESTURES.lines().filter(|_| gestures));
    let script: String = lines.collect();
    let script = script.replace("__TARGET__", &script_string(origin));
    format!("<script>(()=>{{{script}}})();</script>")
}

/// The page with `addition` before its last `</body>`, or at its end when it has none.
#[must_use]
pub fn before_body_end(html: &str, addition: &str) -> String {
    const BODY_END: &[u8] = b"</body>";
    let end = html
        .as_bytes()
        .windows(BODY_END.len())
        .rposition(|part| part.eq_ignore_ascii_case(BODY_END))
        .unwrap_or(html.len());
    let (before, after) = html.split_at(end);
    format!("{before}{addition}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn writes_the_originals_script() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "newer/board-height-reporter") {
            let gestures = case
                .raw_argument(1)
                .and_then(|options| options.get("gestures")?.as_bool());
            case.assert_returns(&board_height_reporter(
                &case.argument::<String>(0),
                gestures.unwrap_or(true),
            ));
        }
    }

    #[test]
    fn goes_before_the_last_body_end() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "before-body-end") {
            case.assert_returns(&before_body_end(
                &case.argument::<String>(0),
                &case.argument::<String>(1),
            ));
        }
    }
}
