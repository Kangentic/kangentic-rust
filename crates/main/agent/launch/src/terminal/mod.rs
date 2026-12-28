//! What the app reads off an agent's terminal.

mod last_lines;
mod program_status;
mod startup_screen;
mod status_bar;

pub use last_lines::{
    FINAL_LINES, FINAL_OUTPUT_TAIL_CHARACTERS, final_lines_of, identify_login_failure,
};
pub use program_status::{
    ProgramStatusFields, ProgramStatusParser, ProgramStatusParserOptions, program_status_records,
};
pub use startup_screen::{StartupScreenWords, named_startup_screen, screen_ends_with_prompt};
pub use status_bar::{TuiStatus, TuiStatusBarReader, read_tui_model_name};
