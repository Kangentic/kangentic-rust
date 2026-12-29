//! Broken output through all that a page has, not only the grid: the view, its search, its selection and new sizes.

use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::input::compose::TextBox;
use kangentic_terminal_view::view::{Timer, View};
use proptest::collection::vec;
use proptest::prelude::*;

use super::grid::{open, output};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// A new size comes between two pieces, so also in the middle of a code, and can be a single cell. An agent that
    /// prints a broken file must not take the app down with it.
    #[test]
    fn no_output_stops_a_view_that_is_resized_on_the_way(
        pieces in vec((output(), 1_usize..24, 1_usize..7), 1..7),
    ) {
        let mut view = View::new(open([10, 4], 20), Platform::Linux, 1, |_| true);
        view.set_cell_size(10.0, 20.0);
        let mut last_rows = 4;
        for (piece, columns, rows) in &pieces {
            view.write(piece);
            view.select_all();
            let _ = view.selected_text();
            view.resize(*columns, *rows);
            view.find("a", true);
            view.run(&Timer::FindAgain, &TextBox::default());
            view.scroll_lines(-3);
            view.frame();
            view.take_effects();
            last_rows = *rows;
        }
        // The next program finds a terminal that works.
        view.write("\x18\x1b\\\x1bcok");
        let buffer = view.content().buffer();
        prop_assert!(buffer.lines.len() <= last_rows + 20);
        prop_assert_eq!(buffer.lines[0].text(true, 0, None), "ok");
    }
}
