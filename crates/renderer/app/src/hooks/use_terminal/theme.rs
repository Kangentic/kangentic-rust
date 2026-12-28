//! The colors of a terminal, as the page writes them.

use kangentic_shared_types::TerminalColorOverrides;
use kangentic_terminal_view::draw::color::{Color, Theme};
use serde::Serialize;

/// The colors of a terminal. The settings change three of them, and the rest stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTheme<Text = String> {
    pub background: Text,
    pub foreground: Text,
    pub cursor: Text,
    pub selection_background: Text,
    pub black: Text,
    pub red: Text,
    pub green: Text,
    pub yellow: Text,
    pub blue: Text,
    pub magenta: Text,
    pub cyan: Text,
    pub white: Text,
    pub bright_black: Text,
    pub bright_red: Text,
    pub bright_green: Text,
    pub bright_yellow: Text,
    pub bright_blue: Text,
    pub bright_magenta: Text,
    pub bright_cyan: Text,
    pub bright_white: Text,
    /// The text under a block cursor: the background, once a theme is built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor_accent: Option<Text>,
}

/// The colors with no setting: `TERMINAL_DEFAULT_COLORS`.
pub const TERMINAL_DEFAULT_COLORS: TerminalTheme<&str> = TerminalTheme {
    background: "#0c0c0c",
    foreground: "#e4e4e7",
    cursor: "#e4e4e7",
    selection_background: "rgba(58, 130, 246, 0.35)",
    black: "#18181b",
    red: "#C50F1F",
    green: "#13A10E",
    yellow: "#C19C00",
    blue: "#0037DA",
    magenta: "#881798",
    cyan: "#3A96DD",
    white: "#CCCCCC",
    bright_black: "#767676",
    bright_red: "#E74856",
    bright_green: "#16C60C",
    bright_yellow: "#F9F1A5",
    bright_blue: "#3B78FF",
    bright_magenta: "#B4009E",
    bright_cyan: "#61D6D6",
    bright_white: "#F2F2F2",
    cursor_accent: None,
};

/// A setting that is an empty text counts as none.
fn chosen<'colors>(setting: Option<&'colors String>, default: &'colors str) -> &'colors str {
    setting
        .filter(|color| !color.is_empty())
        .map_or(default, String::as_str)
}

/// The background of every terminal, for what is drawn before the terminal or around it.
#[must_use]
pub fn resolve_terminal_background(colors: Option<&TerminalColorOverrides>) -> &str {
    let setting = colors.and_then(|colors| colors.background.as_ref());
    chosen(setting, TERMINAL_DEFAULT_COLORS.background)
}

/// The color of plain text in every terminal.
#[must_use]
pub fn resolve_terminal_foreground(colors: Option<&TerminalColorOverrides>) -> &str {
    let setting = colors.and_then(|colors| colors.foreground.as_ref());
    chosen(setting, TERMINAL_DEFAULT_COLORS.foreground)
}

/// The colors of a terminal under these settings.
#[must_use]
pub fn build_terminal_theme(colors: Option<&TerminalColorOverrides>) -> TerminalTheme<&str> {
    let background = resolve_terminal_background(colors);
    let cursor = colors.and_then(|colors| colors.cursor.as_ref());
    TerminalTheme {
        background,
        foreground: resolve_terminal_foreground(colors),
        cursor: chosen(cursor, TERMINAL_DEFAULT_COLORS.cursor),
        cursor_accent: Some(background),
        ..TERMINAL_DEFAULT_COLORS
    }
}

impl TerminalTheme<&str> {
    /// The same for the terminal itself. `parse` reads a color, and one it cannot read is the terminal's own.
    #[must_use]
    pub fn drawn(&self, parse: impl Fn(&str) -> Option<Color>) -> Theme {
        let usual = Theme::default();
        let or = |text: &str, usual: Color| parse(text).unwrap_or(usual);
        let palette = [
            self.black,
            self.red,
            self.green,
            self.yellow,
            self.blue,
            self.magenta,
            self.cyan,
            self.white,
            self.bright_black,
            self.bright_red,
            self.bright_green,
            self.bright_yellow,
            self.bright_blue,
            self.bright_magenta,
            self.bright_cyan,
            self.bright_white,
        ];
        Theme {
            foreground: or(self.foreground, usual.foreground),
            background: or(self.background, usual.background),
            cursor: or(self.cursor, usual.cursor),
            cursor_accent: self
                .cursor_accent
                .map_or(usual.cursor_accent, |color| or(color, usual.cursor_accent)),
            selection: or(self.selection_background, usual.selection),
            selection_inactive: None,
            selection_foreground: None,
            palette: std::array::from_fn(|index| or(palette[index], usual.palette[index])),
        }
    }
}
