//! What an agent keeps by a folder, and the accounts it has.

use std::cell::RefCell;
use std::io::ErrorKind;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_launch::accounts::*;
use kangentic_agent_launch::conversation::*;
use kangentic_agent_launch::disk::*;
use kangentic_agent_launch::folders::*;
use kangentic_agent_launch::git_exclude::*;
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::outside::{failed, logged, printed, programs};
use crate::{assert_constant, each_case, finish};

const LINUX: Platform = Platform::Linux;
const WINDOWS: Platform = Platform::Windows;

#[test]
fn knows_the_folders_the_app_made() {
    each_case("made-folder", |case| {
        let folder: String = case.argument(0);
        case.assert_returns(&json!([
            is_kangentic_made_folder(&folder),
            preview_project_root(&folder),
            kangentic_made_folder_owner(&folder)
        ]));
    });
}

#[test]
fn finds_the_made_folders_that_are_gone() {
    each_case("gone-made-folders", |case| {
        let (folders, missing): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
        let asked = RefCell::new(Vec::new());
        let exists = |folder: &str| {
            asked.borrow_mut().push(folder.to_owned());
            !missing.iter().any(|gone| gone == folder)
        };
        let gone = gone_kangentic_made_folders(folders.iter().copied(), exists);
        let still = still_gone(&folders, exists);
        case.assert_returns(&json!({ "gone": gone, "still": still, "asked": asked.take() }));
    });
}

/// Node sorts the names of a folder on macOS and Linux. The disk there has them in any order.
#[test]
fn lists_a_folder_in_the_order_of_its_names() {
    let disk = FakeDisk::default();
    for name in ["B", "a", "é"] {
        disk.put(&format!("/p/{name}/x"), "");
        disk.put(&format!("/new/.kangentic/worktrees/{name}/x"), "");
        disk.put(&format!("/home/.nvm/versions/node/{name}/x"), "");
        disk.put(&format!("/files/{name}"), "");
    }
    disk.list_backwards();
    let paths = |folder: &str| ["B", "a", "é"].map(|name| format!("{folder}/{name}"));
    assert_eq!(
        list_project_folders(&disk, LINUX, "/p").unwrap(),
        paths("/p")
    );
    let full_path = |entry: RankedEntry| entry.full_path;
    let options = MostRecentDirs::default();
    let folders = list_most_recent_dirs(&disk, LINUX, "/p", 9, options);
    assert_eq!(
        folders.into_iter().map(full_path).collect::<Vec<_>>(),
        paths("/p")
    );
    let files = list_most_recent_files(&disk, LINUX, "/files", |_| true, 9);
    assert_eq!(
        files.into_iter().map(full_path).collect::<Vec<_>>(),
        paths("/files")
    );
    let pairs = collect_relocation_pairs(&disk, LINUX, "/old", "/new", &[]);
    let moved: Vec<String> = pairs
        .into_iter()
        .skip(1)
        .map(|pair| pair.new_absolute)
        .collect();
    assert_eq!(moved, paths("/new/.kangentic/worktrees"));
    let fallbacks = standard_unix_fallback_paths(&disk, LINUX, "/home", "cli");
    let of_nvm = paths("/home/.nvm/versions/node").map(|version| format!("{version}/bin/cli"));
    assert_eq!(fallbacks[fallbacks.len() - 3..], of_nvm);
    // Windows lists by name itself, without regard to case.
    let on_windows = list_project_folders(&disk, WINDOWS, "/p").unwrap();
    assert!(on_windows[0].ends_with('é'));
}

#[test]
fn takes_a_folder_it_cannot_ask_about_for_there() {
    let disk = FakeDisk::default();
    assert!(!folder_exists(&disk, "/p"));
    disk.fail("stat", "/p", ErrorKind::PermissionDenied);
    assert!(folder_exists(&disk, "/p"));
}

#[test]
fn holds_a_file_until_the_last_session_ends() {
    for (fixture, platform) in [
        ("folder-holds-linux", LINUX),
        ("folder-holds-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let steps: Vec<Vec<Option<String>>> = case.argument(0);
            let holds = SharedFolderHolds::new(platform);
            let answer = |step: &Vec<Option<String>>| {
                let at = |index: usize| step.get(index).and_then(Option::as_deref);
                match step[0].as_deref() {
                    Some("retain") => {
                        holds.retain(at(1), at(2).unwrap());
                        Value::Null
                    }
                    Some("release") => json!(holds.release(at(1), at(2).unwrap())),
                    Some("holds") => json!(holds.holds(at(1).unwrap())),
                    _ => json!(holds.is_held(at(1).unwrap())),
                }
            };
            case.assert_returns(&steps.iter().map(answer).collect::<Vec<_>>());
        });
    }
    each_case("folder-key-win32", |case| {
        case.assert_returns(&shared_folder_key(&case.argument::<String>(0), WINDOWS));
    });
}

