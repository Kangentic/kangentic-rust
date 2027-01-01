//! What the summaries and their sources say when the database fails under them. A failure read as "none" would
//! send a model the same tasks again, or show that none are left.

use crate::common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use common::{Shared, StillClock};
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_retrieval_embedder::branch::DefaultBranch;
use kangentic_retrieval_embedder::summary::sources::{
    read_summary_candidates, read_summary_fingerprint,
};
use kangentic_retrieval_embedder::summary::store::{SummaryRow, SummaryStore};
use kangentic_retrieval_index::branch_git::BranchGit;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::store::index_counts::SummaryCountSource;
use kangentic_shared_types::SummaryChoice;
use rusqlite::Connection;

type Call = fn(&Connection) -> Result<(), IndexError>;

fn entry() -> SummaryRow {
    SummaryRow {
        task_id: "t".to_owned(),
        summary: "what was done".to_owned(),
        input_hash: "h".to_owned(),
        agent: "claude".to_owned(),
        model: None,
        effort: None,
        created_at: String::new(),
    }
}

#[test]
fn a_database_that_fails_is_never_read_as_no_summary() {
    let cases: [(&str, &str, Call); 5] = [
        (
            "the summaries of tasks",
            "DROP TABLE memory_task_summaries",
            |connection| {
                SummaryStore::new(connection)
                    .summaries_for(&["t".to_owned()])
                    .map(drop)
            },
        ),
        (
            "a new summary",
            "DROP TABLE memory_task_summaries",
            |connection| SummaryStore::new(connection).write(&entry()),
        ),
        (
            "a mark to write again",
            "DROP TABLE memory_task_summaries",
            |connection| {
                let choice = SummaryChoice {
                    agent: "claude".to_owned(),
                    model: None,
                    effort: None,
                };
                SummaryStore::new(connection)
                    .mark_for_rewrite(&choice)
                    .map(drop)
            },
        ),
        (
            "who wrote them",
            "DROP TABLE memory_task_summaries",
            |connection| SummaryStore::new(connection).written_with().map(drop),
        ),
        (
            "what changed",
            "DROP TABLE memory_index_state",
            |connection| read_summary_fingerprint(connection).map(drop),
        ),
    ];
    for (what, broken, call) in cases {
        let database = Shared::project();
        database.on(|connection| {
            connection.execute_batch(broken).unwrap();
            assert!(call(connection).is_err(), "{what}");
        });
    }
}

fn git(folder: &Path, args: &[&str]) -> String {
    let isolated = [
        "-c",
        "user.name=dev",
        "-c",
        "user.email=dev@example.com",
        "-c",
        "core.autocrlf=false",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=",
    ];
    let output = Command::new("git")
        .args(isolated)
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The index reads the files of the default branch through this.
#[tokio::test]
async fn the_sweep_reads_the_files_of_a_real_branch() {
    let folder = tempfile::tempdir().unwrap();
    git(folder.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(folder.path().join("a b.txt"), "words\n").unwrap();
    git(folder.path(), &["add", "."]);
    git(folder.path(), &["commit", "-q", "-m", "first"]);
    let head = git(folder.path(), &["rev-parse", "HEAD"]);
    let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::current(), None);
    let branch = BranchGit::new(Arc::new(off_main));
    let project = folder.path().to_str().unwrap();

    let tree = DefaultBranch::list_tree(&branch, project, &head)
        .await
        .unwrap();
    let paths: Vec<&str> = tree.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(paths, ["a b.txt"]);
    let blobs = [tree[0].blob.clone()];
    let read = DefaultBranch::read_blobs(&branch, project, &blobs)
        .await
        .unwrap();
    assert_eq!(read[&blobs[0]], b"words\n");
}

#[tokio::test]
async fn a_finished_task_that_cannot_be_read_ends_the_pass() {
    for broken in [
        "ALTER TABLE tasks RENAME COLUMN title TO renamed",
        "DROP TABLE memory_chunks",
        "ALTER TABLE sessions RENAME COLUMN started_at TO renamed",
    ] {
        let database = Shared::project();
        database.on(|connection| {
            connection
                .execute_batch(
                    "INSERT INTO swimlanes (id, name, role, position, created_at)
                       VALUES ('done-lane', 'Done', 'done', 99, '');
                     INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at)
                       VALUES ('t', 'T', 'done-lane', 0, '', '')",
                )
                .unwrap();
            connection.execute_batch(broken).unwrap();
        });
        let read = read_summary_candidates(&database, &StillClock::default(), &TimeZone::UTC).await;
        assert!(read.is_err(), "{broken}");
    }
}
