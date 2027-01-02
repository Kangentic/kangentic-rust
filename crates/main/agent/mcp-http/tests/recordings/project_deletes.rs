//! Deleting a project: what the agent is told, and when the user is asked. The checks are proven beside their code.

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_launch::running_work::{ApprovalDeed, DeedVerb, NamedInQuestion};
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::request::delete_project::{
    DeletedProject, ProjectDeletes, ProjectToDelete,
};
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use serde_json::{Value, json};

use crate::tools::{Who, tools_of};
use crate::world::{Agent, FakeApp, OTHER, OWN, World, threw};

/// Answers from the lists `described` and `deletes` of the world, one after the other. A `key` is a question, and
/// `gone` a project that was deleted.
pub struct Deleting(pub FakeApp);

fn question(key: &str) -> ApprovalDeed {
    ApprovalDeed {
        verb: DeedVerb::Delete,
        subject: "the project".to_owned(),
        key: key.to_owned(),
        done_to: NamedInQuestion::Project {
            name: "Website".to_owned(),
        },
        also_named: Vec::new(),
        question: format!("Do you want {key}?"),
    }
}

impl Deleting {
    fn next(&self, list: &str, asked: &ProjectToDelete, agreed: Option<&str>) -> Value {
        self.0.move_log.push(json!({
            list: asked.project_id, "from": asked.caller_project_id,
            "session": asked.caller_session_id, "agreed": agreed,
        }));
        self.0.next_of(list)
    }
}

impl ProjectDeletes for Deleting {
    fn describe(
        &self,
        asked: &ProjectToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>> {
        let found = self.next("described", asked, None);
        let answer = match found["refused"].as_str() {
            Some(text) => Err(ToolError::refused(text.to_owned())),
            None => Ok(question(found["key"].as_str().unwrap())),
        };
        async { answer }.boxed()
    }

    fn delete(
        &self,
        asked: &ProjectToDelete,
        agreed_key: &str,
    ) -> BoxFuture<'static, Result<Acted<DeletedProject>, ToolError>> {
        let found = self.next("deletes", asked, Some(agreed_key));
        let answer = if let Some(text) = found["refused"].as_str() {
            Err(ToolError::refused(text.to_owned()))
        } else if let Some(key) = found["key"].as_str() {
            Ok(Acted::Changed(question(key)))
        } else {
            self.0.remove(&asked.project_id);
            Ok(Acted::Done(DeletedProject {
                name: found["gone"].as_str().unwrap().to_owned(),
                folder_left: found["left"].as_str().map(str::to_owned),
            }))
        };
        async { answer }.boxed()
    }
}

/// What the tool answers in such a world, what was asked meanwhile, and the projects a list in the same request shows.
async fn deletes(setup: Value, project: &str, session: Option<&str>) -> (Value, Vec<Value>, Value) {
    let world = World::new(setup);
    let asked = world.app.move_log.clone();
    let who = Who::of_session(session);
    let agent = Agent::start().await;
    agent.give(move || tools_of("project", &world, &who));
    let list = async || agent.call("kangentic_list_projects", &json!({})).await;
    // The list is held from here on.
    list().await;
    let arguments = json!({ "project": project });
    let answer = agent.call("kangentic_delete_project", &arguments).await;
    let listed = list().await["structuredContent"]["items"].take();
    let names = listed.as_array().unwrap().iter();
    let names = names.map(|project| project["name"].clone()).collect();
    (answer, asked.take(), names)
}

