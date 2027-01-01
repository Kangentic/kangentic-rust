//! The design kit and the canvas sheet, over a folder in memory.

use std::cell::RefCell;
use std::sync::Arc;

use futures_util::future::ready;
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_app_traits::PartError;
use kangentic_artifacts::canvas::canvas_sheet::{
    CANVAS_SHEET, with_canvas_sheet, write_canvas_sheet,
};
use kangentic_artifacts::delivery::builds::{ArtifactBuilds, BuildTurn, build_turn_of};
use kangentic_artifacts::design_kit::{
    FRAGMENT_NAME, KitBuild, KitCapture, KitChoice, KitKey, KitLocks, KitPick, KitRecord,
    KitSource, KitWriteResult, PageKit, age_text, choose_kit_to_copy, copied_kit_answer,
    copy_kit_into, kit_answer, kit_line, kit_styles_bytes, list_kit_records, origin_kit_key,
    page_slug, parse_kit_record, without_unused_kit, write_design_kit,
};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::ArtifactCopySource;
use kangentic_artifacts::store::ArtifactFileInput;
use kangentic_shared_content::artifacts::local_artifacts::MAX_ARTIFACT_FILE_BYTES;
use kangentic_shared_types::ValueLocation;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::support::{MemoryFs, ROOT, load};

const NOW: &str = "2026-12-24T13:05:00.000Z";

fn ms(iso: &str) -> i64 {
    iso.parse::<Timestamp>().unwrap().as_millisecond()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|texts| texts.iter().map(text).collect())
        .unwrap_or_default()
}

fn build(value: &Value) -> Option<KitBuild> {
    Some(KitBuild {
        commit: value["commit"].as_str()?.to_owned(),
        dirty: value["dirty"].as_bool()?,
    })
}

fn capture(value: &Value) -> KitCapture {
    let list = |key: &str| value[key].as_array().cloned().unwrap_or_default();
    let assets = value["assets"].as_object().cloned().unwrap_or_default();
    let url = text(&value["url"]);
    KitCapture {
        kit: PageKit {
            sheets: texts(&value["sheets"]),
            page: value["page"]
                .as_str()
                .map_or_else(|| format!("<main>{url}</main>"), str::to_owned),
            fragments: list("fragments")
                .iter()
                .map(|fragment| fragment.as_str().map(str::to_owned))
                .collect(),
            assets: assets
                .iter()
                .map(|(name, held)| (name.clone(), text(held).into_bytes()))
                .collect(),
        },
        picks: list("picks")
            .iter()
            .map(|pick| KitPick {
                name: text(&pick["name"]),
                selector: text(&pick["selector"]),
            })
            .collect(),
        url,
    }
}

fn source(value: &Value) -> KitSource {
    match value["kind"].as_str().unwrap() {
        "served" => KitSource::Served {
            started_at: text(&value["startedAt"]),
        },
        "other-task" => KitSource::OtherTask,
        _ => KitSource::Origin,
    }
}

fn shown(result: &KitWriteResult) -> Value {
    let missed = result
        .missed
        .iter()
        .map(|pick| json!({ "name": pick.name, "selector": pick.selector }));
    let written = result
        .written
        .iter()
        .map(|line| json!({ "path": line.path, "bytes": line.bytes }));
    json!({
        "record": result.record,
        "previous": result.previous,
        "addedSheets": result.added_sheets,
        "missed": missed.collect::<Vec<_>>(),
        "written": written.collect::<Vec<_>>(),
        "keptPages": result.kept_pages,
        "keptFragments": result.kept_fragments,
        "assetCount": result.asset_count,
        "legacyCleared": result.legacy_cleared,
        "pruned": result.pruned,
    })
}

async fn run(memory: &MemoryFs, step: &Value) -> Result<Value> {
    let drawings = format!("{ROOT}/drawings/task-1");
    let named = || step[1].as_str().unwrap();
    Ok(match step[0].as_str().unwrap() {
        "put" => {
            memory.put(&format!("{ROOT}/{}", named()), step[2].as_str().unwrap());
            Value::Null
        }
        "fail" => {
            memory.fail_at(named());
            Value::Null
        }
        "write" => {
            let target = KitKey {
                key: text(&step[2]["key"]),
                build: build(&step[2]["build"]),
            };
            let at = ms(step[3].as_str().unwrap());
            let result = write_design_kit(memory, &capture(&step[1]), &target, at).await?;
            let answer = kit_answer(&result, "/work/drawings/task", &source(&step[4]), ms(NOW));
            json!({ "result": shown(&result), "answer": answer })
        }
        "copy" => {
            copy_kit_into(memory, named(), memory, &drawings).await?;
            Value::Null
        }
        "list" => {
            let records = list_kit_records(memory).await?;
            let lines: Vec<String> = records.iter().map(kit_line).collect();
            json!({ "records": records, "line": lines })
        }
        "styles" => json!(kit_styles_bytes(memory, named()).await),
        "sheet" => json!(write_canvas_sheet(memory, &drawings).await?),
        other => unreachable!("{other}"),
    })
}

