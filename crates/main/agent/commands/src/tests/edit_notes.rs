//! The note to an agent about an edit of its task, where the edit is too long to be quoted whole.

use kangentic_shared_types::Number;

use crate::tasks::task_edit_note::{DescriptionChange, TaskEditNoteInput, build_task_edit_note};

/// The note about an edit of this many places, each longer than a message may be.
fn note(places: usize) -> String {
    build_task_edit_note(&TaskEditNoteInput {
        display_id: Number::new(7.0),
        description: Some(DescriptionChange {
            replaced: false,
            edited_spans: vec!["words ".repeat(20_000); places],
            appended: None,
        }),
        attachments_added: 0,
        editor_task_display_id: None,
    })
}

/// An agent that is not told of the other changes would take the one it reads for all of them.
#[test]
fn the_note_says_how_many_changes_it_does_not_quote() {
    assert!(!note(1).contains("not quoted here"));
    assert!(note(2).contains("\n\nOne more change is not quoted here.\n\n"));
    assert!(note(4).contains("\n\n3 more changes are not quoted here.\n\n"));
}
