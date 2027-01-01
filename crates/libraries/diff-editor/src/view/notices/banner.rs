//! The bar above a text with more characters that look like others, or that cannot be seen, than get a box. Parts of
//! `unicodeHighlighter.js` and `bannerController.js`. Monaco translates none of its texts here.

/// How much of the height it takes from the text.
pub const HEIGHT: i64 = 26;
pub const CLASS: &str = "editor-banner";
pub const CLOSE: &str = "Close Banner";

/// What a text has the most of, when it has too many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Many {
    Alike,
    Invisible,
}

impl Many {
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::Alike => "This document contains many ambiguous unicode characters",
            Self::Invisible => "This document contains many invisible unicode characters",
        }
    }

    /// What is in the bar.
    #[must_use]
    pub fn markup(self) -> String {
        let (command, label) = match self {
            Self::Alike => (
                "disableHighlightingOfAmbiguousCharacters",
                "Disable Ambiguous Highlight",
            ),
            Self::Invisible => (
                "disableHighlightingOfInvisibleCharacters",
                "Disable Invisible Highlight",
            ),
        };
        format!(
            "<div aria-hidden=\"true\" class=\"icon-container\">\
             <div class=\"codicon codicon-extensions-warning-message\"></div></div>\
             <div aria-hidden=\"true\" class=\"message-container\"><span>{}</span></div>\
             <div class=\"message-actions-container\"><a aria-disabled=\"false\" class=\"monaco-link\" \
             href=\"command:editor.action.unicodeHighlight.{command}\" role=\"button\" \
             style=\"pointer-events: auto; opacity: 1; cursor: pointer;\" tabindex=\"0\">{label}</a></div>\
             <div class=\"action-container\"><div class=\"monaco-action-bar\">\
             <ul class=\"actions-container\" role=\"toolbar\"><li class=\"action-item\" role=\"presentation\">\
             <a aria-label=\"{CLOSE}\" class=\"action-label codicon codicon-widget-close\" role=\"button\" \
             tabindex=\"-1\"></a></li></ul></div></div>",
            self.message()
        )
    }
}

/// Whether a text has its bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Banner {
    shown: Option<Many>,
    is_closed: bool,
}

impl Banner {
    #[must_use]
    pub fn shown(&self) -> Option<Many> {
        self.shown
    }

    /// Hears what a text that was looked through has too many of.
    pub fn see(&mut self, many: Option<Many>) {
        if many.is_none() || !self.is_closed {
            self.shown = many;
        }
    }

    /// It stays away until there is another text.
    pub fn close(&mut self) {
        (self.shown, self.is_closed) = (None, true);
    }

    pub fn see_other_text(&mut self) {
        *self = Self::default();
    }
}
