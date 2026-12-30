//! The Design agent of a task and what it saves: its pages, the owner's notes on them, the design
//! guide, a restart of the core between two notes, its ports, the build of the project that it
//! looks at, and what is left of all that when the task is done and when it is deleted. Last, the
//! same notes where no Design agent is set.
//!
//! The expected words are those of `artifact-commands.ts`, `design-roles.ts`,
//! `design-guide-commands.ts`, `artifact-messages.ts`, `design-serve.ts` and `dev-port-commands.ts`
//! of 0.74.0.

use kangentic_artifact_viewer::bridge::messages::{local_artifacts, sessions};
use kangentic_shared_types::{LocalArtifact, Project};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::agents::{also_in_the_agent, found};
use super::between_agents::tell_hooks;
use super::columns::{TURN_OVER, heard};
use super::tools::{Caller, session_of};
use super::*;

/// Writes down what each conversation reads in a file of its own. The one file of the other tests
/// has all agents in it, and does not tell which of two agents got a note.
pub(super) const READ_BY_CONVERSATION: &str = r"{
  const at = process.argv.findIndex((word) => word === '--session-id' || word === '--resume');
  const file = require('node:path').join(__dirname, 'read-' + process.argv[at + 1] + '.txt');
  const talks = at > 0 && !process.argv.includes('--print');
  if (talks) process.stdin.on('data', (data) => require('node:fs').appendFileSync(file, data));
}";

/// The first message of the task's agent to its Design agent.
const BRIEF: &str = "Draw the door.";

pub(super) fn read_by(core: &AgentRun, conversation: &str) -> String {
    let file = core.folder.path().join(format!("read-{conversation}.txt"));
    fs::read_to_string(file).unwrap_or_default()
}

/// The conversation of a task's Design agent, as its task keeps it for the next start.
fn kept_conversation(core: &AgentRun, project_id: &str, task_id: &str) -> Option<Value> {
    let file = core.folder.path();
    let file = file.join(format!("data/projects/{project_id}.db"));
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql = "SELECT design_agent_conversation FROM tasks WHERE id = ?";
    let kept = database.query_row(sql, [task_id], |row| row.get::<_, Option<String>>(0));
    serde_json::from_str(&kept.unwrap()?).ok()
}

/// Has the Design agent begin a turn, which lasts until it reads something or its `Stop` comes.
pub(super) async fn begins_a_turn(core: &AgentRun, project: &Project, session: &str) {
    let folder = Path::new(&project.path);
    let its_folder = folder.join(".kangentic/sessions").join(session);
    // A turn that the mock plays by itself would end this one.
    until("a turn of the mock is over", LIMIT, || {
        its_folder.join("turn-end.emitted").exists()
    })
    .await;
    sleep(TURN_OVER).await;
    let settings = fs::read_to_string(its_folder.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&settings).unwrap();
    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Draw." });
    tell_hooks(folder, &settings, &prompt);
    found("the Design agent is at work", async || {
        let asked = json!({ "projectId": null });
        let activity = core.send::<sessions::GetActivity>(asked).await;
        let activity = serde_json::to_value(activity).unwrap();
        (activity[session] == json!("thinking")).then_some(())
    })
    .await;
}

/// The id in the answer to a first save.
fn id_in(answer: &str) -> String {
    let (_, rest) = answer.split_once("(artifact ").unwrap();
    rest.split_once(')').unwrap().0.to_owned()
}

/// A task with its own agent and a Design agent that has had its first message.
struct Studio {
    core: AgentRun,
    project: Project,
    task: Task,
    /// The tools, as the task's own agent has them.
    own: Caller,
    /// The tools, as the Design agent has them.
    design: Caller,
    /// The app's id of the Design agent's session.
    session: String,
    /// The Design agent's own id of its conversation.
    conversation: String,
}

