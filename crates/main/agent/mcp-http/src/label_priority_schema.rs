//! `label-priority-schema.ts`: the arguments for labels and a priority, which several tools take.

use kangentic_mcp_server::schema::{
    NumberSchema, Pattern, Schema, SchemaExt, number, object, string, union,
};
use kangentic_shared_content::board::label_palette::describe_label_palette;

/// `HEX_LABEL_COLOR`
#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant, and a test builds it"
)]
fn hex_label_color() -> Pattern {
    Pattern::new("^#[0-9a-fA-F]{6}$", "").expect("a valid pattern")
}

/// One label: a name, or a name with its color.
#[must_use]
pub fn label_entry() -> Schema {
    union([
        string().into(),
        object()
            .field("name", string())
            .field(
                "color",
                string()
                    .regex(hex_label_color())
                    .describe("Hex color, one of the label palette."),
            )
            .into(),
    ])
}

/// How to write a label, for a tool's description.
#[must_use]
pub fn label_entry_guide() -> String {
    format!(
        "Each entry is a plain name or {{ name, color }} (e.g. [\"bug\", {{ \"name\": \"frontend\", \"color\": \"#3b82f6\" }}]). \
        To color a label, pick from the label palette: {}. \
        A plain name leaves a label uncolored, and passing an existing label as a plain name keeps the color it already has. \
        Use kangentic_board_summary to see the labels this board already uses and their colors, and reuse one rather than inventing a near-duplicate.",
        describe_label_palette()
    )
}

/// An index into the project's priority scale.
#[must_use]
pub fn priority() -> NumberSchema {
    number().int().min(0)
}

/// How to choose a priority, for a tool's description.
pub const PRIORITY_GUIDE: &str = "An index into this project's priority scale, which the user can rename and extend: kangentic_board_summary lists it. 0 is the bottom entry (none by default, shown as nothing on a card); a higher number is a more urgent level. A number past the end of the scale is refused with the scale listed.";
