//! The plain functions of the artifact views beside the originals. `fixtures/record/logic.ts` has the inputs.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a case that does not read as expected fails its test"
)]

use kangentic_port_fixtures::load;
use kangentic_shared_content::artifacts::viewer_protocol::{ViewerInsets, ViewerViewState};
use kangentic_shared_types::{
    ArtifactPickedElement, LocalArtifact, LocalArtifactPublished, Number, TaskArtifact,
    TaskArtifactChanges, ViewerRect, ViewerVersionRef,
};
use kangentic_ui_artifacts::artifacts::artifact_draft::{
    draft_add_artifact, draft_name_of, draft_remove_artifact, draft_rename_artifact, links_to_add,
    preview_artifacts,
};
use kangentic_ui_artifacts::artifacts::view::artifact_notes_model::{
    add_image_note, add_note, add_stroke, can_add_note, can_send, clear_pending, image_numbers,
    images_to_send, note_pick, notes_to_send, notes_version, place_pick, read_notes_draft,
    remove_note, update_note, viewer_marks, without_notes,
};
use kangentic_ui_artifacts::artifacts::view::artifacts_view_model::{
    ORIGINAL, artifact_bytes, artifact_card_kind, building_version_of, link_name,
    pair_links_with_local_copies, shown_version, versions_bytes, versions_newest_first,
};
use kangentic_ui_artifacts::artifacts::view::mark_note_place::{PlaceBox, place_note_field};
use kangentic_ui_artifacts::artifacts::view::overview_layout::{
    OverviewLayout, OverviewSize, fit_layout, full_size_layout, held_overview, room_under,
    shift_into_view,
};
use kangentic_ui_artifacts::artifacts::view::publish_button_state::publish_button_state;
use kangentic_ui_artifacts::artifacts::view::timeline_model::{
    dot_shows, first_shown_card, stop_at, stops_to_draw, tick_at, timeline_layout, timeline_stops,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// The value with its keys in the order of the alphabet. Nobody sees the order of these objects.
fn sorted(value: impl Serialize) -> Value {
    let mut value = serde_json::to_value(value).expect("a value of the port serializes");
    value.sort_all_objects();
    value
}

/// One value of a step, as the type the port takes.
fn value<T: DeserializeOwned>(step: &[Value], index: usize) -> T {
    let value = step.get(index).cloned().unwrap_or_default();
    serde_json::from_value(value).expect("a step has the values its action takes")
}

fn take(draft: &Shared<ArtifactNotesDraft>, step: &[Value]) -> Shared<ArtifactNotesDraft> {
    let name: String = value(step, 0);
    match name.as_str() {
        "stroke" => add_stroke(
            draft,
            value(step, 1),
            &value::<String>(step, 2),
            value(step, 3),
            value(step, 4),
        ),
        "pick" => {
            let element: ArtifactPickedElement = value(step, 3);
            place_pick(
                draft,
                value(step, 1),
                &value::<String>(step, 2),
                note_pick(&element),
                &value(step, 4),
            )
        }
        "note" => add_note(
            draft,
            &value::<String>(step, 1),
            &value(step, 2),
            &value::<String>(step, 3),
        ),
        "image" => add_image_note(
            draft,
            value(step, 1),
            &value(step, 2),
            &value::<String>(step, 3),
        ),
        "update" => update_note(draft, &value::<String>(step, 1), &value::<String>(step, 2)),
        "remove" => remove_note(draft, &value::<String>(step, 1)),
        "without" => without_notes(draft, &value::<Vec<String>>(step, 1)),
        "clear" => clear_pending(draft),
        _ => panic!("no action {name}"),
    }
}

fn version(number: i32) -> ViewerVersionRef {
    ViewerVersionRef::Number(number.into())
}

/// `is_same` says whether the step gave the draft it was given, which decides what is saved and told again.
fn readings(draft: &ArtifactNotesDraft, is_same: bool) -> Value {
    json!({
        "same": is_same,
        "draft": draft,
        "empty": draft.is_empty(),
        "can": (["", " ", "x"].map(|text| (can_add_note(draft, text), can_send(draft, text)))),
        "numbers": image_numbers(&draft.notes).into_iter().collect::<Vec<_>>(),
        "images": images_to_send(draft),
        "notes": notes_to_send(draft),
        "version": notes_version(draft, &version(7)),
        "marks": ([ORIGINAL, version(1), version(2)].map(|version| viewer_marks(draft, &version))),
    })
}

#[test]
fn notes_go_through_the_same_states() {
    for case in load(CRATE, "notes-scenes") {
        let scene: Vec<Vec<Value>> = case.argument(0);
        let mut draft = ArtifactNotesDraft::empty();
        let mut states = vec![readings(&draft, true)];
        let first_shown = scene.len().saturating_sub(6);
        for (index, step) in scene.iter().enumerate() {
            let before = draft;
            draft = take(&before, step);
            if index >= first_shown {
                states.push(readings(&draft, draft == before));
            }
        }
        case.assert_returns(&sorted(states));
    }
}

#[test]
fn a_saved_draft_reads_the_same() {
    for case in load(CRATE, "notes-read") {
        // An `undefined` draft is one that was never saved.
        let saved = case
            .raw_argument(0)
            .filter(|value| value.get("$js").is_none());
        case.assert_returns(&read_notes_draft(saved.unwrap_or(&Value::Null)));
    }
}

#[test]
fn an_artifact_reads_the_same() {
    for case in load(CRATE, "artifact-record") {
        let record: LocalArtifact = case.argument(0);
        let picked = [
            None,
            Some(ORIGINAL),
            Some(version(1)),
            Some(version(2)),
            Some(version(9)),
        ];
        let newest: Vec<Number> = versions_newest_first(&record)
            .iter()
            .map(|version| version.number)
            .collect();
        case.assert_returns(&json!({
            "kind": artifact_card_kind(&record),
            "bytes": [Number::new(artifact_bytes(&record)), Number::new(versions_bytes(&record.versions))],
            "newest": newest,
            "shown": picked.map(|picked| shown_version(&record, picked.as_ref())),
            "building": ([None, Some(0), Some(1), Some(3), Some(4)]
                .map(|latest| building_version_of(&record, latest.map(Number::from)))),
            "stops": timeline_stops(&record),
        }));
    }
}

#[test]
fn a_link_has_the_same_name_and_copy() {
    for case in load(CRATE, "link-names") {
        let links: Vec<TaskArtifact> = case.argument(1);
        let local: Vec<LocalArtifact> = case.argument(2);
        case.assert_returns(&link_name(&case.argument::<String>(0), &links, &local));
    }
    for case in load(CRATE, "link-copies") {
        let local: Vec<LocalArtifact> = case.argument(1);
        let pairs = pair_links_with_local_copies(&case.argument::<Vec<String>>(0), &local);
        let copies: Vec<_> = pairs
            .copy_by_link
            .iter()
            .map(|(url, copy)| (url, &copy.id))
            .collect();
        let own: Vec<_> = pairs.own_cards.iter().map(|card| &card.id).collect();
        case.assert_returns(&json!({ "copies": copies, "own": own }));
    }
}

#[test]
fn the_timeline_stands_in_the_same_places() {
    for case in load(CRATE, "timeline-places") {
        let count: usize = case.argument(0);
        let width: f64 = case.argument(1);
        let layout = timeline_layout(count, width);
        let mut record: LocalArtifact = artifact_with_versions(count);
        record.original = None;
        let stops = timeline_stops(&record);
        assert_eq!(stops.len(), count);
        let numbers = |values: Vec<f64>| values.into_iter().map(Number::new).collect::<Vec<_>>();
        let shown = Number::from(layout.shown_cards);
        case.assert_returns(&json!({
            "layout": [shown, Number::new(layout.card_width), Number::new(layout.pitch)],
            "ticks": numbers((0..count).map(|index| tick_at(&layout, count, width, index)).collect()),
            "hits": ([-500.0, 0.0, 1.0, width / 3.0, width / 2.0, width, width + 500.0]
                .map(|x| stop_at(&layout, count, width, x))),
            "first": (0..count).map(|index| first_shown_card(&layout, count, index)).collect::<Vec<_>>(),
            "dots": (0..count).map(|index| dot_shows(count, index)).collect::<Vec<_>>(),
            "drawn": (0..count)
                .map(|index| stops_to_draw(&layout, &stops, index).iter().map(|stop| &stop.version).collect())
                .collect::<Vec<Vec<_>>>(),
        }));
    }
}

fn artifact_with_versions(count: usize) -> LocalArtifact {
    let saved_at = "2026-12-01T10:00:00.000Z";
    let versions: Vec<Value> = (1..=count)
        .map(|number| json!({ "number": number, "savedAt": saved_at, "bytes": 1 }))
        .collect();
    serde_json::from_value(json!({
        "id": "art-1", "taskId": "task-1", "name": "Pricing page", "kind": "page", "original": null,
        "versions": versions, "nextVersion": count + 1, "createdAt": saved_at, "updatedAt": saved_at,
    }))
    .expect("a record reads")
}

#[test]
fn the_overview_stands_in_the_same_places() {
    let plain = |layout: &OverviewLayout| {
        [
            Number::from(layout.columns),
            Number::new(layout.width),
            Number::new(layout.zoom),
        ]
    };
    for case in load(CRATE, "overview-layout") {
        let view = OverviewSize {
            width: case.argument(0),
            height: case.argument(1),
        };
        let cards = case.argument(2);
        let fit = fit_layout(view, cards, 170.0);
        let under = Number::new(room_under(cards, fit.columns));
        case.assert_returns(&(plain(&full_size_layout(view.width)), plain(&fit), under));
    }
    for case in load(CRATE, "overview-held") {
        let place = ViewerViewState {
            x: case.argument(0),
            y: case.argument(1),
            zoom: case.argument(2),
            fit: None,
        };
        let cards = OverviewSize {
            width: 976.0,
            height: case.argument(3),
        };
        let view = OverviewSize {
            width: 1001.0,
            height: 600.0,
        };
        case.assert_returns(&held_overview(&place, cards, view, case.argument(4)));
    }
    for case in load(CRATE, "shift-into-view") {
        let shift = shift_into_view(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&Number::new(shift));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PublishInput {
    can_publish: bool,
    shown: Option<ViewerVersionRef>,
    pdf: bool,
    #[serde(default)]
    published: Option<LocalArtifactPublished>,
    #[serde(default)]
    publishing_version: Option<Number>,
}

#[test]
fn the_publish_button_says_the_same() {
    for case in load(CRATE, "publish-button") {
        let input: PublishInput = case.argument(0);
        case.assert_returns(&publish_button_state(
            input.can_publish,
            input.shown.as_ref(),
            input.pdf,
            input.published.as_ref(),
            input.publishing_version,
        ));
    }
}

#[derive(Deserialize)]
struct Size {
    width: f64,
    height: f64,
}

#[test]
fn a_note_field_goes_to_the_same_place() {
    let place = |rect: &ViewerRect| PlaceBox {
        x: rect.x.get(),
        y: rect.y.get(),
        width: rect.width.get(),
        height: rect.height.get(),
    };
    let size = |size: Size| OverviewSize {
        width: size.width,
        height: size.height,
    };
    for case in load(CRATE, "note-field-place") {
        let others: Vec<PlaceBox> = case
            .argument::<Vec<ViewerRect>>(4)
            .iter()
            .map(place)
            .collect();
        let clear: ViewerInsets = case.argument(3);
        let spot = place_note_field(
            &place(&case.argument(0)),
            size(case.argument(1)),
            size(case.argument(2)),
            clear,
            &others,
        );
        case.assert_returns(&json!({ "x": Number::new(spot.x), "y": Number::new(spot.y) }));
    }
}

#[test]
fn a_draft_of_links_changes_the_same() {
    let change = |case: &kangentic_port_fixtures::Case| case.argument::<TaskArtifactChanges>(0);
    let url = |case: &kangentic_port_fixtures::Case| case.argument::<String>(1);
    for case in load(CRATE, "draft-add") {
        case.assert_returns(&sorted(draft_add_artifact(&change(&case), &url(&case))));
    }
    for case in load(CRATE, "draft-remove") {
        let saved: Vec<TaskArtifact> = case.argument(2);
        case.assert_returns(&sorted(draft_remove_artifact(
            &change(&case),
            &url(&case),
            &saved,
        )));
    }
    for case in load(CRATE, "draft-rename") {
        let saved: Vec<TaskArtifact> = case.argument(2);
        let name: String = case.argument(3);
        case.assert_returns(&sorted(draft_rename_artifact(
            &change(&case),
            &saved,
            &url(&case),
            &name,
        )));
    }
    for case in load(CRATE, "draft-name") {
        let saved: Option<String> = case.argument(2);
        case.assert_returns(&draft_name_of(
            &change(&case),
            &url(&case),
            saved.as_deref(),
        ));
    }
    for case in load(CRATE, "draft-preview") {
        let saved: Vec<TaskArtifact> = case.argument(0);
        case.assert_returns(&preview_artifacts(&saved, &case.argument(1)));
    }
    for case in load(CRATE, "links-to-add") {
        case.assert_returns(&links_to_add(&case.argument::<String>(0)));
    }
}
