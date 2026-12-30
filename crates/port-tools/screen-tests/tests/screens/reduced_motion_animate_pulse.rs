//! Whoever asks the system for less motion sees nothing pulse. One rule of the styles stops it for all that pulses.
//!
//! So an element with nothing but the class shows it, in the page with all its styles.
use kangentic_browser_page::Media;
use serde_json::Value;

use crate::app::{load_app, mock_page};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "prefers-reduced-motion: Tailwind stock .animate-pulse > animates normally without the OS preference",
        pulses,
    ),
    (
        "prefers-reduced-motion: Tailwind stock .animate-pulse > stops animating under prefers-reduced-motion: reduce",
        stands_still,
    ),
]);

#[track_caller]
fn launch(reduced_motion: &str) -> Page {
    let how = Open {
        size: Some((1280, 800)),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[]);
    page.emulate_media(&Media {
        reduced_motion: reduced_motion.to_owned(),
        ..Media::default()
    });
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// The name of the animation that an element with this class has.
#[track_caller]
fn animation_of_the_class(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const probe = document.createElement('div');
          probe.className = 'animate-pulse';
          document.body.appendChild(probe);
          const animationName = getComputedStyle(probe).animationName;
          probe.remove();
          return animationName;
        }",
    )
}

/// Without this, the other case would also pass when the class never moved anything.
fn pulses() {
    let page = launch("no-preference");
    assert_eq!(animation_of_the_class(&page), "pulse");
}

fn stands_still() {
    let page = launch("reduce");
    let is_known =
        page.evaluate("() => window.matchMedia('(prefers-reduced-motion: reduce)').matches");
    assert_eq!(
        is_known, true,
        "the page does not know the wish of the system"
    );
    assert_eq!(animation_of_the_class(&page), "none");
}
