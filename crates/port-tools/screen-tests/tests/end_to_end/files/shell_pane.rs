//! The shell beside a task runs in a terminal of its own: it does what is typed, `exit` ends it for good, and the next start is a new one.
use serde_json::{Value, json};

use crate::agents::Desk;
use crate::board::{create_task, project_id, task_id};
use crate::expect::poll;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{scrollback, sessions};

pub const FILE: File = File::free(&[(
    "a task's shell runs in a real PTY, and exit ends it for good",
    runs_until_exit,
)]);

fn write(page: &Page, session: &str, text: &str) {
    page.evaluate_with(
        "({ session, text }) => { window.electronAPI.sessions.write(session, text); }",
        json!({ "session": session, "text": text }),
    );
}

fn id_of(shell: &Value) -> &str {
    shell["id"].as_str().expect("a session with an id")
}

fn runs_until_exit() {
    let desk = Desk::start("shell-pane", &["claude"], "default");
    let page = &desk.page;
    create_task(page, "Shell Pane", "Owns a shell pane");
    let task = task_id(page, "Shell Pane");
    let project = project_id(page);
    let start_shell = || {
        page.evaluate_with(
            "({ project, task }) => window.electronAPI.sessions.startShell(project, { kind: 'task', taskId: task })",
            json!({ "project": project, "task": task }),
        )
    };

    let shell = start_shell();
    assert_eq!(shell["shellFor"], json!({ "kind": "task", "taskId": task }));
    assert_eq!(shell["transient"], true);
    // It has a name of its own, so that nobody takes it for the task's agent.
    assert_ne!(shell["taskId"], task.as_str());
    let folder = shell["cwd"].as_str().expect("a folder");
    assert_eq!(
        std::fs::canonicalize(folder).expect("the shell's folder"),
        std::fs::canonicalize(desk.project.path()).expect("the project's folder")
    );
    // A second start answers with the shell that runs.
    assert_eq!(start_shell()["id"], shell["id"]);

    // The terminal shows what is typed, so the word stands whole only in what the shell answers.
    let session = id_of(&shell);
    write(page, session, "echo kangentic''shell\r");
    poll(|| scrollback(page, session))
        .timeout(15_000)
        .until(|text| text.contains("kangenticshell"));

    write(page, session, "exit\r");
    poll(|| sessions(page).iter().any(|row| row.id == session))
        .timeout(15_000)
        .to_be(false);
    let next = start_shell();
    assert_ne!(next["id"], shell["id"]);
    assert_eq!(next["status"], "running");
}