/// Has the agent keep its conversations in the folder that is named after the project's path. A
/// Design agent only goes on with a conversation that is there. The app looks there each time, and
/// in any other folder only once in 30 seconds.
pub(super) fn keep_conversations_by_project(core: &AgentRun, project: &Project) {
    let is_other = |sign: char| !sign.is_ascii_alphanumeric();
    let kept_in = json!(project.path.replace(is_other, "-")).to_string();
    let agent = core.folder.path().join("claude.js");
    let text = fs::read_to_string(&agent).unwrap();
    assert!(text.contains("'w'"));
    fs::write(&agent, text.replace("'w'", &kept_in)).unwrap();
}

/// Starts the core once more on what the last one left. The address for agents is a new one then, so
/// the old one goes first: `Caller::of` takes what it finds.
pub(super) async fn begin_again(core: &mut AgentRun, project: &Project) {
    let address = Path::new(&project.path).join(".kangentic/mcp-config.json");
    if address.exists() {
        fs::remove_file(address).unwrap();
    }
    let folder = core.folder.path().to_owned();
    let test_box = TestBox::here().unwrap();
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
}

/// A task whose agent has a conversation, and that agent's tools.
async fn task_with_agent(core: &AgentRun, project: &Project) -> (Task, Caller) {
    let task = core.working_task().await;
    found("the agent has a conversation", async || {
        let live = core.send::<sessions::List>(json!({})).await;
        let live = serde_json::to_value(live).unwrap();
        let mut live = live.as_array().unwrap().iter();
        live.any(|one| one["taskId"] == json!(task.id) && one["agentSessionId"].is_string())
            .then_some(())
    })
    .await;
    let session = session_of(core, &project.id, &task);
    let own = Caller::of(Path::new(&project.path), Some(&session)).await;
    (task, own)
}

impl Studio {
    /// Sends `messages` one right after the other, so that the first one starts the Design agent
    /// and the others come while it starts.
    async fn open(messages: &[&str]) -> Self {
        let core = AgentRun::begin(TestBox::here().unwrap()).await;
        Self::of(core, messages).await
    }

    async fn of(core: AgentRun, messages: &[&str]) -> Self {
        also_in_the_agent(&core, &READ_BY_CONVERSATION.replace('\n', " "));
        let project = core.project().await;
        keep_conversations_by_project(&core, &project);
        let designer = json!({ "artifacts": { "designAgent": { "agent": "claude" } } });
        core.set(designer).await;
        let (task, own) = task_with_agent(&core, &project).await;
        for message in messages {
            let asked = json!({ "agent": "design", "message": message });
            let answer = own.does("kangentic_send_session_message", asked).await;
            assert!(answer.contains("Design agent is starting"), "{answer}");
        }
        let kept = found("the task keeps the conversation", async || {
            kept_conversation(&core, &project.id, &task.id)
        })
        .await;
        let text = |name: &str| kept[name].as_str().unwrap().to_owned();
        let (session, conversation) = (text("sessionId"), text("agentSessionId"));
        let design = Caller::of(Path::new(&project.path), Some(&session)).await;
        Self {
            core,
            project,
            task,
            own,
            design,
            session,
            conversation,
        }
    }

    fn read(&self) -> String {
        read_by(&self.core, &self.conversation)
    }

    async fn reads(&self, text: &str) {
        until(text, LIMIT, || self.read().contains(text)).await;
    }

    /// Where the task's agents draw, in the project's folder because the task has no worktree.
    fn drawings(&self) -> PathBuf {
        let folder = Path::new(&self.project.path).join(".kangentic/drawings");
        folder.join(&self.task.id)
    }

    /// Where the pages of the task are kept.
    fn saved(&self) -> PathBuf {
        let folder = Path::new(&self.project.path).join(".kangentic/artifacts");
        folder.join(&self.task.id)
    }

    /// Draws `door.html` with `text` on it, and gives its path back.
    fn draw(&self, text: &str) -> PathBuf {
        fs::create_dir_all(self.drawings()).unwrap();
        let page = self.drawings().join("door.html");
        fs::write(&page, format!("<h1>{text}</h1>")).unwrap();
        page
    }