pub fn says(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

fn described(session: Option<&str>) -> Value {
    json!({ "described": OTHER, "from": OWN, "session": session, "agreed": null })
}

fn deleted(agreed: &str) -> Value {
    json!({ "deletes": OTHER, "from": OWN, "session": "session-1", "agreed": agreed })
}

#[tokio::test]
async fn nothing_is_deleted_before_the_user_said_yes() {
    let world = json!({ "described": [{ "key": "it gone" }], "approvals": ["Ask them."] });
    let (answer, asked, left) = deletes(world, "Website", Some("session-1")).await;
    assert_eq!(answer, threw("Ask them."));
    let question = json!({ "ask": "it gone", "session": "session-1" });
    assert_eq!(asked, [described(Some("session-1")), question]);
    assert_eq!(left, json!(["Kangentic", "Website"]));
}

/// A list in the same request no longer has it.
#[tokio::test]
async fn a_project_goes_after_the_yes() {
    let world = json!({
        "described": [{ "key": "it gone" }], "approvals": ["yes"], "deletes": [{ "gone": "Website" }],
    });
    let (answer, asked, left) = deletes(world, "website", Some("session-1")).await;
    assert_eq!(answer, says("Deleted project \"Website\"."));
    assert_eq!(asked.last(), Some(&deleted("it gone")));
    assert_eq!(left, json!(["Kangentic"]));
}

#[tokio::test]
async fn a_folder_that_stays_is_named() {
    let gone = json!({ "gone": "Website", "left": "/p/website/.kangentic" });
    let world = json!({
        "described": [{ "key": "it gone" }], "approvals": ["yes"], "deletes": [gone],
    });
    let (answer, ..) = deletes(world, OTHER, Some("session-1")).await;
    let text = "Deleted project \"Website\".\nAnother program holds files in /p/website/.kangentic on the user's \
                computer, so that folder is still there. Tell them.";
    assert_eq!(answer, says(text));
}

/// A yes is for what the question said. Here a task arrives while the user answers.
#[tokio::test]
async fn what_changed_since_the_yes_is_asked_again() {
    let world = json!({
        "described": [{ "key": "1 task gone" }], "deletes": [{ "key": "2 tasks gone" }],
        "approvals": ["yes", "Ask about 2 tasks."],
    });
    let (answer, asked, left) = deletes(world, "Website", Some("session-1")).await;
    assert_eq!(answer, threw("Ask about 2 tasks."));
    let asks = |key: &str| json!({ "ask": key, "session": "session-1" });
    let order = [
        described(Some("session-1")),
        asks("1 task gone"),
        deleted("1 task gone"),
        asks("2 tasks gone"),
    ];
    assert_eq!(asked, order);
    assert_eq!(left, json!(["Kangentic", "Website"]));
}

#[tokio::test]
async fn a_refusal_reaches_the_agent_before_the_question_and_after_the_yes() {
    let refusal = json!([{ "refused": "Nothing was deleted. An agent runs." }]);
    let world = json!({ "described": refusal });
    let (answer, asked, _) = deletes(world, "Website", Some("session-1")).await;
    assert_eq!(answer, threw("Nothing was deleted. An agent runs."));
    assert_eq!(asked, [described(Some("session-1"))]);

    let world = json!({
        "described": [{ "key": "it gone" }], "approvals": ["yes"], "deletes": refusal,
    });
    let (answer, _, left) = deletes(world, "Website", Some("session-1")).await;
    assert_eq!(answer, threw("Nothing was deleted. An agent runs."));
    assert_eq!(left, json!(["Kangentic", "Website"]));
}

/// A workflow's agent has no conversation in which a user could say yes.
#[tokio::test]
async fn an_agent_whose_user_cannot_be_asked_sends_them_to_the_left_panel() {
    let world = json!({ "described": [{ "key": "it gone" }], "approvals": ["yes"] });
    let (answer, asked, left) = deletes(world, "Website", None).await;
    let text = answer["content"][0]["text"].as_str().unwrap();
    let panel = "Tell them they can do it in Kangentic's left panel.";
    assert!(answer["isError"] == true && text.contains(panel), "{text}");
    assert_eq!(asked, [described(None)]);
    assert_eq!(left, json!(["Kangentic", "Website"]));
}

/// A blank name would be the caller's own project, and an unknown one must not become it.
#[tokio::test]
async fn a_project_that_is_not_named_is_no_project() {
    for (name, text) in [
        (" ", "Nothing was deleted. Pass the project to delete."),
        ("nope", "nope"),
    ] {
        let (answer, asked, left) = deletes(json!({}), name, Some("session-1")).await;
        let told = answer["content"][0]["text"].as_str().unwrap();
        assert!(answer["isError"] == true && told.contains(text), "{told}");
        assert!(asked.is_empty());
        assert_eq!(left, json!(["Kangentic", "Website"]));
    }
    // And no name at all breaks the tool's own rules.
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    agent.give(move || tools_of("project", &world, &Who::default()));
    let answer = agent.call("kangentic_delete_project", &json!({})).await;
    assert_eq!(answer["isError"], json!(true), "{answer}");
}
