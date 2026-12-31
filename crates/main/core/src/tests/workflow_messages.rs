//! What the Workflows page asks, against the database of a test project. Nothing here starts a workflow.

use kangentic_artifact_viewer::bridge::messages::workflows;
use kangentic_shared_types::{Workflow, WorkflowDetail};

use super::board_messages::cell;
use super::*;

const PLAN: &str = "SELECT draft_json FROM workflows";

/// A workflow of the open project, and how its messages name it.
struct Plan<'a> {
    desktop: &'a Desktop,
    place: Value,
}

impl Plan<'_> {
    async fn send<R: Request>(&self, more: Value) -> Answer<R::Answer> {
        let mut fields = self.place.clone();
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        self.desktop.send::<R>(fields).await
    }

    async fn add(&self, title: &str) -> String {
        let input = json!({ "input": { "title": title } });
        self.send::<workflows::AddTask>(input).await.unwrap()
    }

    async fn link(&self, blocker: &str, blocked: &str) -> Answer<()> {
        let link = json!({ "blockerKey": blocker, "blockedKey": blocked, "linked": true });
        self.send::<workflows::SetLink>(link).await
    }

    async fn detail(&self) -> WorkflowDetail {
        self.send::<workflows::Get>(json!({})).await.unwrap()
    }

    /// The plan as the database has it.
    async fn stored(&self) -> Value {
        let text = cell(self.desktop, PLAN).await.unwrap();
        serde_json::from_str(&text).unwrap()
    }
}

#[tokio::test]
async fn a_plan_is_made_changed_and_deleted() {
    let desktop = start();
    let project = desktop.project_id().await;
    let source = desktop.create("Ship the thing", "To Do").await;
    let asked = json!({ "projectId": project, "sourceTaskId": source.id });
    let made: Workflow = desktop.send::<workflows::Create>(asked).await.unwrap();
    assert_eq!(made.title, "Untitled workflow");
    assert_eq!(made.brief.as_deref(), Some("Ship the thing"));
    assert_eq!(made.source_task_id.as_deref(), Some(source.id.as_str()));
    let plan = Plan {
        desktop: &desktop,
        place: json!({ "projectId": project, "workflowId": made.id }),
    };

    let (first, second) = (plan.add("Draw it").await, plan.add("Build it").await);
    plan.link(&first, &second).await.unwrap();
    let circle = plan.link(&second, &first).await.unwrap_err();
    let refusal = "That link closes a loop. A workflow's links cannot go in a circle.";
    assert_eq!(circle.message, refusal);
    let itself = plan.link(&first, &first).await.unwrap_err();
    assert_eq!(itself.message, "A task cannot wait for itself.");

    let positions = json!({ "positions": [{ "key": first, "x": 40, "y": 60 }] });
    plan.send::<workflows::SetPositions>(positions)
        .await
        .unwrap();
    let approval = json!({ "key": first, "planApproval": "automatic" });
    plan.send::<workflows::SetTaskPlanApproval>(approval)
        .await
        .unwrap();
    let edit = json!({ "key": second, "input": { "title": "Build it well", "labels": ["core"] } });
    plan.send::<workflows::UpdateTask>(edit).await.unwrap();
    plan.send::<workflows::Rename>(json!({ "title": "Release" }))
        .await
        .unwrap();

    let stored = plan.stored().await;
    let titles: Vec<&str> = stored["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Draw it", "Build it well"]);
    assert_eq!(stored["tasks"][0]["canvas_x"], 40);
    assert_eq!(stored["tasks"][0]["plan_approval"], "automatic");
    assert_eq!(stored["tasks"][1]["labels"], json!(["core"]));
    assert_eq!(
        stored["links"],
        json!([{ "blocker": first, "blocked": second }])
    );
    let title = cell(&desktop, "SELECT title FROM workflows").await;
    assert_eq!(title.as_deref(), Some("Release"));

    let detail = plan.detail().await;
    assert_eq!(detail.home_project_id, project);
    assert_eq!(detail.tasks.len(), 2);
    assert_eq!(detail.links.len(), 1);
    let listed = desktop.send::<workflows::ListAll>(json!({})).await.unwrap();
    assert_eq!(listed.len(), 1);
    let of_project = json!({ "projectId": project });
    let summaries = desktop
        .send::<workflows::List>(of_project.clone())
        .await
        .unwrap();
    assert_eq!(summaries[0].workflow.title, "Release");

    let gone = json!({ "key": first });
    plan.send::<workflows::RemoveTask>(gone).await.unwrap();
    assert_eq!(
        plan.stored().await["links"],
        json!([]),
        "its link goes with it"
    );

    let report = plan
        .send::<workflows::Delete>(json!({ "options": null }))
        .await
        .unwrap();
    assert!(report.failed.is_empty());
    assert_eq!(cell(&desktop, PLAN).await, None);
    let summaries = desktop.send::<workflows::List>(of_project).await.unwrap();
    assert!(summaries.is_empty());
    assert_eq!(
        desktop.titles("To Do").await,
        ["Ship the thing"],
        "its source stays"
    );
}

