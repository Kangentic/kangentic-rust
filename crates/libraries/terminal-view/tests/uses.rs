//! What the app asks of a terminal and no recording shows, because xterm has it in another form or not at all.

use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::input::touch::Touch;
use kangentic_terminal_view::model::color_code::{ColorRequest, slot};
use kangentic_terminal_view::model::line::{Attributes, Line, bg_flag};
use kangentic_terminal_view::view::{Effect, View};

use super::grid::open;

const FIVE: &str = "1\r\n2\r\n3\r\n4\r\n5";

fn view(size: [usize; 2]) -> View {
    View::new(open(size, 20), Platform::Windows, 0, |_| false)
}

/// The core writes the screen back to a window that opens later, and has no code for a link in it.
#[test]
fn leaves_the_links_of_a_program_out_for_the_core() {
    let text = "\x1b]8;;http://a.test\x07ab\x1b]8;;\x07c";
    let mut terminal = open([6, 2], 5);
    terminal.write(text);
    let has_link = |terminal: &kangentic_terminal_view::model::Terminal| {
        let line = &terminal.content().buffer().lines[0];
        assert_eq!(line.text(true, 0, None), "abc");
        line.extended(0).link != 0
            || line
                .cells()
                .any(|cell| cell.bg & bg_flag::HAS_EXTENDED != 0)
    };
    assert!(has_link(&terminal));
    let mut terminal = open([6, 2], 5);
    terminal.ignore_links();
    terminal.write(text);
    assert!(!has_link(&terminal));
}

/// xterm keeps the cells a narrower second screen no longer shows, and the core must not write them back.
#[test]
fn cuts_the_lines_of_the_second_screen_for_the_core() {
    let mut terminal = open([8, 2], 5);
    terminal.write("\x1b[?1049h\x1b[Habcdefgh");
    terminal.resize(4, 2);
    let lengths = |terminal: &kangentic_terminal_view::model::Terminal| {
        let lines = terminal.content().alternate_buffer().lines.iter();
        lines.map(Line::len).collect::<Vec<_>>()
    };
    assert_eq!(lengths(&terminal)[0], 8);
    terminal.cut_alternate_lines();
    assert_eq!(lengths(&terminal), [4, 4]);
    let line = &terminal.content().alternate_buffer().lines[0];
    assert_eq!(line.text(true, 0, None), "abcd");
}

/// The core reads both screens, whichever is in use.
#[test]
fn shows_the_core_both_screens_while_a_program_uses_the_second() {
    let mut terminal = open([6, 2], 5);
    terminal.write("one\x1b[?1049h\x1b[Htwo");
    let content = terminal.content();
    assert!(content.is_alternate());
    assert_eq!(content.normal_buffer().lines[0].text(true, 0, None), "one");
    assert_eq!(
        content.alternate_buffer().lines[0].text(true, 0, None),
        "two"
    );
    assert_eq!(content.buffer().lines[0].text(true, 0, None), "two");
}

/// The core ends what it writes back with this style, so the program goes on in its own colors.
#[test]
fn tells_the_core_the_style_of_the_next_letter() {
    let mut terminal = open([6, 2], 5);
    terminal.write("\x1b[1;31;48;5;17;4:3ma");
    let style = *terminal.content().attributes();
    let line = &terminal.content().buffer().lines[0];
    let cell = line.cell(0).unwrap();
    assert_eq!((style.fg, style.bg), (cell.fg, cell.bg));
    assert_eq!(style.extended, line.extended(0));
    assert_ne!(style, Attributes::default());
}

/// Bells, titles, copies and questions about colors reach the page, in the order the program wrote them.
#[test]
fn hands_the_page_what_a_program_says() {
    let mut view = view([12, 3]);
    view.take_effects();
    view.write("\x07\x1b]2;title\x07\x1b]52;c;aGk=\x07\x1b]10;?\x07");
    let told: Vec<String> = view
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Bell => Some("bell".to_owned()),
            Effect::Title(title) => Some(title),
            Effect::Clipboard(data) => Some(data),
            Effect::Colors(requests) => {
                assert_eq!(requests, [ColorRequest::Report(slot::FOREGROUND)]);
                Some("colors".to_owned())
            }
            _ => None,
        })
        .collect();
    assert_eq!(told, ["bell", "title", "c;aGk=", "colors"]);
}

