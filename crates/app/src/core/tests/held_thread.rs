//! What the core answers never waits for the disk on the core's own thread, nor for a thread that waits for the disk.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use kangentic_app_config::disk::{Disk, DiskError, FileStamp, LocalDisk};
use kangentic_app_core::files::{JsonDisk, LocalJsonDisk};

use super::*;
use crate::core::desk::Disks;
use crate::core::folder_check;
use crate::core::stretches::seen;

/// How long the slow disk takes for one call on another thread.
const SLOW: Duration = Duration::from_millis(400);
/// A wait for one such call is longer, and a computer that is busy with other work hardly ever holds a turn up for as
/// long.
const STANDS_STILL: Duration = Duration::from_millis(300);

/// The real disk. While it is slow, it takes its time on every other thread and writes down who calls it on the core's.
#[derive(Default)]
struct SlowDisk {
    is_slow: AtomicBool,
    asked_by_the_core: Mutex<Vec<String>>,
}

impl SlowDisk {
    fn asked(&self, what: &str, path: &Path) {
        if !self.is_slow.load(Ordering::Relaxed) {
            return;
        }
        if thread::current().name() != Some("desk") {
            thread::sleep(SLOW);
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut asked = self.asked_by_the_core.lock().unwrap();
        asked.push(format!("{what} {name}"));
    }
}

struct Files(Arc<SlowDisk>);

impl Disk for Files {
    fn exists(&self, path: &Path) -> bool {
        self.0.asked("exists", path);
        LocalDisk.exists(path)
    }
    fn is_link(&self, path: &Path) -> bool {
        self.0.asked("is_link", path);
        LocalDisk.is_link(path)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.0.asked("create_folder", path);
        LocalDisk.create_folder(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.asked("read", path);
        LocalDisk.read(path)
    }
    fn write(&self, path: &Path, content: &[u8]) -> std::result::Result<(), DiskError> {
        self.0.asked("write", path);
        LocalDisk.write(path, content)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.0.asked("rename", to);
        LocalDisk.rename(from, to)
    }
    fn stamp(&self, path: &Path) -> io::Result<FileStamp> {
        self.0.asked("stamp", path);
        LocalDisk.stamp(path)
    }
}

impl JsonDisk for Files {
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.0.asked("create_folder", path);
        LocalJsonDisk.create_folder(path)
    }
    fn write(&self, path: &Path, content: &[u8], mode: Option<u32>) -> std::result::Result<(), DiskError> {
        self.0.asked("write", path);
        LocalJsonDisk.write(path, content, mode)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.0.asked("rename", to);
        LocalJsonDisk.rename(from, to)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        self.0.asked("remove", path);
        LocalJsonDisk.remove(path)
    }
    fn wait(&self, time: Duration) {
        LocalJsonDisk.wait(time);
    }
}

/// The core over a slow disk, and what held its thread.
struct Watched {
    desktop: Desktop,
    disk: Arc<SlowDisk>,
    held: Vec<String>,
}

impl Watched {
    fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let disk = Arc::<SlowDisk>::default();
        let disks = Disks {
            files: Arc::new(Files(Arc::clone(&disk))),
            json: Arc::new(Files(Arc::clone(&disk))),
        };
        let records = Records::new(&guard, Handle::current());
        let desk = DeskThread::start_on(&guard, Handle::current(), &records, disks).unwrap();
        start_services(&desk);
        Self {
            desktop: Desktop {
                guard,
                desk,
                _folder: folder,
            },
            disk,
            held: Vec::new(),
        }
    }

    /// Lets the core come to rest, and begins to watch.
    async fn slow_from_now(&self) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.disk.is_slow.store(true, Ordering::Relaxed);
        let _ = self.desktop.desk.ask(|_| Ok(seen::take())).await.unwrap();
    }

    /// Asks one message, and one more beside it, which has to get its answer all the same.
    async fn ask<R: Request>(&mut self, fields: Value) -> R::Answer {
        let answer = self.desktop.send::<R>(fields).await;
        self.look(R::NAME).await;
        answer.unwrap_or_else(|failure| panic!("{}: {failure:?}", R::NAME))
    }

    /// Asks for the board again and again for a while.
    async fn beside(&mut self, project_id: &str, name: &str) {
        let until = tokio::time::Instant::now() + Duration::from_secs(4);
        while tokio::time::Instant::now() < until {
            let asked = json!({ "projectId": project_id });
            self.desktop.send::<swimlanes::List>(asked.clone()).await.unwrap();
            self.desktop.send::<config::Get>(asked.clone()).await.unwrap();
            self.desktop
                .send::<board_config::GetLastWarnings>(asked)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.look(name).await;
    }

    async fn look(&mut self, name: &str) {
        let (part, took) = self.desktop.desk.ask(|_| Ok(seen::take())).await.unwrap();
        let asked = std::mem::take(&mut *self.disk.asked_by_the_core.lock().unwrap());
        if !asked.is_empty() {
            self.held.push(format!("{name}: {}", asked.join(", ")));
        }
        if took >= STANDS_STILL {
            self.held.push(format!("{name}: {part} stood still for {took:?}"));
        }
    }
}

