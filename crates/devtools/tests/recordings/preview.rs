use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kangentic_devtools::preview::instances::{
    LocalPreviewServers, PreviewLockfileStatus, PreviewServers, Previews, ProjectWorktrees,
};
use kangentic_devtools::preview::lockfile::{PreviewLockfile, WriteLockfile};
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::fakes::{Living, lockfiles, memory};
use crate::load;

#[test]
fn reads_and_removes_a_lockfile() {
    for case in load("read-lockfile") {
        let lockfiles = lockfiles(&memory(case.files()), Arc::default(), 0);
        case.assert_returns(&lockfiles.read(&case.argument::<String>(0)));
    }
    for case in load("remove-lockfile") {
        let files = memory(case.files());
        lockfiles(&files, Arc::default(), 0).remove(&case.argument::<String>(0));
        case.assert_files(&files.left());
    }
}

/// The cases of `tests/unit/devtools-lockfile.test.ts` that write one.
#[test]
fn writes_a_lockfile_and_empties_the_screenshots() {
    let files = memory(&BTreeMap::from([
        (
            "/repo/.kangentic/devtools-shots/old.png".to_owned(),
            "png".to_owned(),
        ),
        (
            "/repo/.kangentic/preview.lock".to_owned(),
            "an earlier one".to_owned(),
        ),
    ]));
    let lockfiles = lockfiles(&files, Arc::default(), 1_793_882_096_789);
    lockfiles.write(WriteLockfile {
        project_root: "/repo",
        port: 51234,
        worktree_path: "/repo",
        project_id: "proj-uuid-1",
        pid: 4242,
        kangentic_version: "9.9.9",
    });
    let text = "{\n  \"pid\": 4242,\n  \"port\": 51234,\n  \"worktreePath\": \"/repo\",\n  \"projectRoot\": \"/repo\",\n  \"projectId\": \"proj-uuid-1\",\n  \"startedAt\": \"2026-11-05T12:34:56.789Z\",\n  \"kangenticVersion\": \"9.9.9\"\n}";
    let left = files.left();
    assert_eq!(
        left.get("/repo/.kangentic/preview.lock").map(String::as_str),
        Some(text)
    );
    assert_eq!(left.len(), 1);
    assert_eq!(lockfiles.read("/repo").unwrap().project_id, "proj-uuid-1");
}

fn lockfile(root: &str, pid: f64, port: u16) -> PreviewLockfile {
    PreviewLockfile {
        pid: Number::new(pid),
        port: Number::new(port.into()),
        worktree_path: root.to_owned(),
        project_root: root.to_owned(),
        project_id: "project-1".to_owned(),
        started_at: "2026-11-05T00:00:00.000Z".to_owned(),
        kangentic_version: "1.0.0".to_owned(),
    }
}

#[test]
fn asks_whether_the_process_of_a_lockfile_lives() {
    let processes = Arc::new(Living {
        own: vec![10],
        of_others: vec![20],
        ..Living::default()
    });
    let lockfiles = lockfiles(&memory(&BTreeMap::new()), Arc::clone(&processes), 0);
    let is_alive = |pid| lockfiles.is_alive(&lockfile("/repo", pid, 1));
    assert!(is_alive(10.0));
    assert!(is_alive(20.0));
    assert!(!is_alive(2_147_483_646.0));
    // None of these is ever asked about.
    for pid in [0.0, -10.0, 10.5, 2_147_483_648.0, 4_294_967_306.0] {
        assert!(!is_alive(pid), "{pid}");
    }
    assert_eq!(*processes.asked.lock().unwrap(), [10, 20, 2_147_483_646]);
}