#[tokio::test]
async fn keeps_and_copies_kits_as_the_original_does() {
    for case in load("kit-steps") {
        let memory = MemoryFs::default();
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Value>>(0) {
            answers.push(match run(&memory, &step).await {
                Ok(answer) => json!({ "ok": answer }),
                Err(error) => json!({ "error": error.to_string() }),
            });
        }
        let mut tree = memory.tree();
        for held in tree.values_mut().filter(|held| *held == CANVAS_SHEET) {
            "<the sheet>".clone_into(held);
        }
        case.assert_returns(&json!({ "answers": answers, "tree": tree }));
    }
}

#[test]
fn reads_records_and_names_as_the_original_does() {
    for case in load("kit-records") {
        let written: Option<String> = case.argument(0);
        case.assert_returns(&parse_kit_record(written.as_deref().map(str::as_bytes)));
    }
    for case in load("kit-record-lists") {
        let written: String = case.argument(0);
        case.assert_returns(&parse_kit_record(Some(written.as_bytes())).is_some());
    }
    for case in load("kit-names") {
        let url: String = case.argument(0);
        case.assert_returns(&[page_slug(&url), origin_kit_key(&url)]);
    }
    for case in load("fragment-names") {
        case.assert_returns(&FRAGMENT_NAME.is_match(&case.argument::<String>(0)));
    }
    for case in load("kit-ages") {
        let now: String = case.argument(1);
        case.assert_returns(&age_text(&case.argument::<String>(0), ms(&now)));
    }
}

fn record(value: &Value) -> KitRecord {
    parse_kit_record(Some(value.to_string().as_bytes())).unwrap()
}

#[test]
fn says_what_was_copied_as_the_original_does() {
    for case in load("kit-copied-answers") {
        let choice = KitChoice {
            record: record(&case.argument(0)),
            on_branch: case.argument(1),
        };
        case.assert_returns(&copied_kit_answer(
            &choice,
            "/work/drawings/task",
            case.argument(2),
            ms(NOW),
        ));
    }
}

#[tokio::test]
async fn chooses_a_kit_as_the_original_does() {
    for case in load("kit-choices") {
        let records: Vec<KitRecord> = case.argument::<Vec<Value>>(0).iter().map(record).collect();
        let served: Option<String> = case.argument(1);
        let branch: Vec<String> = case.argument(2);
        let asked = RefCell::new(Vec::new());
        let choice = choose_kit_to_copy(&records, served.as_deref(), |commit: String| {
            let is_on_branch = branch.contains(&commit);
            asked.borrow_mut().push(commit);
            ready(is_on_branch)
        })
        .await;
        let choice = choice.map(|choice| json!([choice.record.key, choice.on_branch]));
        case.assert_returns(&json!({ "choice": choice, "asked": asked.into_inner() }));
    }
}

fn inputs(files: Vec<(String, Option<String>)>) -> Vec<ArtifactFileInput> {
    let files = files.into_iter().map(|(path, held)| match held {
        Some(held) => ArtifactFileInput::bytes(path, held),
        None => {
            let source = ArtifactCopySource::new(ValueLocation::Local, format!("/mock/{path}"), 10);
            ArtifactFileInput::copy_from(path, source)
        }
    });
    files.collect()
}

fn paths(files: Vec<ArtifactFileInput>) -> Vec<String> {
    files.into_iter().map(|file| file.path).collect()
}

#[test]
fn trims_the_kit_and_adds_the_sheet_as_the_original_does() {
    for case in load("kit-unused") {
        case.assert_returns(&paths(without_unused_kit(inputs(case.argument(0)))));
    }
    for case in load("canvas-sheet-links") {
        case.assert_returns(&paths(with_canvas_sheet(inputs(case.argument(0)))));
    }
    for case in load("canvas-sheet") {
        case.assert_returns(&CANVAS_SHEET);
    }
}

fn page_kit(sheet: String, page: String, fragments: Vec<Option<String>>) -> PageKit {
    PageKit {
        sheets: vec![sheet],
        page,
        fragments,
        assets: IndexMap::new(),
    }
}

