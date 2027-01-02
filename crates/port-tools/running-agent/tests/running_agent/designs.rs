//! The Design agent of a task and what it saves: its pages, the owner's notes on them, the design
//! guide, a restart of the core between two notes, its ports, the build of the project that it
//! looks at, and what is left of all that when the task is done and when it is deleted. Then the
//! same notes where no Design agent is set, and last what goes wrong: an agent that does not start,
//! one that takes no note, and one whose program has ended. After those a page that is published,
//! an agent that names its conversation itself, and what waits for an agent that is not there yet.

use kangentic_shared_types::{LocalArtifact, Project};
use kangentic_window_api::messages::{local_artifacts, sessions};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::agents::{also_in_the_agent, found, type_in_terminal};
use super::between_agents::tell_hooks;
use super::columns::{TURN_OVER, heard};
use super::tools::{Caller, session_of};
use super::typed::WAITS_FOR_GO;
use super::workflows::{
    NO_CHAT_YET, PROCESS_BY_CONVERSATION, change_executing, chats_of, is_running, lines_for_cursor,
    process_of, write_slow_cursor,
};
use super::*;

/// Writes down what each conversation reads in a file of its own. The one file of the other tests
/// has all agents in it, and does not tell which of two agents got a note.
pub(super) const READ_BY_CONVERSATION: &str = r"{
  const at = process.argv.findIndex((word) => word === '--session-id' || word === '--resume');
  const file = require('node:path').join(__dirname, 'read-' + process.argv[at + 1] + '.txt');
  const talks = at > 0 && !process.argv.includes('--print');
  if (talks) process.stdin.on('data', (data) => require('node:fs').appendFileSync(file, data));
}";

/// What the program does at its start while a file of that name lies beside it. The one that ends
/// at once has a process of its own draw the screen after its end, so that the app never finds the
/// screen and still sees the program. The one that asks goes on as ever once its file is gone.
const STARTS_BADLY: &str = r#"if (process.argv.includes('--settings')) {
  const { existsSync, writeSync } = require('node:fs');
  const is = (name) => existsSync(require('node:path').join(__dirname, name));
  if (is('ends-at-once')) {
    const draws = "setTimeout(() => process.stdout.write('\\x1b[?1049h\\x1b[?25l'), 500)";
    const apart = { detached: true, stdio: 'inherit' };
    require('node:child_process').spawn(process.execPath, ['-e', draws], apart).unref();
    process.exit(1);
  }
  if (is('asks-first')) writeSync(1, '\x1b[?25lWhich color? ');
  while (is('asks-first')) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
}"#;

/// While the file lies there, the agent asks something in its terminal. Then it takes no paste, and
/// what is typed goes into a file of its own.
const ASKS_IN_BETWEEN: &str = r"if (process.argv.includes('--settings')) {
  const { appendFileSync, existsSync } = require('node:fs');
  const at = (name) => require('node:path').join(__dirname, name);
  const pass = process.stdin.emit;
  process.stdin.emit = function (name, data) {
    if (name !== 'data' || !existsSync(at('asks-now'))) return pass.apply(this, arguments);
    appendFileSync(at('not-taken.txt'), data);
    process.stdout.write('\x1b[?2004l');
    return true;
  };
}";

/// A profile that takes as long as the file `slow-shell` lies there, in a terminal only. It waits for a
/// pipe that nobody writes to, and starts no program for that: one below the shell counts as the agent.
const SLOW_PROFILE: &str = r#"if [ -t 0 ] && [ -z "$BASH_EXECUTION_STRING" ]; then
  mkfifo "$HOME/never-$$"
  exec 9<> "$HOME/never-$$"
  [ -e "$HOME/slow-shell" ] && echo "The profile is loading."
  while [ -e "$HOME/slow-shell" ]; do echo waits > "$HOME/shell-waits"; read -t 0.2 -u 9; done
  exec 9>&-
fi
"#;

/// Longer than the 15 and 20 seconds that a Design agent has to show itself and to draw its screen.
const FIRST_WAITS: Duration = Duration::from_secs(40);

