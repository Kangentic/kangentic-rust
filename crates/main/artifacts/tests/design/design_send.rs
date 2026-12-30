//! What the task's own agent sends the Design agent. The cases are the ones of `artifact-delivery-order.test.ts`
//! that go through the gateway.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::design_agent::send::{
    DesignAgentDelivery, DesignAgentGateway, DesignSend,
};
use kangentic_artifacts::artifacts::design_agent_prompt::{
    DESIGN_AGENT_PROMPT, DESIGN_AGENT_REMINDER,
};
use kangentic_artifacts::artifacts::design_roles::DesignSendRefusal;
use kangentic_artifacts::artifacts::outside::{BriefAbout, DesignDeliveries, WireframeBoard};
use kangentic_artifacts::notes_relay::{AppDesigner, RelayDesigner as _};
use kangentic_shared_types::Project;
use tokio::sync::oneshot;

use super::artifact_app::PROJECT;
use super::design_agent_app::{ROOT, Rig, gate, refusal, settle, until};

type Key = (String, String);

/// The end of each delivery, for the one after it, and how many are on their way.
#[derive(Default)]
struct Order {
    last: HashMap<Key, oneshot::Receiver<()>>,
    on_their_way: HashMap<Key, usize>,
}

/// Ends as it is dropped.
struct Place {
    order: Arc<Mutex<Order>>,
    key: Key,
    _ends: oneshot::Sender<()>,
}

impl Drop for Place {
    fn drop(&mut self) {
        *self
            .order
            .lock()
            .unwrap()
            .on_their_way
            .get_mut(&self.key)
            .unwrap() -= 1;
    }
}

/// The deliveries, which show what a message is made of.
#[derive(Default)]
struct FakeDeliveries {
    order: Arc<Mutex<Order>>,
    kit: Option<&'static str>,
    served: Option<&'static str>,
    /// `None` cannot be read.
    boards: Option<Vec<WireframeBoard>>,
    log: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl DesignDeliveries for FakeDeliveries {
    fn in_flight(&self, project_id: &str, task_id: &str) -> bool {
        let key = (project_id.to_owned(), task_id.to_owned());
        let order = self.order.lock().unwrap();
        order.on_their_way.get(&key).is_some_and(|&count| count > 0)
    }

    fn take_turn(&self, project_id: &str, task_id: &str) -> BoxFuture<'static, Box<dyn Send>> {
        let key = (project_id.to_owned(), task_id.to_owned());
        let (ends, ended) = oneshot::channel();
        let before = {
            let mut order = self.order.lock().unwrap();
            *order.on_their_way.entry(key.clone()).or_default() += 1;
            order.last.insert(key.clone(), ended)
        };
        let place = Place {
            order: self.order.clone(),
            key,
            _ends: ends,
        };
        Box::pin(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            Box::new(place) as Box<dyn Send>
        })
    }

    async fn kit_line(&self, project_path: &str) -> Option<String> {
        assert_eq!(project_path, ROOT);
        self.kit.map(str::to_owned)
    }

    async fn serve_line(&self, project_path: &str, task_id: &str) -> Option<String> {
        assert_eq!(project_path, ROOT);
        self.log
            .lock()
            .unwrap()
            .push(format!("serve line {task_id}"));
        self.served.map(str::to_owned)
    }

    async fn newest_wireframe_boards(
        &self,
        project: &Project,
        _task_id: &str,
    ) -> Result<Vec<WireframeBoard>, ArtifactError> {
        assert_eq!(project.path, ROOT);
        let boards = self.boards.clone();
        boards.ok_or_else(|| Caught::named("Error", "gone").into())
    }

    fn brief_message(&self, message: &str, about: &BriefAbout<'_>) -> String {
        let guide = about.guide.map(|guide| format!("<guide>{}", guide.len()));
        let boards = about
            .wireframe_boards
            .iter()
            .map(|board| board.title.clone());
        let mut lines = vec![about.brief.to_owned()];
        lines.extend(guide);
        lines.extend(boards);
        lines.extend(about.design_kit.map(str::to_owned));
        format!("{}\n\n{message}", lines.join("\n"))
    }

    fn close_task_builds(&self, project_id: &str, task_id: &str) {
        let closed = format!("close {project_id} {task_id}");
        self.log.lock().unwrap().push(closed);
    }
}