/// Servers that answer on these ports, and what they were asked.
#[derive(Default)]
struct Answering {
    ports: Vec<u16>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl PreviewServers for Answering {
    async fn answers(&self, port: &str) -> bool {
        self.asked.lock().unwrap().push(port.to_owned());
        self.ports.iter().any(|known| known.to_string() == port)
    }

    async fn info(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}

/// `/project` with a preview in its root and in some of its tasks.
fn previews(found: &[(&str, f64, u16)]) -> (Previews, Arc<Answering>) {
    let files = found.iter().map(|(root, pid, port)| {
        let text = serde_json::to_string(&lockfile(root, *pid, *port)).unwrap();
        (format!("{root}/.kangentic/preview.lock"), text)
    });
    let mut files: BTreeMap<String, String> = files.collect();
    files.insert(
        "/project/.kangentic/worktrees/no-preview/a.txt".to_owned(),
        String::new(),
    );
    files.insert("/project/.kangentic/worktrees/a-file".to_owned(), String::new());
    let processes = Arc::new(Living {
        own: vec![10],
        ..Living::default()
    });
    let servers = Arc::new(Answering {
        ports: vec![5000],
        ..Answering::default()
    });
    let lockfiles = lockfiles(&memory(&files), processes, 0);
    let asked = Arc::clone(&servers);
    (Previews { lockfiles, servers }, asked)
}

/// The cases of `tests/unit/preview-instance-discovery.test.ts` about `findRespondingPreviews`.
#[tokio::test]
async fn finds_the_previews_of_a_project_that_answer() {
    let roots = async |found: &[(&str, f64, u16)]| {
        let (previews, servers) = previews(found);
        let responding = previews.responding("/project").await;
        let roots: Vec<String> = responding
            .into_iter()
            .map(|lockfile| lockfile.project_root)
            .collect();
        (roots, servers.asked.lock().unwrap().len())
    };
    let task = "/project/.kangentic/worktrees/task-a";
    assert_eq!(
        roots(&[("/project", 10.0, 5000)]).await,
        (vec!["/project".to_owned()], 1)
    );
    let both = roots(&[(task, 10.0, 5000), ("/project", 10.0, 5000)]).await;
    assert_eq!(both, (vec!["/project".to_owned(), task.to_owned()], 2));
    // A process that is gone is not asked, and a port that is silent does not count.
    assert_eq!(
        roots(&[("/project", 11.0, 5000), (task, 10.0, 5001)]).await,
        (vec![], 1)
    );
    assert_eq!(roots(&[]).await, (vec![], 0));
    let (previews, _) = previews(&[]);
    assert!(previews.responding("/nowhere").await.is_empty());
}

#[tokio::test]
async fn lists_every_worktree_with_what_its_lockfile_says() {
    let worktree = |path: &str| {
        serde_json::from_value(json!({
            "path": path, "location": "local", "branch": "main", "baseRef": null, "dirty": false,
            "commitsAhead": null, "commitsBehind": null, "lastCommitTs": null, "isMainCheckout": true,
        }))
        .unwrap()
    };
    let (previews, _) = previews(&[("/project", 10.0, 5000), ("/dead", 11.0, 5000)]);
    let records = previews
        .all(vec![ProjectWorktrees {
            project_id: "project-1".to_owned(),
            project_name: "One".to_owned(),
            worktrees: ["/project", "/dead", "/none"].map(worktree).to_vec(),
        }])
        .await;
    let statuses: Vec<_> = records.iter().map(|record| record.lockfile_status).collect();
    assert_eq!(
        statuses,
        [
            PreviewLockfileStatus::Responding,
            PreviewLockfileStatus::Stale,
            PreviewLockfileStatus::Absent
        ]
    );
    let record = serde_json::to_value(&records[2]).unwrap();
    let keys: Vec<&String> = record.as_object().unwrap().keys().collect();
    assert_eq!(keys[0], "path");
    assert_eq!(
        keys[keys.len() - 4..],
        ["projectId", "projectName", "lockfile", "lockfileStatus"]
    );
    assert_eq!(
        (&record["lockfile"], &record["lockfileStatus"]),
        (&Value::Null, &json!("absent"))
    );
}

/// A server on this computer that gives every request `answer`, or takes it and stays silent.
/// It only listens on a free port of this computer.
async fn serve(answer: Option<&'static str>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut request = [0; 1024];
                let read = stream.read(&mut request).await.unwrap();
                assert!(request[..read].starts_with(b"GET /info HTTP/1.1\r\n"));
                match answer {
                    Some(answer) => stream.write_all(answer.as_bytes()).await.unwrap(),
                    None => tokio::time::sleep(Duration::from_secs(60)).await,
                }
            });
        }
    });
    port
}

#[tokio::test]
async fn asks_a_real_server_for_its_info() {
    let ok = serve(Some("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{\"pid\":7}")).await;
    let no_json = serve(Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi")).await;
    let missing = serve(Some("HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}")).await;
    let silent = serve(None).await;
    let (mut previews, _) = previews(&[]);
    let servers = Arc::new(LocalPreviewServers::new().unwrap());
    previews.servers = Arc::clone(&servers) as Arc<dyn PreviewServers>;

    assert_eq!(previews.info(ok).await, Some(json!({ "pid": 7 })));
    assert_eq!(previews.info(no_json).await, None);
    assert_eq!(previews.info(missing).await, None);
    assert!(servers.answers(&no_json.to_string()).await);
    assert!(!servers.answers(&missing.to_string()).await);
    let started = Instant::now();
    assert!(!servers.answers(&silent.to_string()).await);
    assert!(started.elapsed() < Duration::from_secs(10));
}