/// Longer than the minute between two looks for Design agents that nobody needs.
const NEXT_CLOSED_CHECK: Duration = Duration::from_secs(90);

/// The first message of the task's agent to its Design agent.
const BRIEF: &str = "Draw the door.";

pub(super) fn read_by(core: &AgentRun, conversation: &str) -> String {
    let file = core.folder.path().join(format!("read-{conversation}.txt"));
    fs::read_to_string(file).unwrap_or_default()
}

/// Waits until the first message of a conversation is sent. Its Enter comes seconds after its
/// words, and later the longer it is. What is typed in between is sent with it.
async fn first_message_is_sent(core: &AgentRun, conversation: &str) {
    until("the first message is sent", LIMIT, || {
        read_by(core, conversation).contains('\r')
    })
    .await;
}

/// The conversation of a task's Design agent, as its task keeps it for the next start.
pub(super) fn kept_conversation(core: &AgentRun, project_id: &str, task_id: &str) -> Option<Value> {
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
    let sent = try_notes(core, project, task, artifact_id, text).await;
    sent.unwrap_or_else(|refusal| panic!("{text}: {refusal}"))
}

/// The same, with the words the view shows when the note was not sent.
async fn try_notes(
    core: &AgentRun,
    project: &Project,
    task: &Task,
    artifact_id: &str,
    text: &str,
) -> Result<Value, String> {
    let input = json!({
        "kind": "notes", "artifactId": artifact_id, "version": 1,
        "notes": [{ "number": 1, "board": null, "text": text }],
        // The word `picture`. Nobody looks into the bytes.
        "capturePngBase64": "cGljdHVyZQ==",
    });
    let asked = json!({ "taskId": task.id, "input": input, "projectId": project.id });
    let asked: local_artifacts::Send = serde_json::from_value(asked).unwrap();
    let sent = core.window.request(&asked).await;
    let sent = sent.map_err(|refusal| refusal.to_string())?;
    Ok(serde_json::to_value(sent).unwrap())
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

/// A rule needs a note that the owner sent, and only the Design agent that got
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
    let version = word_after(&studio.read(), "\nGuide version: ").to_owned();
    let rule = |note_id: &str| {
        json!({
            "action": "add", "rule": "The recommended option comes first.",
            "summary": "Recommended option first", "noteId": note_id, "guideVersion": version,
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
            read.starts_with("The design guide in effect, version "),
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
    assert_eq!(told["event"]["taskId"], studio.task.id);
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

/// The command of the board's file runs on a port of its own for as long as the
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

/// Each failed start is told to whoever sent the note, and the note is not kept for later. An agent
/// that asks something at its start is left running, so that the owner can answer it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_design_agent_that_does_not_start_says_why_and_one_that_asks_gets_the_next_note() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &READ_BY_CONVERSATION.replace('\n', " "));
    also_in_the_agent(&core, STARTS_BADLY);
    let project = core.project().await;
    keep_conversations_by_project(&core, &project);
    let (task, own) = task_with_agent(&core, &project).await;
    // Else it would find the file that is meant for the Design agent, and end too.
    core.agent_with("Fix the door").await;
    let page = Path::new(&project.path).join("door.html");
    fs::write(&page, "<h1>A door</h1>").unwrap();
    let asked = json!({ "path": page, "name": "The door" });
    let id = id_in(&own.does("kangentic_artifact_save", asked).await);
    core.set(json!({ "artifacts": { "designAgent": { "agent": "claude" } } }))
        .await;
    let note = async |text: &str| try_notes(&core, &project, &task, &id, text).await;
    let beside = |name: &str| core.folder.path().join(name);

    let agent_is_at = |path: &Path| json!({ "agent": { "cliPaths": { "claude": path } } });
    core.set(agent_is_at(&beside("nowhere/claude"))).await;
    let refused = note("Make it green.").await.unwrap_err();
    let not_there = "Kangentic cannot find Claude Code on this machine. Choose another Design \
                     agent in Settings, Artifacts.";
    assert_eq!(refused, not_there);
    core.set(agent_is_at(&beside("claude.js"))).await;

    fs::write(beside("ends-at-once"), "").unwrap();
    let refused = note("Make it red.").await.unwrap_err();
    assert_eq!(refused, "The Design agent exited as it started.");
    fs::remove_file(beside("ends-at-once")).unwrap();
    assert_eq!(kept_conversation(&core, &project.id, &task.id), None);

    fs::write(beside("asks-first"), "").unwrap();
    let waits = "The Design agent is waiting for an answer in its terminal.";
    // The second one finds the agent that the first one started.
    for text in ["Make it black.", "Make it white."] {
        assert_eq!(note(text).await.unwrap_err(), waits, "{text}");
    }
    fs::remove_file(beside("asks-first")).unwrap();
    let sent = found("the note goes to the agent that asked", async || {
        note("Make it blue.").await.ok()
    })
    .await;
    assert_eq!(sent["outcome"], "sent", "{sent}");
    let kept = found("the task keeps the conversation", async || {
        kept_conversation(&core, &project.id, &task.id)
    })
    .await;
    assert_eq!(sent["sessionId"], kept["sessionId"], "{kept}");
    let conversation = kept["agentSessionId"].as_str().unwrap();
    until("the note is read", LIMIT, || {
        read_by(&core, conversation).contains("Make it blue.")
    })
    .await;
    let read = read_by(&core, conversation);
    assert_eq!(read.matches("Make it").count(), 1, "{read}");
    // The one of the task and the one that asked, which was not started again.
    assert_eq!(core.started_with("--session-id"), 2);
    core.finish_run().await;
}

/// A note that the agent did not take leaves nothing behind: no picture, and no words that the next
/// version would name as what it answers.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_note_that_the_design_agent_cannot_take_is_told_and_its_picture_goes_with_it() {
    let core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, ASKS_IN_BETWEEN);
    let mut studio = Studio::of(core, &[BRIEF]).await;
    studio.reads(BRIEF).await;
    first_message_is_sent(&studio.core, &studio.conversation).await;
    let page = studio.draw("A door");
    let first = json!({ "path": page, "name": "The door" });
    let id = id_in(&studio.design.does("kangentic_artifact_save", first).await);
    let (core, project, task) = (&studio.core, &studio.project, &studio.task);
    let picture_in = |read: &str| {
        let picture = word_after(read, "The view as the owner saw it: @");
        Path::new(&project.path).join(picture)
    };

    let asks = core.folder.path().join("asks-now");
    fs::write(&asks, "").unwrap();
    let refused = try_notes(core, project, task, &id, "Make it blue.").await;
    let words = "Agent has a permission prompt or modal open. Resolve it in the terminal, then \
                 send again.";
    assert_eq!(refused.unwrap_err(), words);
    let not_taken = fs::read_to_string(core.folder.path().join("not-taken.txt")).unwrap();
    assert!(not_taken.contains("Make it blue."), "{not_taken}");
    // A second Enter could have said yes to what the agent asks.
    assert_eq!(not_taken.matches('\r').count(), 1, "{not_taken:?}");
    let picture = picture_in(&not_taken);
    until("the picture is gone", LIMIT, || !picture.exists()).await;
    let page = serde_json::to_value(studio.listed().await.remove(0)).unwrap();
    assert_eq!(page["pendingPrompt"], Value::Null, "{page}");

    fs::remove_file(asks).unwrap();
    let sent = owner_notes(core, project, task, &id, "Make it red.").await;
    assert_eq!(sent["outcome"], "sent", "{sent}");
    assert_eq!(sent["sessionId"], json!(studio.session), "{sent}");
    studio.reads("Make it red.").await;
    studio.reads("</artifact>").await;
    let read = studio.read();
    assert!(!read.contains("Make it blue."), "{read}");
    assert_eq!(fs::read(picture_in(&read)).unwrap(), b"picture");
    let page = serde_json::to_value(studio.listed().await.remove(0)).unwrap();
    assert_eq!(page["pendingPrompt"], json!(["Make it red."]));
    studio.core.finish_run().await;
}

/// No window shows either task. An agent with something typed and not sent is not ended, because
/// the owner would lose it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_design_agent_at_rest_ends_while_its_task_is_closed_and_the_next_message_resumes_it() {
    let mut studio = Studio::open(&[BRIEF]).await;
    studio.reads(BRIEF).await;
    let (core, project) = (&studio.core, &studio.project);
    let (other, others_own) = task_with_agent(core, project).await;
    let asked = json!({ "agent": "design", "message": "Draw the window." });
    others_own
        .does("kangentic_send_session_message", asked)
        .await;
    let kept = found("the other task keeps its conversation", async || {
        kept_conversation(core, &project.id, &other.id)
    })
    .await;
    let [typed_in, others] =
        ["sessionId", "agentSessionId"].map(|name| kept[name].as_str().unwrap().to_owned());
    until("the other agent has its message", LIMIT, || {
        read_by(core, &others).contains("Draw the window.")
    })
    .await;
    first_message_is_sent(core, &others).await;
    type_in_terminal(core, &typed_in, "Not so").await;
    until("the owner's words are typed", LIMIT, || {
        read_by(core, &others).ends_with("Not so")
    })
    .await;

    let folder = Path::new(&project.path).join(".kangentic/sessions");
    assert!(folder.join(&studio.session).exists());
    until("the agent at rest has ended", NEXT_CLOSED_CHECK, || {
        !folder.join(&studio.session).exists()
    })
    .await;
    sleep(TURN_OVER).await;
    assert!(folder.join(&typed_in).exists());
    // Its turn is over as well, so only the words kept it.
    let asked = json!({ "projectId": null });
    let activity = core.send::<sessions::GetActivity>(asked).await;
    let activity = serde_json::to_value(activity).unwrap();
    assert_eq!(activity[&typed_in], "idle", "{activity}");
    assert!(read_by(core, &others).ends_with("Not so"));

    let resumed = format!("--resume {}", studio.conversation);
    assert_eq!(core.started_with(&resumed), 0);
    let asked = json!({ "agent": "design", "message": "Draw the roof." });
    let answer = studio.own.does("kangentic_send_session_message", asked);
    let answer = answer.await;
    assert!(answer.contains("Design agent is starting"), "{answer}");
    studio.reads("Draw the roof.").await;
    assert_eq!(core.started_with(&resumed), 1);
    studio.core.finish_run().await;
}

