//! The Knowledge Graph shows the recorded maps, and only a frame that opens it loads them.
//!
//! The maps are large and no board draws them, so they are a file of their own. The rest is what the core would answer: which project
//! gets which map, what a failed read leaves behind, and which questions stay with the stand-in, whose own counters then move.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::scene_boots::board;
use crate::expect::expect;
use crate::frame::{Demo, Requests, assert_hashed};
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::{fixture, id, list, scene, text};
use crate::server::Reply;

pub const FILE: File = File::free(&[
    (
        "the Knowledge Graph's maps are fetched once, by a frame that opens the graph, and never by a board",
        loaded_once,
    ),
    (
        "an id the sample install does not have is left to the mock and reads no map",
        unknown_project,
    ),
    (
        "a project of the sample install is answered with its own map, and every ask gets its own copy",
        own_copy,
    ),
    (
        "a failed read of the maps rejects with its status, and the next ask reads them again",
        failed_read,
    ),
    (
        "the snapshot and the picker asked together share one read of the maps",
        one_read_for_two,
    ),
    (
        "the Projects picker lists one row per project of the sample install, counted from the fixture",
        picker,
    ),
    (
        "an empty install keeps the mock's empty Knowledge Graph answers and reads no map",
        empty_install,
    ),
])
.lasting(Duration::from_secs(30));

const MAPS: &str = "/graph/";

/// The board, which has read no map yet, and all it asks for.
#[track_caller]
fn on_the_board() -> (Demo, Requests) {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "board"), ("embed", "1"), ("still", "1")]);
    board(&demo);
    assert_eq!(asked.containing(MAPS), [""; 0], "a board read the maps");
    (demo, asked)
}

fn loaded_once() {
    let (demo, asked) = on_the_board();
    demo.goto_ready(&[("view", "knowledge-graph"), ("embed", "1"), ("still", "1")]);
    let ready = text(&scene("knowledge-graph")["ready"]);
    expect(&demo.page.locator(ready).first()).to_be_visible();
    let maps = asked.containing(MAPS);
    assert_eq!(maps.len(), 1, "{maps:?}");
    assert_hashed(&maps[0], "/graph/knowledge-graph-", ".json");
}

fn unknown_project() {
    let (demo, asked) = on_the_board();
    let unknown = "proj-not-in-the-sample-install";
    let (answers, handed_on): (Value, Value) = demo.page.read(
        "async (unknown) => {
          const before = window.__mockGraphSnapshotCalls?.length ?? 0;
          const { graphSnapshot } = window.electronAPI.knowledgeGraph;
          const answers = [await graphSnapshot(null), await graphSnapshot(unknown)];
          return [answers, window.__mockGraphSnapshotCalls?.slice(before) ?? []];
        }",
        unknown,
    );
    assert_eq!(answers, json!([null, null]));
    assert_eq!(asked.containing(MAPS), [""; 0]);
    let both = json!([{ "projectId": null }, { "projectId": unknown }]);
    assert_eq!(handed_on, both, "the stand-in was not asked");

    // A project that is there does read them, so the silence before was no broken ear.
    let known = demo.page.evaluate_with(
        "(project) => window.electronAPI.knowledgeGraph.graphSnapshot(project).then((map) => map?.projectId)",
        id("PROJECT_CONTOSO"),
    );
    assert_eq!(known, id("PROJECT_CONTOSO"));
    assert_eq!(asked.containing(MAPS).len(), 1);
}

/// Who changes what it was given changes nothing for the next one.
fn own_copy() {
    let (demo, _) = on_the_board();
    let maps = fixture("graph/knowledge-graph.json");
    for project in list("projects") {
        let project = text(&project["id"]);
        let nodes = maps["projects"][project]["projection"]["nodes"]
            .as_array()
            .unwrap_or_else(|| panic!("there is no map of {project}"));
        assert!(!nodes.is_empty(), "the map of {project} is empty");
        let sessions: Vec<&Value> = nodes.iter().map(|node| &node["sessionId"]).collect();
        let answer = demo.page.evaluate_with(
            "async (project) => {
              const ask = () => window.electronAPI.knowledgeGraph.graphSnapshot(project);
              const first = await ask();
              const second = await ask();
              const isSameObject = first === second;
              const isSameContent = JSON.stringify(first) === JSON.stringify(second);
              first.projection.nodes.length = 0;
              const third = await ask();
              return {
                project: first.projectId,
                sessions: second.projection.nodes.map((node) => node.sessionId),
                isSameObject,
                isSameContent,
                nodesAfterAChange: third.projection.nodes.length,
              };
            }",
            project,
        );
        let wanted = json!({
            "project": project,
            "sessions": sessions,
            "isSameObject": false,
            "isSameContent": true,
            "nodesAfterAChange": sessions.len(),
        });
        assert_eq!(answer, wanted, "{project}");
    }
}