    /// The pages of the task, as the Artifacts view lists them.
    async fn listed(&self) -> Vec<LocalArtifact> {
        let asked = json!({ "taskId": self.task.id, "projectId": self.project.id });
        self.core.send::<local_artifacts::List>(asked).await
    }
}

/// What the Artifacts view sends for one note on a version.
async fn owner_notes(
    core: &AgentRun,
    project: &Project,
    task: &Task,
    artifact_id: &str,
    text: &str,
) -> Value {
    let input = json!({
        "kind": "notes", "artifactId": artifact_id, "version": 1,
        "notes": [{ "number": 1, "board": null, "text": text }],
        // The word `picture`. Nobody looks into the bytes.
        "capturePngBase64": "cGljdHVyZQ==",
    });
    let asked = json!({ "taskId": task.id, "input": input, "projectId": project.id });
    let sent = core.send::<local_artifacts::Send>(asked).await;
    serde_json::to_value(sent).unwrap()
}

/// The word that follows `lead` in what an agent has read.
pub(super) fn word_after<'a>(read: &'a str, lead: &str) -> &'a str {
    let (_, rest) = read.split_once(lead).unwrap();
    rest.split_whitespace().next().unwrap()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_design_agent_saves_pages_that_the_owner_and_the_tasks_agent_send_notes_on() {
    let mut studio = Studio::open(&[BRIEF]).await;
    studio.reads(BRIEF).await;
    let mut pushes = studio.core.window.follow::<Pushes>().await.unwrap();

    // All saves of one turn are one version.
    begins_a_turn(&studio.core, &studio.project, &studio.session).await;
    let page = studio.draw("A door");
    let first = json!({ "path": page, "name": "The door" });
    let answer = studio.design.does("kangentic_artifact_save", first).await;
    let lead = "Saved \"The door\" as a new page, v1 (artifact ";
    assert!(answer.starts_with(lead), "{answer}");
    let id = id_in(&answer);
    let told = heard(&mut pushes, local_artifacts::OnChanged::METHOD).await["event"].clone();
    assert_eq!(told["artifactId"], json!(id), "{told}");
    assert_eq!(told["taskId"], json!(studio.task.id), "{told}");
    studio.draw("A taller door");
    let again = json!({ "path": page, "artifactId": id });
    let answer = studio
        .design
        .does("kangentic_artifact_save", again.clone())
        .await;
    assert!(
        answer.starts_with("Saved over v1 of \"The door\""),
        "{answer}"
    );
    let listed = studio.listed().await;
    assert_eq!((listed.len(), listed[0].versions.len()), (1, 1));
    assert_eq!(listed[0].name, "The door");
    let kept = fs::read_to_string(studio.saved().join(&id).join("v1/index.html")).unwrap();
    assert!(kept.contains("A taller door"), "{kept}");

    let (core, project, task) = (&studio.core, &studio.project, &studio.task);
    let sent = owner_notes(core, project, task, &id, "Make it blue.").await;
    assert_eq!(sent["outcome"], "sent", "{sent}");
    assert_eq!(sent["sessionId"], json!(studio.session), "{sent}");
    studio.reads("Make it blue.").await;
    let about = "The owner wrote the text above about v1 of the local artifact \"The door\".";
    studio.reads(about).await;
    studio.reads("</artifact>").await;
    let read = studio.read();
    let picture = word_after(&read, "The view as the owner saw it: @");
    // A path that is not absolute counts from where the agent runs.
    let picture = fs::read(Path::new(&project.path).join(picture)).unwrap();
    assert_eq!(picture, b"picture");

    // The next save answers the note, and says so.
    studio.draw("A blue door");
    let answer = studio.design.does("kangentic_artifact_save", again).await;
    assert!(answer.starts_with("Saved v2 of \"The door\""), "{answer}");
    let versions = studio.listed().await.remove(0).versions;
    assert_eq!(versions.len(), 2);
    assert_eq!(
        versions[1].prompt.as_deref(),
        Some(&["Make it blue.".to_owned()][..])
    );
    assert_eq!(versions[0].prompt, None);

    let relayed = json!({ "artifactId": id, "notes": "Make it red." });
    let answer = studio
        .own
        .does("kangentic_artifact_notes", relayed.clone())
        .await;
    let words = "Design agent has the owner's words as notes on v2 of \"The door\".";
    assert!(answer.contains(words), "{answer}");
    let by_whom = "The owner's words above came from the task's agent, which relayed them about v2";
    studio.reads(by_whom).await;
    assert!(studio.read().contains("Make it red."));
    let waits = serde_json::to_value(studio.listed().await.remove(0)).unwrap();
    assert_eq!(waits["pendingPrompt"], json!(["Make it red."]));
    assert_eq!(waits["pendingPromptFrom"], json!(["task_agent"]));
    let refused = studio.design.call("kangentic_artifact_notes", relayed);
    let refused = refused.await.unwrap_err();
    assert!(
        refused.starts_with("Refused: you are a Design agent"),
        "{refused}"
    );
    studio.core.finish_run().await;
}