/// The shell of an agent that has ended would run a note as a command. For the first 30 seconds
/// after its start an agent may still come, so the app does not end that shell yet.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_note_never_goes_into_the_shell_that_the_tasks_agent_left() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, PROCESS_BY_CONVERSATION);
    let project = core.project().await;
    let (task, own) = task_with_agent(&core, &project).await;
    core.agent_with("Fix the door").await;
    let page = Path::new(&project.path).join("door.html");
    fs::write(&page, "<h1>A door</h1>").unwrap();
    let asked = json!({ "path": page, "name": "The door" });
    let id = id_in(&own.does("kangentic_artifact_save", asked).await);
    let its_session = async || {
        let live = core.send::<sessions::List>(json!({})).await;
        let live = serde_json::to_value(live).unwrap();
        let mut live = live.as_array().unwrap().iter();
        live.find(|one| one["taskId"] == json!(task.id)).cloned()
    };
    let session = its_session().await.unwrap();
    let conversation = session["agentSessionId"].as_str().unwrap();
    let process = process_of(&core, conversation).to_string();
    let ended = Command::new("kill").args(["-KILL", &process]).status();
    assert!(ended.unwrap().success());
    until("the agent has ended", LIMIT, || {
        !is_running(&core, conversation)
    })
    .await;

    let note = async || try_notes(&core, &project, &task, &id, "Make it blue.").await;
    let refused = note().await.unwrap_err();
    assert_eq!(refused, "The agent just exited. Try again in a minute.");
    let still = its_session().await.unwrap();
    assert_eq!(still["status"], "running", "{still}");
    let held = found("the note is taken", async || note().await.ok()).await;
    assert_eq!(held["outcome"], "held", "{held}");
    let left = its_session().await;
    assert!(
        left.as_ref().is_none_or(|one| one["status"] != "running"),
        "{left:?}"
    );
    core.finish_run().await;
}

