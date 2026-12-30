//! The window that edits an automation of a column: its four sections, what limits a run (a condition, and how often at most), what runs
//! when the agent ends its turn, and the field that names another column. And the row of an automation in the Column Manager, with its
//! marks. To add, order, copy and delete automations is in the tests of the Column Manager.
use crate::runner::File;

mod column_field;
mod conditions;
pub mod editor;
mod rows;
mod sections;

pub const FILE: File = File::free(&[
    (
        "Edit automation: guards, turn end and Move to column > the Condition and Frequency switches lock and unlock their sections, and a header click only opens one",
        sections::switches_lock_them,
    ),
    (
        "Edit automation: guards, turn end and Move to column > sections read Trigger, Condition, Action, Frequency; a closed card tints whole, the open one closes from its header; the Column Manager lifts its fill",
        sections::open_close_and_hover,
    ),
    (
        "Edit automation: guards, turn end and Move to column > ArrowUp in Maximum runs steps from what is typed and commits it, so the blur keeps the step",
        sections::arrow_up_from_typed,
    ),
    (
        "Edit automation: guards, turn end and Move to column > ArrowDown in Maximum runs steps from what is typed and commits it, so the blur keeps the step",
        sections::arrow_down_from_typed,
    ),
    (
        "Edit automation: guards, turn end and Move to column > an arrow key in Maximum runs with nothing typed steps from the committed value",
        sections::arrows_from_committed,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the guards set in the dialog show on the row, and Save persists them",
        rows::shows_and_saves_limits,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Move to column disables the enter and exit triggers with the reason, and keeps turn end",
        sections::move_runs_at_turn_end_only,
    ),
    (
        "Edit automation: guards, turn end and Move to column > switching a row to Move to column moves it to turn end, the one trigger it takes",
        sections::switching_to_move,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the Type picker leaves Move to column out of To Do, where no agent ever ends a turn",
        sections::types_of_to_do,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the Type picker leaves Move to column out of a column that starts no agent",
        sections::types_without_an_agent,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a row on a turn end the column can no longer run keeps its type listed, and a type change lands it on a trigger that runs",
        sections::turn_end_that_never_comes,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the pane stacks enter, turn end and exit, and a guarded row marks its guards beside its name",
        rows::three_groups,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a row with one guard shows only that guard's mark",
        rows::one_limit,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a long name truncates before the guard marks give ground",
        rows::long_name,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a waiting Send message on enter or exit carries the Delivery mark, and only there",
        rows::delivery_mark,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Move to column's message is a mark after the guards, all in one tone",
        rows::message_mark,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a long value ends where the row ends, and the sentence tooltip holds all of it",
        rows::long_value,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a multi-line message shows its first line, and the tooltips hold every line",
        rows::several_lines,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a script's sentence is set in the mono font, and an empty one is not",
        rows::font_of_a_script,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Delivery on a turn-end Send message is disabled with the reason, and keeps its value",
        sections::delivery_at_turn_end,
    ),
    (
        "Edit automation: guards, turn end and Move to column > with no Automation agent an Agent evaluation offers setup, not a field",
        conditions::without_an_agent,
    ),
    (
        "Edit automation: guards, turn end and Move to column > an agent without a model is still not set up",
        conditions::agent_without_a_model,
    ),
    (
        "Edit automation: guards, turn end and Move to column > with an agent and a model the Condition card has its field, picker and a live switch",
        conditions::with_an_agent,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Text match is offered only at a turn end, and a line kept off one is greyed with the reason",
        conditions::text_match_at_turn_end_only,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Prompt shares the patterns field with Reply, reads the user's message, and saves the source",
        conditions::prompt_and_reply_share_a_field,
    ),
    (
        "Edit automation: guards, turn end and Move to column > with no Automation agent a Reply needs no setup, and sits beside an Evaluation that does",
        conditions::reply_beside_an_evaluation,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a Reply line waits while the Trigger is off a turn end, comes back on return, and Done off a turn end saves the row without it",
        conditions::reply_waits_for_a_turn_end,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a Reply takes one pattern per line, edited like a text editor, and saves the lines",
        conditions::patterns_as_in_a_text_editor,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the last empty line stays when Backspace is pressed on it",
        conditions::last_line_stays,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the patterns tip opens on hover and on keyboard focus, with its rules and examples",
        conditions::tip_about_patterns,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Move to column's Message is tagged Optional and has no placeholder, and Column starts at Next column",
        column_field::starts_at_the_next_column,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the Column picker shows each column's icon in its color, and Next column a muted arrow apart from them",
        column_field::icons_in_their_colors,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a column renamed in the open Board Manager keeps its glyph in the Column picker",
        column_field::renamed_and_not_saved,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the Column picker works from the keyboard alone, as the native select it replaced did",
        column_field::keyboard_alone,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Tab on a Column menu option closes the menu onto its field and leaves the dialogs open",
        column_field::tab_closes,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Shift+Tab on a Column menu option closes the menu onto its field and leaves the dialogs open",
        column_field::shift_tab_closes,
    ),
    (
        "Edit automation: guards, turn end and Move to column > ArrowUp on the first Column menu option moves focus back to the field, and ArrowDown returns to it",
        column_field::up_to_the_field_and_back,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a Column the board no longer has stays listed, marked, and without a glyph",
        column_field::column_that_is_gone,
    ),
    (
        "Edit automation: guards, turn end and Move to column > Send message's Action card: its own icon, info on Type, Message and Delivery, Delivery on one row, a growing Message",
        sections::action_of_send_message,
    ),
    (
        "Edit automation: guards, turn end and Move to column > a new automation opens with its generated name selected, so typing replaces it",
        sections::name_is_selected,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the header tip gives the turn-end count for a column with one turn-end row",
        rows::tip_of_the_head,
    ),
    (
        "Edit automation: guards, turn end and Move to column > the tip adds turn-end rows to the other two counts, and skips a column no agent works in",
        rows::tip_with_all_counts,
    ),
]);
