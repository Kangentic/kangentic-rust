//! The tools for boards, groups and a project's place: what each hands on, and what the agent is told. What happens to a
//! board in a real database is proven in `agent/core`.

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_launch::running_work::{ApprovalDeed, DeedVerb, NamedInQuestion};
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::board_changes::{
    BoardAsked, BoardChanges, BoardPlace, BoardToDelete, BoardUpdate, DeletedBoard, NewBoard,
    UpdatedBoard,
};
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use kangentic_agent_mcp_http::request::toolbox::Toolbox;
use kangentic_shared_types::{CreatedProjectBoard, ProjectBoard};
use serde_json::{Value, json};

use crate::project_deletes::says;
use crate::tools::{Who, add_set};
use crate::world::{Agent, FakeApp, OTHER, OWN, World, lock, threw};

/// Answers from the lists of the world, one after the other. `refused` is a refusal.
pub struct Boarding(pub FakeApp);

fn board(id: &str, name: &Value) -> ProjectBoard {
    let row = json!({
        "id": id, "name": name, "position": 0, "is_home": false, "created_at": "",
    });
    serde_json::from_value(row).unwrap()
}

fn question(key: &str) -> ApprovalDeed {
    ApprovalDeed {
        verb: DeedVerb::Delete,
        subject: "the board".to_owned(),
        key: key.to_owned(),
        done_to: NamedInQuestion::Board {
            name: "Bugfix".to_owned(),
        },
        also_named: Vec::new(),
        question: format!("Do you want {key}?"),
    }
}

impl Boarding {
    /// Writes down what was asked, and answers with what `read` makes of the list's next entry.
    fn answer<Answer: Send + 'static>(
        &self,
        asked: Value,
        list: &str,
        read: impl FnOnce(&Value) -> Answer,
    ) -> BoxFuture<'static, Result<Answer, ToolError>> {
        self.0.move_log.push(asked);
        let next = self.0.next_of(list);
        let answer = match next["refused"].as_str() {
            Some(text) => Err(ToolError::refused(text.to_owned())),
            None => Ok(read(&next)),
        };
        async { answer }.boxed()
    }
}

fn reason(answer: &Value) -> Option<String> {
    answer["notSaved"].as_str().map(str::to_owned)
}

fn place(place: &BoardPlace) -> Value {
    json!([place.project_id, place.board_id])
}

impl BoardChanges for Boarding {
    fn find(&self, asked: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>> {
        let told = json!({
            "find": asked.board, "in": asked.project_id, "task": asked.own_task_id,
            "else": asked.consequence,
        });
        self.answer(told, "found", |found| board("b2", &found["name"]))
    }

    fn create(
        &self,
        project_id: String,
        name: String,
        source: Option<BoardPlace>,
    ) -> BoxFuture<'static, Result<NewBoard, ToolError>> {
        let source = source.as_ref().map(place);
        let asked = json!({ "create": name, "in": project_id, "from": source });
        self.answer(asked, "created", |created| NewBoard {
            created: CreatedProjectBoard {
                board: board("b3", &json!(name.trim())),
                named_first_board: created["namedFirst"] == true,
                notes: serde_json::from_value(created["notes"].clone()).unwrap_or_default(),
                not_saved_reason: reason(created),
            },
            columns: vec!["To Do".to_owned(), "Done".to_owned()],
        })
    }

    fn update(
        &self,
        at: BoardPlace,
        update: BoardUpdate,
    ) -> BoxFuture<'static, Result<UpdatedBoard, ToolError>> {
        let asked = json!({
            "update": place(&at), "name": update.name, "position": update.position,
        });
        self.answer(asked, "updated", |updated| UpdatedBoard {
            names: serde_json::from_value(updated["names"].clone()).unwrap(),
            not_saved_reason: reason(updated),
        })
    }

    fn describe_delete(
        &self,
        asked: BoardToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>> {
        let asked = json!({ "describe": place(&asked.place), "as": asked.project.in_words() });
        self.answer(asked, "described", |found| {
            question(found["key"].as_str().unwrap())
        })
    }

    fn delete(
        &self,
        asked: BoardToDelete,
        agreed_key: String,
    ) -> BoxFuture<'static, Result<Acted<DeletedBoard>, ToolError>> {
        let asked = json!({ "delete": place(&asked.place), "agreed": agreed_key });
        self.answer(asked, "deletes", |found| match found["key"].as_str() {
            Some(key) => Acted::Changed(question(key)),
            None => Acted::Done(DeletedBoard {
                task_count: serde_json::from_value(found["tasks"].clone()).unwrap(),
                not_saved_reason: reason(found),
            }),
        })
    }
}

