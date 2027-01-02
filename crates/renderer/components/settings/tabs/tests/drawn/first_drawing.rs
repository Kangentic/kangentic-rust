//! Each tab as it is drawn first. `drawn(element)` of `scripts/port-record-page.ts` drew the originals.

use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_port_fixtures::Case;
use kangentic_ui_hooks::format::datetime::{LocalTime, Moment};
use kangentic_ui_settings_panel::settings::mcp_tool_manifest::MCP_TOOL_MANIFEST;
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

/// An id that no person chose is its place among them: React's `useId`, `ui-common` and the drag make up others.
fn with_numbered_ids(piece: &str, made_up: &mut Vec<String>) -> String {
    let parts = piece.split(" | ").map(|part| {
        let given = part
            .strip_prefix("id=")
            .or_else(|| part.strip_prefix("aria-controls="))
            .or_else(|| part.strip_prefix("aria-describedby="));
        let Some(id) = given.filter(|id| {
            ["_R_", "card-group-", "DndDescribedBy-"]
                .iter()
                .any(|start| id.starts_with(start))
        }) else {
            return part.to_owned();
        };
        let place = made_up
            .iter()
            .position(|known| known == id)
            .unwrap_or_else(|| {
                made_up.push(id.to_owned());
                made_up.len() - 1
            });
        part.replace(id, &format!("made-up-{place}"))
    });
    parts.collect::<Vec<_>>().join(" | ")
}

/// The markup without the help of a drag, which the original draws only after its first drawing. The walks compare it.
fn without_drag_help(html: &str) -> String {
    let mut html = html.to_owned();
    for start in ["<div id=\"DndDescribedBy", "<div id=\"DndLiveRegion"] {
        while let Some(from) = html.find(start) {
            let to = html[from..].find("</div>").expect("a closed tag") + "</div>".len();
            html.replace_range(from..from + to, "");
        }
    }
    html
}

/// Where the two first differ, with what stands before it.
fn difference(port: &str, original: &str) -> Option<String> {
    let (port, original) = (drawn(&without_drag_help(port)), drawn(original));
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

/// What the original drew under UTC, as it is where this test runs: the rows of accounts read the computer's own zone.
/// It drew in 2026, so it wrote a time of that year without it.
fn in_this_zone(original: String, state: &Value) -> String {
    fn write<'a>(moment: impl Into<Moment<'a>>) -> [String; 2] {
        write_as(moment, LocalTime::format_month_day_time)
    }
    fn write_as<'a>(
        moment: impl Into<Moment<'a>>,
        format: impl Fn(&LocalTime, Moment<'a>) -> String,
    ) -> [String; 2] {
        let moment = moment.into();
        let here = LocalTime {
            zone: TimeZone::system(),
            ..LocalTime::now()
        };
        let recorded = LocalTime {
            now: 1_792_518_660_000.0,
            zone: TimeZone::UTC,
            ..here.clone()
        };
        [format(&recorded, moment), format(&here, moment)]
    }
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let cards = list(&state["accounts"]["cards"]);
    let accounts = cards.iter().flat_map(|card| list(&card["accounts"]));
    let moments = accounts.flat_map(|account| {
        let windows = list(&account["lastUsage"]).into_iter();
        let resets =
            windows.filter_map(|window| Some(write(window["resetsAt"].as_f64()? * 1000.0)));
        resets
            .chain(account["refusedAt"].as_str().map(write))
            .collect::<Vec<_>>()
    });
    let phones = list(&state["phones"]["devices"]);
    let phone_moments = phones.iter().flat_map(|phone| {
        let since = phone["connectionStateSince"]
            .as_str()
            .filter(|since| !since.is_empty());
        let since = since.map(|since| {
            let tip = write_as(since, LocalTime::format_date_time);
            [write_as(since, LocalTime::format_short_date_time), tip]
        });
        let paired = phone["pairedAt"].as_str();
        let since = since.into_iter().flatten();
        since.chain(paired.map(|paired| write_as(paired, LocalTime::format_date)))
    });
    let hosts = list(&state["ssh"]["hosts"]);
    let host_moments = hosts.iter().flat_map(|host| {
        let since = host["since"].as_str().filter(|since| !since.is_empty());
        let since = since.map(|since| {
            let tip = write_as(since, LocalTime::format_date_time);
            [write_as(since, LocalTime::format_short_date_time), tip]
        });
        since.into_iter().flatten()
    });
    let moments = moments.chain(phone_moments).chain(host_moments);
    // Each once, so that no text is moved twice.
    let mut moments: Vec<_> = moments.collect();
    moments.sort();
    moments.dedup();
    let marked = moments.iter().enumerate();
    let marked = marked.fold(original, |text, (index, [utc, _])| {
        text.replace(utc, &format!("<moment {index}>"))
    });
    let written = moments.iter().enumerate();
    written.fold(marked, |text, (index, [_, here])| {
        text.replace(&format!("<moment {index}>"), here)
    })
}