fn failed_read() {
    let (demo, asked) = on_the_board();
    let has_failed = AtomicBool::new(false);
    demo.server.answer(move |path| {
        let fails = path.contains(MAPS) && !has_failed.swap(true, Ordering::Relaxed);
        fails.then(|| Reply::text(500, "unavailable"))
    });
    let (first, second): (String, String) = demo.page.read(
        "async (project) => {
          const ask = () => window.electronAPI.knowledgeGraph.graphSnapshot(project)
            .then((map) => map.projectId, (error) => error.message);
          return [await ask(), await ask()];
        }",
        id("PROJECT_CONTOSO"),
    );
    assert!(first.contains("returned 500"), "{first}");
    assert_eq!(second, id("PROJECT_CONTOSO"), "the failure was kept");
    assert_eq!(asked.containing(MAPS).len(), 2);
}

fn one_read_for_two() {
    let (demo, asked) = on_the_board();
    let answers = demo.page.evaluate_with(
        "async (project) => {
          const { graphSnapshot, graphProjects } = window.electronAPI.knowledgeGraph;
          const [map, projects] = await Promise.all([graphSnapshot(project), graphProjects()]);
          return [map?.projectId, projects.length];
        }",
        id("PROJECT_CONTOSO"),
    );
    let wanted = json!([id("PROJECT_CONTOSO"), list("projects").len()]);
    assert_eq!(answers, wanted);
    assert_eq!(asked.containing(MAPS).len(), 1, "each question read them");
}

fn picker() {
    let (demo, _) = on_the_board();
    let maps = fixture("graph/knowledge-graph.json");
    let (rows, after_a_change): (Vec<Value>, Vec<Value>) = demo.page.read(
        "async () => {
          const { graphProjects } = window.electronAPI.knowledgeGraph;
          const asked = await graphProjects();
          const rows = structuredClone(asked);
          asked[0].name = 'edited';
          asked.length = 0;
          return [rows, await graphProjects()];
        }",
        Value::Null,
    );
    assert_eq!(rows, after_a_change);
    let projects = list("projects");
    assert_eq!(rows.len(), projects.len());
    for project in projects {
        let name = text(&project["name"]);
        let row = rows
            .iter()
            .find(|row| row["id"] == project["id"])
            .unwrap_or_else(|| panic!("there is no row for {name}"));
        assert_eq!(row["name"], name);
        let corpora = &maps["projects"][text(&project["id"])]["index"]["corpora"];
        let documents = |corpus: &str| {
            let all = corpora.as_array().expect("what the index counts");
            let one = all.iter().find(|one| one["corpus"] == corpus);
            one.map(|one| &one["documents"])
        };
        assert_eq!(
            Some(&row["conversations"]),
            documents("conversation"),
            "{name}"
        );
        assert_eq!(Some(&row["taskRecords"]), documents("task"), "{name}");
        assert!(row["conversations"].as_u64() > Some(0), "{name}");
        assert!(row["lastActivityMs"].is_number(), "{name}");
    }
}

/// Nothing is there, so not even a project of the sample install has a map.
fn empty_install() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "welcome"), ("embed", "1"), ("still", "1")]);
    expect(&demo.page.locator(text(&scene("welcome")["ready"]))).to_be_visible();
    let (answers, counted): (Value, Value) = demo.page.read(
        "async (project) => {
          const counts = () => [window.__mockGraphProjectsCalls ?? 0, window.__mockGraphSnapshotCalls?.length ?? 0];
          const before = counts();
          const { graphSnapshot, graphProjects } = window.electronAPI.knowledgeGraph;
          const answers = [await graphProjects(), await graphSnapshot(project)];
          return [answers, counts().map((count, place) => count - before[place])];
        }",
        id("PROJECT_CONTOSO"),
    );
    assert_eq!(answers, json!([[], null]));
    assert_eq!(asked.containing(MAPS), [""; 0]);
    assert_eq!(counted, json!([1, 1]), "the stand-in was not asked");
}