/// A profile can take longer than the app waits at first. The agent is not there yet then, and that
/// is no reason to end its shell: the line that starts it is typed already, and the note waits. Only
/// an agent that is also known by what its terminal prints is waited for, so this is not Claude.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_design_agent_in_a_slow_shell_gets_its_first_note_once_it_runs() {
    let test_box = TestBox::here().unwrap();
    // It also answers what it reads, long enough for the app to take that for a sign.
    let write = |folder: &Path, read: &Path| {
        let agent = write_slow_cursor(folder, read);
        let text = fs::read_to_string(&agent).unwrap();
        let (first, rest) = text.split_once('\n').unwrap();
        let reads = format!(
            "if (process.stdin.isTTY) process.stdin.on('data', (data) => {{ \
             require('node:fs').appendFileSync({}, data); \
             console.log('The agent has read this and draws it. '.repeat(3)); }});",
            json!(read)
        );
        fs::write(&agent, format!("{first}\n{reads}\n{rest}")).unwrap();
        agent
    };
    let mut core = AgentRun::begin_as(test_box, "cursor", write).await;
    let home = core.folder.path().join("home");
    fs::write(home.join(".profile"), SLOW_PROFILE).unwrap();
    core.set(json!({ "artifacts": { "designAgent": { "agent": "cursor" } } }))
        .await;
    // So that the Design agent is the only one.
    change_executing(&core, json!({ "auto_spawn": false })).await;
    let project = core.project().await;
    let task = core.working_task().await;
    let of_the_task = json!({ "taskId": task.id, "projectId": project.id });
    let canvas = core.send::<local_artifacts::NewCanvas>(of_the_task).await;

    let slow = home.join("slow-shell");
    fs::write(&slow, "").unwrap();
    let its_session = async || {
        let live = core.send::<sessions::List>(json!({})).await;
        let live = serde_json::to_value(live).unwrap();
        let mut live = live.as_array().unwrap().iter();
        live.find(|one| one["designAgentFor"] == json!(task.id))
            .cloned()
    };
    let the_shell = async {
        until("its shell waits for the profile", LIMIT, || {
            home.join("shell-waits").exists()
        })
        .await;
        let waiting = its_session().await.unwrap();
        sleep(FIRST_WAITS).await;
        let still = its_session().await.unwrap();
        assert_eq!(still["id"], waiting["id"], "another one was started");
        assert_eq!(still["status"], "running", "{still}");
        assert_eq!(core.started_with("--resume="), 0);
        fs::remove_file(&slow).unwrap();
        waiting["id"].clone()
    };
    let note = owner_notes(&core, &project, &task, &canvas.id, "Make it blue.");
    let (sent, session) = tokio::join!(note, the_shell);
    assert_eq!(sent["outcome"], "sent", "{sent}");
    assert_eq!(sent["sessionId"], session, "{sent}");
    let read = || fs::read_to_string(&core.read).unwrap_or_default();
    until("the agent has the note", LIMIT, || {
        read().contains("Make it blue.")
    })
    .await;
    assert_eq!(core.started_with("--resume="), 1);
    core.finish_run().await;
}