/// The slider has a color of its own while it is held.
#[test]
fn says_whether_the_scrollbar_is_held() {
    let mut view = view([6, 3]);
    view.set_cell_size(10.0, 20.0);
    view.write(FIVE);
    view.frame();
    assert!(!view.is_bar_dragged());
    let _ = view.press_bar(5.0, 5.0, 2);
    assert!(!view.is_bar_dragged(), "only the left button holds it");
    let _ = view.press_bar(5.0, 5.0, 0);
    assert!(view.is_bar_dragged());
    view.release_bar();
    assert!(!view.is_bar_dragged());
}

/// A finger can come down before the font is measured, and then no line has a height.
#[test]
fn a_finger_scrolls_nothing_before_a_cell_has_a_size() {
    let keys = |has_size: bool| {
        let mut view = view([6, 3]);
        if has_size {
            view.set_cell_size(10.0, 20.0);
        }
        view.write("\x1b[?1049h");
        let finger = |y| [Touch { id: 0, x: 5.0, y }];
        let _ = view.touch_start(&finger(5.0), 0.0, true);
        let _ = view.touch_move(&finger(55.0), 16.0);
        let effects = view.take_effects().into_iter();
        effects
            .filter(|effect| matches!(effect, Effect::Send(_)))
            .count()
    };
    assert_eq!(keys(false), 0);
    assert_eq!(keys(true), 2);
}

/// The text box follows the cursor for an input method, and stays when the cursor is out of sight.
#[test]
fn knows_whether_the_cursor_is_in_view() {
    let mut terminal = open([6, 3], 20);
    terminal.write(FIVE);
    let is_in_view = |terminal: &kangentic_terminal_view::model::Terminal| {
        terminal.content().buffer().is_cursor_in_view()
    };
    assert!(is_in_view(&terminal));
    terminal.scroll_lines(-1);
    assert!(!is_in_view(&terminal));
    terminal.write("\x1b[A");
    assert!(is_in_view(&terminal));
}

#[test]
fn a_line_is_empty_only_without_columns() {
    assert!(Line::new(0, &Attributes::default(), false).is_empty());
    assert!(!Line::new(1, &Attributes::default(), false).is_empty());
}

/// The lines are a ring of slots. After 5 lines in 4 slots the first line is in the second slot, so one slot is above it.
#[test]
fn a_line_above_the_first_is_there_only_as_far_as_the_first_slot() {
    let mut terminal = open([6, 4], 0);
    let text = |terminal: &kangentic_terminal_view::model::Terminal, row: i32| {
        let line = terminal.content().buffer().line_at(row);
        line.map(|line| line.text(true, 0, None))
    };
    assert_eq!(text(&terminal, -1), None);
    terminal.write(FIVE);
    assert_eq!(text(&terminal, 0).as_deref(), Some("2"));
    assert_eq!(text(&terminal, -1).as_deref(), Some("5"));
    assert_eq!(text(&terminal, -2), None);
}

/// xterm adds a mark for every one it is asked for. A row that holds more than that already gets none.
#[test]
fn a_row_full_of_marks_takes_no_repeated_ones() {
    let mut terminal = open([6, 2], 5);
    terminal.write(&format!("a{}", "\u{301}".repeat(40_000)));
    let units = terminal.content().buffer().lines[0].units(0);
    assert_eq!(units, 40_001);
    terminal.write("\x1b[5b");
    let buffer = terminal.content().buffer();
    assert_eq!(buffer.lines[0].units(0), units);
    assert_eq!((buffer.x, buffer.y), (1, 0));
}
