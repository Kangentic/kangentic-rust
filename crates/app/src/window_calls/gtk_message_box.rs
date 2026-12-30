//! A message with buttons as Electron shows it through GTK (`message_box_gtk.cc`): the message as a headline over its
//! detail, and the buttons side by side in their order.

use std::cell::Cell;

use gtk::prelude::*;
use gtk::{ApplicationWindow, ButtonsType, DialogFlags, MessageDialog, MessageType, ResponseType};

use crate::window_messages::ShownMessage;

fn kind_of(message: &ShownMessage) -> MessageType {
    if message.is_error {
        MessageType::Error
    } else {
        MessageType::Warning
    }
}

/// GTK has the numbers below zero for its own answers.
fn answer_of(button: usize) -> ResponseType {
    u16::try_from(button).map_or(ResponseType::None, ResponseType::Other)
}

/// The pressed button. Escape and the desktop's own close button press the one that cancels.
fn button_of(pressed: ResponseType, message: &ShownMessage) -> usize {
    match pressed {
        ResponseType::Other(button) => button.into(),
        _ => message.cancel_button.unwrap_or_default(),
    }
}

/// Shows it in front of a window, on the thread of the windows. When that window goes first, the box goes with it and
/// `answer` is never called.
pub fn show(over: &ApplicationWindow, message: ShownMessage, answer: impl FnOnce(usize) + 'static) {
    let dialog = MessageDialog::new(
        Some(over),
        DialogFlags::MODAL | DialogFlags::DESTROY_WITH_PARENT,
        kind_of(&message),
        ButtonsType::None,
        &message.message,
    );
    dialog.set_title(&message.title);
    if !message.detail.is_empty() {
        dialog.set_secondary_text(Some(&message.detail));
    }
    for (button, name) in message.buttons.iter().enumerate() {
        dialog.add_button(name, answer_of(button));
    }
    if let Some(button) = message.default_button {
        dialog.set_default_response(answer_of(button));
    }
    let answer = Cell::new(Some(answer));
    dialog.connect_response(move |dialog, pressed| {
        // The close is an answer too, and only the first one counts.
        if let Some(answer) = answer.take() {
            answer(button_of(pressed, &message));
            dialog.close();
        }
    });
    dialog.show_all();
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(cancel_button: Option<usize>) -> ShownMessage {
        ShownMessage {
            page: None,
            is_error: true,
            title: "The title".to_owned(),
            message: "The headline".to_owned(),
            detail: "The detail".to_owned(),
            buttons: vec!["Retry".to_owned(), "Quit".to_owned()],
            plain_buttons: true,
            default_button: Some(0),
            cancel_button,
        }
    }

    #[test]
    fn a_box_answers_with_the_pressed_button_and_escape_with_the_one_that_cancels() {
        let asks = message(Some(1));
        assert_eq!(button_of(answer_of(0), &asks), 0);
        assert_eq!(button_of(answer_of(1), &asks), 1);
        assert_eq!(button_of(ResponseType::DeleteEvent, &asks), 1);
        // With one button there is nothing else to press.
        assert_eq!(button_of(ResponseType::DeleteEvent, &message(None)), 0);
    }

    // runs-here: it compares two names of GTK, and opens nothing
    #[test]
    fn a_box_says_whether_it_is_an_error() {
        let mut shown = message(None);
        assert_eq!(kind_of(&shown), MessageType::Error);
        shown.is_error = false;
        assert_eq!(kind_of(&shown), MessageType::Warning);
    }
}