/// The link that Claude's tool answers belongs to the page that was published. It is not one more
/// link of the task.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_published_page_keeps_the_link_that_the_design_agents_tool_answers() {
    let mut studio = Studio::open(&[BRIEF]).await;
    studio.reads(BRIEF).await;
    first_message_is_sent(&studio.core, &studio.conversation).await;
    let page = studio.draw("A door");
    let first = json!({ "path": page, "name": "The door" });
    let id = id_in(&studio.design.does("kangentic_artifact_save", first).await);
    let (core, project, task) = (&studio.core, &studio.project, &studio.task);
    assert_eq!(studio.listed().await[0].published, None);

    let asked = json!({
        "taskId": task.id, "artifactId": id, "version": 1, "projectId": project.id,
    });
    core.send::<local_artifacts::Publish>(asked).await;
    studio
        .reads("Make this one call to the Artifact tool:")
        .await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let folder = Path::new(&project.path);
    let settings = folder.join(".kangentic/sessions").join(&studio.session);
    let settings = fs::read_to_string(settings.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&settings).unwrap();
    let link = "https://claude.ai/artifact/0c2d4f5a-1b2c-4d3e-8f90-a1b2c3d4e5f6";
    let result = json!({
        "hook_event_name": "PostToolUse", "tool_name": "Artifact",
        "tool_input": { "action": "publish", "title": "The door" },
        "tool_response": format!("Published at {link}"),
    });
    tell_hooks(folder, &settings, &result);

    // The board reads its cards again.
    let told = heard(&mut pushes, tasks::OnPrLinkChanged::METHOD).await;
    assert_eq!(told["projectId"], json!(project.id), "{told}");
    let ended = heard(&mut pushes, local_artifacts::OnPublishEnded::METHOD).await;
    let ended = &ended["event"];
    assert_eq!(ended["outcome"], "published", "{ended}");
    assert_eq!(ended["url"], link, "{ended}");
    assert_eq!(ended["artifactId"], json!(id), "{ended}");
    assert_eq!(ended["taskTitle"], "Fix the door", "{ended}");
    let published = studio.listed().await.remove(0).published.unwrap();
    assert_eq!(published.url, link);
    let cards = core.ask("task:list", json!({ "swimlaneId": null })).await;
    let mut cards = cards.as_array().unwrap().iter();
    let card = cards.find(|card| card["id"] == json!(task.id)).unwrap();
    let of_the_page = &card["local_artifacts"][0]["published"]["url"];
    assert_eq!(*of_the_page, link, "{card}");
    assert_eq!(card["artifacts"], json!([]), "{card}");
    studio.core.finish_run().await;
}