#[test]
fn lists_the_folders_of_projects() {
    each_case("project-folders", |case| {
        let disk = FakeDisk::of(case);
        let (root, relative): (String, String) = (case.argument(0), case.argument(1));
        let folders = list_project_folders(&disk, LINUX, &root);
        let holds = folders
            .as_ref()
            .map(|folders| no_folder_holds(&disk, LINUX, folders, &relative));
        case.assert_returns(&json!({ "folders": folders, "holds": holds }));
    });
}

/// The recorder's disk has no links.
#[test]
fn counts_a_link_that_may_lead_to_a_folder() {
    let disk = FakeDisk::default();
    disk.put("/real/x", "");
    disk.put("/file", "");
    disk.put("/s/a/x", "");
    for (link, target) in [
        ("/s/dir", "/real"),
        ("/s/file", "/file"),
        ("/s/gone", "/gone"),
    ] {
        disk.put_link(link, target);
    }
    disk.put_link("/s/locked", "/other");
    disk.fail("stat", "/s/locked", ErrorKind::PermissionDenied);
    let folders = list_project_folders(&disk, LINUX, "/s").unwrap();
    assert_eq!(folders, ["/s/a", "/s/dir", "/s/gone", "/s/locked"]);
    assert!(!no_folder_holds(&disk, LINUX, &folders, "x"));
    disk.fail("stat", "/s/a/y", ErrorKind::PermissionDenied);
    assert!(!no_folder_holds(&disk, LINUX, &folders, "y"));
    assert!(no_folder_holds(&disk, LINUX, &folders, "z"));
}

#[test]
fn pairs_each_old_path_with_its_new_one() {
    for (fixture, platform) in [
        ("relocation-pairs-linux", LINUX),
        ("relocation-pairs-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let (old, new): (String, String) = (case.argument(0), case.argument(1));
            let more: Vec<String> = case.argument(2);
            let disk = FakeDisk::of(case);
            case.assert_returns(&collect_relocation_pairs(
                &disk, platform, &old, &new, &more,
            ));
        });
    }
}

#[test]
fn moves_a_folder_or_what_is_in_it() {
    each_case("rename-or-merge", |case| {
        let disk = FakeDisk::of(case);
        let (source, target): (String, String) = (case.argument(0), case.argument(1));
        case.assert_result(&rename_or_merge_directory(&disk, LINUX, &source, &target));
        case.assert_files(&disk.files());
    });
    // The recorder's disk moves only files.
    let disk = FakeDisk::default();
    disk.put("/a/b/c", "1");
    rename_or_merge_directory(&disk, LINUX, "/a", "/new").unwrap();
    assert_eq!(disk.files().keys().collect::<Vec<_>>(), ["/new/b/c"]);
    assert!(!disk.exists("/a"));
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Rewrite {
    backup: Option<bool>,
    log_tag: Option<String>,
}

#[test]
fn replaces_a_file_and_keeps_the_old_one() {
    each_case("atomic-write", |case| {
        let disk = FakeDisk::of(case);
        let options: Rewrite = case.argument::<Option<Rewrite>>(2).unwrap_or_default();
        let default = RewriteOptions::default();
        let options = RewriteOptions {
            backup: options.backup.unwrap_or(default.backup),
            log_tag: options.log_tag.as_deref().unwrap_or(default.log_tag),
        };
        let (path, text): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&atomic_write_file_with_backup(&disk, &path, &text, options));
        case.assert_files(&disk.files());
    });
}

#[test]
fn leaves_a_file_it_cannot_replace_as_it_was() {
    let disk = FakeDisk::default();
    disk.put("/s/a.json", "before");
    disk.fail(
        "rename",
        "/s/a.json.kangentic-tmp",
        ErrorKind::PermissionDenied,
    );
    let options = RewriteOptions {
        backup: false,
        log_tag: "[X]",
    };
    let (is_written, lines) =
        logged(|| atomic_write_file_with_backup(&disk, "/s/a.json", "after", options));
    assert!(!is_written);
    assert_eq!(
        disk.files().into_iter().collect::<Vec<_>>(),
        [("/s/a.json".to_owned(), "before".to_owned())]
    );
    assert!(lines[0].starts_with("[X] Failed to write /s/a.json: "));
}