/// An agent with the tools for projects, boards and groups, for calls one after the other.
struct Place {
    agent: Agent,
    app: FakeApp,
}

impl Place {
    async fn new(setup: Value, who: Who) -> Self {
        let world = World::new(setup);
        world.know_caller(who.task_id.as_deref());
        let app = world.app.clone();
        let agent = Agent::start().await;
        agent.give(move || {
            let mut tools = Toolbox::new("", world.reports.clone(), ToolCaller::External);
            for set in ["project", "board", "group"] {
                add_set(&mut tools, set, &world, &who);
            }
            tools.finish().unwrap()
        });
        Self { agent, app }
    }

    async fn of(setup: Value) -> Self {
        Self::new(setup, Who::of_session(Some("session-1"))).await
    }

    async fn call(&self, tool: &str, arguments: Value) -> Value {
        let tool = format!("kangentic_{tool}");
        self.agent.call(&tool, &arguments).await
    }

    /// What was asked of the boards and the user since the last look.
    fn asked(&self) -> Vec<Value> {
        self.app.move_log.take()
    }

    /// How often the windows were told since the last look.
    fn pushes(&self) -> usize {
        let log = self.app.log.take();
        log.iter()
            .filter(|entry| entry["listChanged"] == true)
            .count()
    }

    /// The projects in the order of the left panel, with the group each is in.
    fn panel(&self) -> Vec<String> {
        let groups = lock(&self.app.left_groups).clone();
        let projects = self.app.all_projects().into_iter();
        projects
            .map(|project| {
                let group = groups
                    .iter()
                    .find(|group| Some(&group.id) == project.group_id.as_ref());
                match group {
                    Some(group) => format!("{}/{}", group.name, project.name),
                    None => project.name,
                }
            })
            .collect()
    }
}

fn group(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "position": 0, "is_collapsed": false })
}

const SAVED_HERE: &str =
    "Warning: kangentic.json was not updated, so the change is on this computer only. It is full.";

#[tokio::test]
async fn a_new_board_is_told_with_its_columns_and_what_went_wrong_beside_it() {
    let setup = json!({
        "created": [{}, { "namedFirst": true, "notes": ["A note."], "notSaved": "It is full." }],
    });
    let here = Place::of(setup).await;
    let answer = here.call("create_board", json!({ "name": "Spike" })).await;
    let mut expected =
        says("Created board \"Spike\" in \"Kangentic\" (id: b3). Columns: To Do, Done.");
    expected["structuredContent"] = json!({
        "id": "b3", "name": "Spike", "projectId": OWN, "columns": ["To Do", "Done"],
    });
    assert_eq!(answer, expected);
    assert_eq!(
        here.asked(),
        [json!({ "create": "Spike", "in": OWN, "from": null })]
    );

    let asked = json!({ "name": "Spike", "project": "website" });
    let answer = here.call("create_board", asked).await;
    let text = format!(
        "Created board \"Spike\" in \"Website\" (id: b3). Columns: To Do, Done.\nThe project now has several boards, so the one it had is called \"Default\". Pass `board` to the task and column tools from now on.\nA note.\n{SAVED_HERE}"
    );
    assert_eq!(answer["content"], says(&text)["content"]);
    assert_eq!(
        here.asked(),
        [json!({ "create": "Spike", "in": OTHER, "from": null })]
    );
}

/// The caller's own board stands in only for a call that names no project.
#[tokio::test]
async fn the_board_to_copy_is_looked_for_where_the_call_says() {
    let found = |board: Value, project: &str, task: Value| json!({ "find": board, "in": project, "task": task, "else": "No board was created." });
    let made = |project: &str, from: &str| json!({ "create": "Copy", "in": project, "from": [from, "b2"] });
    for (asked, looked, project, from) in [
        (
            json!({ "sourceBoard": "main" }),
            found(json!("main"), OWN, json!("task-1")),
            OWN,
            OWN,
        ),
        (
            json!({ "sourceBoard": "main", "project": "Website" }),
            found(json!("main"), OTHER, Value::Null),
            OTHER,
            OTHER,
        ),
        // Alone it means that project's only board, and the lookup refuses when it has several.
        (
            json!({ "sourceProject": "Website" }),
            found(Value::Null, OTHER, Value::Null),
            OWN,
            OTHER,
        ),
        (
            json!({ "sourceBoard": "main", "sourceProject": "Kangentic", "project": "Website" }),
            found(json!("main"), OWN, Value::Null),
            OTHER,
            OWN,
        ),
    ] {
        let setup = json!({ "found": [{ "name": "Main" }], "created": [{}] });
        let here = Place::new(setup, Who::of_task("task-1")).await;
        let mut arguments = asked;
        arguments["name"] = json!("Copy");
        let answer = here.call("create_board", arguments).await;
        let text = answer["content"][0]["text"].as_str().unwrap();
        let copied = "(id: b3), a copy of \"Main\" without its tasks. Columns:";
        assert!(text.contains(copied), "{text}");
        assert_eq!(here.asked(), [looked, made(project, from)]);
    }
}

