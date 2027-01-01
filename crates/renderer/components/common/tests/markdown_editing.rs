//! What a key, a mark or a paste does to markdown in a text area.

use std::cell::RefCell;

use kangentic_port_fixtures::Case;
use kangentic_ui_common::text::markdown_editing::{
    MarkdownEdit, TextArea, apply_textarea_edit, continue_list_on_enter, indent_list_selection,
    is_single_line_absolute_url, link_from_pasted_url, link_selection, should_convert_pasted_html,
    toggle_wrap,
};

use crate::cases;

fn range(case: &Case) -> (String, usize, usize) {
    (case.argument(0), case.argument(1), case.argument(2))
}

#[test]
fn lists() {
    for case in cases("continue-list-on-enter") {
        case.assert_returns(&continue_list_on_enter(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
    for case in cases("indent-list-selection") {
        let (value, start, end) = range(&case);
        case.assert_returns(&indent_list_selection(&value, start, end, case.argument(3)));
    }
}

#[test]
fn marks_and_links() {
    for case in cases("toggle-wrap") {
        let (value, start, end) = range(&case);
        case.assert_returns(&toggle_wrap(
            &value,
            start,
            end,
            &case.argument::<String>(3),
        ));
    }
    for case in cases("link-selection") {
        let (value, start, end) = range(&case);
        case.assert_returns(&link_selection(&value, start, end));
    }
    for case in cases("link-from-pasted-url") {
        let (value, start, end) = range(&case);
        case.assert_returns(&link_from_pasted_url(
            &value,
            start,
            end,
            &case.argument::<String>(3),
        ));
    }
}

#[test]
fn what_a_paste_holds() {
    for case in cases("is-single-line-absolute-url") {
        case.assert_returns(&is_single_line_absolute_url(&case.argument::<String>(0)));
    }
    for case in cases("should-convert-pasted-html") {
        case.assert_returns(&should_convert_pasted_html(&case.argument::<String>(0)));
    }
}

struct FakeTextArea {
    value: String,
    commands_work: bool,
    calls: RefCell<Vec<String>>,
}

impl FakeTextArea {
    fn call(&self, call: impl Into<String>) {
        self.calls.borrow_mut().push(call.into());
    }
}

impl TextArea for FakeTextArea {
    fn focus(&self) {
        self.call("focus");
    }

    fn value(&self) -> String {
        self.value.clone()
    }

    fn set_selection_range(&self, start: usize, end: usize) {
        self.call(format!("select {start} {end}"));
    }

    fn insert_text(&self, text: &str) -> bool {
        self.call(format!("insertText {text}"));
        self.commands_work
    }

    fn delete_selection(&self) -> bool {
        self.call("delete");
        self.commands_work
    }

    fn select_on_next_frame(&self, start: usize, end: usize) {
        self.call("frame");
        self.focus();
        self.set_selection_range(start, end);
    }
}

#[test]
fn edits_a_text_area() {
    for case in cases("apply-textarea-edit") {
        let edit: serde_json::Value = case.argument(1);
        let offset = |name: &str| usize::try_from(edit[name].as_u64().unwrap()).unwrap();
        let edit = MarkdownEdit {
            replace_start: offset("replaceStart"),
            replace_end: offset("replaceEnd"),
            insert: edit["insert"].as_str().unwrap().to_owned(),
            selection_start: offset("selectionStart"),
            selection_end: offset("selectionEnd"),
        };
        let textarea = FakeTextArea {
            value: case.argument(0),
            commands_work: case.argument(2),
            calls: RefCell::default(),
        };
        apply_textarea_edit(&textarea, &edit, |next| {
            textarea.call(format!("change {next}"))
        });
        case.assert_returns(&*textarea.calls.borrow());
    }
}
