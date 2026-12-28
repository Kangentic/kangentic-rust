//! What a terminal prints and what is pasted into it.

mod ansi;
mod codes;
mod paste;
mod width;

use kangentic_shared_types::{
    Number, PREVIOUS_TERMINAL_DEFAULTS, TerminalAppearanceDefaults, TerminalCursorStyle,
};

pub use ansi::{
    HyperlinkStripper, carry_for_partial_escape, expose_hyperlink_targets, readable_terminal_text,
    skip_truncated_string_sequence, strip_ansi_control_codes, strip_ansi_escapes,
    trailing_partial_escape,
};
pub use paste::{
    convert_path_for_shell, drop_paste_packets, format_image_reference, needs_image_normalization,
    quote_for_shell, resolve_image_paste_text,
};
pub use width::wcwidth_v11;

/// How many paths of one row are looked up on disk.
pub const MAX_LINK_PATHS_PER_ROW: usize = 12;
/// The longest path that is looked up, in UTF-16 units.
pub const MAX_PRINTED_PATH_LENGTH: usize = 1024;

/// The look of a new install's terminals, which is that of the platform's own terminal app. `platform` is
/// `win32`, `darwin` or `linux`.
#[must_use]
pub fn native_terminal_defaults(platform: &str) -> TerminalAppearanceDefaults {
    match platform {
        "win32" => TerminalAppearanceDefaults {
            font_family: "\"Cascadia Mono\", Consolas, \"Courier New\", monospace",
            font_size: Number::new(14.0),
            cursor_style: TerminalCursorStyle::Bar,
        },
        "linux" => TerminalAppearanceDefaults {
            font_family: "\"Adwaita Mono\", \"Source Code Pro\", \"DejaVu Sans Mono\", monospace",
            font_size: Number::new(14.0),
            cursor_style: TerminalCursorStyle::Block,
        },
        _ => PREVIOUS_TERMINAL_DEFAULTS,
    }
}

/// Whether saved settings still have the font every platform once started with.
#[must_use]
pub fn is_previous_terminal_default(font_family: Option<&str>, font_size: Option<Number>) -> bool {
    font_family == Some(PREVIOUS_TERMINAL_DEFAULTS.font_family)
        && font_size == Some(PREVIOUS_TERMINAL_DEFAULTS.font_size)
}