/// `handleDesignGuide`: a rule needs a note that the owner sent, and only the Design agent that got
/// it makes one.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_note_of_the_owner_becomes_a_rule_of_the_design_guide_and_a_refused_save_says_why() {
    let mut studio = Studio::open(&[BRIEF]).await;
    let page = studio.draw("A door");
    let nowhere = studio.drawings().join("window.html");
    let nothing_there = format!("Nothing is at {}.", nowhere.display());
    let long = "A door that has far too many words in its name";
    let too_long = format!("\"{long}\" is too long for the card.");
    let save = "kangentic_artifact_save";
    for (asked, words) in [
        (
            json!({ "path": page }),
            "A new artifact needs a name: two to four words",
        ),
        (
            json!({ "path": page, "artifactId": "door" }),
            "\"door\" is not an artifact id.",
        ),
        (json!({ "path": page, "name": long }), too_long.as_str()),
        (
            json!({ "path": nowhere, "name": "The window" }),
            nothing_there.as_str(),
        ),
    ] {
        let refused = studio.design.call(save, asked).await.unwrap_err();
        assert!(refused.starts_with(words), "{refused}");
    }
    assert_eq!(studio.listed().await, Vec::<LocalArtifact>::new());

    let first = json!({ "path": page, "name": "The door" });
    let id = id_in(&studio.design.does(save, first).await);
    let note = "Always put the recommended option first.";
    let (core, project, task) = (&studio.core, &studio.project, &studio.task);
    owner_notes(core, project, task, &id, note).await;
    let named = "Its noteId: the text above is ";
    studio.reads(named).await;
    studio.reads("</artifact>").await;
    let read = studio.read();
    let note_id = word_after(&read, named).trim_end_matches('.');

    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let guide = "kangentic_design_guide";
    let rule = |note_id: &str| {
        json!({
            "action": "add", "rule": "The recommended option comes first.",
            "summary": "Recommended option first", "noteId": note_id,
        })
    };
    let refused = studio.design.call(guide, rule("00000000")).await;
    let refused = refused.unwrap_err();
    assert!(
        refused.starts_with("No note 00000000 on task #"),
        "{refused}"
    );
    let refused = studio.own.call(guide, rule(note_id)).await.unwrap_err();
    assert!(
        refused.starts_with("Only this task's Design agent makes rules"),
        "{refused}"
    );
    let has_rule = async || {
        let read = json!({ "action": "read" });
        let read = studio.own.does(guide, read).await;
        assert!(
            read.starts_with("The design guide in effect, one rule per paragraph:"),
            "{read}"
        );
        read.contains("The recommended option comes first.")
    };
    assert!(!has_rule().await);
    let added = studio.design.does(guide, rule(note_id)).await;
    assert!(
        added.starts_with("The design guide has the new rule."),
        "{added}"
    );
    let told = heard(&mut pushes, local_artifacts::OnDesignGuideChanged::METHOD).await;
    assert_eq!(told["event"]["summary"], "Recommended option first");
    assert!(has_rule().await);
    studio.core.finish_run().await;
}

