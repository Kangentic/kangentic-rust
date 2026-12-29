//! How a comparison is shown, and what another choice asks for. A port of parts of `diffEditorOptions.js`,
//! `diffEditorViewModel.js` and `codeEditorWidget.js`.

use crate::compare::Algorithm;
use crate::tokens::Theme;

/// How the comparison is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub is_side_by_side: bool,
    /// Whether both texts are shown in one when there is little room.
    pub is_inline_when_narrow: bool,
    pub wraps: bool,
    pub ignores_trim_whitespace: bool,
    pub hides_unchanged: bool,
    /// Whether the lines a place is inside of stand still at the top. Hiding what is unchanged turns it off.
    pub has_sticky_lines: bool,
    pub algorithm: Algorithm,
    /// Milliseconds.
    pub max_computation_time: f64,
    pub theme: Theme,
    pub font_family: String,
}

/// What two choices differ in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// How the texts are compared.
    pub comparing: bool,
    /// Whether they are side by side, or may be. A viewer that was made wider by hand can be side by side again.
    pub sides: bool,
    pub look: bool,
    pub folds: bool,
    /// Something that each text has for itself.
    pub texts: bool,
    /// Anything but the look.
    pub others: bool,
}

impl Options {
    #[must_use]
    pub fn changed_to(&self, new: &Self) -> Changed {
        let comparing = (self.algorithm, self.ignores_trim_whitespace)
            != (new.algorithm, new.ignores_trim_whitespace)
            || self
                .max_computation_time
                .total_cmp(&new.max_computation_time)
                .is_ne();
        let sides = (self.is_side_by_side, self.is_inline_when_narrow)
            != (new.is_side_by_side, new.is_inline_when_narrow);
        let folds = self.hides_unchanged != new.hides_unchanged;
        let texts = (self.wraps, &self.font_family) != (new.wraps, &new.font_family);
        let sticky_lines = self.has_sticky_lines != new.has_sticky_lines;
        Changed {
            comparing,
            sides,
            look: self.theme != new.theme,
            folds,
            texts,
            others: comparing || sides || folds || texts || sticky_lines,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Options {
        Options {
            is_side_by_side: true,
            is_inline_when_narrow: true,
            wraps: false,
            ignores_trim_whitespace: false,
            hides_unchanged: false,
            has_sticky_lines: true,
            algorithm: Algorithm::Advanced,
            max_computation_time: 5000.0,
            theme: Theme::Dark,
            font_family: "one".to_owned(),
        }
    }

    fn after(change: impl FnOnce(&mut Options)) -> Changed {
        let mut new = options();
        change(&mut new);
        options().changed_to(&new)
    }

    #[test]
    fn says_what_another_choice_differs_in() {
        let others = Changed {
            others: true,
            ..Changed::default()
        };
        assert_eq!(after(|_| {}), Changed::default());
        let look = Changed {
            look: true,
            ..Changed::default()
        };
        assert_eq!(after(|new| new.theme = Theme::Light), look);
        assert_eq!(after(|new| new.has_sticky_lines = false), others);
        let folds = Changed {
            folds: true,
            ..others
        };
        assert_eq!(after(|new| new.hides_unchanged = true), folds);
        let sides = Changed {
            sides: true,
            ..others
        };
        assert_eq!(after(|new| new.is_side_by_side = false), sides);
        assert_eq!(after(|new| new.is_inline_when_narrow = false), sides);
        let texts = Changed {
            texts: true,
            ..others
        };
        assert_eq!(after(|new| new.wraps = true), texts);
        assert_eq!(after(|new| new.font_family = "two".to_owned()), texts);
        let comparing = Changed {
            comparing: true,
            ..others
        };
        assert_eq!(after(|new| new.ignores_trim_whitespace = true), comparing);
        assert_eq!(after(|new| new.algorithm = Algorithm::Legacy), comparing);
        assert_eq!(after(|new| new.max_computation_time = 2000.0), comparing);
    }
}
