//! Which branch the index reads, and what git says of it: the cases of the original's `branch-git.test.ts`.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use common::Shared;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecOutput, HostExecRequest,
};
use kangentic_retrieval_index::branch_git::{
    BranchGit, BranchGitError, BranchHead, TreeEntry, parse_batch, parse_ref_list, parse_tree,
    read_indexed_head, write_indexed_head,
};
use kangentic_retrieval_index::store::RetrievalStore;

/// Keeps the git settings of whoever runs the tests out of them.
const ISOLATION: [&str; 10] = [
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

fn git(folder: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    let output = command
        .args(ISOLATION)
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository with one commit, unless it is to be empty.
fn repository(root: &Path, name: &str, branch: &str, empty: bool) -> PathBuf {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    git(&folder, &["init", "-q", "-b", branch]);
    if !empty {
        std::fs::write(folder.join("readme.md"), format!("# {name}\n")).unwrap();
        git(&folder, &["add", "."]);
        git(&folder, &["commit", "-q", "-m", "first"]);
    }
    folder
}

fn off_main() -> OffMain {
    OffMain::new(Arc::new(SystemProcesses), Platform::current(), None)
}

fn real_git() -> BranchGit {
    BranchGit::new(Arc::new(off_main()))
}

fn head(reference: &str, sha: &str) -> BranchHead {
    BranchHead {
        reference: reference.to_owned(),
        sha: sha.to_owned(),
    }
}

// runs-here: it starts only git, in repositories of its own.
#[tokio::test]
async fn reads_the_branch_the_project_has() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let read = async |folder: &Path, base: &str| {
        real_git()
            .read_branch_head(folder.to_str().unwrap(), base)
            .await
    };
    let with_main = repository(root, "with-main", "main", false);
    let sha = git(&with_main, &["rev-parse", "HEAD"]);
    assert_eq!(read(&with_main, "main").await, Some(head("main", &sha)));

    // With no main anywhere it is what origin starts with. The base on origin comes before the one here.
    let upstream = repository(root, "upstream", "trunk", false);
    let sha = git(&upstream, &["rev-parse", "HEAD"]);
    git(root, &["clone", "-q", "upstream", "clone"]);
    for base in ["main", "trunk"] {
        assert_eq!(
            read(&root.join("clone"), base).await,
            Some(head("origin/trunk", &sha))
        );
    }

    let only_master = repository(root, "only-master", "master", false);
    let sha = git(&only_master, &["rev-parse", "HEAD"]);
    assert_eq!(read(&only_master, "main").await, Some(head("master", &sha)));
    git(&only_master, &["checkout", "-q", "--detach"]);
    git(&only_master, &["branch", "-q", "-D", "master"]);
    assert_eq!(read(&only_master, "main").await, Some(head("HEAD", &sha)));

    let empty = repository(root, "empty", "main", true);
    assert_eq!(read(&empty, "main").await, None);
    let plain = root.join("plain");
    std::fs::create_dir(&plain).unwrap();
    assert_eq!(read(&plain, "main").await, None);
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn reads_the_files_of_a_commit() {
    let root = tempfile::tempdir().unwrap();
    let folder = repository(root.path(), "tree", "main", false);
    let trick = format!(
        "{} missing\n{} blob 3\nabc\n",
        "d".repeat(40),
        "e".repeat(40)
    );
    let files: [(&str, &[u8]); 5] = [
        ("docs/my notes.md", b"# Notes\n\nline two\n"),
        (
            "src/na\u{ef}ve.ts",
            b"export const naive = 1;\r\nexport const two = 2;\n",
        ),
        ("empty.txt", b""),
        ("assets/blob.bin", &[0x00, 0xff, 0x0a, 0x0a, 0x00]),
        ("trick.txt", trick.as_bytes()),
    ];
    for (name, content) in files {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-q", "-m", "files"]);
    let commit = git(&folder, &["rev-parse", "HEAD"]);
    let path = folder.to_str().unwrap();

    let entries = real_git().list_tree(path, &commit).await.unwrap();
    assert_eq!(entries.len(), files.len() + 1);
    let not_there = "0".repeat(40);
    let mut blobs: Vec<String> = entries.iter().map(|entry| entry.blob.clone()).collect();
    blobs.extend([not_there.clone(), "not-an-object".to_owned()]);
    let contents = real_git().read_blobs(path, &blobs).await.unwrap();
    assert_eq!(contents.len(), entries.len());
    assert!(!contents.contains_key(&not_there));
    for (name, content) in files {
        let entry = entries.iter().find(|entry| entry.path == name).unwrap();
        assert_eq!(
            entry.blob,
            git(&folder, &["rev-parse", &format!("{commit}:{name}")])
        );
        assert_eq!(entry.size, content.len() as u64);
        assert_eq!(contents[&entry.blob], content);
    }

    // Outside a repository git fails, and with nothing to read it is not started.
    let nowhere = root.path().to_str().unwrap();
    let failed = real_git().read_blobs(nowhere, &blobs).await.unwrap_err();
    assert_eq!(failed.to_string(), "git cat-file exited with 128");
    let none = real_git().read_blobs("/mock/no-such-folder", &[]).await;
    assert!(none.unwrap().is_empty());
}

#[tokio::test]
async fn has_the_host_run_git() {
    let sha = "a".repeat(40);
    let blob = "b".repeat(40);
    let requests: Arc<Mutex<Vec<HostExecRequest>>> = Arc::default();
    let git_that_prints = |stdout: String| {
        let off_main = off_main();
        let asked = Arc::clone(&requests);
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            asked.lock().unwrap().push(request);
            let output = ExecOutput {
                stdout: stdout.clone(),
                stderr: String::new(),
            };
            Box::pin(std::future::ready(Ok(output)))
        })));
        BranchGit::new(Arc::new(off_main))
    };
    let read = git_that_prints(format!("refs/heads/main\t{sha}\t\n"))
        .read_branch_head("/mock/repo", "main")
        .await;
    assert_eq!(read, Some(head("main", &sha)));
    let entries = git_that_prints(format!("100644 blob {blob}      12\tsrc/main.ts\0"))
        .list_tree("/mock/repo", &sha)
        .await;
    assert_eq!(
        entries.unwrap(),
        [TreeEntry {
            path: "src/main.ts".to_owned(),
            blob,
            size: 12
        }]
    );
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for (request, subcommand) in requests.iter().zip(["for-each-ref", "ls-tree"]) {
        let ExecCommand::File { file, args } = &request.command else {
            unreachable!("not a program: {request:?}")
        };
        assert_eq!((file.as_str(), args[0].as_str()), ("git", subcommand));
        assert_eq!(request.options.cwd.as_deref(), Some("/mock/repo"));
        assert!(request.options.windows_hide);
    }
}