/// Cursor makes the id of a conversation, and the app writes its hooks and tools into the project's
/// own files. A task that is done while its Design agent starts gets no agent, and the files are as
/// before.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_design_agent_that_names_its_conversation_does_not_start_for_a_task_that_is_done() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin_as(test_box, "cursor", write_slow_cursor).await;
    core.set(json!({ "artifacts": { "designAgent": { "agent": "cursor" } } }))
        .await;
    // So that the Design agent is the only one.
    change_executing(&core, json!({ "auto_spawn": false })).await;
    let project = core.project().await;
    let chats = || chats_of(&core);
    let not_yet = core.folder.path().join(NO_CHAT_YET);

    let task = core.working_task().await;
    let of_the_task = json!({ "taskId": task.id, "projectId": project.id });
    let canvas = core
        .send::<local_artifacts::NewCanvas>(of_the_task.clone())
        .await;
    fs::write(&not_yet, "").unwrap();
    core.send::<local_artifacts::WarmAgent>(of_the_task).await;
    until("a conversation is asked for", LIMIT, || chats().len() == 1).await;
    let calling_off = async {
        found("the card is on its way to Done", async || {
            (!core.is_in(&task.id, "Executing").await).then_some(())
        })
        .await;
        // It is refused as soon as the start is called off. One that comes before that waits for
        // the start, which then is called off long before this wait is over.
        let note = try_notes(&core, &project, &task, &canvas.id, "Make it blue.");
        let mut note = std::pin::pin!(note);
        let early = timeout(Duration::from_secs(5), &mut note).await;
        fs::remove_file(&not_yet).unwrap();
        let answer = match early {
            Ok(answer) => answer,
            Err(_) => note.await,
        };
        let moved_on = "The task moved on before its Design agent started.";
        assert_eq!(answer.unwrap_err(), moved_on);
    };
    tokio::join!(core.move_to(&task.id, "Done"), calling_off);
    until("the project's files are as before", LIMIT, || {
        lines_for_cursor(&project.path) == [false, false]
    })
    .await;

    let task = core.working_task().await;
    let of_the_task = json!({ "taskId": task.id, "projectId": project.id });
    core.send::<local_artifacts::WarmAgent>(of_the_task).await;
    until("the next Design agent has started", LIMIT, || {
        core.started_with("--resume=") > 0
    })
    .await;
    assert_eq!(chats().len(), 2);
    let its_own = format!("--resume={}", chats()[1]);
    assert_eq!(core.started_with(&its_own), 1);
    // Nothing was started for the task that is done.
    assert_eq!(core.started_with("--resume="), 1);
    assert_eq!(lines_for_cursor(&project.path), [true, true]);
    core.finish_run().await;
}