// runs-here: the core is a thread of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn the_folder_of_a_message_is_looked_at_before_its_turn() {
    let mut core = Watched::start();
    let current = core.desktop.send::<project_messages::GetCurrent>(json!({})).await;
    let project = current.unwrap().unwrap();
    let task = core.desktop.create("one", "To Do").await;
    let (id, path) = (project.id.as_str(), project.path.as_str());
    tokio::time::sleep(Duration::from_secs(1)).await;
    // The core learns by the first message of a name whether it works in a project.
    let mut asked = Vec::new();
    for _ in 0..2 {
        let _ = core.desktop.desk.ask(|_| Ok(folder_check::seen::take())).await;
        core.ask::<swimlanes::List>(json!({ "projectId": id })).await;
        core.ask::<task_messages::List>(json!({ "swimlaneId": null }))
            .await;
        core.ask::<attachments::List>(json!({ "taskId": task.id })).await;
        core.ask::<board_config::GetPrompts>(json!({ "projectPath": path }))
            .await;
        core.ask::<project_messages::Open>(json!({ "id": id })).await;
        let seen = core.desktop.desk.ask(|_| Ok(folder_check::seen::take())).await;
        asked.push(seen.unwrap());
    }
    assert!(!asked[0].is_empty(), "the check is still made");
    assert!(asked[1].is_empty(), "{:?}", asked[1]);
}

// runs-here: the core is a thread of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn no_answer_waits_for_the_disk_on_the_cores_thread() {
    let mut core = Watched::start();
    let current = core.desktop.send::<project_messages::GetCurrent>(json!({})).await;
    let project = current.unwrap().unwrap();
    let task = core.desktop.create("one", "To Do").await;
    let columns = core.desktop.columns().await;
    let (id, path) = (project.id.as_str(), project.path.as_str());
    core.slow_from_now().await;

    core.ask::<config::Get>(json!({ "projectId": id })).await;
    core.ask::<config::GetGlobal>(json!({})).await;
    core.ask::<config::Set>(json!({ "config": { "theme": "light" } }))
        .await;
    core.ask::<config::Get>(json!({ "projectId": null })).await;
    core.ask::<config::GetProjectOverrides>(json!({})).await;
    core.ask::<config::SetProjectOverrides>(json!({ "overrides": { "theme": "moon" } }))
        .await;
    core.ask::<config::GetProjectOverridesByPath>(json!({ "projectPath": path }))
        .await;
    core.ask::<config::SetProjectOverridesByPath>(
        json!({ "projectPath": path, "overrides": { "theme": "night" } }),
    )
    .await;
    core.ask::<config::SyncDefaultToProjects>(json!({ "partial": { "theme": "light" } }))
        .await;

    core.ask::<board_config::Exists>(json!({})).await;
    core.ask::<board_config::GetLastWarnings>(json!({ "projectId": id }))
        .await;
    core.ask::<board_config::GetBoardProfiles>(json!({ "projectId": id }))
        .await;
    core.ask::<board_config::SetBoardProfiles>(json!({ "profiles": [], "projectId": id }))
        .await;
    core.ask::<board_config::GetShortcuts>(json!({})).await;
    core.ask::<board_config::SetShortcuts>(json!({ "actions": [], "target": "team" }))
        .await;
    core.ask::<board_config::GetPrompts>(json!({ "projectPath": path }))
        .await;
    core.ask::<board_config::SetDefaultBaseBranch>(json!({ "branch": "main" }))
        .await;
    core.ask::<board_config::SetStopScript>(json!({ "projectId": id, "script": "echo" }))
        .await;
    core.ask::<board_config::Export>(json!({})).await;
    core.ask::<board_config::Apply>(json!({ "projectId": id })).await;

    core.ask::<project_messages::List>(json!({})).await;
    core.ask::<project_messages::GetCurrent>(json!({})).await;
    core.ask::<project_messages::PausedTasks>(json!({})).await;
    core.ask::<project_messages::Rename>(json!({ "id": id, "name": "Renamed" }))
        .await;
    core.ask::<swimlanes::List>(json!({ "projectId": id })).await;
    core.ask::<automations::List>(json!({ "projectId": id })).await;
    core.ask::<task_messages::List>(json!({ "swimlaneId": null }))
        .await;
    core.ask::<task_messages::ListArchived>(json!({})).await;
    let input = json!({ "title": "two", "description": "", "swimlane_id": columns[0].id });
    core.ask::<task_messages::Create>(json!({ "input": input, "projectId": id }))
        .await;
    let input = json!({ "id": task.id, "title": "renamed" });
    core.ask::<task_messages::Update>(json!({ "input": input, "projectId": id }))
        .await;
    let input = json!({ "taskId": task.id, "targetSwimlaneId": columns[0].id, "targetPosition": 1 });
    core.ask::<task_messages::Move>(json!({ "input": input, "projectId": id }))
        .await;
    core.ask::<attachments::List>(json!({ "taskId": task.id })).await;
    // What a change of the board starts by itself, such as the write to the board's file. One message after the other is
    // asked beside it, so that a lock that is held for as long as the disk takes shows too.
    core.beside(id, "what runs by itself").await;
    // Whoever saves waits for the disk. Nobody else does.
    let saved = json!({ "projectId": id, "script": "echo later" });
    let saving = tokio::spawn(
        core.desktop
            .desk
            .tell(message::<board_config::SetStopScript>(saved)),
    );
    core.beside(id, "a save of a board's file").await;
    saving.await.unwrap().unwrap();
    core.ask::<project_messages::Open>(json!({ "id": id })).await;
    core.beside(id, "what an opened project starts").await;

    core.disk.is_slow.store(false, Ordering::Relaxed);
    assert!(core.held.is_empty(), "\n{}\n", core.held.join("\n"));
}