#[test]
fn reads_refs_by_their_exact_name() {
    let refs = parse_ref_list(
        "refs/heads/main/wip\taaa\t\nrefs/remotes/origin/HEAD\tbbb\trefs/remotes/origin/master\n",
    );
    assert_eq!(refs.len(), 2);
    let wip = &refs["refs/heads/main/wip"];
    assert_eq!((wip.sha.as_str(), wip.symref.as_str()), ("aaa", ""));
    let origin = &refs["refs/remotes/origin/HEAD"];
    assert_eq!(
        (origin.sha.as_str(), origin.symref.as_str()),
        ("bbb", "refs/remotes/origin/master")
    );
}

#[test]
fn reads_a_tree() {
    let (blob, other) = ("a".repeat(40), "b".repeat(40));
    let submodule = "c".repeat(40);
    let entry = |path: &str, blob: &str, size| TreeEntry {
        path: path.to_owned(),
        blob: blob.to_owned(),
        size,
    };
    let printed = format!(
        "100644 blob {blob}     123\tsrc/main.ts\0160000 commit {submodule}       -\tvendor/library\0100755 blob {other}       0\tscripts/empty.sh\0"
    );
    assert_eq!(
        parse_tree(&printed),
        [
            entry("src/main.ts", &blob, 123),
            entry("scripts/empty.sh", &other, 0)
        ]
    );
    let odd = format!("100644 blob {blob}      42\tdocs/odd\tname\nfile.md\0");
    assert_eq!(
        parse_tree(&odd),
        [entry("docs/odd\tname\nfile.md", &blob, 42)]
    );
    assert!(parse_tree("").is_empty());
    assert!(parse_tree("\0").is_empty());
}

