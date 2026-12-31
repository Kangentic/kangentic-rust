//! What the task window asks of an agent: a pause, a resume and a reset, with what the database
//! keeps of each, and what is sent to a task that has no agent and waits for its next one.
//!
//! The expected answers are those of `session-pause.ts`, `session-resume.ts`, the reset in `sessions.ts` and
//! `held-messages.ts` of 0.74.0.

use kangentic_artifact_viewer::bridge::messages::{config, sessions, transcripts};

use super::*;

const COMMENT: &str = "Why two of them?";

/// A kept message: its state, and whether it names the session that got it.
type Kept = (String, bool);

/// The answers of `gh` in the recordings of `crates/main/pr`, and what the original made of them.
#[cfg(unix)]
pub(super) fn recorded(name: &str) -> (String, Value) {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../main/pr/fixtures/{name}.json"));
    let recording: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let case = &recording["cases"][0];
    let answer = case["input"][0]["answers"][0][1]
        .as_str()
        .unwrap()
        .to_owned();
    (answer, case["output"][0]["answer"].clone())
}

/// A `gh` in the first folder of the path that answers for pull request 7, and refuses all else.
#[cfg(unix)]
pub(super) fn write_gh(folder: &Path, pull_request: &str, checks: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let (pull_request, checks) = (json!(pull_request), json!(checks));
    let text = format!(
        "#!/usr/bin/env node
const asked = process.argv.slice(2).join(' ');
if (asked === 'pr view 7 --json url,statusCheckRollup') process.stdout.write({checks});
else if (asked.startsWith('pr view 7 --json number,')) process.stdout.write({pull_request});
else {{ process.stderr.write('no such thing: ' + asked); process.exitCode = 1; }}
"
    );
    let programs = folder.join("bin");
    fs::create_dir_all(&programs).unwrap();
    let program = programs.join("gh");
    fs::write(&program, text).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Adds a line to the conversation of an agent, as Claude does.
pub(super) fn say_in(conversation: &Path, id: u32, role: &str, text: &str) {
    write_in(
        conversation,
        id,
        role,
        &json!({ "type": "text", "text": text }),
    );
}

fn write_in(conversation: &Path, id: u32, role: &str, block: &Value) {
    use std::io::Write as _;
    let line = json!({
        "type": role,
        "uuid": format!("turn-{id}"),
        "timestamp": format!("2026-12-01T10:00:{id:02}.000Z"),
        "message": { "role": role, "content": [block] },
    });
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(conversation)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

/// Calls a tool of the core as the agent of a session does, and gives back the text of the answer.
async fn call_tool(project: &str, session_id: &str, tool: &str, arguments: Value) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let file = Path::new(project).join(".kangentic/mcp-config.json");
    // The server of the tools starts after the board, or some seconds after a start without a window.
    until("the address of the tools is written", LIMIT, || {
        fs::read_to_string(&file).is_ok_and(|written| written.contains("http://"))
    })
    .await;
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let server = &written["mcpServers"]["kangentic"];
    let url = server["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap();
    let (host, path) = url.split_once('/').unwrap();
    let token = server["headers"]["X-Kangentic-Token"].as_str().unwrap();
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments } });
    let (body, length) = (body.to_string(), body.to_string().len());
    let request = format!(
        "POST /{path}/{session_id} HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {token}\r\nConnection: close\r\n\
         Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    );
    let asks = async {
        let mut connection = tokio::net::TcpStream::connect(host).await.unwrap();
        connection.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        answer
    };
    let answer = timeout(LIMIT, asks).await.unwrap();
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    let answer: Value = serde_json::from_str(body).unwrap();
    let text = answer["result"]["content"][0]["text"].as_str();
    text.unwrap().to_owned()
}

impl AgentRun {
    async fn column_of(&self, task: &Task) -> String {
        let asked = json!({ "swimlaneId": null });
        let tasks = self.send::<tasks::List>(asked).await;
        let found = tasks.into_iter().find(|one| one.id == task.id);
        found.unwrap().swimlane_id
    }