/// A second press of Edit asks for the same thing again, and the next agent gets one copy. A note
/// that comes while that agent starts is typed when the agent is there. In Done nothing is held.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_edit_pressed_twice_waits_once_and_a_note_to_an_agent_that_starts_comes_after_it() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &WAITS_FOR_GO.replace('\n', " "));
    let folder = core.folder.path().to_owned();
    let (go, waits) = (folder.join("go"), folder.join("waits"));
    fs::write(&go, "").unwrap();
    let project = core.project().await;
    let (task, own) = task_with_agent(&core, &project).await;
    core.agent_with("Fix the door").await;
    let picture = Path::new(&project.path).join("door.png");
    fs::write(&picture, b"picture").unwrap();
    let asked = json!({ "path": picture, "name": "The door" });
    let id = id_in(&own.does("kangentic_artifact_original", asked).await);
    core.send::<sessions::Suspend>(json!({ "taskId": task.id, "projectId": null }))
        .await;

    let input = json!({ "kind": "edit", "artifactId": id, "version": "original", "notes": [] });
    for press in ["first", "second"] {
        let asked = json!({ "taskId": task.id, "input": input, "projectId": project.id });
        let held = core.send::<local_artifacts::Send>(asked).await;
        let held = serde_json::to_value(held).unwrap();
        assert_eq!(held["outcome"], "held", "{press}: {held}");
    }
    fs::remove_file(&go).unwrap();
    let read_file = core.read.clone();
    let read = || fs::read_to_string(&read_file).unwrap_or_default();
    let (build, note) = ("Build v1 of the local artifact", "Make it blue.");
    let owner = Caller::of(Path::new(&project.path), None).await;
    let telling = async {
        until("the agent is starting", LIMIT, || waits.exists()).await;
        let sent = owner_notes(&core, &project, &task, &id, note).await;
        assert_eq!(sent["outcome"], "sent", "{sent}");
        // Longer than a paste takes.
        sleep(Duration::from_secs(2)).await;
        let early = fs::read_to_string(folder.join("early.txt")).unwrap_or_default();
        for text in [build, note] {
            assert!(!early.contains(text), "{early:?}");
        }
        fs::write(&go, "").unwrap();
    };
    let resume = json!({ "taskId": task.id });
    tokio::join!(owner.does("kangentic_resume_task", resume), telling);
    until("the agent has both", NEXT_WRITE, || {
        read().contains(build) && read().contains(note)
    })
    .await;
    sleep(TURN_OVER).await;
    assert!(read().find(build) < read().find(note), "{}", read());
    for text in [build, note] {
        assert_eq!(read().matches(text).count(), 1, "{text}: {}", read());
        assert_eq!(core.started_with(text), 0, "{text}");
    }

    core.move_to(&task.id, "Done").await;
    let refused = try_notes(&core, &project, &task, &id, "Make it red.").await;
    let refused = refused.unwrap_err();
    let words = "is in Done, where no agent runs, so nothing is held for it. Move it out of Done \
                 first.";
    assert!(refused.ends_with(words), "{refused}");
    core.finish_run().await;
}