/// A Design agent holds nothing back: a message to one that starts waits for that start, one to an
/// agent at work goes in at once, and one after a restart of the core starts it again in its old
/// conversation. None of them is in an opening message.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_design_agent_gets_every_message_while_it_starts_works_and_after_a_restart() {
    let mut studio = Studio::open(&[BRIEF, "Draw the window."]).await;
    studio.reads("Draw the window.").await;
    let read = studio.read();
    assert!(
        read.find(BRIEF).unwrap() < read.find("Draw the window.").unwrap(),
        "{read}"
    );
    let fresh = format!("--session-id {}", studio.conversation);
    assert_eq!(studio.core.started_with(&fresh), 1);

    begins_a_turn(&studio.core, &studio.project, &studio.session).await;
    let asked = json!({ "agent": "design", "message": "Draw the roof." });
    let answer = studio.own.does("kangentic_send_session_message", asked);
    let answer = answer.await;
    assert!(
        answer.contains("Design agent has your message."),
        "{answer}"
    );
    // Nothing but this message ends the turn.
    studio.reads("Draw the roof.").await;
    let page = studio.draw("A door");
    let first = json!({ "path": page, "name": "The door" });
    let answer = studio.design.does("kangentic_artifact_save", first).await;
    let id = id_in(&answer);

    studio.core.finish_run().await;
    let resumed = format!("--resume {}", studio.conversation);
    assert_eq!(studio.core.started_with(&resumed), 0);
    begin_again(&mut studio.core, &studio.project).await;
    let (core, project, task) = (&studio.core, &studio.project, &studio.task);
    // The view opens, which starts the agent, and the note comes while it does.
    let asked = json!({ "taskId": task.id, "projectId": project.id });
    core.send::<local_artifacts::WarmAgent>(asked).await;
    let sent = owner_notes(core, project, task, &id, "Make it blue.").await;
    assert_eq!(sent["outcome"], "sent", "{sent}");
    assert_ne!(sent["sessionId"], json!(studio.session), "{sent}");
    studio.reads("Make it blue.").await;
    assert_eq!(core.started_with(&resumed), 1);
    assert_eq!(core.started_with("Make it blue."), 0);
    studio.core.finish_run().await;
}

/// A done task keeps its pages and its ports. A deleted one leaves nothing.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_done_task_ends_its_design_agent_and_a_deleted_one_leaves_no_page_and_no_port() {
    let mut studio = Studio::open(&[BRIEF]).await;
    let (core, project, task) = (&studio.core, &studio.project, &studio.task);
    let page = studio.draw("A door");
    let mut saved = Vec::new();
    for name in ["The door", "The window"] {
        let asked = json!({ "path": page, "name": name });
        let answer = studio.design.does("kangentic_artifact_save", asked).await;
        saved.push(id_in(&answer));
    }
    let removed = json!({ "taskId": task.id, "artifactId": saved[1], "projectId": project.id });
    core.send::<local_artifacts::Delete>(removed).await;
    assert!(!studio.saved().join(&saved[1]).exists());
    assert_eq!(studio.listed().await.len(), 1);

    let answer = studio
        .design
        .does("kangentic_reserve_dev_ports", json!({ "count": 1 }))
        .await;
    let port: u16 = word_after(&answer, "Reserved port ").parse().unwrap();
    let other = core.new_task("Hang the door").await;
    let outside = Caller::of(Path::new(&project.path), None).await;
    let of_the_port = async || {
        let asked = json!({ "taskId": other, "ports": [port] });
        outside.does("kangentic_check_dev_ports", asked).await
    };
    let taken = format!("{port} (reserved by another task - do not use)");
    let answer = of_the_port().await;
    assert!(answer.contains(&taken), "{answer}");
    let mine = studio.own.does("kangentic_check_dev_ports", json!({}));
    let mine = mine.await;
    let words = format!("Reserved by this task: {port} (yours, nothing listening");
    assert!(mine.starts_with(&words), "{mine}");

    core.move_to(&task.id, "Done").await;
    let its_folder = Path::new(&project.path).join(".kangentic/sessions");
    let its_folder = its_folder.join(&studio.session);
    until("the Design agent has ended", LIMIT, || !its_folder.exists()).await;
    found("the conversation is forgotten", async || {
        kept_conversation(core, &project.id, &task.id)
            .is_none()
            .then_some(())
    })
    .await;
    assert!(studio.saved().join(&saved[0]).is_dir());
    let answer = of_the_port().await;
    assert!(answer.contains(&taken), "{answer}");

    let asked = json!({ "id": task.id, "projectId": null });
    core.send::<tasks::Delete>(asked).await;
    until("the pages and the drawings are gone", LIMIT, || {
        !studio.saved().exists() && !studio.drawings().exists()
    })
    .await;
    let answer = of_the_port().await;
    let free = format!("{port} (free - not reserved, nothing listening)");
    assert!(answer.contains(&free), "{answer}");
    studio.core.finish_run().await;
}

