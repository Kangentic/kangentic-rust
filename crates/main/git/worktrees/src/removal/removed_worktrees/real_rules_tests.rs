//! The real access rules of macOS. Only a Mac shows that the system answers as the deleter expects, and that `find` and
//! `chmod` reach nothing outside of the worktree. What is decided around it is in `refused_tests.rs`, for every system.

use std::process::Command;

use kangentic_agent_common::process::SystemProcesses;

use super::*;
use crate::disk::LinkKind;
use crate::test_support::{FakeWorktrees, FaultyDisk, TempFolder, fake_worktrees_since, make_link};

const COPY: &str = ".kangentic/removed-worktrees/42-mabc1230-0a1b2c";

struct Project {
    folder: TempFolder,
    fake: FakeWorktrees,
}

impl Project {
    fn new() -> Self {
        // No rule holds the administrator, so a run as one would prove nothing.
        assert_ne!(answer_of_mac("/usr/bin/id", &["-u"]).trim(), "0");
        let folder = TempFolder::new();
        folder.make_folder(COPY);
        let (programs, disk) = (Arc::new(SystemProcesses), FaultyDisk::default());
        let fake = fake_worktrees_since(EARLIEST_ASIDE_TIME_MS, programs, Platform::MacOs, disk);
        Self { folder, fake }
    }

    /// A path in the copy.
    fn inside(name: &str) -> String {
        format!("{COPY}/{name}")
    }

    fn deny(&self, right: &str, relative: &str) {
        let rule = format!("everyone deny {right}");
        answer_of_mac("/bin/chmod", &["+a", &rule, &self.folder.at(relative)]);
    }

    fn is_denied(&self, relative: &str) -> bool {
        answer_of_mac("/bin/ls", &["-lde", &self.folder.at(relative)]).contains("deny delete")
    }

    async fn delete(&self) {
        let (worktrees, folder) = (&self.fake.worktrees, self.folder.path());
        worktrees.delete_removed_worktrees_now(&folder).await;
    }
}

impl Drop for Project {
    /// Else the temp folder would stay.
    fn drop(&mut self) {
        answer_of_mac("/bin/chmod", &["-R", "-N", &self.folder.path()]);
    }
}

fn answer_of_mac(program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program).args(arguments).output().unwrap();
    assert!(output.status.success(), "{program} {arguments:?}");
    String::from_utf8(output.stdout).unwrap()
}

// runs-here: the programs are `chmod`, `ls` and `id`, in a folder of its own.
#[test]
fn a_rule_refuses_the_delete_whatever_the_mode_of_the_folder_around_it() {
    use std::os::unix::fs::PermissionsExt;
    for (right, of) in [("delete", "parent/folder"), ("delete_child", "parent")] {
        let project = Project::new();
        let folder = Project::inside("parent/folder");
        project.folder.make_folder(&folder);
        project.deny(right, &Project::inside(of));
        for _ in 0..2 {
            let refused = std::fs::remove_dir(project.folder.at(&folder)).unwrap_err();
            assert_eq!(refused.raw_os_error(), Some(libc::EACCES), "{right}");
            let parent = project.folder.at(&Project::inside("parent"));
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
}

// runs-here: the programs are `find`, `chmod`, `ls` and `id`, in a folder of its own.
#[tokio::test]
async fn a_copy_full_of_rules_goes_and_what_a_link_points_at_keeps_its_own() {
    let project = Project::new();
    let (write, make) = (
        |name: &str| project.folder.write(&Project::inside(name), "x"),
        |name: &str| project.folder.make_folder(&Project::inside(name)),
    );
    write("plain.txt");
    make("denied-folder/inner");
    make("denying-parent/folder");
    write("denying-parent/file.txt");
    write("denied-file.txt");
    project.folder.write("outside/keep.txt", "x");
    let link = Project::inside("denying-parent/link");
    make_link(&project.folder, "outside", &link, LinkKind::Directory);
    project.deny("delete", "outside");
    project.deny("delete", &Project::inside("denied-folder/inner"));
    project.deny("delete_child", &Project::inside("denying-parent"));
    project.deny("delete", &Project::inside("denied-file.txt"));

    project.delete().await;

    assert!(!project.folder.exists(COPY));
    assert!(project.is_denied("outside"));
    assert!(project.folder.exists("outside/keep.txt"));
}

/// pnpm gives the files of its store a second name, and a rule belongs to the file.
// runs-here: the programs are `find`, `chmod`, `ls` and `id`, in a folder of its own.
#[tokio::test]
async fn a_file_with_a_second_name_outside_keeps_its_rule() {
    let project = Project::new();
    let shared = Project::inside("node_modules/shared.js");
    project.folder.write("store/shared.js", "x");
    project.folder.make_folder(&Project::inside("node_modules"));
    let (from, to) = (
        project.folder.at("store/shared.js"),
        project.folder.at(&shared),
    );
    std::fs::hard_link(from, to).unwrap();
    project
        .folder
        .make_folder(&Project::inside("denied-folder"));
    project.deny("delete", "store/shared.js");
    project.deny("delete", &Project::inside("denied-folder"));

    project.delete().await;

    assert!(project.is_denied("store/shared.js"));
    // All that only the copy had is gone.
    assert_eq!(project.folder.names_in(COPY), ["node_modules"]);
    let left = project.folder.names_in(&Project::inside("node_modules"));
    assert_eq!(left, ["shared.js"]);
}