#[tokio::test]
async fn no_board_is_made_when_the_one_to_copy_is_not_clear() {
    let several = "This project has several boards: \"Default\", \"Bugfix\".";
    let here = Place::of(json!({ "found": [{ "refused": several }] })).await;
    let asked = json!({ "name": "Copy", "sourceProject": "Website" });
    assert_eq!(here.call("create_board", asked).await, threw(several));
    assert_eq!(here.asked().len(), 1);
    for (asked, text) in [
        (
            json!({ "name": "Copy", "sourceBoard": " " }),
            "The board's name is blank. No board was created.",
        ),
        (json!({ "name": "Copy", "project": "nope" }), "nope"),
        (json!({ "name": "Copy", "sourceProject": "nope" }), "nope"),
    ] {
        let answer = here.call("create_board", asked).await;
        let told = answer["content"][0]["text"].as_str().unwrap();
        assert!(answer["isError"] == true && told.contains(text), "{told}");
        assert!(here.asked().is_empty());
    }
}

#[tokio::test]
async fn a_change_of_a_board_tells_the_new_order() {
    let setup = json!({
        "found": [{ "name": "Spike" }, { "name": null }],
        "updated": [{ "names": ["Research", "Default"] }, { "names": ["Default"], "notSaved": "It is full." }],
    });
    let here = Place::of(setup).await;
    let asked = json!({ "board": "spike", "name": "Research", "position": 1 });
    assert_eq!(
        here.call("update_board", asked).await,
        says(
            "Updated board \"Spike\" in \"Kangentic\". Its boards, in order: \"Research\", \"Default\"."
        )
    );
    let looked = json!({
        "find": "spike", "in": OWN, "task": null, "else": "The board was not changed.",
    });
    let changed = json!({ "update": [OWN, "b2"], "name": "Research", "position": 1 });
    assert_eq!(here.asked(), [looked, changed]);
    // A board without a name of its own is the first one.
    let asked = json!({ "board": "default", "position": 3, "project": "Website" });
    let text = format!(
        "Updated board \"Default\" in \"Website\". Its boards, in order: \"Default\".\n{SAVED_HERE}"
    );
    assert_eq!(here.call("update_board", asked).await, says(&text));
    let changed = json!({ "update": [OTHER, "b2"], "name": null, "position": 3 });
    assert_eq!(here.asked().last(), Some(&changed));
}

#[tokio::test]
async fn a_board_that_is_not_named_is_neither_changed_nor_deleted() {
    let here = Place::of(json!({})).await;
    for (tool, asked, text) in [
        (
            "update_board",
            json!({ "board": "Bugfix" }),
            "Pass name, position, or both. The board was not changed.",
        ),
        (
            "update_board",
            json!({ "board": " ", "name": "New" }),
            "The board's name is blank. The board was not changed.",
        ),
        (
            "delete_board",
            json!({ "board": " " }),
            "The board's name is blank. No board was deleted.",
        ),
    ] {
        assert_eq!(here.call(tool, asked).await, threw(text));
        assert!(here.asked().is_empty());
    }
}

fn deletes(described: Value, approvals: Value, deletes: Value) -> Value {
    json!({
        "found": [{ "name": "Bugfix" }], "described": described, "approvals": approvals, "deletes": deletes,
    })
}