/// Serves one page on the port it is given, and writes that port down. `/end` ends it.
const SERVER: &str = r"
const { appendFileSync } = require('node:fs');
const port = Number(process.argv[2]);
const server = require('node:http').createServer((asked, answer) => {
  answer.end('the page of the door');
  if (asked.url === '/end') setTimeout(() => process.exit(3), 100);
});
server.listen(port, '127.0.0.1', () => appendFileSync(__dirname + '/served.txt', port + '\n'));
";

/// What a page of the server answers. `None` when nobody listens there.
async fn page(port: u16, path: &str) -> Option<String> {
    let mut connection = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!("GET {path} HTTP/1.0\r\n\r\n");
    connection.write_all(request.as_bytes()).await.ok()?;
    let mut answer = String::new();
    connection.read_to_string(&mut answer).await.ok()?;
    Some(answer)
}

/// `design-serve.ts`: the command of the board's file runs on a port of its own for as long as the
/// Design agent is there.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_design_agent_is_told_where_the_projects_build_is_served_until_its_task_is_done() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    start_repository(&project.path);
    let range = json!({ "portRangeStart": 47_110, "portRangeEnd": 47_129 });
    core.set(json!({ "devServer": range })).await;
    core.finish_run().await;
    let server = core.folder.path().join("server.js");
    fs::write(&server, SERVER).unwrap();
    // The core reads the file of the board when it opens the project.
    let command = format!("node {} {{{{port}}}}", server.display());
    let serve = json!({ "command": command, "url": "http://127.0.0.1:{{port}}/door" });
    let board = Path::new(&project.path).join("kangentic.local.json");
    let written = fs::read_to_string(&board).unwrap_or_else(|_| "{}".to_owned());
    let mut written: Value = serde_json::from_str(&written).unwrap();
    written["serve"] = serve;
    fs::write(&board, written.to_string()).unwrap();
    begin_again(&mut core, &project).await;

    let mut studio = Studio::of(core, &[BRIEF]).await;
    let served = studio.core.folder.path().join("served.txt");
    let served = || -> Vec<u16> {
        let ports = fs::read_to_string(&served).unwrap_or_default();
        ports.lines().map(|port| port.parse().unwrap()).collect()
    };
    until("the build is served", LIMIT, || served().len() == 1).await;
    let port = served()[0];
    assert!((47_110..=47_129).contains(&port), "{port}");
    let told = format!(
        "Kangentic serves this task's worktree at http://127.0.0.1:{port}/door with the \
         project's serve command."
    );
    studio.reads(&told).await;
    let answer = page(port, "/door").await.unwrap();
    assert!(answer.ends_with("the page of the door"), "{answer}");
    let outside = Caller::of(Path::new(&studio.project.path), None).await;
    let of_the_port = async |port: u16| {
        let asked = json!({ "taskId": studio.task.id, "ports": [port] });
        outside.does("kangentic_check_dev_ports", asked).await
    };
    // Not a port of the task, whose own agent would start its server on it.
    let answer = of_the_port(port).await;
    let taken = format!("{port} (reserved by another task, server running - do not use)");
    assert!(answer.contains(&taken), "{answer}");

    // A server that ended starts again with the next message. The core hears of the end a moment
    // after the port is free.
    page(port, "/end").await;
    found("the build is served again", async || {
        let asked = json!({ "agent": "design", "message": "Draw the roof." });
        studio
            .own
            .does("kangentic_send_session_message", asked)
            .await;
        (served().len() == 2).then_some(())
    })
    .await;
    let port = served()[1];
    found("the page is there again", async || {
        page(port, "/door").await
    })
    .await;

    studio.core.move_to(&studio.task.id, "Done").await;
    let free = format!("{port} (free - not reserved, nothing listening)");
    found("nothing is served and the port is free", async || {
        of_the_port(port).await.contains(&free).then_some(())
    })
    .await;
    assert_eq!(served().len(), 2);
    studio.core.finish_run().await;
}

