//! Each tab as it is drawn first. `drawn(element)` of `scripts/port-record-page.ts` drew the originals.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::Case;
use serde::Deserialize;
use serde_json::Value;

use super::desk::Answers;
use super::pieces::pieces;
use super::shown_tabs::{OneTab, ShownTabs};

/// Each case of a recording, and the markup the original drew for it.
fn load(recording: &str) -> impl Iterator<Item = (Case, String)> {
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

/// The time of the recordings: 2026-11-02T09:05:00Z.
const NOW: i64 = 1_793_610_300_000;

#[component]
fn Root(tab: String, state: Value) -> Element {
    let shown = use_hook(|| ShownTabs::new(&state, Answers::default(), Rc::new(|| NOW)));
    shown.provide();
    rsx! {
        OneTab { tab, state }
    }
}

fn draw(tab: String, state: Value) -> String {
    let mut page = VirtualDom::new_with_props(Root, RootProps { tab, state });
    page.rebuild_in_place();
    dioxus_ssr::render(&page)
}

/// The tags and texts. React writes `inputMode` and Dioxus `inputmode`, which HTML reads alike. React writes what is in
/// a `textarea` as its text and Dioxus as its `value`, and a page shows both alike.
fn drawn(html: &str) -> Vec<String> {
    let pieces = pieces(html).into_iter();
    let pieces = pieces.map(|piece| piece.replace(" | inputMode=", " | inputmode="));
    let parts = pieces.flat_map(|piece| match piece.split_once(" | value=") {
        Some((field, value)) if field.starts_with("<textarea") => {
            let text = (!value.is_empty()).then(|| value.to_owned());
            [Some(field.to_owned()), text]
        }
        _ => [Some(piece), None],
    });
    let mut made_up = Vec::new();
    let parts = parts.flatten();
    parts
        .map(|piece| with_numbered_ids(&piece, &mut made_up))
        .collect()
}

/// An id that no person chose is its place among them: React's `useId` and `ui-common` make up others.
fn with_numbered_ids(piece: &str, made_up: &mut Vec<String>) -> String {
    let parts = piece.split(" | ").map(|part| {
        let given = part
            .strip_prefix("id=")
            .or_else(|| part.strip_prefix("aria-controls="));
        let Some(id) = given.filter(|id| id.starts_with("_R_") || id.starts_with("card-group-")) else {
            return part.to_owned();
        };
        let place = made_up.iter().position(|known| known == id).unwrap_or_else(|| {
            made_up.push(id.to_owned());
            made_up.len() - 1
        });
        part.replace(id, &format!("made-up-{place}"))
    });
    parts.collect::<Vec<_>>().join(" | ")
}

/// Where the two first differ, with what stands before it.
fn difference(port: &str, original: &str) -> Option<String> {
    let (port, original) = (drawn(port), drawn(original));
    let count = port.len().max(original.len());
    let at = (0..count).find(|index| port.get(*index) != original.get(*index))?;
    let show = |pieces: &[String]| -> String {
        let end = pieces.len().min(at + 3);
        pieces[at.saturating_sub(2).min(end)..end]
            .iter()
            .map(|piece| format!("{piece:.400}\n    "))
            .collect()
    };
    Some(format!(
        "piece {at} of {}:\n  port\n    {}\n  original\n    {}",
        original.len(),
        show(&port),
        show(&original)
    ))
}

fn assert_drawn_alike(recording: &str) {
    let mut wrong = Vec::new();
    for (case, original) in load(recording) {
        let (tab, state): (String, Value) = (case.argument(0), case.argument(1));
        let name = format!("{tab} {state:.300}");
        let difference = difference(&draw(tab, state), &original);
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong[..wrong.len().min(3)].join("\n\n")
    );
}

#[test]
fn the_tabs_that_only_show_settings_are_drawn_the_same() {
    assert_drawn_alike("plain-tabs");
}

#[test]
fn the_tabs_that_ask_for_something_are_drawn_the_same() {
    assert_drawn_alike("config-tabs");
}

#[test]
fn the_tabs_about_looks_and_keys_are_drawn_the_same() {
    assert_drawn_alike("look-tabs");
}

#[test]
fn the_tabs_about_notifications_and_artifacts_are_drawn_the_same() {
    assert_drawn_alike("notice-tabs");
}

#[test]
fn the_agent_tab_is_drawn_the_same() {
    assert_drawn_alike("agent-tab");
}
