//! The store: recorded steps over a folder in memory, and the cases of the original's tests that race.

use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

use kangentic_artifacts::canvas_manifest_file::newest_canvas_boards;
use kangentic_artifacts::error::{ArtifactError, Result};
use kangentic_artifacts::files::ArtifactCopySource;
use kangentic_artifacts::store::{
    ArtifactFileInput, Content, LocalArtifactStore, SaveOriginalInput, SaveVersionInput, WriteTurns,
};
use kangentic_shared_types::{
    ArtifactNoteSender, LocalArtifactOriginalKind, Number, StringEnum, ValueLocation,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::support::{MemoryFs, ROOT, load, machine};

fn file_inputs(files: &Value) -> Vec<ArtifactFileInput> {
    let files = files.as_array().unwrap().iter();
    files
        .map(|file| {
            let path = file[0].as_str().unwrap();
            let held = file[1].as_str().unwrap().to_owned();
            match file[2].as_u64() {
                Some(size) => ArtifactFileInput::copy_from(
                    path,
                    ArtifactCopySource::new(ValueLocation::Local, held, size),
                ),
                None => ArtifactFileInput::bytes(path, held),
            }
        })
        .collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn content(value: &Value) -> Content {
    value.as_f64().map_or(Content::Original, |number| {
        Content::Version(Number::new(number))
    })
}

fn original_input(input: &Value) -> SaveOriginalInput {
    SaveOriginalInput {
        task_id: text(&input["taskId"]).unwrap(),
        name: text(&input["name"]).unwrap(),
        kind: LocalArtifactOriginalKind::from_text(input["kind"].as_str().unwrap()).unwrap(),
        url: text(&input["url"]),
        files: file_inputs(&input["files"]),
        readable: text(&input["readable"]),
        captured: input["captured"] == true,
        provisional: input["provisional"] == true,
    }
}

fn returned<T: Serialize>(value: T) -> Result<Value> {
    Ok(serde_json::to_value(value).unwrap())
}

struct Steps {
    memory: Arc<MemoryFs>,
    store: LocalArtifactStore,
    ids: Vec<String>,
}

impl Steps {
    fn known(&self, value: &Value) -> Value {
        let Some(text) = value.as_str() else {
            return value.clone();
        };
        let text = self
            .ids
            .iter()
            .enumerate()
            .fold(text.to_owned(), |text, (index, id)| {
                text.replace(&format!("${index}"), id)
            });
        Value::String(text)
    }

    async fn run(&mut self, step: &Value) -> Result<Value> {
        let step = step.as_array().unwrap();
        let values: Vec<Value> = step[1..].iter().map(|value| self.known(value)).collect();
        let value = |index: usize| values.get(index).unwrap_or(&Value::Null);
        let words = |index: usize| value(index).as_str().unwrap_or_default();
        let (task, artifact) = (words(0), words(1));
        let store = &self.store;
        let from = match words(3) {
            "task_agent" => ArtifactNoteSender::TaskAgent,
            _ => ArtifactNoteSender::Owner,
        };
        let notes = || serde_json::from_value::<Vec<String>>(value(2).clone()).unwrap();
        match step[0].as_str().unwrap() {
            "fail" => self.memory.fail_at(task),
            "mend" => self.memory.mend(),
            "put" => self.memory.put(&format!("{ROOT}/{task}"), artifact),
            "saveVersion" => {
                let input = value(0);
                let replace = input["replaceVersion"].as_f64().map(Number::new);
                let saved = store
                    .save_version(&SaveVersionInput {
                        task_id: text(&input["taskId"]).unwrap(),
                        artifact_id: text(&self.known(&input["artifactId"])),
                        name: text(&input["name"]),
                        files: file_inputs(&input["files"]),
                        replace_version: replace.map(|number| Arc::new(move || Some(number)) as _),
                        saved_in_lane: text(&input["savedInLane"]),
                    })
                    .await?;
                if saved.created {
                    self.ids.push(saved.artifact.id.clone());
                }
                return returned(saved);
            }
            "saveOriginal" => {
                let saved = store.save_original(original_input(value(0))).await?;
                self.ids.push(saved.id.clone());
                return returned(saved);
            }
            "discardOriginal" => {
                let staged = store.stage_original(original_input(value(0))).await?;
                let held = self.memory.tree().len();
                store.discard_original(staged).await;
                return returned(held);
            }
            "retakeOriginal" => {
                let name = text(value(3));
                let provisional = *value(4) == true;
                let files = file_inputs(value(2));
                let retaken =
                    store.retake_original(task, artifact, &files, name.as_deref(), provisional);
                return returned(retaken.await?);
            }
            "addPendingPrompt" => {
                store
                    .add_pending_prompt(task, artifact, &notes(), from)
                    .await?;
            }
            "dropPendingPrompt" => {
                store
                    .drop_pending_prompt(task, artifact, &notes(), from)
                    .await?;
            }
            "setPublished" => {
                let published = value(2);
                // The recording gives one artifact that is not there an empty object.
                let published = if published == &json!({}) {
                    json!({ "url": "", "version": 1, "publishedAt": "" })
                } else {
                    published.clone()
                };
                let published = serde_json::from_value(published).unwrap();
                return returned(store.set_published(task, artifact, published).await?);
            }
            "rename" => return returned(store.rename(task, artifact, words(2)).await?),
            "deleteVersions" => {
                let numbers: Vec<Number> = serde_json::from_value(value(2).clone()).unwrap();
                return returned(store.delete_versions(task, artifact, &numbers).await?);
            }
            "deleteArtifact" => store.delete_artifact(task, artifact).await?,
            "deleteTask" => store.delete_task(task).await?,
            "get" => return returned(store.get(task, artifact).await?),
            "list" => return returned(store.list(task).await?),
            "readFile" => {
                let bytes = store
                    .read_file(task, artifact, content(value(2)), words(3))
                    .await?;
                return returned(bytes.map(|bytes| String::from_utf8(bytes).unwrap()));
            }
            "versionListing" => {
                let version = Number::new(value(2).as_f64().unwrap());
                return returned(store.version_listing(task, artifact, version).await?);
            }
            "contentBytes" => {
                return returned(
                    store
                        .content_bytes(task, artifact, content(value(2)))
                        .await?,
                );
            }
            "newestCanvasBoards" => return returned(newest_canvas_boards(store, task).await?),
            other => unreachable!("no step {other}"),
        }
        Ok(Value::Null)
    }
}

#[tokio::test]
async fn the_store_keeps_what_the_original_keeps() {
    for case in load("store-steps") {
        let memory = Arc::new(MemoryFs::default());
        let store = LocalArtifactStore::new(memory.clone(), Arc::default(), machine());
        let mut steps = Steps {
            memory: memory.clone(),
            store,
            ids: Vec::new(),
        };
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Value>>(0) {
            answers.push(match steps.run(&step).await {
                Ok(value) => json!({ "ok": value }),
                Err(error) => json!({
                    "error": error.to_string(),
                    "refused": matches!(error, ArtifactError::Refused(_)),
                }),
            });
        }
        case.assert_returns(&json!({ "answers": answers, "tree": memory.tree() }));
    }
}

fn page(text: &str) -> Vec<ArtifactFileInput> {
    vec![ArtifactFileInput::bytes("index.html", text)]
}

fn new_page(name: &str) -> SaveVersionInput {
    SaveVersionInput {
        task_id: "task-1".to_owned(),
        name: Some(name.to_owned()),
        files: page("one"),
        ..SaveVersionInput::default()
    }
}

fn next_page(artifact_id: &str, text: &str) -> SaveVersionInput {
    SaveVersionInput {
        task_id: "task-1".to_owned(),
        artifact_id: Some(artifact_id.to_owned()),
        files: page(text),
        ..SaveVersionInput::default()
    }
}

/// Two stores of one project, as two calls each make their own.
fn two_stores() -> (Arc<MemoryFs>, LocalArtifactStore, LocalArtifactStore) {
    let memory = Arc::new(MemoryFs::default());
    let turns = Arc::new(WriteTurns::default());
    let machine = machine();
    let make = || LocalArtifactStore::new(memory.clone(), turns.clone(), machine.clone());
    let (first, second) = (make(), make());
    (memory, first, second)
}

#[tokio::test]
async fn gives_two_saves_that_race_different_numbers() {
    let (_, first, second) = two_stores();
    let id = first
        .save_version(&new_page("Plan"))
        .await
        .unwrap()
        .artifact
        .id;
    let (two, three) = (next_page(&id, "two"), next_page(&id, "three"));
    let (left, right) = tokio::join!(first.save_version(&two), second.save_version(&three));
    let mut numbers = [left.unwrap().version.get(), right.unwrap().version.get()];
    numbers.sort_by(f64::total_cmp);
    assert_eq!(numbers, [2.0, 3.0]);
    assert_eq!(
        first
            .get("task-1", &id)
            .await
            .unwrap()
            .unwrap()
            .versions
            .len(),
        3
    );
}

#[tokio::test]
async fn lets_only_one_of_two_new_artifacts_take_the_last_slot_of_a_task() {
    let (_, first, second) = two_stores();
    for index in 0..49 {
        first
            .save_version(&new_page(&format!("A{index}")))
            .await
            .unwrap();
    }
    let (left, right) = (new_page("Left"), new_page("Right"));
    let (left, right) = tokio::join!(first.save_version(&left), second.save_version(&right));
    assert_ne!(left.is_ok(), right.is_ok());
    assert_eq!(first.list("task-1").await.unwrap().len(), 50);
}

#[tokio::test]
async fn never_lets_a_save_still_writing_put_a_deleted_task_folder_back() {
    let (memory, first, second) = two_stores();
    let id = first
        .save_version(&new_page("Plan"))
        .await
        .unwrap()
        .artifact
        .id;
    let next = next_page(&id, "two");
    let (saved, deleted) = tokio::join!(first.save_version(&next), second.delete_task("task-1"));
    deleted.unwrap();
    assert!(saved.is_err());
    assert_eq!(memory.tree().len(), 0);
    // The task takes saves again after that.
    first.save_version(&new_page("Again")).await.unwrap();
}

/// Lets a change take its place, without an end.
async fn begun(mut save: Pin<&mut impl Future>) {
    let is_pending = poll_fn(|context| Poll::Ready(save.as_mut().poll(context).is_pending())).await;
    assert!(is_pending);
}

/// Takes a change on by one step, and waits until it can go on. The disk works on a thread of its own, so a change that is
/// asked again at once has not moved.
async fn has_ended_in_a_step(mut change: Pin<&mut impl Future>) -> bool {
    let mut is_asked = false;
    poll_fn(|context| {
        if is_asked {
            return Poll::Ready(false);
        }
        is_asked = true;
        change.as_mut().poll(context).map(|_| true)
    })
    .await
}

/// `local-artifact-store.ts` does both in the turn of the artifact, so the later one never writes a list it read before the
/// other's change.
#[tokio::test]
async fn a_version_deleted_during_a_save_stays_deleted_and_the_new_one_is_kept() {
    // The delete is asked for after each step of the save, from before the first one to past the last.
    let mut steps = 0;
    loop {
        let (_, first, second) = two_stores();
        let saved = first.save_version(&new_page("Plan")).await.unwrap();
        let id = saved.artifact.id;
        first.save_version(&next_page(&id, "two")).await.unwrap();
        let three = next_page(&id, "three");
        let mut save = Box::pin(first.save_version(&three));
        let mut has_ended = false;
        for _ in 0..steps {
            has_ended = has_ended_in_a_step(save.as_mut()).await;
            if has_ended {
                break;
            }
        }
        let gone = [saved.version];
        let rest = async {
            if !has_ended {
                save.await.unwrap();
            }
        };
        let ((), deleted) = tokio::join!(rest, second.delete_versions("task-1", &id, &gone));
        deleted.unwrap();
        let kept = first.get("task-1", &id).await.unwrap().unwrap().versions;
        let kept: Vec<f64> = kept.iter().map(|version| version.number.get()).collect();
        assert_eq!(kept, [2.0, 3.0], "after {steps} steps of the save");
        if has_ended {
            break;
        }
        steps += 1;
    }
}

/// `local-artifact-store.ts` deletes in the turn of the artifact too, so no save leaves half a folder behind.
#[tokio::test]
async fn an_artifact_deleted_during_a_save_leaves_nothing_of_itself() {
    // The delete is asked for after each step of the save, from before the first one to past the last.
    let mut steps = 0;
    loop {
        let (memory, first, second) = two_stores();
        let id = first
            .save_version(&new_page("Plan"))
            .await
            .unwrap()
            .artifact
            .id;
        let two = next_page(&id, "two");
        let mut save = Box::pin(first.save_version(&two));
        let mut has_ended = false;
        for _ in 0..steps {
            has_ended = has_ended_in_a_step(save.as_mut()).await;
            if has_ended {
                break;
            }
        }
        let rest = async {
            if !has_ended {
                // One that takes its turn after the delete is refused.
                let _ = save.await;
            }
        };
        let ((), deleted) = tokio::join!(rest, second.delete_artifact("task-1", &id));
        deleted.unwrap();
        assert_eq!(memory.tree().len(), 0, "after {steps} steps of the save");
        if has_ended {
            break;
        }
        steps += 1;
    }
}

#[tokio::test]
async fn a_change_that_is_given_up_while_it_waits_lets_nobody_past_the_running_one() {
    let (_, first, second) = two_stores();
    let id = first
        .save_version(&new_page("Plan"))
        .await
        .unwrap()
        .artifact
        .id;
    let words = ["one", "lost", "two"].map(|text| [text.to_owned()]);
    let note = |index: usize| {
        let from = ArtifactNoteSender::Owner;
        Box::pin(second.add_pending_prompt("task-1", &id, &words[index], from))
    };
    let (mut running, mut waiting) = (note(0), note(1));
    begun(running.as_mut()).await;
    begun(waiting.as_mut()).await;
    drop(waiting);
    // Both change the same record, and the later one would lose what the first wrote.
    let (running, last) = tokio::join!(running, note(2));
    running.unwrap();
    last.unwrap();
    let artifact = first.get("task-1", &id).await.unwrap().unwrap();
    assert_eq!(json!(artifact.pending_prompt), json!(["one", "two"]));
}

#[tokio::test]
async fn a_save_its_caller_gave_up_holds_nobody_up() {
    let (_, first, second) = two_stores();
    let id = first
        .save_version(&new_page("Plan"))
        .await
        .unwrap()
        .artifact
        .id;
    let next = next_page(&id, "two");
    let mut given_up = Box::pin(first.save_version(&next));
    begun(given_up.as_mut()).await;
    drop(given_up);
    let saved = second.save_version(&next_page(&id, "three")).await.unwrap();
    assert_eq!(saved.artifact.id, id);
}
