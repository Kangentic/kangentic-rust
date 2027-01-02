//! Where Claude keeps what belongs to a conversation, and what a resume in another home takes along.

use std::io::{self, ErrorKind};

use kangentic_agent_claude::claude::background::background_sessions::*;
use kangentic_agent_claude::claude::background::background_shell_transcript::*;
use kangentic_agent_claude::claude::background::background_task_output::*;
use kangentic_agent_claude::claude::launch::auto_memory_folder::*;
use kangentic_agent_claude::claude::launch::claude_json_lock::*;
use kangentic_agent_claude::claude::physical_path::physical_path;
use kangentic_agent_claude::claude::plan::plan_carry::*;
use kangentic_agent_claude::claude::repository_root::claude_repository_root;
use kangentic_agent_claude::claude::transcript::home_transcript::find_transcript_in_home;
use kangentic_agent_claude::claude::transcript::transcript_carry::*;
use kangentic_agent_claude::claude::transcript::transcript_locator::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::ConversationCarryInput;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::StoredCliTarget;
use serde::Deserialize;

use crate::computer::{place_of, stored_host};
use crate::fake_disk::FakeDisk;
use crate::{Computer, Step, each_case};

const SESSION: &str = "790dfef5-8325-48fd-bd0f-bd6789a48871";
const PROJECTS: &str = "/home/dev/.claude/projects";

fn linux() -> Computer {
    Computer::with(FakeDisk::default(), Platform::Linux)
}

/// Checks the recordings of both systems, by the end of their names.
fn on_both(fixture: &str, check: impl Fn(&Case, Computer)) {
    for (system, platform) in [("linux", Platform::Linux), ("win32", Platform::Windows)] {
        each_case(&format!("{fixture}-{system}"), |case| {
            check(case, Computer::with(FakeDisk::of(case), platform));
        });
    }
}

#[derive(Deserialize)]
struct Asked {
    id: String,
    cwd: String,
    #[serde(default)]
    remote: bool,
    reported: Option<String>,
}