#[tokio::test]
async fn does_one_piece_of_work_at_a_time() {
    let lock = SerialLock::new();
    let order = RefCell::new(Vec::new());
    let work = |label: u8, turns: usize| {
        let order = &order;
        lock.run(async move {
            for _ in 0..turns {
                tokio::task::yield_now().await;
            }
            order.borrow_mut().push(label);
            if label == 2 { Err("boom") } else { Ok(label) }
        })
    };
    let answers = tokio::join!(biased; work(1, 9), work(2, 3), work(3, 0));
    assert_eq!(answers, (Ok(1), Err("boom"), Ok(3)));
    assert_eq!(order.take(), [1, 2, 3]);
}

#[test]
fn finds_the_git_folder() {
    each_case("git-folders", |case| {
        let disk = FakeDisk::of(case);
        case.assert_returns(&[
            resolve_git_dir(&disk, LINUX, "/p"),
            resolve_git_common_dir(&disk, LINUX, "/p"),
        ]);
    });
}

const MARKER: &str = "# kangentic: board files";
const PATTERNS: [&str; 2] = ["a/", "b/"];

#[test]
fn hides_files_from_git() {
    each_case("git-excludes-ensure", |case| {
        let disk = FakeDisk::of(case);
        ensure_local_git_excludes(&disk, LINUX, "/p", &PATTERNS);
        case.assert_files(&disk.files());
    });
    each_case("git-excludes-seed", |case| {
        let disk = FakeDisk::of(case);
        case.assert_result(&seed_local_git_excludes_once(
            &disk, LINUX, "/p", MARKER, &PATTERNS,
        ));
        case.assert_files(&disk.files());
    });
    each_case("git-excludes-remove", |case| {
        let disk = FakeDisk::of(case);
        case.assert_result(&remove_local_git_exclude_block(
            &disk, LINUX, "/p", MARKER, &PATTERNS,
        ));
        case.assert_files(&disk.files());
    });
}

/// All worktrees of a repository share one exclude file, and sessions start in them at the same moment.
#[test]
fn hides_files_from_git_once_when_sessions_start_together() {
    for round in 0..200 {
        let disk = FakeDisk::default();
        disk.put("/p/.git/HEAD", "x");
        disk.put("/p/.git/info/exclude", "mine\n");
        let together = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    together.wait();
                    ensure_local_git_excludes(&disk, LINUX, "/p", &PATTERNS);
                });
            }
        });
        let text = disk.files()["/p/.git/info/exclude"].clone();
        let lines: Vec<&str> = text.lines().collect();
        let [mine, marker, patterns @ ..] = lines.as_slice() else {
            panic!("round {round}: {text}")
        };
        assert!(marker.starts_with("# kangentic:"), "round {round}: {text}");
        assert_eq!((*mine, patterns), ("mine", &PATTERNS[..]), "round {round}");
    }
}

/// A file that is there and cannot be read is never taken for an empty one.
#[test]
fn leaves_an_exclude_file_it_cannot_read() {
    let disk = FakeDisk::default();
    disk.put("/p/.git/HEAD", "x");
    disk.put("/p/.git/info/exclude", "mine\n");
    disk.fail("read", "/p/.git/info/exclude", ErrorKind::PermissionDenied);
    let before = disk.files();
    let ((), lines) = logged(|| ensure_local_git_excludes(&disk, LINUX, "/p", &PATTERNS));
    assert!(lines[0].starts_with("[git-exclude] Failed to seed .git/info/exclude "));
    assert!(seed_local_git_excludes_once(&disk, LINUX, "/p", MARKER, &PATTERNS).is_err());
    assert!(remove_local_git_exclude_block(&disk, LINUX, "/p", MARKER, &PATTERNS).is_err());
    assert_eq!(disk.files(), before);
}

fn tracking_word(tracking: FileTracking) -> &'static str {
    match tracking {
        FileTracking::Tracked => "tracked",
        FileTracking::Untracked => "untracked",
        FileTracking::Unknown => "unknown",
    }
}

#[test]
fn asks_git_whether_it_tracks_a_file() {
    each_case("file-tracking", |case| {
        let disk = Arc::new(FakeDisk::of(case));
        let (outcome, cwd): (String, String) = (case.argument(1), case.argument(2));
        let (off_main, runs) = programs(LINUX, move |_| match outcome.as_str() {
            "tracked" => printed("kangentic.json\n"),
            how => failed(how),
        });
        let tracking = finish(read_file_tracking(
            &off_main,
            &disk,
            LINUX,
            &cwd,
            "kangentic.json",
        ));
        let asked = runs.asked(|file, args, request| {
            let options = &request.options;
            let timeout = options.timeout.unwrap().as_millis();
            json!([
                file,
                args,
                options.cwd,
                timeout as u64,
                options.windows_hide
            ])
        });
        case.assert_returns(&json!({ "tracking": tracking_word(tracking), "asked": asked }));
    });
}