#[tokio::test]
async fn a_board_goes_only_after_the_users_yes() {
    let key = json!([{ "key": "it gone" }]);
    let bugfix = || json!({ "board": "Bugfix" });
    let here = Place::of(deletes(key.clone(), json!(["Ask them."]), json!([]))).await;
    assert_eq!(
        here.call("delete_board", bugfix()).await,
        threw("Ask them.")
    );
    let looked = json!({
        "find": "Bugfix", "in": OWN, "task": null, "else": "No board was deleted.",
    });
    let described = json!({ "describe": [OWN, "b2"], "as": "the project \"Kangentic\"" });
    let question = json!({ "ask": "it gone", "session": "session-1" });
    assert_eq!(here.asked(), [looked, described.clone(), question]);

    for (gone, text) in [
        (
            json!({ "tasks": 1 }),
            "Deleted board \"Bugfix\" from \"Kangentic\" and its 1 task.".to_owned(),
        ),
        (
            json!({ "tasks": 0, "notSaved": "It is full." }),
            format!("Deleted board \"Bugfix\" from \"Kangentic\".\n{SAVED_HERE}"),
        ),
    ] {
        let here = Place::of(deletes(key.clone(), json!(["yes"]), json!([gone]))).await;
        assert_eq!(here.call("delete_board", bugfix()).await, says(&text));
        let deleted = json!({ "delete": [OWN, "b2"], "agreed": "it gone" });
        assert_eq!(here.asked().last(), Some(&deleted));
    }

    // Nobody can be asked for a caller without a conversation.
    let setup = deletes(key, json!(["yes"]), json!([]));
    let here = Place::new(setup, Who::default()).await;
    let answer = here.call("delete_board", bugfix()).await;
    let told = answer["content"][0]["text"].as_str().unwrap();
    assert!(told.contains("in Kangentic's left panel"), "{told}");
    assert_eq!(here.asked().last(), Some(&described));
}

/// A task arrived on the board while the user answered.
#[tokio::test]
async fn a_board_that_changed_since_the_yes_is_asked_about_again() {
    let here = Place::of(deletes(
        json!([{ "key": "1 task gone" }]),
        json!(["yes", "Ask about 2 tasks."]),
        json!([{ "key": "2 tasks gone" }]),
    ))
    .await;
    let answer = here
        .call("delete_board", json!({ "board": "Bugfix" }))
        .await;
    assert_eq!(answer, threw("Ask about 2 tasks."));
    let asks = here
        .asked()
        .into_iter()
        .filter(|entry| !entry["ask"].is_null());
    let asks: Vec<_> = asks.map(|entry| entry["ask"].clone()).collect();
    assert_eq!(asks, ["1 task gone", "2 tasks gone"]);
}

#[tokio::test]
async fn the_folder_is_named_when_another_project_has_the_same_name() {
    let mut setup = deletes(json!([{ "key": "it gone" }]), json!(["Ask."]), json!([]));
    setup["projects"] = json!([
        { "id": OWN, "name": "Shop", "path": "/p/shop" }, { "id": OTHER, "name": "shop", "path": "/p/two" },
    ]);
    let here = Place::of(setup).await;
    let asked = json!({ "board": "Bugfix", "project": OTHER });
    here.call("delete_board", asked).await;
    assert_eq!(
        here.asked()[1]["as"],
        json!("the project \"shop\" at /p/two")
    );
}

#[tokio::test]
async fn groups_are_made_renamed_and_moved_and_the_windows_hear_each_time() {
    let here = Place::of(json!({})).await;
    let answer = here
        .call("create_group", json!({ "name": " Clients " }))
        .await;
    let mut expected = says("Created group \"Clients\" (id: group-1).");
    expected["structuredContent"] = json!({ "id": "group-1", "name": "Clients" });
    assert_eq!(answer, expected);
    here.call("create_group", json!({ "name": "Tools" })).await;
    let asked = json!({ "group": "tools", "name": "Internal", "position": 1 });
    assert_eq!(
        here.call("update_group", asked).await,
        says("Updated group \"Tools\". Groups, in order: \"Internal\", \"Clients\".")
    );
    assert_eq!(here.pushes(), 3);

    for (tool, asked, text) in [
        (
            "create_group",
            json!({ "name": "clients" }),
            "A group named \"Clients\" already exists (id: group-1).",
        ),
        (
            "update_group",
            json!({ "group": "Internal", "name": "CLIENTS", "position": 2 }),
            "A group named \"Clients\" already exists (id: group-1).",
        ),
        (
            "update_group",
            json!({ "group": "Internal" }),
            "Pass name, position, or both. The group was not changed.",
        ),
        (
            "update_group",
            json!({ "group": "Nope", "position": 1 }),
            "No group matching \"Nope\". Groups: \"Internal\" (id: group-2), \"Clients\" (id: group-1).",
        ),
    ] {
        assert_eq!(here.call(tool, asked).await, threw(text));
    }
    let groups = lock(&here.app.left_groups).clone();
    let names: Vec<_> = groups.iter().map(|group| &*group.name).collect();
    assert_eq!(names, ["Internal", "Clients"]);
    assert_eq!(here.pushes(), 0);
}

