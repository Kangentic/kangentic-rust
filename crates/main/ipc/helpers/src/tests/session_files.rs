//! `tests/unit/session-file-delivery.test.ts` and `tests/unit/session-file-delivery-batch.test.ts` of the original.
//! The host is a fake, and the files are in a temp folder.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_remote_hosts::error::{HostError, Result as HostResult};
use kangentic_remote_hosts::host_transfer::{HostAccess, HostCommandAccess, ProjectHosts};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, PathPresence, RemoveFilesResult,
};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::ProjectRemote;
use serde_json::{from_value, json};
use tempfile::TempDir;

use super::bench::Bench;
use super::small::RecordedRules;
use super::world::FakeApp;
use crate::session_file_delivery::{
    SessionFile, SessionFileContent, SessionFileOutcome, SessionFileTarget, SessionFiles,
};

const SESSION: &str = "0a1b2c3d-0000-4000-8000-000000000001";

/// Holds every file that is asked about in the size it has here, except the refused one.
struct FakeHost {
    root: PathBuf,
    refused: Option<&'static str>,
    questions: Mutex<Vec<Vec<String>>>,
    removed: Mutex<Vec<String>>,
    /// The connection was given up.
    gone: AtomicBool,
}

impl HostCommandAccess for FakeHost {
    fn run_command(&self, request: HostCommandRequest) -> Later<HostResult<HostCommandResult>> {
        let asks_sizes = request.args[1].contains("KG:size");
        let paths = request.args[3..].to_vec();
        let answer = asks_sizes.then(|| {
            let sizes = paths.iter().enumerate().map(|(index, path)| {
                let here = self.root.join(path.strip_prefix("/srv/app/").unwrap());
                let size = match self.refused {
                    Some(refused) if path.ends_with(refused) => "-".to_owned(),
                    _ => fs::metadata(here).unwrap().len().to_string(),
                };
                format!("KG:size:{}:{size}\n", index + 1)
            });
            HostCommandResult {
                code: Some(0),
                stdout: sizes.collect(),
                stderr: String::new(),
                timed_out: false,
                error: None,
            }
        });
        if asks_sizes {
            self.questions.lock().unwrap().push(paths);
        }
        Box::pin(async { answer.ok_or_else(|| HostError::new("The host is not connected.")) })
    }
}

impl HostAccess for FakeHost {
    fn host_id(&self) -> &str {
        "host-1"
    }

    fn path_presence(&self, _: Vec<String>) -> Later<HostResult<Vec<PathPresence>>> {
        unreachable!()
    }

    fn remove_files(&self, paths: Vec<String>) -> Later<HostResult<RemoveFilesResult>> {
        self.removed.lock().unwrap().extend(paths);
        Box::pin(async { Err(HostError::new("The host is busy.")) })
    }

    fn listening_ports(&self) -> Later<HostResult<Vec<u16>>> {
        unreachable!()
    }
}

struct Rig {
    folder: TempDir,
    host: Arc<FakeHost>,
    files: SessionFiles,
}

impl Rig {
    /// `is_remote` says whether the project is on the host.
    fn new(is_remote: bool, refused: Option<&'static str>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap().to_owned();
        let host = Arc::new(FakeHost {
            root: folder.path().to_owned(),
            refused,
            questions: Mutex::default(),
            removed: Mutex::default(),
            gone: AtomicBool::default(),
        });
        let context = json!({ "projectId": "p", "commandCwd": root, "shell": "/bin/bash" });
        let lost = json!({ "projectId": "removed", "commandCwd": root, "shell": "/bin/bash" });
        let context = json!({ "$by": { SESSION: context, "lost": lost } });
        let world = json!({ "projects": [{ "id": "p", "path": root }], "answers": { "path-context": context } });
        let bench = Bench::new();
        let app = FakeApp::new(&bench, from_value(world).unwrap());
        let reached = host.clone();
        let files = SessionFiles {
            hosts: ProjectHosts {
                platform: Platform::current(),
                remote_of_project: Arc::new(move |_| {
                    Ok(is_remote.then(|| ProjectRemote {
                        host_id: "host-1".to_owned(),
                        path: "/srv/app".to_owned(),
                    }))
                }),
                access: Arc::new(move |_| {
                    if reached.gone.load(Ordering::Relaxed) {
                        None
                    } else {
                        Some(reached.clone())
                    }
                }),
            },
            disk: Arc::new(SystemFiles),
            rules: Rc::new(RecordedRules),
            sessions: app.clone(),
            projects: app,
            timers: bench.timers.clone(),
        };
        Self {
            folder,
            host,
            files,
        }
    }