#[test]
fn starts_from_the_right_settings_file() {
    each_case("settings-base-directory", |case| {
        let disk = FakeDisk::of(case);
        let (cwd, root): (String, String) = (case.argument(0), case.argument(1));
        let tracking = case
            .argument::<Option<String>>(2)
            .map(|word| match word.as_str() {
                "tracked" => FileTracking::Tracked,
                "untracked" => FileTracking::Untracked,
                _ => FileTracking::Unknown,
            });
        case.assert_returns(&settings_base_directory(
            &disk, LINUX, &cwd, &root, ".gemini", tracking,
        ));
    });
}

/// The case "carries the answer from the step that waits for git to the build that reads it" of the original's
/// `git-exclude.test.ts`.
#[test]
fn remembers_what_git_said_about_a_folder() {
    let disk = Arc::new(FakeDisk::default());
    let settings = "/w/.gemini/settings.json";
    disk.put(settings, "{}");
    let (off_main, runs) = programs(LINUX, |_| failed("untracked"));
    let ledger = SettingsTrackingLedger::new(off_main, disk.clone(), LINUX, ".gemini");
    assert_eq!(ledger.base_directory("/w", "/p"), "/w");
    finish(ledger.refresh("/w"));
    assert_eq!(ledger.base_directory("/w", "/p"), "/p");
    let asked = runs.asked(|_, args, _| json!(args[3]));
    assert_eq!(asked, [json!(".gemini/settings.json")]);
    // The file goes and comes back, and nobody has asked about the new one.
    disk.remove(settings);
    disk.put("/w/x", "");
    finish(ledger.refresh("/w"));
    disk.put(settings, "{}");
    assert_eq!(ledger.base_directory("/w", "/p"), "/w");
    assert_eq!(runs.count(), 1);
}

#[test]
fn knows_where_a_cli_may_be() {
    for (fixture, platform) in [
        ("unix-fallback-paths", LINUX),
        ("win32-fallback-paths", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let disk = FakeDisk::of(case);
            let program: String = case.argument(0);
            case.assert_returns(&standard_unix_fallback_paths(
                &disk,
                platform,
                "/home/dev",
                &program,
            ));
        });
    }
}

#[test]
fn says_what_the_disk_proves() {
    let word = |state| match state {
        FileState::Present => "present",
        FileState::Missing => "missing",
        FileState::Unknown => "unknown",
    };
    let evidence = |disk: &FakeDisk, path: &str| {
        json!([
            word(file_state_of(disk, path)),
            is_confirmed_missing(disk, path),
            path_store_evidence(disk, path, EntryKind::File),
            path_store_evidence(disk, path, EntryKind::Directory),
        ])
    };
    each_case("file-evidence", |case| {
        case.assert_returns(&evidence(&FakeDisk::of(case), &case.argument::<String>(0)));
    });
    let disk = FakeDisk::default();
    disk.fail("stat", "/s", ErrorKind::PermissionDenied);
    assert_eq!(
        evidence(&disk, "/s"),
        json!(["unknown", false, "unknown", "unknown"])
    );
}