#[tokio::test]
async fn a_card_of_the_board_joins_a_plan_with_its_columns() {
    let desktop = start();
    let project = desktop.project_id().await;
    let card = desktop.create("On the board", "To Do").await;
    let asked = json!({ "projectId": project, "sourceTaskId": null });
    let made = desktop.send::<workflows::Create>(asked).await.unwrap();
    let plan = Plan {
        desktop: &desktop,
        place: json!({ "projectId": project, "workflowId": made.id }),
    };
    let waits = plan.add("After it").await;

    let board = json!({ "boardProjectId": project });
    let offered = plan
        .send::<workflows::ListJoinCandidates>(board.clone())
        .await
        .unwrap();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].task_id, card.id);
    assert_eq!(offered[0].column.name, "To Do");

    let joins = json!({ "blockedKey": waits, "cardProjectId": project, "cardTaskId": card.id });
    plan.send::<workflows::AddCardBlocker>(joins).await.unwrap();
    let offered = plan
        .send::<workflows::ListJoinCandidates>(board)
        .await
        .unwrap();
    assert!(offered.is_empty(), "the plan has it already");
    let stored = plan.stored().await;
    assert_eq!(stored["tasks"][1]["existing_task_id"], json!(card.id));

    let step = desktop.column("Executing").await;
    let route = json!({ "key": waits, "swimlaneIds": [step] });
    plan.send::<workflows::SetRoute>(route).await.unwrap();
    let stored = plan.stored().await;
    assert_eq!(stored["tasks"][0]["route_start_swimlane_id"], json!(step));
    assert_eq!(stored["tasks"][0]["route_last_swimlane_id"], json!(step));
}

#[tokio::test]
async fn a_page_hears_of_a_change_and_no_workflow_starts() {
    let desktop = start();
    let project = desktop.project_id().await;
    desktop
        .with_window(async |window| {
            let mut follower = window.follow::<AppPushes>().await.unwrap();
            let asked = json!({ "projectId": project, "sourceTaskId": null });
            let create: workflows::Create = message(asked);
            let made = window.request(&create).await.unwrap();
            let heard = loop {
                if let Update::Change { change, .. } = follower.next().await.unwrap()
                    && let Some(told) = SentPush::read::<workflows::OnChanged>(&change)
                {
                    break told;
                }
            };
            assert_eq!(heard.event.workflow_id, made.id);

            let start: workflows::Start = message(json!({
                "projectId": project, "workflowId": made.id, "resetTaskIds": [],
            }));
            let refused = window.request(&start).await.unwrap_err();
            assert!(
                matches!(refused, LinkError::UnknownName { .. }),
                "{refused}"
            );
        })
        .await;
}

// A card can be in a workflow of another project. That project has the link.
#[tokio::test]
async fn a_deleted_task_leaves_no_link_in_the_home_of_its_workflow() {
    let desktop = start();
    let home = desktop.project_id().await;
    let (kept, gone) = (
        desktop.create("Kept", "To Do").await,
        desktop.create("Gone", "To Do").await,
    );
    let asked = json!({ "projectId": home, "sourceTaskId": null });
    let made = desktop.send::<workflows::Create>(asked).await.unwrap();
    let (kept, gone) = (kept.id, gone.id);
    let link = format!(
        "INSERT INTO task_links (id, workflow_id, blocker_project_id, blocker_task_id, blocked_project_id,
             blocked_task_id, created_at)
         VALUES ('l', '{}', '{home}', '{kept}', '{home}', '{gone}', '2026-01-01T00:00:00.000Z')",
        made.id
    );
    desktop.sql(link).await;
    let elsewhere = move |desk: &Desk| {
        let task = desk.project(None)?.tasks().get_by_id(&gone)?.unwrap();
        let task = Task {
            workflow_project_id: Some(home),
            ..task
        };
        desk.home_links.remove(&task).unwrap();
        // A home that was deleted has no links any more, and the task goes all the same.
        let task = Task {
            workflow_project_id: Some("gone".to_owned()),
            ..task
        };
        desk.home_links.remove(&task).unwrap();
        Ok(())
    };
    desktop.desk.ask(elsewhere).await.unwrap();
    assert_eq!(cell(&desktop, "SELECT id FROM task_links").await, None);
}

#[tokio::test]
async fn an_open_page_of_workflows_hears_that_a_task_is_deleted() {
    let desktop = start();
    let project = desktop.project_id().await;
    let task = desktop.create("Goes", "To Do").await;
    let asked = json!({ "projectId": project, "sourceTaskId": null });
    let made = desktop.send::<workflows::Create>(asked).await.unwrap();
    let is_told = |push: &SentPush| push.read::<workflows::OnChanged>().is_some();
    let deletes = async {
        let asked = json!({ "id": task.id, "projectId": null });
        desktop.send::<task_messages::Delete>(asked).await.unwrap();
    };
    let heard = desktop.heard(deletes, is_told).await;
    let told = heard
        .last()
        .unwrap()
        .read::<workflows::OnChanged>()
        .unwrap();
    assert_eq!(told.event.workflow_id, made.id);
}
