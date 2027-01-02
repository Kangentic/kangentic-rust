//! The recorded screens that differ on purpose, and how they are compared. The tests of `kangentic-pty-screen-grid` take it too.

use serde_json::Value;

/// Better than the original, which loses bold where dim ends, or dim where bold ends. Each of these recorded cases has such a
/// place, and `serialize.rs` of the output crate holds what is right.
pub const LOSES_BOLD_OR_DIM: [usize; 5] = [145, 178, 205, 211, 319];

/// The answer without what the one and the other lose: bold and dim in a code that ends both.
pub fn without_lost_style(mut answer: Value) -> Value {
    fn strip(text: &mut Value) {
        let read = text.as_str().unwrap().to_owned();
        let codes = read.split_inclusive('m').map(|piece| {
            let Some((before, code)) = piece.rsplit_once("\x1b[") else {
                return piece.to_owned();
            };
            let parts: Vec<_> = code.trim_end_matches('m').split(';').collect();
            if !code.ends_with('m') || !parts.contains(&"22") {
                return piece.to_owned();
            }
            let left: Vec<_> = parts
                .into_iter()
                .filter(|part| !["1", "2"].contains(part))
                .collect();
            format!("{before}\x1b[{}m", left.join(";"))
        });
        *text = codes.collect::<String>().into();
    }
    strip(&mut answer["whole"]);
    let frames = answer["frames"].as_array_mut().unwrap();
    frames.iter_mut().for_each(strip);
    answer
}