#[test]
fn knows_a_path_of_this_computer() {
    for (fixture, platform) in [
        ("names-a-file-here-win32", WINDOWS),
        ("names-a-file-here-linux", LINUX),
    ] {
        each_case(fixture, |case| {
            case.assert_returns(&names_a_file_here(&case.argument::<String>(0), platform));
        });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    transcript_path: Option<String>,
    agent_session_id: Option<String>,
    cwd: Option<String>,
}

#[test]
fn finds_the_conversation_of_a_run() {
    each_case("run-transcript-path", |case| {
        let disk = Arc::new(FakeDisk::of(case));
        let (run, located): (Run, Option<String>) = (case.argument(0), case.argument(1));
        let input = RunTranscriptInput {
            transcript_path: run.transcript_path.as_deref(),
            agent_session_id: run.agent_session_id.as_deref(),
            cwd: run.cwd.as_deref(),
            place: None,
        };
        let asked = RefCell::new(Vec::new());
        let locate = |agent_session_id: &str, cwd: &str, place: Option<&_>| {
            assert!(place.is_none());
            asked
                .borrow_mut()
                .push(json!([agent_session_id, cwd, null]));
            async { located }
        };
        let answer = finish(resolve_run_transcript_path(&disk, LINUX, input, locate));
        case.assert_returns(&json!({ "answer": answer, "asked": asked.take() }));
    });
}

#[derive(Deserialize)]
struct Listed {
    names: Vec<String>,
    subpath: Option<String>,
}

#[test]
fn lists_the_last_changed_first() {
    let ranked = |entries: Vec<RankedEntry>| {
        let entry = |entry: RankedEntry| {
            let changed_at_ms = i64::try_from(entry.modified_ns / 1_000_000).unwrap();
            json!({ "fullPath": entry.full_path, "mtimeMs": changed_at_ms })
        };
        entries.into_iter().map(entry).collect::<Vec<_>>()
    };
    each_case("list-most-recent", |case| {
        let disk = FakeDisk::of(case);
        let (folder, count, listed): (String, usize, Listed) =
            (case.argument(0), case.argument(1), case.argument(2));
        let options = MostRecentDirs {
            mtime_subpath: listed.subpath.as_deref(),
            require_mtime_subpath: listed.names.iter().any(|name| name == "required"),
        };
        let folders = list_most_recent_dirs(&disk, Platform::MacOs, &folder, count, options);
        let is_wanted = |name: &str| name.ends_with(".jsonl");
        let files = list_most_recent_files(&disk, Platform::MacOs, &folder, is_wanted, count);
        case.assert_returns(&json!({ "folders": ranked(folders), "files": ranked(files) }));
    });
    // The recorder's files all have one time.
    let disk = FakeDisk::default();
    for (name, changed_at_ms) in [("a", 1), ("b", 3), ("c", 2)] {
        disk.put_at(&format!("/s/{name}"), "", changed_at_ms, 1);
    }
    let files = list_most_recent_files(&disk, LINUX, "/s", |_| true, 2);
    let paths: Vec<_> = files.iter().map(|file| file.full_path.as_str()).collect();
    assert_eq!(paths, ["/s/b", "/s/c"]);
}

#[test]
fn names_the_fields_of_an_answer() {
    each_case("unreadable-usage-keys", |case| {
        case.assert_returns(&unreadable_usage_keys_of(&case.argument::<JsonRecord>(0)));
    });
}

#[test]
fn says_how_old_a_usage_read_is() {
    each_case("usage-cache-age", |case| {
        let age = case.argument::<Option<f64>>(0).unwrap_or(f64::INFINITY);
        case.assert_returns(&usage_cache_age_of(age));
    });
}

#[test]
fn says_why_an_account_gave_no_answer() {
    use EmptyUsageReadReason::*;
    let reasons = [
        RunFailed,
        StateUnreadable,
        StateNotRecord,
        NoCache,
        CacheStale,
        CliTooOld,
        NoWindows,
        NoAnswer,
    ];
    let identity = [
        IdentityReadReason::RunFailed,
        IdentityReadReason::Unreadable,
    ]
    .map(|reason| IdentityReadError::new(reason).to_string());
    let unreadable = UnreadableUsageError {
        keys: "a,b".to_owned(),
    };
    assert_constant(
        "account-errors",
        &json!({
            "unreadable": unreadable.to_string(),
            "empty": reasons.map(|reason| EmptyUsageReadError::new(reason).to_string()),
            "identity": identity,
            "plan": PlanCheckError::default().to_string(),
        }),
    );
}

fn folder_accounts(conversations_stay_on_account: bool) -> AgentAccountSupport {
    AgentAccountSupport::Folder(Box::new(FolderAccountSupport {
        base: AccountSupportBase::default(),
        account_env: Arc::new(|_, _| indexmap::IndexMap::new()),
        home_env_vars: Vec::new(),
        default_home: Arc::new(String::new),
        builtin_home: None,
        account_data_subfolder: None,
        login_args: Vec::new(),
        login_email_args: None,
        read_home_identity: None,
        login_files: None,
        login_is_interactive: false,
        home_logins_kept_apart: false,
        shared_entries: Vec::new(),
        carry_conversation: None,
        conversations_stay_on_account,
        unproven: false,
        is_conversation_refusal: None,
        identify: Arc::new(|_, _| {
            Box::pin(async { Err(IdentityReadError::new(IdentityReadReason::Unreadable).into()) })
        }),
        read_idle_usage: None,
        check_plan: None,
    }))
}

#[test]
fn knows_whether_a_session_can_change_its_account() {
    each_case("sessions-can-move", |case| {
        let kind = case.argument::<Option<String>>(0);
        let support = kind.map(|kind| match kind.as_str() {
            "folder" => folder_accounts(case.argument(1)),
            _ => AgentAccountSupport::KeyFile(KeyFileAccountSupport::default()),
        });
        case.assert_returns(&sessions_can_move(support.as_ref()));
    });
}
