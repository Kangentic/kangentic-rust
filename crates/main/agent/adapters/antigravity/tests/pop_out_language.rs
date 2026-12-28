//! The language a window is told on its command line. The language is the whole process's, so this test has a process
//! of its own.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

#[expect(dead_code, reason = "the other test of the windows uses the rest")]
#[path = "pop_out/desk.rs"]
mod desk;

use kangentic_i18n::{Locale, set_language};
use kangentic_shared_types::PopOutDescriptor;

/// `pop-out-window-manager.test.ts`
#[test]
fn tells_a_window_the_language_of_the_app() {
    set_language(Locale::ZhCn);
    let window = desk::Bench::new().open(PopOutDescriptor::Stats {});
    let [who, locale] = window.arguments() else {
        panic!("{:?}", window.arguments())
    };
    assert!(who.starts_with("--kangentic-popout="));
    assert_eq!(locale, "--kangentic-locale=zh-CN");
}
