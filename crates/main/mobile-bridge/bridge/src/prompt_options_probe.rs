//! Reads the numbered answers of a question off an agent's screen, for a phone that comes in while the agent
//! asks.
//!
//! Rather nothing than a wrong list: the phone shows these as buttons that consent to something.

use kangentic_pty_lifecycle::virtual_screen::VirtualScreen;
use kangentic_shared_domain::js;

/// The size of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSize {
    pub columns: usize,
    pub rows: usize,
}

/// Wide enough that no row wraps where the size is not known.
const DEFAULT_GRID: GridSize = GridSize {
    columns: 200,
    rows: 50,
};

/// One numbered row is prose.
const MINIMUM_OPTION_COUNT: usize = 2;

/// How far above the last row with text a question may end.
const BOTTOM_ANCHOR_ROWS: usize = 12;

fn strip_dialog_border(line: &str) -> &str {
    const BORDERS: [char; 2] = ['│', '┃'];
    let text = js::trim(line);
    let text = text.strip_prefix(BORDERS).unwrap_or(text);
    js::trim(text.strip_suffix(BORDERS).unwrap_or(text))
}

/// `/^(?:❯\s*)?(\d+)\.\s+(.+)$/u` on a row with no space around it. A number too large to be an answer's is
/// `None` within.
fn numbered_row(row: &str) -> Option<(Option<usize>, &str)> {
    let row = row.strip_prefix('❯').map_or(row, js::trim_start);
    let digits = row
        .find(|character: char| !character.is_ascii_digit())
        .filter(|end| *end > 0)?;
    let after = row[digits..].strip_prefix('.')?;
    let label = js::trim_start(after);
    // `.` matches no end of a line.
    let is_one_line = !label.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (label.len() < after.len() && !label.is_empty() && is_one_line)
        .then(|| (row[..digits].parse().ok(), label))
}

/// The rows `1.`, `2.` and so on, as they come in.
#[derive(Default)]
struct Runs<'a> {
    current: Vec<&'a str>,
    current_end: usize,
    /// Another row came between two of the run. That is where a long answer wrapped, so its text is cut.
    interrupted: bool,
    /// The last run that was long enough, and its last row.
    complete: Option<(Vec<&'a str>, usize)>,
    /// The last row that went on with a run that was interrupted.
    corrupted_at: Option<usize>,
}

impl<'a> Runs<'a> {
    fn close(&mut self) {
        let run = std::mem::take(&mut self.current);
        if run.len() >= MINIMUM_OPTION_COUNT {
            self.complete = Some((run, self.current_end));
        }
        self.interrupted = false;
    }

    fn push(&mut self, label: &'a str, at: usize) {
        self.current.push(label);
        self.current_end = at;
    }

    fn read(&mut self, row: &'a str, at: usize) {
        let Some((number, label)) = numbered_row(row) else {
            self.interrupted |= !self.current.is_empty();
            return;
        };
        if number == Some(self.current.len() + 1) {
            if self.interrupted {
                self.corrupted_at = Some(at);
                self.current.clear();
                self.interrupted = false;
            } else {
                self.push(label, at);
            }
            return;
        }
        self.close();
        if number == Some(1) {
            self.push(label, at);
        }
    }
}

/// `extractNumberedOptions`: the answers of the last question on the screen.
#[must_use]
pub fn extract_numbered_options(screen_text: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = screen_text.split('\n').collect();
    let mut runs = Runs::default();
    for (at, line) in lines.iter().enumerate() {
        runs.read(strip_dialog_border(line), at);
    }
    runs.close();
    let (options, end) = runs.complete?;
    if runs.corrupted_at.is_some_and(|corrupted| corrupted > end) {
        return None;
    }
    let last_content = lines.iter().rposition(|line| !js::trim(line).is_empty())?;
    (end + BOTTOM_ANCHOR_ROWS >= last_content)
        .then(|| options.into_iter().map(str::to_owned).collect())
}

/// `extractPromptOptions`: the same for a frame with its colors and cursor moves.
#[must_use]
pub fn extract_prompt_options(
    serialized_frame: &str,
    size: Option<GridSize>,
) -> Option<Vec<String>> {
    if serialized_frame.is_empty() {
        return None;
    }
    let GridSize { columns, rows } = size.unwrap_or(DEFAULT_GRID);
    // A low terminal still shows what scrolled a little above it.
    let mut screen = VirtualScreen::new(columns, rows.max(DEFAULT_GRID.rows));
    screen.write(serialized_frame);
    extract_numbered_options(&screen.text())
}
