//! What of a Browser pane's page shows.
//!
//! In the original the page is an element, so the app draws over it. Here it is a window that lies over the app, and
//! whatever the app has to show there needs a way through. [`cover`] picks one of three:
//!
//! - The page shows, with a hole for each thing the app has over it. Dialogs, menus and tips show through the holes.
//! - A picture of the page shows, and its window is out of sight. That is for what holes cannot do: Mark mode, which
//!   draws on the page, a dialog that dims all of it, and a pane on the move, whose window would trail behind.
//! - Nothing of it shows: a pane that is hidden, a page that has not drawn yet, or one that crashed.

use crate::webview_types::Rect;

/// How wide the line along the edge is that says an agent is at work: `ring-2`, and the one of `kng-designer-edge`.
const RING_WIDTH: f64 = 2.0;

/// What the pane has around its page.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "they are separate facts, each with its own reason"
)]
pub struct CoverState {
    /// The pane shows, and its page has something to show.
    pub is_there: bool,
    /// Mark mode is on.
    pub is_marking: bool,
    /// An agent has the page: the user's mouse does not reach it, and a ring shows that.
    pub is_blocking: bool,
    /// The app has a line along the page's edge, and the page takes the mouse all the same.
    pub has_edge: bool,
    /// The pane changed its place a moment ago.
    pub is_moving: bool,
}

/// Where the things are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoverPlaces {
    /// The page's place in the window. `None` when it has none.
    pub page: Option<Rect>,
    /// What belongs to the pane and is always over the page: the annotation bar, and the words that an agent drives.
    pub own: Vec<Rect>,
    /// What belongs to the rest of the app and lies over the pane.
    pub others: Vec<Rect>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cover {
    Nothing,
    Picture,
    Page { cuts: Vec<Rect> },
}

/// The part of `rect` that is in `area`.
fn within(area: &Rect, rect: &Rect) -> Option<Rect> {
    let left = rect.left.max(area.left);
    let top = rect.top.max(area.top);
    let part = Rect::new(
        left,
        top,
        rect.right.min(area.right) - left,
        rect.bottom.min(area.bottom) - top,
    );
    part.has_area().then_some(part)
}

fn covers_all(area: &Rect, rect: &Rect) -> bool {
    rect.left <= area.left
        && rect.top <= area.top
        && rect.right >= area.right
        && rect.bottom >= area.bottom
}

/// The four sides of the ring.
fn ring(page: &Rect) -> [Rect; 4] {
    [
        Rect::new(page.left, page.top, page.width, RING_WIDTH),
        Rect::new(page.left, page.bottom - RING_WIDTH, page.width, RING_WIDTH),
        Rect::new(page.left, page.top, RING_WIDTH, page.height),
        Rect::new(page.right - RING_WIDTH, page.top, RING_WIDTH, page.height),
    ]
}

