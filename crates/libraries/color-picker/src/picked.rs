//! What the picker decides, with no page: where a pointer is in a control, which color that makes, and whether that color
//! is told. It is `useColorManipulation` and what the two controls do in `react-colorful`.

use crate::color::{Hsva, hex_to_hsva, hsva_to_hex, is_same_hex};

/// A place in a control, or a way to go in it. The whole control is 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub left: f64,
    pub top: f64,
}

/// Where the pointer is in a control, and at its edge when it is outside.
pub fn place_in(pointer: (f64, f64), corner: (f64, f64), size: (f64, f64)) -> Place {
    Place {
        left: ((pointer.0 - corner.0) / size.0).clamp(0.0, 1.0),
        top: ((pointer.1 - corner.1) / size.1).clamp(0.0, 1.0),
    }
}

/// What one of the two controls changes of a color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Hue(f64),
    Shade { saturation: f64, brightness: f64 },
}

impl Change {
    /// A pointer on the square.
    pub fn shade_at(to: Place) -> Self {
        Self::Shade {
            saturation: 100.0 * to.left,
            brightness: 100.0 - 100.0 * to.top,
        }
    }

    /// A key on the square.
    pub fn shade_by(shown: Hsva, by: Place) -> Self {
        Self::Shade {
            saturation: (shown.saturation + 100.0 * by.left).clamp(0.0, 100.0),
            brightness: (shown.brightness - 100.0 * by.top).clamp(0.0, 100.0),
        }
    }

    /// A pointer on the bar.
    pub fn hue_at(to: Place) -> Self {
        Self::Hue(360.0 * to.left)
    }

    /// A key on the bar.
    pub fn hue_by(shown: Hsva, by: Place) -> Self {
        Self::Hue((shown.hue + 360.0 * by.left).clamp(0.0, 360.0))
    }
}

/// What the picker compares with, and changes without being drawn again.
pub struct Picked {
    /// The last color it was given.
    given: String,
    /// The color it told or was given last, and what that was made of.
    color: String,
    from: Hsva,
    now: Hsva,
}

impl Picked {
    pub fn new(color: &str) -> Self {
        let now = hex_to_hsva(color);
        Self {
            given: color.to_owned(),
            color: color.to_owned(),
            from: now,
            now,
        }
    }

    pub fn now(&self) -> Hsva {
        self.now
    }

    /// The color to show when the one it is given is not the one it told.
    pub fn give(&mut self, color: &str) -> Option<Hsva> {
        let is_other = color != self.given && !is_same_hex(color, &self.color);
        color.clone_into(&mut self.given);
        is_other.then(|| {
            color.clone_into(&mut self.color);
            self.now = hex_to_hsva(color);
            self.from = self.now;
            self.now
        })
    }

    /// The hex color to tell. One that differs from the last by less than a step of a hex color is not told.
    pub fn change(&mut self, change: Change) -> Option<String> {
        match change {
            Change::Hue(hue) => self.now.hue = hue,
            Change::Shade {
                saturation,
                brightness,
            } => (self.now.saturation, self.now.brightness) = (saturation, brightness),
        }
        let hex = hsva_to_hex(self.now);
        if self.now == self.from || is_same_hex(&hex, &self.color) {
            return None;
        }
        self.from = self.now;
        self.color.clone_from(&hex);
        Some(hex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::hsva_to_hsl_text;
    use kangentic_shared_domain::js;

    /// One change of a picker that was just drawn, asked of the library.
    #[test]
    fn tells_the_color_that_the_library_tells() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "changed") {
            let color: String = case.argument(0);
            let place = Place {
                left: case.argument(3),
                top: case.argument(4),
            };
            let mut picked = Picked::new(&color);
            let shown = picked.now();
            let change = match (
                case.argument::<String>(1).as_str(),
                case.argument::<String>(2).as_str(),
            ) {
                ("Color", "onMove") => Change::shade_at(place),
                ("Color", _) => Change::shade_by(shown, place),
                (_, "onMove") => Change::hue_at(place),
                _ => Change::hue_by(shown, place),
            };
            case.assert_returns(&picked.change(change));
        }
    }

    /// The numbers and the colors in the markup of the library.
    #[test]
    fn shows_a_color_as_the_library_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "shown") {
            let shown = Picked::new(&case.argument::<String>(0)).now();
            let round = |value: f64| js::round(value).to_string();
            case.assert_returns(&[
                hsva_to_hsl_text(shown),
                round(shown.hue),
                round(shown.saturation),
                round(shown.brightness),
            ]);
        }
    }

    #[test]
    fn a_pointer_outside_a_control_is_at_its_edge() {
        let place = |x, y| {
            let Place { left, top } = place_in((x, y), (10.0, 20.0), (200.0, 50.0));
            (left, top)
        };
        assert_eq!(place(60.0, 30.0), (0.25, 0.2));
        assert_eq!(place(9.0, 71.0), (0.0, 1.0));
        assert_eq!(place(211.0, 19.0), (1.0, 0.0));
        // A control that is not shown has no size.
        let nowhere = place_in((5.0, 0.0), (0.0, 0.0), (0.0, 0.0));
        assert!(nowhere.top.is_nan());
        assert_eq!(nowhere.left.total_cmp(&1.0), std::cmp::Ordering::Equal);
    }

    /// `tests/page/picker.spec.ts` plays the same on the library's page.
    #[test]
    fn a_given_color_is_shown_when_it_is_another_than_the_one_it_told() {
        let mut picked = Picked::new("#ff0000");
        assert_eq!(picked.give("#ff0000"), None);
        // The same color in other words.
        assert_eq!(picked.give("#F00"), None);
        assert_eq!(picked.give("#00ff00"), Some(hex_to_hsva("#00ff00")));
        assert_eq!(picked.now(), hex_to_hsva("#00ff00"));
        let told = picked.change(Change::Hue(240.0));
        assert_eq!(told.as_deref(), Some("#0000ff"));
        // Its own color comes back, and one that differs by less than a step is not told.
        assert_eq!(picked.give("#0000ff"), None);
        assert_eq!(picked.change(Change::Hue(240.01)), None);
        // Whoever refuses its color gives the old one, and that one is shown.
        assert_eq!(picked.give("#00ff00"), Some(hex_to_hsva("#00ff00")));
    }

    /// The second comes before the picker is drawn again, and goes on from the first.
    #[test]
    fn two_changes_in_a_row_are_one_color() {
        let mut picked = Picked::new("#ff0000");
        let half = Place {
            left: 0.5,
            top: 0.0,
        };
        assert_eq!(
            picked.change(Change::shade_at(half)).as_deref(),
            Some("#ff8080")
        );
        assert_eq!(
            picked.change(Change::hue_at(half)).as_deref(),
            Some("#80ffff")
        );
    }
}