fn send_to(task: &str, message: &str) -> DesignSend {
    DesignSend {
        project_id: PROJECT.to_owned(),
        task_id: task.to_owned(),
        message: message.to_owned(),
    }
}

/// Pastes a message, which goes in.
async fn takes(delivery: DesignAgentDelivery) -> Result<String, ArtifactError> {
    delivery.landed();
    Ok(delivery.text)
}

/// Pastes a message, which does not go in.
async fn refuses(delivery: DesignAgentDelivery) -> Result<String, ArtifactError> {
    Ok(delivery.text)
}

fn gateway(rig: &Rig, deliveries: FakeDeliveries) -> (DesignAgentGateway, Arc<FakeDeliveries>) {
    let deliveries = Arc::new(deliveries);
    let gateway = DesignAgentGateway::new(rig.agents.clone(), deliveries.clone());
    (gateway, deliveries)
}

#[tokio::test]
async fn a_message_takes_its_place_at_the_call() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, deliveries) = gateway(&rig, FakeDeliveries::default());
    let note = deliveries.take_turn(PROJECT, &task).await;
    let brief = tokio::spawn(gateway.deliver(send_to(&task, "Draw the settings page."), takes));
    // Asked for after the brief, though the brief is not polled yet.
    let later = deliveries.take_turn(PROJECT, &task);
    let after = {
        let log = deliveries.log.clone();
        tokio::spawn(async move {
            let _place = later.await;
            log.lock().unwrap().push("later".to_owned());
        })
    };
    settle().await;
    assert!(deliveries.log.lock().unwrap().is_empty());
    assert!(rig.spawned().is_empty());
    drop(note);
    let text = brief.await.unwrap().unwrap();
    after.await.unwrap();
    assert!(text.ends_with("\n\nDraw the settings page."));
    let expected = [
        format!("serve line {task}"),
        format!("close {PROJECT} {task}"),
        "later".to_owned(),
    ];
    assert_eq!(*deliveries.log.lock().unwrap(), expected);
}

#[tokio::test]
async fn the_job_and_the_guide_go_ahead_until_a_message_went_in() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, _) = gateway(&rig, FakeDeliveries::default());
    let first = gateway
        .deliver(send_to(&task, "one"), refuses)
        .await
        .unwrap();
    let second = gateway.deliver(send_to(&task, "two"), takes).await.unwrap();
    let third = gateway
        .deliver(send_to(&task, "three"), takes)
        .await
        .unwrap();
    for text in [first, second] {
        assert!(text.starts_with(&format!("{DESIGN_AGENT_PROMPT}\n<guide>")));
    }
    assert_eq!(third, format!("{DESIGN_AGENT_REMINDER}\n\nthree"));
    assert_eq!(rig.spawned().len(), 1);
}

#[tokio::test]
async fn closes_the_builds_of_the_task_before_the_paste() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, deliveries) = gateway(&rig, FakeDeliveries::default());
    let log = deliveries.log.clone();
    let paste = |_delivery| async move { Ok::<_, ArtifactError>(log.lock().unwrap().clone()) };
    let at_paste = gateway.deliver(send_to(&task, "Change both."), paste).await;
    let closed = format!("close {PROJECT} {task}");
    assert_eq!(at_paste.unwrap().last(), Some(&closed));
}

#[tokio::test]
async fn names_the_kit_the_served_build_and_the_wireframes() {
    let board = WireframeBoard {
        index: 0,
        title: "Two ways".to_owned(),
    };
    let cases = [
        (
            Some("kit"),
            Some("served"),
            Some(vec![board]),
            "Two ways\nkit\nserved",
        ),
        (Some("kit"), None, None, "kit"),
        (Some(""), Some("served"), None, "served"),
    ];
    for (kit, served, boards, expected) in cases {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        rig.designer
            .change(|facts| facts.takes_system_prompt = true);
        let deliveries = FakeDeliveries {
            kit,
            served,
            boards,
            ..FakeDeliveries::default()
        };
        let (gateway, _) = gateway(&rig, deliveries);
        gateway.deliver(send_to(&task, "one"), takes).await.unwrap();
        let text = gateway.deliver(send_to(&task, "two"), takes).await.unwrap();
        assert_eq!(text, format!("{DESIGN_AGENT_REMINDER}\n{expected}\n\ntwo"));
    }
}