#[tokio::test]
async fn a_group_goes_after_the_users_yes_and_its_projects_stay() {
    let setup = json!({
        "groups": [group("g1", "Clients")], "approvals": ["Ask them.", "yes"],
        "projects": [{ "id": OWN, "name": "Shop" }, { "id": OTHER, "name": "Website", "group_id": "g1" }],
    });
    let here = Place::of(setup).await;
    let clients = || json!({ "group": "clients" });
    assert_eq!(
        here.call("delete_group", clients()).await,
        threw("Ask them.")
    );
    assert_eq!(here.panel(), ["Shop", "Clients/Website"]);
    let question = json!({ "ask": format!("group:g1\nClients\n{OTHER}"), "session": "session-1" });
    assert_eq!(here.asked(), [question]);
    assert_eq!(here.pushes(), 0);
    assert_eq!(
        here.call("delete_group", clients()).await,
        says("Deleted group \"Clients\". Its projects are ungrouped.")
    );
    assert_eq!(here.panel(), ["Shop", "Website"]);
    assert_eq!(here.pushes(), 1);
    assert_eq!(
        here.call("delete_group", clients()).await,
        threw("There are no groups. Make one with kangentic_create_group.")
    );
}

#[tokio::test]
async fn a_project_changes_its_name_its_group_and_its_place() {
    let setup = json!({
        "groups": [group("g1", "Clients")],
        "projects": [
            { "id": OWN, "name": "Shop" }, { "id": OTHER, "name": "Website" }, { "id": "d", "name": "Docs" },
        ],
        "hidden": [{ "id": "h", "name": "Away" }],
    });
    let here = Place::of(setup).await;
    let asked = json!({ "project": "website", "name": " Mobile app ", "group": "clients" });
    assert_eq!(
        here.call("update_project", asked).await,
        says(
            "Updated project \"Website\": it is now called \"Mobile app\", it is in the group \"Clients\"."
        )
    );
    assert_eq!(here.panel(), ["Shop", "Clients/Mobile app", "Docs"]);
    assert_eq!(here.pushes(), 1);
    // The new name is good at once, and the place counts in the new group.
    let asked = json!({ "project": "Mobile app", "group": null, "position": 1 });
    assert_eq!(
        here.call("update_project", asked).await,
        says("Updated project \"Mobile app\": it is in no group, it moved in the left panel.")
    );
    assert_eq!(here.panel(), ["Mobile app", "Shop", "Docs"]);
    // A project on a host that is away keeps its place.
    assert_eq!(here.asked(), [json!({ "order": [OTHER, OWN, "d", "h"] })]);
    // Without a project it is the caller's own, and its own name in another case is free.
    let answer = here.call("update_project", json!({ "name": "SHOP" })).await;
    assert_eq!(
        answer,
        says("Updated project \"Shop\": it is now called \"SHOP\".")
    );
}

#[tokio::test]
async fn a_project_stays_as_it_is_when_any_part_is_refused() {
    let hidden = json!([{ "id": "h", "name": "Away" }]);
    let here = Place::of(json!({ "hidden": hidden })).await;
    for (asked, text) in [
        (
            json!({ "name": "New name", "group": "Nope", "position": 1 }),
            "There are no groups. Make one with kangentic_create_group.".to_owned(),
        ),
        (
            json!({ "name": "kangentic" }),
            format!(
                "A project named \"Kangentic\" already exists (id: {OWN}). Pass name with a different project name."
            ),
        ),
        (
            json!({ "name": "away" }),
            "A project named \"Away\" already exists (id: h). Pass name with a different project name."
                .to_owned(),
        ),
        (
            json!({ "name": " ", "position": 1 }),
            "A project needs a name. The project was not changed.".to_owned(),
        ),
        (
            json!({}),
            "Pass name, group, position, or several of them. The project was not changed."
                .to_owned(),
        ),
    ] {
        let mut arguments = asked;
        arguments["project"] = json!("Website");
        assert_eq!(here.call("update_project", arguments).await, threw(&text));
    }
    assert_eq!(here.panel(), ["Kangentic", "Website"]);
    assert_eq!(here.pushes(), 0);
    assert!(here.asked().is_empty());
}
