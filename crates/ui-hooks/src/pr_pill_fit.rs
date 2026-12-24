//! How much of a pull request's state fits on a card: `lib/pr-pill-fit.ts`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrPillForm {
    /// The number, the icon of the state and its word.
    Word,
    /// The number and the icon.
    Icon,
    /// The number alone.
    Bare,
}

/// The widths are in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrPillFitInput {
    pub available_width: f64,
    pub word_form_width: f64,
    pub icon_form_width: f64,
    pub has_state_icon: bool,
    pub has_word: bool,
}

/// The most that fits. Half a pixel over still does.
#[must_use]
pub fn choose_pr_pill_form(input: PrPillFitInput) -> PrPillForm {
    let room = input.available_width + 0.5;
    if input.has_word && input.word_form_width <= room {
        PrPillForm::Word
    } else if input.has_state_icon && input.icon_form_width <= room {
        PrPillForm::Icon
    } else {
        PrPillForm::Bare
    }
}
