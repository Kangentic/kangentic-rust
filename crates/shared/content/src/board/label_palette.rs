//! `src/shared/board/label-palette.ts`: the colors a label can be given.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LabelColor {
    pub hex: &'static str,
    pub name: &'static str,
}

/// The palette, in the order the picker shows it.
pub const LABEL_PALETTE: [LabelColor; 11] = [
    color("#6b7280", "gray"),
    color("#ef4444", "red"),
    color("#f43f5e", "rose"),
    color("#f97316", "orange"),
    color("#f59e0b", "amber"),
    color("#10b981", "green"),
    color("#06b6d4", "cyan"),
    color("#3b82f6", "blue"),
    color("#8b5cf6", "violet"),
    color("#ec4899", "pink"),
    color("#78716c", "stone"),
];

const fn color(hex: &'static str, name: &'static str) -> LabelColor {
    LabelColor { hex, name }
}

/// Whether the text is `#` and six hex digits.
#[must_use]
pub fn is_hex_label_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

/// The palette on one line, for a tool's description.
#[must_use]
pub fn describe_label_palette() -> String {
    LABEL_PALETTE
        .map(|color| format!("{} {}", color.hex, color.name))
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn holds_the_same_colors() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "label-palette") {
            case.assert_returns(&(LABEL_PALETTE, describe_label_palette()));
        }
    }

    #[test]
    fn knows_a_hex_color() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "hex-label-color") {
            case.assert_returns(&is_hex_label_color(&case.argument::<String>(0)));
        }
    }
}