impl Asked {
    fn query(self, place: Option<&CliPlace>) -> ClaudeTranscriptQuery {
        ClaudeTranscriptQuery::new(self.id, self.cwd)
            .in_place(place.filter(|_| self.remote).cloned())
            .reported(self.reported)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WalkStep {
    Change(Step),
    Find { find: Asked },
    Resolve { resolve: Asked },
    Peek { peek: Asked },
    Resume { resume: Asked },
    Wait { wait: i64 },
}

#[test]
fn finds_a_conversation_wherever_claude_wrote_it() {
    on_both("locate", |case, computer| {
        let place = place_of(case, 1);
        let query = |asked: Asked| asked.query(place.as_ref());
        let locator = ClaudeTranscriptLocator::new(computer.machine.clone());
        let mut answers = Vec::new();
        for step in case.argument::<Vec<WalkStep>>(0) {
            match step {
                WalkStep::Change(change) => change.apply(&computer.disk),
                WalkStep::Find { find } => answers.push(locator.find(&query(find))),
                WalkStep::Resolve { resolve } => {
                    answers.push(Some(locator.resolve(&query(resolve))))
                }
                WalkStep::Peek { peek } => answers.push(Some(locator.peek(&query(peek)))),
                WalkStep::Resume { resume } => answers.push(locator.find_resume(&query(resume))),
                WalkStep::Wait { wait } => computer.clock.advance(wait),
            }
        }
        case.assert_returns(&answers);
    });
    on_both("resume-folder-names", |case, computer| {
        let place = (computer.machine.platform == Platform::Windows)
            .then(|| place_of(case, 1))
            .flatten();
        let locator = ClaudeTranscriptLocator::new(computer.machine);
        case.assert_returns(
            &locator.resume_folder_names(&case.argument::<String>(0), place.as_ref()),
        );
    });
}

/// From `claude-transcript-locator.test.ts`: only the last place lists folders, and a listing answers for a while.
#[test]
fn lists_the_folders_only_when_nothing_else_helps() {
    let computer = linux();
    let locator = ClaudeTranscriptLocator::new(computer.machine);
    let query = |id: &str| ClaudeTranscriptQuery::new(id, "/home/dev/app/.kangentic/worktrees/9");
    computer
        .disk
        .put(&format!("{PROJECTS}/-home-dev-app/c-1.jsonl"), "{}");
    assert!(locator.find(&query("c-1")).is_some());
    assert_eq!(computer.disk.count("list"), 0);
    computer
        .disk
        .put(&format!("{PROJECTS}/-other/c-2.jsonl"), "{}");
    assert!(locator.find(&query("c-2")).is_some());
    let one_scan = computer.disk.count("list");
    assert!(one_scan > 0);
    assert_eq!(locator.find(&query("c-3")), None);
    computer.clock.advance(29_000);
    assert_eq!(locator.find(&query("c-4")), None);
    assert_eq!(computer.disk.count("list"), one_scan);
    computer.clock.advance(2_000);
    assert_eq!(locator.find(&query("c-3")), None);
    assert_eq!(computer.disk.count("list"), one_scan * 2);
}

/// Not recorded, because the recorder has no failures of the disk. A file that may not be read is still there.
#[test]
fn a_file_that_cannot_be_looked_at_counts_as_there_only_by_its_own_path() {
    let query = ClaudeTranscriptQuery::new("c-1", "/work/a");
    let own = format!("{PROJECTS}/-work-a/c-1.jsonl");
    for (kind, found) in [
        (ErrorKind::PermissionDenied, Some(own.clone())),
        (ErrorKind::NotADirectory, None),
    ] {
        let computer = linux();
        computer.disk.fail("stat", &own, kind);
        let locator = ClaudeTranscriptLocator::new(computer.machine);
        assert_eq!(locator.find(&query), found);
    }
    let computer = linux();
    let parents = format!("{PROJECTS}/-work/c-1.jsonl");
    computer
        .disk
        .fail("stat", &parents, ErrorKind::PermissionDenied);
    assert_eq!(
        ClaudeTranscriptLocator::new(computer.machine).find(&query),
        None
    );
}

/// Claude names a folder by its physical path, so a conversation in a linked project is filed under that one.
#[test]
fn a_resume_finds_the_conversation_of_a_linked_project() {
    let computer = linux();
    computer.disk.put_folder("/real/app/src");
    computer.disk.put_link("/home/dev/app", "/real/app");
    let path = format!("{PROJECTS}/-real-app/c-1.jsonl");
    computer.disk.put(&path, "{}");
    let locator = ClaudeTranscriptLocator::new(computer.machine.clone());
    let query = ClaudeTranscriptQuery::new("c-1", "/home/dev/app/src");
    assert_eq!(locator.find_resume(&query), Some(path));
    let names = locator.resume_folder_names("/home/dev/app", None);
    assert_eq!(
        names,
        [
            "-home-dev-app",
            "-home-dev",
            "-home",
            "-",
            "-real-app",
            "-real",
            "-"
        ]
    );
    assert_eq!(
        physical_path(&computer.machine, "/home/dev/app/gone/x"),
        "/real/app/gone/x"
    );
}

#[test]
fn resolves_the_part_of_a_path_that_exists() {
    each_case("physical-path", |case| {
        let machine = Computer::of(case).machine;
        case.assert_returns(&physical_path(&machine, &case.argument::<String>(0)));
    });
}

#[test]
fn finds_the_repository_claude_asks_to_trust() {
    on_both("repository-root", |case, computer| {
        let (directory, never): (String, Vec<String>) = (case.argument(1), case.argument(2));
        case.assert_returns(&claude_repository_root(
            &computer.machine,
            &directory,
            &never,
        ));
    });
}

/// From `claude-repository-root.test.ts`: what the recorder's files in memory cannot show.
#[test]
fn a_linked_or_locked_git_folder_is_no_repository() {
    let root_of = |computer: &Computer, directory: &str, never: &[&str]| {
        let never: Vec<String> = never.iter().map(|&home| home.to_owned()).collect();
        claude_repository_root(&computer.machine, directory, &never)
    };
    let computer = linux();
    for folder in [
        "/repo/.git",
        "/repo/linked",
        "/repo/locked",
        "/repo/user",
        "/elsewhere/.git",
    ] {
        computer.disk.put_folder(folder);
    }
    computer
        .disk
        .put_link("/repo/linked/.git", "/elsewhere/.git");
    computer
        .disk
        .fail("stat", "/repo/locked/.git", ErrorKind::PermissionDenied);
    // Neither goes on to the repository above it.
    assert_eq!(root_of(&computer, "/repo/linked", &[]), None);
    assert_eq!(root_of(&computer, "/repo/locked", &[]), None);
    assert_eq!(
        root_of(&computer, "/repo/user", &[]),
        Some("/repo".to_owned())
    );
    // A home and a root both count by where their links lead.
    computer.disk.put_link("/home-link", "/repo/user");
    computer.disk.put_link("/alias", "/repo");
    assert_eq!(root_of(&computer, "/repo", &["/home-link"]), None);
    assert_eq!(root_of(&computer, "/alias/user", &["/repo"]), None);
}

#[test]
fn a_worktree_whose_main_checkout_cannot_be_read_is_no_repository() {
    let computer = linux();
    computer
        .disk
        .put("/tree/.git", "gitdir: /repo/.git/worktrees/tree\n");
    let common = "/repo/.git/worktrees/tree/commondir";
    computer.disk.put(common, "../..\n");
    let root = || claude_repository_root(&computer.machine, "/tree", &[]);
    assert_eq!(root().as_deref(), Some("/repo"));
    computer
        .disk
        .fail("read", common, ErrorKind::PermissionDenied);
    assert_eq!(root(), None);
}

#[test]
fn names_the_memory_folder_of_a_project() {
    each_case("memory-project-folder", |case| {
        let machine = Computer::of(case).machine;
        case.assert_returns(&claude_memory_project_folder(
            &machine,
            &case.argument::<String>(1),
        ));
    });
    each_case("account-memory-folder", |case| {
        let machine = Computer::of(case).machine;
        let account: Option<String> = case.argument(1);
        case.assert_returns(&account_auto_memory_directory(
            &machine,
            account.as_deref(),
            "/config",
            &case.argument::<String>(2),
            &case.argument(3),
        ));
    });
}

#[test]
fn finds_a_conversation_in_one_home() {
    each_case("transcript-in-home", |case| {
        let machine = Computer::of(case).machine;
        case.assert_returns(&find_transcript_in_home(
            &machine,
            "/config",
            &case.argument::<String>(1),
            "c-1",
        ));
    });
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ShellStep {
    Change(Step),
    Ask {
        ids: Vec<String>,
        session: Option<String>,
    },
}

fn shells_of(computer: &Computer) -> ClaudeShellNotifications {
    ClaudeShellNotifications::new(ClaudeTranscriptLocator::new(computer.machine.clone()))
}

#[test]
fn says_which_commands_in_the_background_ended() {
    each_case("newer/terminated-shells", |case| {
        let computer = linux();
        let notifications = shells_of(&computer);
        let mut answers = Vec::new();
        for step in case.argument::<Vec<ShellStep>>(0) {
            match step {
                ShellStep::Change(change) => change.apply(&computer.disk),
                ShellStep::Ask { ids, session } => {
                    let session = session.unwrap_or_else(|| SESSION.to_owned());
                    let query = ClaudeTranscriptQuery::new(session, "/work");
                    answers.push(notifications.report_terminated(&query, &ids));
                }
            }
        }
        case.assert_returns(&answers);
    });
}

/// From `claude-background-shell-transcript.test.ts`: the first read looks back one MiB. Not recorded, because the
/// files would be too large.
#[test]
fn the_first_read_of_a_long_conversation_takes_its_end() {
    let window = usize::try_from(FIRST_READ_LOOKBACK_BYTES).unwrap();
    let ended = |id: &str| {
        format!(
            "<task-notification><task-id>{id}</task-id><status>completed</status></task-notification>\n"
        )
    };
    let path = format!("{PROJECTS}/-work/{SESSION}.jsonl");
    // Each text is written and then asked about, for the commands `half` and `whole`.
    let walk = |texts: &[String]| {
        let computer = linux();
        let notifications = shells_of(&computer);
        let query = ClaudeTranscriptQuery::new(SESSION, "/work");
        let ids = ["half", "whole"].map(str::to_owned);
        let mut written = String::new();
        let mut answers = Vec::new();
        for text in texts {
            written.push_str(text);
            computer.disk.put(&path, &written);
            answers.push(notifications.report_terminated(&query, &ids).join(" "));
        }
        answers
    };
    let whole = ended("whole");
    // Before the window, and then once more after it.
    let filler = format!("{}\n", "x".repeat(window + 4096));
    assert_eq!(
        walk(&[whole.clone() + &filler, whole.clone()]),
        ["", "whole"]
    );
    // The window starts inside a line, whose end looks like a notification.
    let cut = "y".repeat(window) + &ended("half");
    assert_eq!(walk(&[cut + &whole]), ["whole"]);
    // The window starts with the line, and one byte into it.
    let after = |spare: usize| format!("{}\n", "a".repeat(window - whole.len() - 1 + spare));
    assert_eq!(walk(&[format!("p\n{whole}{}", after(0))]), ["whole"]);
    assert_eq!(walk(&[format!("p\n{whole}{}", after(1))]), [""]);
    // The whole window is inside one line, which ends later.
    let inside = "z".repeat(window + 16);
    let split = whole.split_at(20);
    let ends = ended("half") + split.0;
    assert_eq!(
        walk(&[inside, "q".repeat(32), ends, split.1.to_owned()]),
        ["", "", "", "whole"]
    );
}

#[test]
fn a_conversation_that_could_not_be_opened_is_read_later() {
    let computer = linux();
    let path = format!("{PROJECTS}/-work/{SESSION}.jsonl");
    let ended =
        "<task-notification><task-id>b1</task-id><status>completed</status></task-notification>\n";
    computer.disk.put(&path, ended);
    computer
        .disk
        .fail_times("read", &path, ErrorKind::PermissionDenied, 1);
    let notifications = shells_of(&computer);
    let query = ClaudeTranscriptQuery::new(SESSION, "/work");
    let report = || notifications.report_terminated(&query, &["b1".to_owned()]);
    assert_eq!(report(), [""; 0]);
    assert_eq!(report(), ["b1"]);

    // What ended before is still known while the file cannot be opened.
    computer.disk.put(&path, format!("{ended}{{}}\n"));
    computer
        .disk
        .fail_times("read", &path, ErrorKind::PermissionDenied, 1);
    assert_eq!(report(), ["b1"]);
}

#[test]
fn finds_the_output_of_a_command() {
    each_case("tasks-cwd-slug", |case| {
        case.assert_returns(&claude_tasks_cwd_slug(&case.argument::<String>(0)));
    });
    on_both("task-output", |case, computer| {
        let steps: Vec<Step> = case.argument(0);
        steps.iter().for_each(|step| step.apply(&computer.disk));
        let target: Option<StoredCliTarget> = (computer.machine.platform == Platform::Windows)
            .then(|| case.argument(3))
            .flatten();
        case.assert_returns(&resolve_background_task_output_file(
            &computer.machine,
            &case.argument::<String>(1),
            &case.argument::<String>(2),
            target.as_ref(),
            None,
        ));
    });
}

#[test]
fn takes_the_output_file_that_claude_names() {
    for (system, platform) in [("linux", Platform::Linux), ("win32", Platform::Windows)] {
        each_case(&format!("newer/task-output-told-{system}"), |case| {
            let computer = Computer::with(FakeDisk::of(case), platform);
            let steps: Vec<Step> = case.argument(0);
            steps.iter().for_each(|step| step.apply(&computer.disk));
            let target: Option<StoredCliTarget> = case.argument(3);
            let told: Option<String> = case.argument(4);
            case.assert_returns(&resolve_background_task_output_file(
                &computer.machine,
                &case.argument::<String>(1),
                &case.argument::<String>(2),
                target.as_ref(),
                told.as_deref(),
            ));
        });
    }
}

#[test]
fn follows_a_conversation_into_the_background_and_back() {
    each_case("records-hold-a-message", |case| {
        case.assert_returns(&records_hold_a_message(&case.argument::<String>(0)));
    });
    each_case("background-moves", |case| {
        let computer = linux();
        let steps: Vec<Step> = case.argument(0);
        steps.iter().for_each(|step| step.apply(&computer.disk));
        let answer = |id: String| {
            let locator = ClaudeTranscriptLocator::new(computer.machine.clone());
            let moved_to =
                |to: &str| claude_confirms_background_move(&locator, "/work", &id, to, None, None);
            let moves = [
                "8c4cb30b-352c-4d33-ba24-3c53324bfd49",
                "a46702f2-f4fa-4fb4-9a74-2f6226497882",
                "58bd8a86-0d47-4861-8449-63202d8e6a43",
            ]
            .map(moved_to);
            (
                claude_background_session_of(&locator, &id, "/work", None),
                resolve_claude_resumable_session_id(&locator, &id, "/work", None),
                moves,
            )
        };
        let answers: Vec<_> = case
            .argument::<Vec<String>>(1)
            .into_iter()
            .map(answer)
            .collect();
        case.assert_returns(&answers);
    });
}

/// Of a Claude on a host, whose home is copied to a folder here.
#[test]
fn follows_a_conversation_of_a_host() {
    const NEXT: &str = "8c4cb30b-352c-4d33-ba24-3c53324bfd49";
    let computer = linux();
    let text = format!(r#"{{"type":"continued-in","continuedInSessionId":"{NEXT}"}}"#);
    let path = format!("/mirror/.claude/projects/-work/{SESSION}.jsonl");
    computer.disk.put(&path, text);
    let locator = ClaudeTranscriptLocator::new(computer.machine);
    let place = place_from_stored(&stored_host()).unwrap();
    let session_of = |place| claude_background_session_of(&locator, SESSION, "/work", place);
    assert_eq!(session_of(Some(&place)).as_deref(), Some(NEXT));
    assert_eq!(session_of(None), None);
    // The one in the background has no turn yet, so a resume goes by the id before it.
    let resumable = |place| resolve_claude_resumable_session_id(&locator, NEXT, "/work", place);
    assert_eq!(resumable(Some(&place)), SESSION);
    assert_eq!(resumable(None), NEXT);
}

#[test]
fn a_move_is_confirmed_in_the_file_claude_reported() {
    let computer = linux();
    let reported = "/s/projects/-x/c-1.jsonl";
    let text = r#"{"type":"continued-in","continuedInSessionId":"c-2"}"#;
    computer.disk.put(reported, text);
    let locator = ClaudeTranscriptLocator::new(computer.machine);
    let confirms =
        |path| claude_confirms_background_move(&locator, "/work", "c-1", "c-2", None, path);
    assert!(confirms(Some(reported)));
    assert!(!confirms(None));
}

#[test]
fn reads_the_name_of_a_plan() {
    each_case("transcript-slug", |case| {
        let machine = Computer::of(case).machine;
        case.assert_returns(&read_transcript_slug(&machine, "/t.jsonl"));
    });
}

/// From `claude-account-plans-memory.test.ts`: 256 KiB of the end are read, and then four MiB.
#[test]
fn looks_for_the_name_of_a_plan_in_the_last_four_mebibytes() {
    let slug_before = |bytes: usize| {
        let computer = linux();
        let text = format!("{{\"slug\":\"far-back\"}}\n{}\n", "x".repeat(bytes));
        computer.disk.put("/t.jsonl", text);
        read_transcript_slug(&computer.machine, "/t.jsonl")
    };
    assert_eq!(slug_before(300 * 1024).as_deref(), Some("far-back"));
    assert_eq!(slug_before(4 * 1024 * 1024), None);
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Carry {
    to: String,
    homes: Option<Vec<String>>,
    id: Option<String>,
    default_home: Option<String>,
}

impl Carry {
    fn input(self) -> ConversationCarryInput {
        let homes = || {
            ["/config", "/accounts/2", "/accounts/3"]
                .map(str::to_owned)
                .to_vec()
        };
        ConversationCarryInput {
            agent_session_id: self.id.unwrap_or_else(|| SESSION.to_owned()),
            cwd: "/project".to_owned(),
            default_home: self.default_home.unwrap_or_else(|| "/config".to_owned()),
            to_home: self.to,
            homes: self.homes.unwrap_or_else(homes),
        }
    }
}

#[test]
fn a_resume_in_another_home_takes_the_conversation_and_its_plan_along() {
    each_case("carry-conversation", |case| {
        let computer = linux();
        let steps: Vec<Step> = case.argument(0);
        steps.iter().for_each(|step| step.apply(&computer.disk));
        let input = case.argument::<Carry>(1).input();
        let rename = |from: &str, to: &str| computer.disk.rename(from, to);
        carry_claude_conversation(&computer.machine, &input, &rename).unwrap();
        case.assert_files(&computer.disk.files());
        case.assert_returns(&computer.disk.times());
    });
}

/// From `claude-account-plans-memory.test.ts`: a conversation in the home is always whole.
#[test]
fn a_conversation_that_cannot_be_copied_leaves_nothing_behind() {
    let source = format!("{PROJECTS}/-project/{SESSION}.jsonl");
    let to_account = || {
        let carry = Carry {
            to: "/accounts/2".to_owned(),
            ..Carry::default()
        };
        carry.input()
    };
    let computer = linux();
    computer.disk.put(&source, "{}\n");
    let refuse = |_: &str, _: &str| Err(io::Error::from(ErrorKind::PermissionDenied));
    let failed = carry_claude_transcript(&computer.machine, &to_account(), &refuse).unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::PermissionDenied);
    assert_eq!(
        computer.disk.files().into_keys().collect::<Vec<_>>(),
        [source]
    );
}

#[test]
fn a_plan_that_goes_away_does_not_stop_the_others() {
    let computer = linux();
    let transcript = format!("/config/projects/-project/{SESSION}.jsonl");
    computer
        .disk
        .put(&transcript, "{\"slug\":\"calm-river\"}\n");
    computer
        .disk
        .put("/config/plans/calm-river.md", "gone soon");
    computer
        .disk
        .put("/config/plans/calm-river-agent-a1.md", "stays");
    computer
        .disk
        .fail("stat", "/config/plans/calm-river.md", ErrorKind::NotFound);
    let carry = Carry {
        to: "/accounts/2".to_owned(),
        ..Carry::default()
    };
    carry_claude_plan_files(&computer.machine, &carry.input()).unwrap();
    let files = computer.disk.files();
    assert_eq!(files["/accounts/2/plans/calm-river-agent-a1.md"], "stays");
    assert!(!files.contains_key("/accounts/2/plans/calm-river.md"));
}

#[test]
fn a_plan_that_cannot_be_copied_is_an_error_unless_it_is_there() {
    let transcript = format!("/config/projects/-project/{SESSION}.jsonl");
    let carry = |to: &str, kind| {
        let computer = linux();
        computer
            .disk
            .put(&transcript, "{\"slug\":\"calm-river\"}\n");
        for name in ["calm-river.md", "calm-river-agent-a1.md"] {
            computer
                .disk
                .put(&format!("/accounts/3/plans/{name}"), "plan");
        }
        // The first of the two.
        let first = format!("{to}/plans/calm-river-agent-a1.md");
        computer.disk.fail("write", &first, kind);
        let carry = Carry {
            to: to.to_owned(),
            ..Carry::default()
        };
        let carried = carry_claude_plan_files(&computer.machine, &carry.input());
        let second = format!("{to}/plans/calm-river.md");
        (
            carried.map_err(|error| error.kind()),
            computer.disk.files().contains_key(&second),
        )
    };
    let refused = ErrorKind::PermissionDenied;
    assert_eq!(carry("/accounts/2", refused), (Err(refused), false));
    // Another resume added it to the default home a moment ago.
    assert_eq!(carry("/config", ErrorKind::AlreadyExists), (Ok(()), true));
}

#[test]
fn knows_claudes_home_and_its_state_file() {
    on_both("claude-homes", |case, computer| {
        let inherited: Option<String> = case.argument(0);
        let variables = inherited.map(|home| ("CLAUDE_CONFIG_DIR".to_owned(), home));
        let environment: Environment = variables.into_iter().collect();
        let platform = computer.machine.platform;
        let machine =
            Computer::with_environment(FakeDisk::default(), platform, environment).machine;
        let place = place_of(case, 1);
        let home = claude_home_dir(&machine);
        case.assert_returns(&(
            &home,
            is_default_claude_home(&machine, &home),
            claude_state_path_for_home(&machine, &home),
            claude_json_path(&machine, None),
            claude_json_path(&machine, place.as_ref()),
            claude_json_lock_path(&machine, place.as_ref()),
        ));
    });
}

/// The files beside a conversation, such as those of its agents, go along. A resume that would miss one is an error.
#[test]
fn takes_the_folder_of_a_conversation_along_and_says_when_it_cannot() {
    let source = format!("{PROJECTS}/-project/{SESSION}");
    let target = format!("/config/projects/-project/{SESSION}");
    let carried = |fails: Option<String>| {
        let computer = linux();
        computer.disk.put(&format!("{source}.jsonl"), "{}\n");
        computer.disk.put(&format!("{source}/agent.jsonl"), "one");
        // A link to a folder is left out.
        computer.disk.put_folder("/elsewhere");
        computer
            .disk
            .put_link(&format!("{source}/linked"), "/elsewhere");
        if let Some(path) = fails {
            computer
                .disk
                .fail("write", &path, ErrorKind::PermissionDenied);
        }
        let input = Carry {
            to: "/accounts/2".to_owned(),
            ..Carry::default()
        }
        .input();
        let rename = |from: &str, to: &str| computer.disk.rename(from, to);
        let done = carry_claude_transcript(&computer.machine, &input, &rename);
        (done.map_err(|error| error.kind()), computer.disk.files())
    };
    let (done, files) = carried(None);
    assert_eq!(done, Ok(()));
    assert_eq!(files[&format!("{target}/agent.jsonl")], "one");
    for unwritable in [target.clone(), format!("{target}/agent.jsonl")] {
        let (done, _) = carried(Some(unwritable));
        assert_eq!(done, Err(ErrorKind::PermissionDenied));
    }
}

#[test]
fn something_else_of_the_name_of_git_is_passed_over() {
    let computer = linux();
    computer.disk.put_folder("/repo/.git");
    computer.disk.put_other("/repo/inner/.git");
    let root = claude_repository_root(&computer.machine, "/repo/inner", &[]);
    assert_eq!(root.as_deref(), Some("/repo"));
}

/// What ended is kept for the conversations asked about last, also when it is no longer in the file. One that was
/// forgotten is read anew, as on the first look.
#[test]
fn remembers_the_place_in_the_conversations_asked_about_last() {
    let computer = linux();
    let notifications = shells_of(&computer);
    let ended =
        "<task-notification><task-id>b1</task-id><status>completed</status></task-notification>\n";
    let report = |number: usize, text: &str| {
        let session = format!("session-{number}");
        computer
            .disk
            .put(&format!("{PROJECTS}/-work/{session}.jsonl"), text);
        let query = ClaudeTranscriptQuery::new(session, "/work");
        notifications.report_terminated(&query, &["b1".to_owned()])
    };
    for number in 0..33 {
        assert_eq!(report(number, ended), ["b1"], "{number}");
    }
    assert_eq!(report(1, ""), ["b1"]);
    assert_eq!(report(0, ""), [""; 0]);
}