/// `refuses a fragment or a stylesheet past the file limit and writes nothing`, and a stylesheet that only grows
/// past it. Too large to record.
#[tokio::test]
async fn refuses_a_part_past_the_file_limit() {
    let limit = usize::try_from(MAX_ARTIFACT_FILE_BYTES).unwrap();
    let too_large = "a".repeat(limit + 1);
    let target = KitKey {
        key: "7d41e09".to_owned(),
        build: None,
    };
    let pick = KitPick {
        name: "big".to_owned(),
        selector: ".big".to_owned(),
    };
    let memory = MemoryFs::default();
    memory.put(&format!("{ROOT}/kit.json"), "{}");
    let write = async |kit: PageKit| {
        let capture = KitCapture {
            url: "http://localhost:5173/board".to_owned(),
            kit,
            picks: vec![pick.clone()],
        };
        write_design_kit(&memory, &capture, &target, 0).await
    };
    let refusal = |what: &str| {
        format!(
            "The captured {what} is larger than 25 MB, so the design kit was not changed. Name a smaller part of the page."
        )
    };
    let small = || ".a{}".to_owned();
    for (kit, what) in [
        (
            page_kit(small(), small(), vec![Some(too_large.clone())]),
            "fragment \"big\"",
        ),
        (page_kit(too_large.clone(), small(), vec![]), "stylesheet"),
        (page_kit(small(), too_large.clone(), vec![]), "page"),
    ] {
        let Err(PartError::Refused(message)) = write(kit).await else {
            panic!("{what} was taken");
        };
        assert_eq!(message, refusal(what));
    }
    // The kit from before kits were kept per build is still there too.
    assert_eq!(memory.tree().len(), 1);

    write(page_kit("a".repeat(limit - 10), small(), vec![]))
        .await
        .unwrap();
    let before = memory.tree();
    let grown = write(page_kit(
        ".b{color:blue;margin:0}".to_owned(),
        small(),
        vec![],
    ))
    .await;
    assert_eq!(grown.unwrap_err().to_string(), refusal("stylesheet"));
    assert!(memory.tree() == before);
}

/// `withKitLock`: one kit's work in order, also after work that failed.
#[tokio::test]
async fn takes_turns_on_one_kit() {
    let (locks, kit) = (KitLocks::default(), MemoryFs::default());
    let events = RefCell::new(Vec::new());
    let release = Arc::new(Notify::new());
    let first = locks.with(&kit, async {
        events.borrow_mut().push("first-start");
        release.notified().await;
        events.borrow_mut().push("first-end");
        Err::<(), &str>("boom")
    });
    let second = locks.with(&kit, async {
        events.borrow_mut().push("second-start");
        "ran"
    });
    let wake = async {
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert_eq!(*events.borrow(), ["first-start"]);
        release.notify_one();
    };
    let (failed, ran, ()) = tokio::join!(first, second, wake);
    assert_eq!((failed, ran), (Err("boom"), "ran"));
    assert_eq!(
        *events.borrow(),
        ["first-start", "first-end", "second-start"]
    );
}

/// The cases of `artifact-builds.test.ts`.
#[test]
fn keeps_one_version_per_turn() {
    let turn = |session: &str, turn_started_at| BuildTurn {
        session_id: session.to_owned(),
        turn_started_at,
    };
    let (first, second) = (turn("session-a", 1000), turn("session-a", 2000));
    let builds = ArtifactBuilds::default();
    let version = |task: &str, artifact: &str, turn: Option<&BuildTurn>| {
        builds.version_for("project-1", task, artifact, turn)
    };
    assert_eq!(version("task-1", "one", Some(&first)), None);
    builds.note_save("project-1", "task-1", "one", Some(&first), 3);
    assert_eq!(version("task-1", "one", Some(&first)), Some(3));
    assert_eq!(version("task-1", "one", Some(&second)), None);
    assert_eq!(
        version("task-1", "one", Some(&turn("session-b", 1000))),
        None
    );
    assert_eq!(version("task-2", "one", Some(&first)), None);

    builds.note_save("project-1", "task-1", "none", None, 1);
    assert_eq!(version("task-1", "none", None), None);
    assert_eq!(build_turn_of(None, |_| Some(1000)), None);
    assert_eq!(build_turn_of(Some(""), |_| Some(1000)), None);
    assert_eq!(build_turn_of(Some("session-a"), |_| None), None);
    assert_eq!(
        build_turn_of(Some("session-a"), |_| Some(1000)),
        Some(first.clone())
    );

    builds.note_save("project-1", "task-1", "two", Some(&first), 4);
    builds.close("project-1", "task-1", "one");
    assert_eq!(version("task-1", "one", Some(&first)), None);
    assert_eq!(version("task-1", "two", Some(&first)), Some(4));

    builds.note_save("project-1", "task-1", "two", Some(&second), 5);
    assert_eq!(version("task-1", "two", Some(&first)), None);
    assert_eq!(version("task-1", "two", Some(&second)), Some(5));

    builds.note_save("project-1", "task-10", "two", Some(&first), 6);
    builds.close_task("project-1", "task-1");
    assert_eq!(version("task-1", "two", Some(&second)), None);
    assert_eq!(version("task-10", "two", Some(&first)), Some(6));
    // The oldest of more than 500 is forgotten.
    for index in 0..500 {
        builds.note_save("project-1", "task-3", &index.to_string(), Some(&first), 1);
    }
    assert_eq!(version("task-10", "two", Some(&first)), None);
    assert_eq!(version("task-3", "0", Some(&first)), Some(1));
}