#[tokio::test]
async fn pastes_nothing_without_an_agent_and_lets_the_next_message_go() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, deliveries) = gateway(&rig, FakeDeliveries::default());
    rig.designer
        .change(|facts| facts.trust = Err("trust file is read-only"));
    let failed = gateway.deliver(send_to(&task, "Draw it."), takes).await;
    assert_eq!(failed.unwrap_err().to_string(), "trust file is read-only");
    rig.choose_none();
    let refused = gateway.deliver(send_to(&task, "Draw it."), takes).await;
    assert_eq!(refusal(refused), DesignSendRefusal::NoneSet.to_string());
    assert!(deliveries.log.lock().unwrap().is_empty());
    assert!(!gateway.arriving(PROJECT, &task));
}

#[tokio::test]
async fn says_before_a_start_why_nothing_can_be_sent() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, _) = gateway(&rig, FakeDeliveries::default());
    let number = rig
        .databases
        .tasks(|tasks| tasks.get_by_id(&task).unwrap().unwrap().display_id);
    let refusal = |task: &str| gateway.refusal(PROJECT, task).unwrap();
    assert_eq!(refusal(&task), None);
    assert_eq!(refusal("gone"), None);
    rig.move_to(&task, "todo");
    assert_eq!(refusal(&task), Some(DesignSendRefusal::InToDo(number)));
    rig.move_to(&task, "done");
    assert_eq!(refusal(&task), Some(DesignSendRefusal::InDone(number)));
    rig.choose_none();
    assert_eq!(refusal(&task), Some(DesignSendRefusal::NoneSet));
    assert!(!gateway.is_set(PROJECT).unwrap());
}

/// The owner's notes reach the Design agent this way.
#[tokio::test]
async fn relayed_notes_ask_and_start_the_design_agent_of_their_own_task() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, _) = gateway(&rig, FakeDeliveries::default());
    let designer = AppDesigner {
        agents: rig.agents.clone(),
        gateway,
    };
    let number = rig
        .databases
        .tasks(|tasks| tasks.get_by_id(&task).unwrap().unwrap().display_id);
    assert_eq!(designer.refusal(PROJECT, &task).unwrap(), None);
    rig.move_to(&task, "done");
    let done = DesignSendRefusal::InDone(number).to_string();
    assert_eq!(designer.refusal(PROJECT, &task).unwrap(), Some(done));

    let task = rig.databases.add_task();
    assert!(!designer.is_up(&task));
    let session = designer.session(PROJECT, &task).await.unwrap();
    assert_eq!(session, Some(rig.spawned_ids()[0].clone()));
    assert!(designer.is_up(&task));
    assert!(!designer.is_up("other"));
}

#[tokio::test]
async fn a_message_to_a_project_that_went_meanwhile_names_no_kit_and_no_build() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let deliveries = FakeDeliveries {
        kit: Some("The kit."),
        served: Some("The build."),
        ..FakeDeliveries::default()
    };
    let (gateway, deliveries) = gateway(&rig, deliveries);
    gateway.deliver(send_to(&task, "one"), takes).await.unwrap();
    deliveries.log.lock().unwrap().clear();
    // It is there as the agent is looked up, and gone as the lines about it are written.
    *rig.projects.answers_left.lock().unwrap() = Some(1);
    let text = gateway.deliver(send_to(&task, "two"), takes).await.unwrap();
    assert_eq!(text, format!("{DESIGN_AGENT_REMINDER}\n\ntwo"));
    let closed = format!("close {PROJECT} {task}");
    assert_eq!(*deliveries.log.lock().unwrap(), [closed]);
}

#[tokio::test]
async fn a_message_arrives_while_a_delivery_or_a_start_is_under_way() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (gateway, deliveries) = gateway(&rig, FakeDeliveries::default());
    let arriving = || gateway.arriving(PROJECT, &task);
    assert!(!arriving());
    let note = deliveries.take_turn(PROJECT, &task).await;
    assert!(arriving() && !gateway.arriving(PROJECT, "other"));
    drop(note);
    assert!(!arriving());

    let (ready, waits) = gate();
    rig.sessions.input_ready.once(waits);
    let start = rig.begin(&task);
    until(|| !rig.sessions.called("input_ready").is_empty()).await;
    assert!(arriving() && !gateway.is_up(&task));
    ready.send(true).unwrap();
    let session = start.await.unwrap().unwrap();
    assert!(!arriving() && gateway.is_up(&task));
    assert_eq!(gateway.live_session(&task), Some(session));
}