#[must_use]
pub fn cover(state: CoverState, places: &CoverPlaces) -> Cover {
    let page = places.page.filter(Rect::has_area);
    let Some(page) = page.filter(|_| state.is_there) else {
        return Cover::Nothing;
    };
    let is_covered = places.others.iter().any(|other| covers_all(&page, other));
    if state.is_marking || state.is_moving || is_covered {
        return Cover::Picture;
    }
    let sides = if state.is_blocking || state.has_edge {
        ring(&page).to_vec()
    } else {
        Vec::new()
    };
    let mut cuts = Vec::<Rect>::new();
    for rect in sides.iter().chain(&places.own).chain(&places.others) {
        let Some(part) = within(&page, rect) else {
            continue;
        };
        if !cuts.iter().any(|cut| covers_all(&part, cut)) {
            cuts.push(part);
        }
    }
    Cover::Page { cuts }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THERE: CoverState = CoverState {
        is_there: true,
        is_marking: false,
        is_blocking: false,
        has_edge: false,
        is_moving: false,
    };

    fn page() -> Option<Rect> {
        Some(Rect::new(100.0, 50.0, 400.0, 300.0))
    }

    fn with(others: Vec<Rect>) -> CoverPlaces {
        CoverPlaces {
            page: page(),
            own: Vec::new(),
            others,
        }
    }

    #[test]
    fn a_page_with_nothing_over_it_is_whole() {
        assert_eq!(
            cover(THERE, &with(Vec::new())),
            Cover::Page { cuts: Vec::new() }
        );
    }

    #[test]
    fn a_menu_gets_a_hole_no_larger_than_the_page() {
        let menu = Rect::new(450.0, 40.0, 200.0, 100.0);
        let beside = Rect::new(500.0, 50.0, 100.0, 100.0);
        let cuts = vec![Rect::new(450.0, 50.0, 50.0, 90.0)];
        assert_eq!(
            cover(THERE, &with(vec![menu, beside])),
            Cover::Page { cuts }
        );
    }

    #[test]
    fn a_dialog_that_dims_the_whole_page_is_over_a_picture() {
        let dim = Rect::new(0.0, 0.0, 1280.0, 800.0);
        assert_eq!(cover(THERE, &with(vec![dim])), Cover::Picture);
        // The bar of the pane itself never hides the page, however small the pane is.
        let bar = CoverPlaces {
            page: page(),
            own: vec![dim],
            others: Vec::new(),
        };
        assert!(matches!(cover(THERE, &bar), Cover::Page { .. }));
    }

    #[test]
    fn marking_and_moving_are_over_a_picture() {
        let marking = CoverState {
            is_marking: true,
            is_blocking: true,
            ..THERE
        };
        let moving = CoverState {
            is_moving: true,
            ..THERE
        };
        assert_eq!(cover(marking, &with(Vec::new())), Cover::Picture);
        assert_eq!(cover(moving, &with(Vec::new())), Cover::Picture);
    }

    #[test]
    fn an_agent_at_work_shows_its_ring_and_its_words() {
        let blocking = CoverState {
            is_blocking: true,
            ..THERE
        };
        let label = Rect::new(250.0, 320.0, 100.0, 20.0);
        let places = CoverPlaces {
            page: page(),
            own: vec![label],
            others: Vec::new(),
        };
        let cuts = vec![
            Rect::new(100.0, 50.0, 400.0, 2.0),
            Rect::new(100.0, 348.0, 400.0, 2.0),
            Rect::new(100.0, 50.0, 2.0, 300.0),
            Rect::new(498.0, 50.0, 2.0, 300.0),
            label,
        ];
        assert_eq!(cover(blocking, &places), Cover::Page { cuts });
    }

    #[test]
    fn a_line_of_the_app_along_the_page_shows() {
        let edged = CoverState {
            has_edge: true,
            ..THERE
        };
        let cuts = vec![
            Rect::new(100.0, 50.0, 400.0, 2.0),
            Rect::new(100.0, 348.0, 400.0, 2.0),
            Rect::new(100.0, 50.0, 2.0, 300.0),
            Rect::new(498.0, 50.0, 2.0, 300.0),
        ];
        assert_eq!(cover(edged, &with(Vec::new())), Cover::Page { cuts });
    }

    #[test]
    fn a_page_that_is_not_there_stays_away_whatever_is_over_it() {
        let hidden = CoverState {
            is_there: false,
            is_marking: true,
            is_blocking: true,
            has_edge: true,
            is_moving: true,
        };
        assert_eq!(cover(hidden, &with(Vec::new())), Cover::Nothing);
        let no_box = CoverPlaces {
            page: Some(Rect::new(100.0, 50.0, 0.0, 300.0)),
            ..CoverPlaces::default()
        };
        assert_eq!(cover(THERE, &no_box), Cover::Nothing);
        assert_eq!(cover(THERE, &CoverPlaces::default()), Cover::Nothing);
    }
}