/// The one case where a note is held: nobody else draws, and the task's own agent is paused.
#[tokio::test]
#[ignore = "needs the VM"]
async fn without_a_design_agent_a_note_goes_to_the_tasks_agent_or_waits_for_its_next_start() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let (task, own) = task_with_agent(&core, &project).await;
    // A note that comes while the agent starts is kept back for a moment too.
    core.agent_with("Fix the door").await;
    let session = session_of(&core, &project.id, &task);
    let page = Path::new(&project.path).join("door.html");
    fs::write(&page, "<h1>A door</h1>").unwrap();
    let asked = json!({ "path": page, "name": "The door" });
    let id = id_in(&own.does("kangentic_artifact_save", asked).await);

    let sent = owner_notes(&core, &project, &task, &id, "Make it blue.").await;
    assert_eq!(sent["outcome"], "sent", "{sent}");
    assert_eq!(sent["sessionId"], json!(session), "{sent}");
    // The answer comes after the Enter, so the pause cannot take this note back.
    let read = fs::read_to_string(&core.read).unwrap_or_default();
    assert!(read.contains("Make it blue."), "{sent}, but read: {read:?}");

    core.send::<sessions::Suspend>(json!({ "taskId": task.id, "projectId": null }))
        .await;
    let held = owner_notes(&core, &project, &task, &id, "Make it green.").await;
    assert_eq!(held["outcome"], "held", "{held}");
    let owner = Caller::of(Path::new(&project.path), None).await;
    owner
        .does("kangentic_resume_task", json!({ "taskId": task.id }))
        .await;
    let asked = json!({ "taskId": task.id });
    let messages = async || {
        let log = "kangentic_get_session_messages_sent";
        owner.does(log, asked.clone()).await
    };
    let landing = async {
        while !messages().await.contains("\"delivered_from_hold\"") {
            sleep(Duration::from_millis(200)).await;
        }
    };
    let has_landed = timeout(NEXT_WRITE, landing).await.is_ok();
    let read = fs::read_to_string(&core.read).unwrap();
    let starts = fs::read_to_string(core.folder.path().join(STARTS)).unwrap();
    let log = messages().await;
    let seen = format!("messages: {log}\nstarts: {starts}\nread: {read:?}");
    assert!(has_landed, "the note did not land\n{seen}");
    // The design guide is in a held note. That is more than the 6,000 characters which go with the
    // command of a resume, so the note is typed.
    assert_eq!(core.started_with("--resume "), 1, "{seen}");
    assert_eq!(core.started_with("Make it green."), 0, "{seen}");
    assert_eq!(read.matches("Make it green.").count(), 1, "{seen}");
    // The first note was not held, and does not come once more.
    assert_eq!(read.matches("Make it blue.").count(), 1, "{seen}");
    core.finish_run().await;
}