    /// A Command Terminal whose conversation the app knows: its session and the file of the conversation.
    pub(super) async fn command_terminal(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> (String, PathBuf) {
        let asked = json!({ "input": { "projectId": project_id } });
        let session = self
            .send::<sessions::SpawnTransient>(asked)
            .await
            .session
            .id;
        let learning = async {
            loop {
                let live = self.send::<sessions::List>(json!({})).await;
                let ours = live.into_iter().find(|one| one.id == session);
                if let Some(conversation) = ours.and_then(|one| one.agent_session_id) {
                    break conversation;
                }
                sleep(Duration::from_millis(200)).await;
            }
        };
        let conversation = timeout(LIMIT, learning).await.unwrap();
        let folder = project_path.replace(|one: char| !one.is_ascii_alphanumeric(), "-");
        let folder = self
            .folder
            .path()
            .join("home/.claude/projects")
            .join(folder);
        fs::create_dir_all(&folder).unwrap();
        (session, folder.join(format!("{conversation}.jsonl")))
    }

    pub fn arguments_of_starts(&self) -> String {
        fs::read_to_string(self.folder.path().join(STARTS)).unwrap_or_default()
    }

    async fn started(&self, text: &str) {
        until(text, LIMIT, || self.arguments_of_starts().contains(text)).await;
    }

    /// Whether each start of the program still runs, the first one first. The app asks it for its version before the agent.
    /// One that ended and was not waited for has no command.
    #[cfg(target_os = "linux")]
    fn agents_run(&self) -> Vec<bool> {
        let processes = fs::read_to_string(self.folder.path().join(PROCESSES)).unwrap_or_default();
        let runs = |id: &str| {
            fs::read(format!("/proc/{id}/cmdline")).is_ok_and(|command| !command.is_empty())
        };
        processes.lines().map(runs).collect()
    }

    pub(super) fn database(&self, project_id: &str) -> Connection {
        let file = self
            .folder
            .path()
            .join(format!("data/projects/{project_id}.db"));
        Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }

    /// The conversation and the state of each session, the oldest first.
    fn conversations(&self, project_id: &str) -> Vec<(Option<String>, String)> {
        let database = self.database(project_id);
        let sql = "SELECT agent_session_id, status FROM sessions ORDER BY rowid";
        let mut statement = database.prepare(sql).unwrap();
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        rows.map(Result::unwrap).collect()
    }

    fn kept_messages(&self, project_id: &str) -> Vec<Kept> {
        let database = self.database(project_id);
        let sql = "SELECT status, session_id IS NOT NULL FROM session_messages_sent ORDER BY rowid";
        let mut statement = database.prepare(sql).unwrap();
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        rows.map(Result::unwrap).collect()
    }

    async fn comment(&self, task: &Task) -> ChangesCommentResultOutcome {
        let input = json!({ "file": "a.txt", "lines": "1-2", "view": "working", "diff": "+one", "comment": COMMENT });
        let asked = json!({ "taskId": task.id, "input": input, "projectId": null });
        self.send::<tasks::SendChangesComment>(asked).await.outcome
    }

    /// Saves a prompt for the board and sends it.
    async fn prompt(&self, project: &str, task: &Task, body: &str) -> BoardPromptSendResultOutcome {
        let prompt = json!({ "id": "p", "name": "Say it", "body": body, "icon": "code" });
        let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
        self.send::<board_config::ApplyPromptChange>(
            json!({ "projectPath": project, "change": change }),
        )
        .await;
        let saved = self
            .send::<board_config::GetPrompts>(json!({ "projectPath": project }))
            .await;
        let saved = serde_json::to_value(saved).unwrap()["team"][0]["id"].clone();
        let asked = json!({ "taskId": task.id, "promptId": saved, "projectId": null });
        self.send::<tasks::SendBoardPrompt>(asked).await.outcome
    }

    async fn pause(&self, task: &Task) {
        self.send::<sessions::Suspend>(json!({ "taskId": task.id, "projectId": null }))
            .await;
    }

    async fn move_into(&self, task: &Task, column: &str) {
        let input = json!({ "taskId": task.id, "targetSwimlaneId": self.column(column).await });
        self.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
            .await;
    }

    async fn resume(&self, task: &Task) {
        let asked = json!({ "taskId": task.id, "resumePrompt": null, "projectId": null });
        self.send::<sessions::Resume>(asked).await;
    }
}

/// A repository that is made beside a running core gets `--template=`: the core writes `info/exclude` at once, and Git would
/// refuse to copy its own over it.
pub(super) fn git_in(folder: &str, words: &[&str]) {
    let git = Command::new("git")
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(words)
        .current_dir(folder)
        .status();
    assert!(git.unwrap().success(), "{words:?}");
}

fn delivered(count: usize) -> Vec<Kept> {
    vec![("delivered_from_hold".to_owned(), true); count]
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_paused_agent_gets_what_was_sent_meanwhile_once_when_it_goes_on() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;

    core.pause(&task).await;
    let by_the_user = Some("user".to_owned());
    assert_eq!(
        core.left_as(&project.id),
        ("suspended".to_owned(), by_the_user, None)
    );

    assert_eq!(core.comment(&task).await, ChangesCommentResultOutcome::Held);
    let sent = core
        .prompt(&project.path, &task, "Look at {{title}}.")
        .await;
    assert_eq!(sent, BoardPromptSendResultOutcome::Held);
    assert_eq!(
        core.kept_messages(&project.id),
        vec![("held".to_owned(), false); 2]
    );

    core.resume(&task).await;
    core.started("--resume").await;
    core.started("Look at Fix the door.").await;
    until("both messages are delivered", LIMIT, || {
        core.kept_messages(&project.id) == delivered(2)
    })
    .await;
    // Longer than the turn after which a message would be typed.
    sleep(Duration::from_secs(5)).await;
    let starts = core.arguments_of_starts();
    assert_eq!(starts.matches(COMMENT).count(), 1, "{starts}");
    assert_eq!(
        starts.matches("Look at Fix the door.").count(),
        1,
        "{starts}"
    );
    assert!(!core.has_read(COMMENT));

    // The same conversation goes on in a session of its own.
    let kept = core.conversations(&project.id);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(kept[0].0, kept[1].0);
    let conversation = kept[1].0.clone().unwrap();
    assert!(
        starts.contains(&format!("--resume {conversation}")),
        "{starts}"
    );
    assert_eq!(
        (kept[0].1.as_str(), kept[1].1.as_str()),
        ("exited", "running")
    );
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_first_agent_gets_what_was_sent_before_it_after_its_own_message() {
    // No message of the column can carry it, so it goes alone, once the enter group is done (`deliverHeldRemainder` in
    // `agent-spawn.ts`).
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let input = json!({ "title": "Fix the door", "description": "It is stuck.", "swimlane_id": core.column("To Do").await });
    let task = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;
    assert_eq!(core.comment(&task).await, ChangesCommentResultOutcome::Held);

    let input = json!({ "taskId": task.id, "targetSwimlaneId": core.column("Executing").await });
    core.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
        .await;
    core.started("It is stuck.").await;
    until("the message is delivered", LIMIT, || {
        core.kept_messages(&project.id) == delivered(1)
    })
    .await;
    until("the agent has read it", LIMIT, || core.has_read(COMMENT)).await;
    let starts = core.arguments_of_starts();
    assert!(!starts.contains(COMMENT), "{starts}");
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_reset_ends_the_agent_and_a_resume_goes_on_with_its_conversation() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;

    let conversation = core.conversations(&project.id)[0].0.clone().unwrap();
    #[cfg(target_os = "linux")]
    assert_eq!(core.agents_run().last(), Some(&true));

    core.send::<sessions::Reset>(json!({ "taskId": task.id, "projectId": null }))
        .await;
    #[cfg(target_os = "linux")]
    until("the agent has ended", LIMIT, || {
        !core.agents_run().contains(&true)
    })
    .await;
    assert_eq!(core.left_as(&project.id), ("exited".to_owned(), None, None));
    let live = core.send::<sessions::List>(json!({})).await;
    assert!(live.is_empty(), "{live:?}");

    // An ended record that names a conversation can still go on with it (`isResumeEligible` in `spawn-intent.ts`).
    core.resume(&task).await;
    core.started(&format!("--resume {conversation}")).await;
    let kept = core.conversations(&project.id);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(kept[0].0.as_ref(), Some(&conversation));
    assert_eq!(kept[1], (Some(conversation), "running".to_owned()));
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_conversation_of_a_running_agent_is_read_as_it_grows() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    core.working_task().await;
    let folders = core.folder.path().join("home/.claude/projects");
    until("the agent has a conversation", LIMIT, || {
        folders.join("w").exists()
    })
    .await;
    let id = core.conversations(&project.id)[0].0.clone().unwrap();
    // Claude names the folder after the project's path (`claudeProjectSlug`). The mock does not.
    let folder = folders.join(
        project
            .path
            .replace(|one: char| !one.is_ascii_alphanumeric(), "-"),
    );
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{id}.jsonl"));

    let read = async |known: Option<Value>| {
        let mut input = json!({ "sessionId": id });
        if let Some(revision) = known {
            input["knownRevision"] = revision;
        }
        let answer = core
            .send::<transcripts::Get>(json!({ "input": input }))
            .await;
        serde_json::to_value(answer).unwrap()
    };
    say_in(&file, 1, "user", "Is it stuck?");
    let first = read(None).await;
    assert!(first.to_string().contains("Is it stuck?"), "{first}");
    say_in(&file, 2, "assistant", "It was locked.");
    let next = read(Some(first["revision"].clone())).await;
    assert!(next.to_string().contains("It was locked."), "{next}");
    assert_ne!(first["revision"], next["revision"]);
    // Only what is new (`taskTranscriptJson` in `transcript-methods.ts`).
    assert_eq!(
        (&next["delta"], &next["baseRevision"]),
        (&json!(true), &first["revision"])
    );
    assert!(!next.to_string().contains("Is it stuck?"), "{next}");
    core.finish_run().await;
}

/// `running-work-approval/` of 0.74.0: an agent resets the running task of another one only after the owner's yes.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_command_terminal_resets_a_running_task_once_the_owner_says_yes() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    git_in(
        &project.path,
        &["init", "--quiet", "--template=", "--initial-branch=main"],
    );
    git_in(
        &project.path,
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let task = core.working_task().await;
    let (terminal, conversation) = core.command_terminal(&project.id, &project.path).await;
    let number = task.display_id;
    let asks = async || {
        let arguments = json!({ "taskId": number.to_string(), "column": "To Do" });
        call_tool(&project.path, &terminal, "kangentic_move_task", arguments).await
    };

    let question = asks().await;
    assert!(
        question.contains("This resets 1 running task."),
        "{question}"
    );
    let named = format!("- Task #{number}");
    assert!(question.contains(&named), "{question}");
    let working = core.column("Executing").await;
    assert_eq!(core.column_of(&task).await, working);

    // The agent has the answer of the tool, and asks its owner.
    let call = json!({ "type": "tool_use", "id": "call-1", "name": "mcp__kangentic__kangentic_move_task", "input": {} });
    write_in(&conversation, 1, "assistant", &call);
    let result = json!({ "type": "tool_result", "tool_use_id": "call-1", "content": question });
    write_in(&conversation, 2, "user", &result);
    let asked = format!("This resets 1 running task.\n{named}\nDo you want to proceed?");
    say_in(&conversation, 3, "assistant", &asked);
    let waits = asks().await;
    assert!(
        waits.contains("There is no answer to this question yet."),
        "{waits}"
    );
    assert_eq!(core.column_of(&task).await, working);

    say_in(&conversation, 4, "user", "Yes");
    let moved = asks().await;
    assert_eq!(
        core.column_of(&task).await,
        core.column("To Do").await,
        "{moved}"
    );
    core.finish_run().await;
}

/// `recoverSessionsAfterPtyHostLoss`, and a message that waits for the end of a turn.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "needs the VM"]
async fn agents_come_back_when_the_program_of_the_terminals_ends() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    git_in(
        &project.path,
        &["init", "--quiet", "--template=", "--initial-branch=main"],
    );
    git_in(
        &project.path,
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    let conversation = core.conversations(&project.id)[0].0.clone().unwrap();

    let (terminal, _) = core.command_terminal(&project.id, &project.path).await;
    let arguments = json!({
        "taskId": task.display_id.to_string(),
        "message": "Oil it as well.",
        "deliverWhen": "idle",
    });
    let sent = call_tool(
        &project.path,
        &terminal,
        "kangentic_send_session_message",
        arguments,
    )
    .await;
    until(&format!("the agent has read it: {sent}"), LIMIT, || {
        core.has_read("Oil it as well.")
    })
    .await;

    let data = core.folder.path().join("data").canonicalize().unwrap();
    let is_ours = |process: &Path| {
        let command = fs::read(process.join("cmdline")).unwrap_or_default();
        let is_host = command.split(|byte| *byte == 0).nth(1) == Some(b"terminals".as_slice());
        is_host && fs::read_link(process.join("cwd")).is_ok_and(|folder| folder == data)
    };
    let processes = fs::read_dir("/proc")
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let hosts: Vec<PathBuf> = processes.filter(|process| is_ours(process)).collect();
    assert_eq!(hosts.len(), 1, "{hosts:?}");
    let id = hosts[0].file_name().unwrap();
    let ended = Command::new("kill").arg("-KILL").arg(id).status().unwrap();
    assert!(ended.success());

    core.started(&format!("--resume {conversation}")).await;
    until("the task has its agent again", LIMIT, || {
        let kept = core.conversations(&project.id);
        kept.last() == Some(&(Some(conversation.clone()), "running".to_owned()))
    })
    .await;
    core.finish_run().await;
}

/// `sendBoardPromptToCommandTerminal`
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_command_terminal_gets_a_saved_prompt_until_it_is_closed() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    git_in(
        &project.path,
        &["init", "--quiet", "--template=", "--initial-branch=main"],
    );
    git_in(
        &project.path,
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let prompt =
        json!({ "id": "p", "name": "Say it", "body": "Look at the hinges.", "icon": "code" });
    let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
    core.send::<board_config::ApplyPromptChange>(
        json!({ "projectPath": project.path, "change": change }),
    )
    .await;
    let saved = core
        .send::<board_config::GetPrompts>(json!({ "projectPath": project.path }))
        .await;
    let saved = serde_json::to_value(saved).unwrap()["team"][0]["id"].clone();

    let (terminal, _) = core.command_terminal(&project.id, &project.path).await;
    let asked = json!({ "sessionId": terminal, "promptId": saved });
    let asked: sessions::SendBoardPrompt = serde_json::from_value(asked).unwrap();
    let sending = async {
        loop {
            let refused = core.window.request(&asked).await.unwrap_err();
            let refused = format!("{refused:?}");
            if !refused.contains("is still starting. Try again in a moment.") {
                break refused;
            }
            sleep(Duration::from_millis(500)).await;
        }
    };
    // The mock plays no turn in a Command Terminal, so nothing says that the message was sent.
    let refused = timeout(LIMIT, sending).await.unwrap();
    let words = "Paste landed but Enter did not submit. Press Enter in the terminal to submit.";
    assert!(refused.contains(words), "{refused}");
    assert!(core.has_read("Look at the hinges."));

    core.send::<sessions::KillTransient>(json!({ "sessionId": terminal, "options": null }))
        .await;
    let refused = core.window.request(&asked).await.unwrap_err();
    let refused = format!("{refused:?}");
    assert!(
        refused.contains("That Command Terminal is no longer running."),
        "{refused}"
    );
    core.finish_run().await;
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn github_is_asked_through_its_own_program() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let ((pull_request, found), (checks, listed)) =
        (recorded("github-pull-request"), recorded("github-checks"));
    write_gh(core.folder.path(), &pull_request, &checks);
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    // Nobody answers there, so nothing of this reaches the real host.
    for words in [
        &["init", "--quiet", "--template="][..],
        &["config", "http.proxy", "http://127.0.0.1:9"],
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/owner/repo.git",
        ],
    ] {
        git_in(&project.path, words);
    }

