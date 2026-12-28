//! Draws a screen, and tells where it differs from what the original drew. The tests of `ui-stats` use it too.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::Case;
use kangentic_ui_settings_panel::app::{StatsAccountsApp, use_stats_accounts_app_provider};
use serde::Deserialize;

use super::pieces::pieces;

/// Each case of a recording, and the markup the original drew for it.
pub fn load(recording: &str) -> impl Iterator<Item = (Case, String)> {
    #[derive(Deserialize)]
    struct Drawn {
        output: String,
    }
    #[derive(Deserialize)]
    struct Recording {
        cases: Vec<Drawn>,
    }
    let folder = env!("CARGO_MANIFEST_DIR");
    let file = format!("{folder}/fixtures/{recording}.json");
    let text = std::fs::read_to_string(file).expect("the recording");
    let drawn: Recording = serde_json::from_str(&text).expect("a recording of markup");
    let drawn = drawn.cases.into_iter().map(|case| case.output);
    kangentic_port_fixtures::load(folder, recording)
        .into_iter()
        .zip(drawn)
}

type MakeApp = Rc<dyn Fn() -> StatsAccountsApp>;
type Show = Rc<dyn Fn() -> Element>;

#[derive(Clone, Props)]
struct RootProps {
    app: MakeApp,
    show: Show,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(RootProps { app, show }: RootProps) -> Element {
    use_stats_accounts_app_provider(|| app());
    show()
}

/// The first drawing of a screen in this app.
pub fn draw(
    app: impl Fn() -> StatsAccountsApp + 'static,
    show: impl Fn() -> Element + 'static,
) -> String {
    let app: MakeApp = Rc::new(app);
    let show: Show = Rc::new(show);
    let mut page = VirtualDom::new_with_props(Root, RootProps { app, show });
    page.rebuild_in_place();
    dioxus_ssr::render(&page)
}

/// Where the two first differ, with what stands before it.
pub fn difference(port: &str, original: &str) -> Option<String> {
    let (port, original) = (pieces(port), pieces(original));
    let count = port.len().max(original.len());
    let at = (0..count).find(|index| port.get(*index) != original.get(*index))?;
    let show = |pieces: &[String]| {
        let end = pieces.len().min(at + 3);
        pieces[at.saturating_sub(2).min(end)..end].join("\n    ")
    };
    Some(format!(
        "piece {at} of {}:\n  port\n    {}\n  original\n    {}",
        original.len(),
        show(&port),
        show(&original)
    ))
}

pub fn assert_alike(wrong: &[String]) {
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
}
