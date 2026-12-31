//! A user who lowers the number of agents at once loses no work: the agents that run stay, and only new ones wait.
//!
//! If the new limit ended agents, their work would be cut off. If it did nothing until the next start, too many would go on starting.
use serde_json::json;

use crate::agents::Desk;
use crate::board::{column_id, create_task, move_task, task_id};
use crate::expect::poll;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{kill, sessions, wait_for_task_scrollback};
use crate::steps::pause;

pub const FILE: File = File::free(&[(
    "Claude Agent -- Config Changes During Active Sessions > lowering maxConcurrentSessions does not kill existing sessions but queues new ones",
    a_lower_limit_ends_nobody,
)]);

const PAUSES: &[u64] = &[100, 250, 500];

/// The ids of the sessions with this status, in the order of the alphabet.
fn sessions_with(page: &Page, status: &str) -> Vec<String> {
    let rows = sessions(page).into_iter();
    let mut ids: Vec<String> = rows
        .filter(|row| row.status == status)
        .map(|row| row.id)
        .collect();
    ids.sort();
    ids
}

/// How many run and how many wait.
fn counts(page: &Page) -> (usize, usize) {
    (
        sessions_with(page, "running").len(),
        sessions_with(page, "queued").len(),
    )
}

/// Whether a session has ended. It counts as running until its process is gone.
fn has_ended(page: &Page, session: &str) -> bool {
    sessions_with(page, "exited").iter().any(|id| id == session)
}

fn a_lower_limit_ends_nobody() {
    // Five agents may run at first.
    let desk = Desk::start("config-changes-live", &["claude"], "default");
    let page = &desk.page;
    let titles = ["CfgChg A", "CfgChg B", "CfgChg C"];
    for title in titles {
        create_task(page, title, "Config change test task");
    }
    let planning = column_id(page, "Planning");
    let tasks = titles.map(|title| task_id(page, title));

    move_task(page, &tasks[0], &planning);
    move_task(page, &tasks[1], &planning);
    poll(|| counts(page))
        .timeout(15_000)
        .pauses(PAUSES)
        .to_be((2, 0));
    // A session runs as soon as its shell does. This is about agents at work, so both have to be there.
    let session_of =
        |task: &str| wait_for_task_scrollback(page, task, "MOCK_CLAUDE_SESSION:", 15_000).session;
    let (first, second) = (session_of(&tasks[0]), session_of(&tasks[1]));

    page.evaluate_with(
        "(change) => window.electronAPI.config.set(change)",
        json!({ "agent": { "maxConcurrentSessions": 1 } }),
    );
    // An agent that is ended this young can count as running for 1.5 seconds more, so a shorter look would not see it.
    pause(2_500);
    let mut both = vec![first.clone(), second.clone()];
    both.sort();
    assert_eq!(sessions_with(page, "running"), both);

    move_task(page, &tasks[2], &planning);
    poll(|| counts(page))
        .timeout(10_000)
        .pauses(PAUSES)
        .to_be((2, 1));
    let waiting = sessions_with(page, "queued");

    // The one that is left still fills the new limit. A start that is wrong would come with the end of the other.
    kill(page, &first);
    poll(|| has_ended(page, &first))
        .timeout(15_000)
        .pauses(PAUSES)
        .to_be(true);
    pause(1_000);
    assert_eq!(sessions_with(page, "running"), [second.as_str()]);
    assert_eq!(sessions_with(page, "queued"), waiting);

    // The one that waited keeps its id.
    kill(page, &second);
    poll(|| sessions_with(page, "running"))
        .timeout(15_000)
        .pauses(PAUSES)
        .to_be(waiting);
    assert!(has_ended(page, &second));
    assert!(sessions_with(page, "queued").is_empty());
}