    fn write(&self, name: &str, contents: &str) -> String {
        let path = self.folder.path().join(name);
        fs::write(&path, contents).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn captures(&self) -> Vec<String> {
        let folder = [".kangentic", "sessions", SESSION, "captures"];
        let folder = folder
            .iter()
            .fold(self.folder.path().to_owned(), |path, name| path.join(name));
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn target(&self) -> SessionFileTarget {
        let root = self.folder.path().to_str().unwrap();
        SessionFileTarget {
            project_path: root.to_owned(),
            session_id: SESSION.to_owned(),
            agent_folder: root.to_owned(),
        }
    }

    async fn refusal(&self, path: &str) -> String {
        let refused = self.files.copy_to_host(SESSION, path).await.unwrap_err();
        assert!(refused.is::<RefusalError>());
        refused.to_string()
    }
}

fn named(name: &str) -> SessionFile {
    SessionFile {
        name: name.to_owned(),
        content: SessionFileContent::Bytes(name.into()),
    }
}

#[tokio::test]
async fn copies_a_dropped_file_to_the_host_of_a_remote_session() {
    let rig = Rig::new(true, None);
    let dropped = rig.write("shot one.png", "png-bytes");
    let file = rig
        .files
        .copy_to_host(SESSION, &dropped)
        .await
        .unwrap()
        .unwrap();
    let name = "1798016887654-shot one.png";
    assert_eq!(rig.captures(), [name]);
    let folder = format!("/srv/app/.kangentic/sessions/{SESSION}/captures");
    assert_eq!(file.path, format!("{folder}/{name}"));
    assert_eq!(file.shell_name, "/bin/bash");
}

#[tokio::test]
async fn copies_nothing_for_a_session_that_is_not_on_a_host() {
    let here = Rig::new(false, None);
    let dropped = here.write("shot.png", "png");
    assert_eq!(
        here.files.copy_to_host(SESSION, &dropped).await.unwrap(),
        None
    );
    let remote = Rig::new(true, None);
    let dropped = remote.write("shot.png", "png");
    assert_eq!(
        remote.files.copy_to_host("gone", &dropped).await.unwrap(),
        None
    );
    assert_eq!(
        remote
            .files
            .copy_to_host(SESSION, "shot.png")
            .await
            .unwrap(),
        None
    );
    assert!(here.captures().is_empty() && remote.captures().is_empty());
}

#[tokio::test]
async fn refuses_with_the_reason_of_the_host_and_leaves_no_copy() {
    let rig = Rig::new(true, Some("shot.png"));
    let dropped = rig.write("shot.png", "png");
    let reason = rig.refusal(&dropped).await;
    assert!(reason.ends_with("The host is not connected."), "{reason}");
    assert!(rig.captures().is_empty());
}

#[tokio::test]
async fn refuses_a_file_that_is_too_large_or_is_none() {
    let rig = Rig::new(true, None);
    let dropped = rig.write("large.png", "");
    // Only its size is read before the refusal, so no byte is written.
    let large = fs::File::options().write(true).open(&dropped).unwrap();
    large.set_len(50 * 1024 * 1024 + 1).unwrap();
    assert_eq!(rig.refusal(&dropped).await, "The file is over 50 MB.");
    let folder = rig.folder.path().to_str().unwrap();
    assert_eq!(
        rig.refusal(folder).await,
        "Only files can be copied to the host."
    );
    let gone = format!("{dropped}.gone");
    assert_eq!(rig.refusal(&gone).await, "The file could not be read.");
    assert!(rig.captures().is_empty());
}

#[tokio::test]
async fn several_files_share_one_copy_to_the_host() {
    let rig = Rig::new(true, None);
    let files = ["one.png", "two.png", "three.png"].map(named).to_vec();
    let outcomes = rig.files.deliver(&rig.target(), files).await.unwrap();
    assert_eq!(rig.host.questions.lock().unwrap().len(), 1);
    let names: Vec<_> = rig.host.questions.lock().unwrap()[0]
        .iter()
        .map(|path| path.rsplit('/').next().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["one.png", "two.png", "three.png"]);
    let mut removed = Vec::new();
    for outcome in outcomes {
        let SessionFileOutcome::Delivered { agent_path, remove } = outcome else {
            panic!("it is not on the host");
        };
        // The host fails to remove it, which nobody hears of.
        remove.remove().await;
        removed.push(agent_path);
    }
    assert!(rig.captures().is_empty());
    assert_eq!(*rig.host.removed.lock().unwrap(), removed);
}

#[tokio::test]
async fn keeps_the_files_the_host_took() {
    let rig = Rig::new(true, Some("two.png"));
    let files = ["one.png", "two.png"].map(named).to_vec();
    let outcomes = rig.files.deliver(&rig.target(), files).await.unwrap();
    assert!(matches!(
        outcomes[..],
        [
            SessionFileOutcome::Delivered { .. },
            SessionFileOutcome::NotOnHost { .. }
        ]
    ));
    assert_eq!(rig.captures(), ["one.png"]);
}

#[tokio::test]
async fn names_a_file_on_this_computer_from_the_folder_of_the_agent() {
    let rig = Rig::new(false, None);
    assert!(
        rig.files
            .deliver(&rig.target(), Vec::new())
            .await
            .unwrap()
            .is_empty()
    );
    let mut outcomes = rig
        .files
        .deliver(&rig.target(), vec![named("one.png")])
        .await
        .unwrap();
    let Some(SessionFileOutcome::Delivered { agent_path, remove }) = outcomes.pop() else {
        panic!("it was not delivered");
    };
    let expected = format!(".kangentic/sessions/{SESSION}/captures/one.png");
    assert_eq!(agent_path, expected);
    assert_eq!(rig.captures(), ["one.png"]);
    remove.remove().await;
    assert!(rig.captures().is_empty());
}

#[tokio::test]
async fn removes_every_file_when_one_cannot_be_written() {
    let rig = Rig::new(false, None);
    let mut files = ["one.png", "two.png"].map(named).to_vec();
    files.push(SessionFile {
        name: "three.png".to_owned(),
        content: SessionFileContent::CopyOf(format!("{}/gone.png", rig.target().project_path)),
    });
    let failed = rig.files.deliver(&rig.target(), files).await.unwrap_err();
    assert!(failed.is::<std::io::Error>());
    assert!(rig.captures().is_empty());
    assert!(rig.host.questions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn copies_nothing_for_a_session_whose_project_is_gone() {
    let rig = Rig::new(true, None);
    let dropped = rig.write("shot.png", "png");
    assert_eq!(
        rig.files.copy_to_host("lost", &dropped).await.unwrap(),
        None
    );
    assert!(rig.captures().is_empty());
}

/// The id of a session becomes a folder's name, so one that is no id writes nothing anywhere.
#[tokio::test]
async fn writes_no_file_for_a_session_id_that_is_no_id() {
    let rig = Rig::new(false, None);
    let mut target = rig.target();
    target.session_id = "../..".to_owned();
    let delivered = rig.files.deliver(&target, vec![named("one.png")]).await;
    assert!(delivered.is_err());
    assert!(fs::read_dir(rig.folder.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn removes_the_copy_here_when_the_host_is_no_longer_reached() {
    let rig = Rig::new(true, None);
    let files = vec![named("one.png")];
    let mut outcomes = rig.files.deliver(&rig.target(), files).await.unwrap();
    let Some(SessionFileOutcome::Delivered { remove, .. }) = outcomes.pop() else {
        panic!("it is not on the host");
    };
    assert_eq!(rig.captures(), ["one.png"]);
    rig.host.gone.store(true, Ordering::Relaxed);
    remove.remove().await;
    assert!(rig.captures().is_empty());
    assert!(rig.host.removed.lock().unwrap().is_empty());
}