    let input = json!({ "title": "Fix the door", "description": "", "swimlane_id": core.column("To Do").await });
    let task = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;
    let input = json!({ "id": task.id, "pr_url": found["url"], "pr_number": found["number"] });
    core.send::<tasks::Update>(json!({ "input": input, "projectId": null }))
        .await;
    let asked = json!({ "taskId": task.id, "projectId": null });
    let looked = core.send::<tasks::ResolvePr>(asked.clone()).await;
    assert!(looked.linked, "{looked:?}");
    let task = serde_json::to_value(looked.task).unwrap();
    assert_eq!(
        json!([
            task["pr_url"],
            task["pr_number"],
            task["pr_state"],
            task["pr_merge_readiness"]
        ]),
        json!([
            found["url"],
            found["number"],
            found["state"],
            found["mergeReadiness"]
        ])
    );
    let shown = core.send::<tasks::ListPrChecks>(asked).await;
    assert_eq!(serde_json::to_value(shown).unwrap(), listed);
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_column_with_sessions_of_its_own_leaves_the_conversation_of_the_task_alone() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let review = core.column("Code Review").await;
    let input = json!({
        "id": review,
        "auto_spawn": true,
        "session_target": "isolated",
        "session_spawn_strategy": "always_spawn_new",
    });
    core.send::<swimlanes::Update>(json!({ "input": input, "projectId": null }))
        .await;
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    let main = core.conversations(&project.id)[0].0.clone().unwrap();

