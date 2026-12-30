//! What of the app's own page moves the window around it.

use kangentic_browser_pane::Rect;

use super::rest_of;

/// The areas in pixels of the screen, as ones that do not overlap. The page gives them in its own pixels and in its own
/// order, and one that begins with a no is cut out of all before it. `scale` is how many pixels of the screen one of the page's is.
pub(super) fn title_areas(areas: &[(bool, Rect)], scale: f64) -> Vec<Rect> {
    #[expect(clippy::cast_possible_truncation, reason = "a screen is far smaller")]
    let pixels = |length: i32| (f64::from(length) * scale).round() as i32;
    let mut title: Vec<Rect> = Vec::new();
    for (moves, area) in areas {
        let (left, top) = (pixels(area.x), pixels(area.y));
        let (right, bottom) = (pixels(area.x + area.width), pixels(area.y + area.height));
        let area = Rect::new(left, top, right - left, bottom - top);
        // One that lies over another takes its place.
        title = title
            .into_iter()
            .flat_map(|part| rest_of(part, area))
            .collect();
        if *moves {
            title.push(area);
        }
    }
    title.retain(|part| !part.is_empty());
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(title: &[Rect], x: i32, y: i32) -> usize {
        let is_in = |area: &&Rect| {
            (area.x..area.x + area.width).contains(&x)
                && (area.y..area.y + area.height).contains(&y)
        };
        title.iter().filter(is_in).count()
    }

    #[test]
    fn the_page_takes_back_what_lies_in_its_title_bar() {
        let bar = (true, Rect::new(0, 0, 500, 20));
        let button = (false, Rect::new(100, 0, 50, 20));
        let name = (true, Rect::new(110, 5, 10, 5));
        let title = title_areas(&[bar, button, name], 2.0);
        // Twice as many pixels on the screen.
        assert_eq!([covers(&title, 999, 39), covers(&title, 999, 40)], [1, 0]);
        assert_eq!([covers(&title, 199, 10), covers(&title, 200, 0)], [1, 0]);
        assert_eq!(covers(&title, 300, 0), 1);
        assert_eq!(covers(&title, 220, 10), 1, "a later area counts again");
        assert_eq!(title_areas(&[button], 1.0), []);
    }

    #[test]
    fn an_area_over_another_counts_once() {
        let title = title_areas(
            &[
                (true, Rect::new(0, 0, 50, 20)),
                (true, Rect::new(40, 10, 50, 20)),
            ],
            1.0,
        );
        assert_eq!(covers(&title, 45, 15), 1);
        assert_eq!([covers(&title, 5, 5), covers(&title, 80, 25)], [1, 1]);
    }
}