/// The newer original says something else of one tool and has more of them. The recordings of the settings panel hold
/// what it says. A new tool is drawn as the one before it.
fn with_newer_tools(tab: &str, mut original: String) -> String {
    if tab != "mcpServer" || !original.contains("Move Task to Project") {
        return original;
    }
    let old = "relocate a To Do task to another project&#x27;s board";
    assert!(original.contains(old), "the old text of the tool is there");
    let mut tools = MCP_TOOL_MANIFEST.iter();
    let tool = tools.find(|tool| tool.name == "kangentic_move_task_to_project");
    original = original.replace(old, tool.expect("the tool").blurb);
    const END: &str = "</button></li>";
    for (before, tool) in MCP_TOOL_MANIFEST.iter().zip(&MCP_TOOL_MANIFEST[1..]) {
        if original.contains(&format!(">{}{END}", tool.label)) || before.category != tool.category {
            continue;
        }
        let row_end = original.find(&format!(">{}{END}", before.label));
        let row_end = row_end.expect("the tool before it") + before.label.len() + END.len() + 1;
        let row_start = original[..row_end].rfind("<li").expect("its row");
        let row = original[row_start..row_end]
            .replace(before.blurb, tool.blurb)
            .replace(before.label, tool.label);
        original.insert_str(row_end, &row);
        let group = format!("mcp-tool-group-{}-toggle", tool.category.as_str());
        let group = original.find(&group).expect("its group");
        let count_end = group + original[group..].find("</span></span>").expect("its count");
        let count_start = original[..count_end].rfind('>').expect("its count") + 1;
        let count: usize = original[count_start..count_end].parse().expect("a number");
        original.replace_range(count_start..count_end, &(count + 1).to_string());
    }
    original
}

fn assert_drawn_alike(recording: &str) {
    let mut wrong = Vec::new();
    for (case, original) in load(recording) {
        let (tab, state): (String, Value) = (case.argument(0), case.argument(1));
        let name = format!("{tab} {:.300}", state.to_string());
        // An update waits for an end or a start of the app since 0.74.0, and its setting says so.
        let original = in_this_zone(original, &state).replace(
            "Install new versions on their own while no agent is working.",
            "Install new versions when you close or open Kangentic.",
        );
        let original = with_newer_tools(&tab, original);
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
    assert_drawn_alike("newer/privacy-tab");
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
fn the_tabs_with_a_sortable_list_are_drawn_the_same() {
    assert_drawn_alike("list-tabs");
}

#[test]
fn the_tabs_about_accounts_and_the_index_are_drawn_the_same() {
    assert_drawn_alike("account-tabs");
}

#[test]
fn the_dictation_tab_is_drawn_the_same() {
    assert_drawn_alike("dictation-tab");
}

#[test]
fn the_mobile_devices_tab_is_drawn_the_same() {
    assert_drawn_alike("mobile-tab");
}

#[test]
fn the_ssh_tab_is_drawn_the_same() {
    assert_drawn_alike("ssh-tab");
}

#[test]
fn the_agent_tab_is_drawn_the_same() {
    assert_drawn_alike("agent-tab");
}
