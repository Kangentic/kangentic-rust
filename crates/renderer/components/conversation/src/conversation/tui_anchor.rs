//! Which turn the terminal shows, so the conversation opens at the same place: `tui-anchor.ts`.

use kangentic_shared_domain::js;

use super::display_rows::Row;

const CENTER_SAMPLE_FRACTION: f64 = 0.3;
const CENTER_SAMPLE_MIN: usize = 6;
const CENTER_SAMPLE_MAX: usize = 20;
/// A shorter line says too little to tell a turn by.
const MIN_NORMALIZED_LINE_LENGTH: usize = 16;

fn sample_size_for(visible_line_count: usize) -> usize {
    let scaled = js::round(visible_line_count as f64 * CENTER_SAMPLE_FRACTION) as usize;
    scaled
        .clamp(CENTER_SAMPLE_MIN, CENTER_SAMPLE_MAX)
        .min(visible_line_count)
}

/// Only its letters a to z and digits, with one space between two runs of them.
fn normalize_for_match(text: &str) -> String {
    let lower = text.to_lowercase();
    let words = lower.split(|character: char| !matches!(character, 'a'..='z' | '0'..='9'));
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// The row with the most lines from the middle of the terminal. Of several, the last.
#[must_use]
pub fn match_tui_viewport_to_row(visible_lines: &[String], rows: &[Row]) -> Option<String> {
    let sample_size = sample_size_for(visible_lines.len());
    let from_center = (visible_lines.len() / 2).saturating_sub(sample_size / 2);
    let start = from_center.min(visible_lines.len() - sample_size);
    let lines: Vec<String> = visible_lines[start..start + sample_size]
        .iter()
        .map(|line| normalize_for_match(line))
        .filter(|line| line.len() >= MIN_NORMALIZED_LINE_LENGTH)
        .collect();
    if lines.is_empty() {
        return None;
    }
    let mut best = (0, None);
    for row in rows {
        let text = normalize_for_match(row.search_text());
        let score = lines
            .iter()
            .filter(|line| text.contains(line.as_str()))
            .count();
        if score > 0 && score >= best.0 {
            best = (score, Some(row));
        }
    }
    best.1.map(|row| row.uuid.clone())
}