#[test]
fn reads_a_batch_by_the_size_of_each_object() {
    let id = |digit: &str| digit.repeat(40);
    let object = |id: &str, content: &[u8]| {
        let mut printed = format!("{id} blob {}\n", content.len()).into_bytes();
        printed.extend_from_slice(content);
        printed.push(b'\n');
        printed
    };
    let output = [
        object(&id("1"), b"hello\nworld"),
        format!("{} missing\n", id("2")).into_bytes(),
        object(&id("3"), b""),
        object(&id("4"), &[0xff, 0x00, 0x0a]),
    ]
    .concat();
    let read = parse_batch(&output);
    let expected: [(String, &[u8]); 3] = [
        (id("1"), b"hello\nworld"),
        (id("3"), b""),
        (id("4"), &[0xff, 0x00, 0x0a]),
    ];
    assert!(
        read.iter()
            .map(|(id, content)| (id.clone(), content.as_slice()))
            .eq(expected)
    );

    // What looks like a header in a file is its content.
    let lookalike = format!("{} blob 2\nxx\n{} missing", id("6"), id("2"));
    let output = [
        object(&id("5"), lookalike.as_bytes()),
        object(&id("1"), b"after"),
    ]
    .concat();
    let read = parse_batch(&output);
    assert_eq!(read.len(), 2);
    assert_eq!(read[&id("5")], lookalike.as_bytes());
    assert_eq!(read[&id("1")], b"after");
    assert!(parse_batch(b"").is_empty());
}

#[test]
fn keeps_the_head_the_index_was_read_at() {
    let database = Shared::project();
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        assert_eq!(read_indexed_head(&store, "code-head"), None);
        write_indexed_head(&store, "code-head", &head("origin/main", "abc"), 3).unwrap();
        // The app before the port reads the same text.
        assert_eq!(
            store.meta("code-head").unwrap().unwrap(),
            r#"{"ref":"origin/main","sha":"abc","version":3}"#
        );
        let read = read_indexed_head(&store, "code-head").unwrap();
        assert_eq!(read.head, head("origin/main", "abc"));
        assert!((read.version - 3.0).abs() < f64::EPSILON);
        for unreadable in ["not json", "null", r#"{"ref":"main","sha":1,"version":3}"#] {
            store.set_meta("code-head", unreadable).unwrap();
            assert_eq!(read_indexed_head(&store, "code-head"), None);
        }
    });
}

// runs-here: it asks to start git in a folder that is not there, so nothing starts.
#[tokio::test]
async fn says_why_the_files_could_not_be_read_when_git_does_not_start() {
    let blobs = ["a".repeat(40)];
    let failed = real_git().read_blobs("/mock/no-such-folder", &blobs).await;
    assert!(
        matches!(failed, Err(BranchGitError::Start(_))),
        "{failed:?}"
    );
}

#[tokio::test]
async fn finds_no_branch_where_git_names_no_commit() {
    let off_main = off_main();
    off_main.set_executor(Some(Arc::new(|_, _| {
        let output = ExecOutput {
            stdout: String::new(),
            stderr: String::new(),
        };
        Box::pin(std::future::ready(Ok(output)))
    })));
    let git = BranchGit::new(Arc::new(off_main));
    assert_eq!(git.read_branch_head("/mock/repo", "main").await, None);
}

#[test]
fn reads_no_further_than_a_size_that_is_no_number() {
    let read = parse_batch(b"a blob 1\nx\nb blob many\ny\nc blob 1\nz\n");
    assert_eq!(
        read.into_iter().collect::<Vec<_>>(),
        [("a".to_owned(), b"x".to_vec())]
    );
}
