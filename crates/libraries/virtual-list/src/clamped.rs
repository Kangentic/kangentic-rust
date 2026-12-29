//! Where a scroll of the list ended, and how it is told from one of the user.

/// A scroll that went less far than it was meant to, because the page was not as high yet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clamped {
    pub target: f64,
    pub max_at_write: f64,
}

impl Clamped {
    /// `None` when the page goes as far as `target`.
    pub fn by(target: f64, max_at_write: f64) -> Option<Self> {
        (target > max_at_write + 0.5).then_some(Self {
            target,
            max_at_write,
        })
    }

    /// Whether the page, which scrolls to `max` now, has become higher since.
    pub fn can_go_on(&self, max: f64) -> bool {
        max > self.max_at_write + 0.5
    }
}

pub(crate) fn is_about(left: f64, right: f64) -> bool {
    (left - right).abs() < 1.01
}

/// The page rounds what was asked of it.
pub(crate) fn is_read_back(left: f64, right: f64) -> bool {
    (left - right).abs() < 1.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_falls_short_when_the_library_says_so() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "clamped-by") {
            let fell_short = Clamped::by(case.argument(0), case.argument(1)).is_some();
            case.assert_returns(&fell_short);
        }
    }

    #[test]
    fn two_places_are_as_near_as_the_library_takes_them() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "is-about") {
            case.assert_returns(&is_about(case.argument(0), case.argument(1)));
        }
    }
}
