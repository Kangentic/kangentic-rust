//! What a program hears from the screen when it asks its terminal. The emulator has the recordings of xterm.js. This holds
//! that its answers come through, with the cursor that a window has.

use kangentic_pty_output::buffer::headless_frame::HeadlessFrame;
use kangentic_pty_screen_grid::ScreenGrid;

#[test]
fn a_program_hears_what_a_window_would_say() {
    let mut screen = HeadlessFrame::new(ScreenGrid::new, 80, 24, 0);
    // An answer to this one would pile up, because nobody waits for it.
    screen.write("one\r\ntwo\x1b[?2004h\x1b[5n");
    for (question, answer) in [
        ("\x1b[c", "\x1b[?1;2c"),
        ("\x1b[>c", "\x1b[>0;276;0c"),
        ("\x1b[5n", "\x1b[0n"),
        ("\x1b[6n", "\x1b[2;4R"),
        ("\x1b[?6n", "\x1b[?2;4R"),
        ("\x1b[?2004$p", "\x1b[?2004;1$y"),
        ("\x1b[?12$p", "\x1b[?12;1$y"),
        ("\x1b[4$p", "\x1b[4;2$y"),
        ("\x1bP$q q\x1b\\", "\x1bP1$r1 q\x1b\\"),
        ("\x1bP$qr\x1b\\", "\x1bP1$r1;24r\x1b\\"),
    ] {
        assert_eq!(
            screen.answer(question).as_deref(),
            Some(answer),
            "{question:?}"
        );
    }
    assert_eq!(screen.answer("\x1b]11;?\x07"), None, "a color is not told");
}
