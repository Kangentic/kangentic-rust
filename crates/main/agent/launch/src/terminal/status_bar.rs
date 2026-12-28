//! The status bar some agents draw: a model's name, a dot, and how full its context is.

use kangentic_shared_domain::terminal::strip_ansi_control_codes;

use crate::js::{self, Pattern};

/// How much of the last chunk is kept, because a bar can arrive in two.
const TUI_TAIL: usize = 64;
const TUI_MODEL_MAX_CHARS: usize = 48;
const TUI_MODEL_MAX_TOKENS: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct TuiStatus {
    pub percent: f64,
    pub model: Option<String>,
}

/// Reads one session's output, chunk by chunk.
#[derive(Debug, Default)]
pub struct TuiStatusBarReader {
    last: Option<TuiStatus>,
    tail: String,
    tail_cut: bool,
}

impl TuiStatusBarReader {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The newest bar in this chunk, unless it says what the last one said.
    pub fn read(&mut self, data: &str) -> Option<TuiStatus> {
        static TUI_OCCUPANCY: Pattern = Pattern::new(r"\u00b7\s*(\d+(?:\.\d+)?)\s*%");
        let carried = self.tail.len();
        let carried_was_cut = self.tail_cut;
        let scan = std::mem::take(&mut self.tail) + &strip_ansi_control_codes(data);
        self.tail = js::last_units(&scan, TUI_TAIL).into_owned();
        self.tail_cut |= self.tail.len() != scan.len();

        let mut latest: Option<(f64, usize)> = None;
        for found in TUI_OCCUPANCY.find_all(&scan) {
            // The last chunk's bar, read already.
            if found.end() <= carried {
                continue;
            }
            let percent = found
                .group(1)
                .and_then(|number| scan[number].parse::<f64>().ok());
            if let Some(percent) = percent.filter(|percent| percent.is_finite()) {
                latest = Some((percent.min(100.0), found.start()));
            }
        }
        let (percent, start) = latest?;
        let model = read_tui_model_name(&scan, start, carried_was_cut, str::to_owned);
        let status = TuiStatus { percent, model };
        if self.last.as_ref() == Some(&status) {
            return None;
        }
        self.last = Some(status.clone());
        Some(status)
    }
}

/// The model's name that ends where the dot starts, at byte `match_start` of `scan`.
///
/// With `scan_start_cut` the text may begin inside a word, so a name that reaches its start is not read.
/// `without_noise` takes off a word an agent draws after the name.
#[must_use]
pub fn read_tui_model_name(
    scan: &str,
    match_start: usize,
    scan_start_cut: bool,
    without_noise: impl FnOnce(&str) -> String,
) -> Option<String> {
    let before = &scan[..match_start];
    let line_start = before.rfind(['\n', '\r']).map_or(0, |end| end + 1);
    let last_line = without_noise(js::trim(&before[line_start..]));
    let tokens: Vec<&str> = js::words(&last_line).collect();
    let readable = tokens.iter().rev().take(TUI_MODEL_MAX_TOKENS);
    let count = readable
        .take_while(|token| is_tui_model_token(token))
        .count();
    let name = &tokens[tokens.len() - count..];
    if !name
        .first()?
        .starts_with(|first: char| first.is_ascii_alphabetic())
    {
        return None;
    }
    if scan_start_cut && line_start == 0 && name.len() == tokens.len() {
        return None;
    }
    let name = name.join(" ");
    (name.len() <= TUI_MODEL_MAX_CHARS).then_some(name)
}

fn is_tui_model_token(token: &str) -> bool {
    static NUMBER: Pattern = Pattern::new(r"^\d+(?:\.\d+)?$");
    static NAME: Pattern = Pattern::new(r"^[A-Za-z][A-Za-z0-9.+()-]*$");
    NUMBER.matches(token) || (!token.ends_with('.') && NAME.matches(token))
}