    core.move_into(&task, "Code Review").await;
    until("the column has its agent", LIMIT, || {
        core.conversations(&project.id).len() == 2
    })
    .await;
    let kept = core.conversations(&project.id);
    let own = kept[1].0.clone().unwrap();
    assert_ne!(own, main);
    assert_eq!(kept[0].1, "suspended");
    until("the second conversation is there", LIMIT, || {
        conversations.join(format!("{own}.jsonl")).exists()
    })
    .await;
    assert!(!core.arguments_of_starts().contains("--resume"));

    core.move_into(&task, "Executing").await;
    core.started(&format!("--resume {main}")).await;
    let columns: Vec<Option<String>> = {
        let database = core.database(&project.id);
        let sql = "SELECT isolated_swimlane_id FROM sessions ORDER BY rowid";
        let mut statement = database.prepare(sql).unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    assert_eq!(columns, [None, Some(review), None]);
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_long_first_message_arrives_whole_once_the_setup_script_is_done() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    git_in(
        &project.path,
        &["init", "--quiet", "--template=", "--initial-branch=main"],
    );
    git_in(
        &project.path,
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let (begun, go) = (
        core.folder.path().join("begun"),
        core.folder.path().join("go"),
    );
    let script = format!(
        "touch '{}' && until [ -e '{}' ]; do sleep 0.1; done",
        begun.display(),
        go.display()
    );
    let settings = json!({ "git": { "worktreesEnabled": true, "initScript": script } });
    core.send::<config::SetProjectOverrides>(json!({ "overrides": settings }))
        .await;

    // Longer than the 900 bytes that are typed into a shell.
    let description = format!("Begin. {}The end.", "Look at each hinge. ".repeat(200));
    let input = json!({ "title": "Fix the door", "description": description, "swimlane_id": core.column("To Do").await });
    let task = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;
    let is_there = || core.arguments_of_starts().contains("The end.") || core.has_read("The end.");
    let let_go = async {
        until("the script runs", LIMIT, || begun.exists()).await;
        sleep(Duration::from_secs(5)).await;
        assert!(!is_there(), "the message waits for the script");
        fs::write(&go, "").unwrap();
    };
    tokio::join!(core.move_into(&task, "Executing"), let_go);
    until(
        "the message is there, by the command or typed",
        LIMIT,
        is_there,
    )
    .await;
    let read = fs::read_to_string(&core.read).unwrap_or_default();
    let all = core.arguments_of_starts() + &read;
    assert_eq!(all.matches(&description).count(), 1, "{all}");
    assert_eq!(core.conversations(&project.id).len(), 1);
    core.finish_run().await;
}
