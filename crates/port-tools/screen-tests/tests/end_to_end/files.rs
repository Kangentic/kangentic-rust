//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod session_resume_os_killed;
mod terminal_input_second_renderer;
mod webgl_atlas_font;

pub const FILES: &[(&str, &File)] = &[
    ("session_resume_os_killed", &session_resume_os_killed::FILE),
    (
        "terminal_input_second_renderer",
        &terminal_input_second_renderer::FILE,
    ),
    ("webgl_atlas_font", &webgl_atlas_font::FILE),
];
