//! What the refs of one repository lead to, asked for together and remembered for one piece of work.
//!
//! The original starts one `git rev-parse` for each ref, and asks for some of them two or three times while it makes a
//! worktree. A start of a program is most of what such a question costs, on Windows above all.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::process::{ChildEvent, CliStopMode, SpawnOptions};

use crate::git::Git;
use crate::history::base_ref::is_option_shaped_ref;
use crate::history::git_object_reader::{GitObjectHeader, parse_object_header};

/// Reads refs, each of them once until [`RefReader::forget`].
pub struct RefReader<'a> {
    git: &'a Git,
    repository: &'a str,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    /// The id behind each revision that was asked for. `None` when git knows none.
    ids: HashMap<String, Option<String>>,
    /// Those that were forgotten. The next question takes them along, because one more name costs nothing.
    forgotten: Vec<String>,
    /// Goes up with each [`RefReader::forget`], so that an answer from before it is not kept.
    times_forgotten: u64,
    /// How many fetches had worked when the reader was made, or was told to forget last.
    fetches: u64,
}

fn commit_of(reference: &str) -> String {
    format!("{reference}^{{commit}}")
}

/// Git takes one name in a line, and reads any other as it is.
fn is_one_line(revision: &str) -> bool {
    !revision.is_empty() && !revision.contains(['\r', '\n'])
}

impl Git {
    /// Reads the refs of this repository, for one piece of work.
    #[must_use]
    pub fn ref_reader<'a>(&'a self, repository: &'a str) -> RefReader<'a> {
        RefReader {
            git: self,
            repository,
            seen: Mutex::new(Seen {
                fetches: self.fetches_that_worked(),
                ..Seen::default()
            }),
        }
    }

    /// The id behind each revision, from one run of git. The names go in on stdin. Always on this computer, as
    /// [`Git::peel_to_commit`]. The outer `None` stands for those git said nothing about: a name such as `@{u}`
    /// without an upstream ends it, and the names behind that one stay unanswered.
    async fn ids_of(&self, repository: &str, revisions: &[String]) -> Vec<Option<Option<String>>> {
        let args = ["cat-file", "--batch-check"].map(str::to_owned);
        let options = SpawnOptions {
            cwd: Some(repository.to_owned()),
            env: (self.parts().environment)(),
            ..SpawnOptions::default()
        };
        let mut run = self.parts().off_main.spawn_off_main("git", &args, &options);
        let mut names = revisions.join("\n");
        names.push('\n');
        run.child.handle.write_stdin(names.as_bytes());
        run.child.handle.end_stdin();

        let mut printed = Vec::new();
        let mut lines = 0;
        while lines < revisions.len() {
            match run.child.events.recv().await {
                Some(ChildEvent::Stdout(data)) => {
                    lines += data.iter().filter(|byte| **byte == b'\n').count();
                    printed.extend_from_slice(&data);
                }
                Some(ChildEvent::Failed(_)) => {
                    run.stopper.stop(CliStopMode::Process);
                    break;
                }
                Some(ChildEvent::Close(_)) | None => break,
                Some(_) => {}
            }
        }
        let printed = String::from_utf8_lossy(&printed);
        let mut lines = printed.lines();
        revisions
            .iter()
            .map(|_| {
                lines.next().map(|line| match parse_object_header(line)? {
                    GitObjectHeader::Object { object_id, .. } => Some(object_id),
                    GitObjectHeader::Missing => None,
                })
            })
            .collect()
    }
}

impl RefReader<'_> {
    pub(crate) const fn git(&self) -> &Git {
        self.git
    }

    pub(crate) const fn repository(&self) -> &str {
        self.repository
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for the commits of these refs at once, for whoever asks for one of them later.
    pub async fn read_commits(&self, references: &[&str]) {
        let revisions: Vec<String> = references
            .iter()
            .map(|reference| commit_of(reference))
            .collect();
        self.read_ahead(revisions).await;
    }

    /// Asks for these revisions at once, and again for as long as something moves the refs while git answers.
    pub async fn read_ahead(&self, mut revisions: Vec<String>) {
        loop {
            let (unread, times_forgotten) = self.take_unread(revisions);
            if unread.is_empty() {
                return;
            }
            let ids = self.git.ids_of(self.repository, &unread).await;
            let mut seen = self.seen();
            if seen.times_forgotten == times_forgotten {
                // One without an answer is asked for by itself when somebody needs it, as in the original.
                let answered = unread
                    .into_iter()
                    .zip(ids)
                    .filter_map(|(name, id)| Some((name, id?)));
                seen.ids.extend(answered);
                return;
            }
            revisions = unread;
        }
    }

    /// Those of these revisions that git has to be asked for, with the forgotten ones, and how often it forgot until now.
    fn take_unread(&self, revisions: Vec<String>) -> (Vec<String>, u64) {
        let mut seen = self.seen();
        let mut unread: Vec<String> = Vec::with_capacity(revisions.len());
        for revision in revisions {
            let can_ask = is_one_line(&revision) && !is_option_shaped_ref(&revision);
            if can_ask && !seen.ids.contains_key(&revision) && !unread.contains(&revision) {
                unread.push(revision);
            }
        }
        if !unread.is_empty() {
            for revision in std::mem::take(&mut seen.forgotten) {
                if !unread.contains(&revision) {
                    unread.push(revision);
                }
            }
        }
        (unread, seen.times_forgotten)
    }

    /// `git rev-parse --verify <revision>`: the id behind it.
    pub async fn id_of(&self, revision: &str) -> Option<String> {
        self.read_ahead(vec![revision.to_owned()]).await;
        self.seen().ids.get(revision).cloned().flatten()
    }

    /// `peelToCommit(projectPath, ref)`
    pub async fn peel(&self, reference: &str) -> Option<String> {
        if reference.is_empty() || is_option_shaped_ref(reference) {
            return None;
        }
        self.id_of(&commit_of(reference)).await
    }

    /// Something may have moved the refs, such as a fetch.
    pub fn forget(&self) {
        let fetches = self.git.fetches_that_worked();
        let mut seen = self.seen();
        seen.fetches = fetches;
        seen.times_forgotten += 1;
        let known: Vec<String> = seen.ids.drain().map(|(revision, _)| revision).collect();
        seen.forgotten.extend(known);
        seen.forgotten.sort_unstable();
    }

    /// Whether a fetch of anybody has worked since the reader was made, or was told to forget last.
    #[must_use]
    pub fn is_older_than_a_fetch(&self) -> bool {
        let fetches = self.git.fetches_that_worked();
        self.seen().fetches != fetches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::fetch_throttle::FetchOptions;
    use crate::test_support::{Asked, Repository, fake_git, real_git};

    /// `git rev-parse`, which the original asks.
    fn rev_parse(repository: &Repository, revision: &str) -> Option<String> {
        let output = std::process::Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", revision])
            .current_dir(repository.path())
            .output()
            .unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        output.status.success().then(|| printed.trim().to_owned())
    }

    // runs-here: it starts only git, in repositories of its own.
    #[tokio::test]
    async fn knows_what_rev_parse_says() {
        let repository = Repository::new();
        let (git, folder) = (real_git(), repository.path());
        assert_eq!(git.ref_reader(&folder).id_of("HEAD").await, None);

        let first = repository.commit_file("first");
        repository.git(&["tag", "-a", "v1.0.0", "-m", "release"]);
        repository.git(&["tag", "both"]);
        repository.git(&["tag", "tree", "HEAD^{tree}"]);
        repository.commit_file("second");
        repository.git(&["branch", "both"]);
        repository.git(&["branch", "with/slash"]);
        repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD~1"]);
        let names = [
            "HEAD",
            "refs/heads/main",
            "refs/remotes/origin/main",
            "origin/main",
            "both",
            "refs/heads/both",
            "refs/tags/both",
            "refs/tags/v1.0.0",
            "v1.0.0",
            "tree",
            "with/slash",
            "nowhere",
            "two words",
            "refs/heads/nowhere",
            &first,
            &first[..7],
        ];
        let reader = git.ref_reader(&folder);
        reader.read_commits(&names).await;
        reader.read_ahead(names.map(str::to_owned).to_vec()).await;
        for name in names {
            let commit = commit_of(name);
            assert_eq!(
                reader.peel(name).await,
                rev_parse(&repository, &commit),
                "{name}"
            );
            assert_eq!(
                reader.id_of(name).await,
                rev_parse(&repository, name),
                "{name}"
            );
            let alone = git.peel_to_commit(&folder, name).await;
            assert_eq!(reader.peel(name).await, alone, "{name}");
        }
        for refused in ["", "--output=pwned", "two\nlines"] {
            assert_eq!(reader.peel(refused).await, None);
        }
        assert_eq!(
            git.ref_reader(&repository.at("gone")).peel("HEAD").await,
            None
        );
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn a_name_that_ends_git_takes_no_other_name_with_it() {
        let repository = Repository::new();
        let first = repository.commit_file("first");
        let (git, folder) = (real_git(), repository.path());
        let reader = git.ref_reader(&folder);
        reader
            .read_commits(&["HEAD", "refs/heads/@{u}", "refs/heads/main"])
            .await;
        assert_eq!(reader.peel("refs/heads/@{u}").await, None);
        assert_eq!(reader.peel("refs/heads/main").await, Some(first));
    }

    #[tokio::test]
    async fn knows_that_somebody_fetched_since() {
        let origin = Repository::new();
        origin.commit_file("first");
        let clone = origin.clone_here();
        let (git, folder) = (real_git(), clone.path());
        let reader = git.ref_reader(&folder);
        assert!(!reader.is_older_than_a_fetch());
        git.fetch_if_stale(&folder, "main", FetchOptions::default())
            .await;
        assert!(reader.is_older_than_a_fetch());
        reader.forget();
        assert!(!reader.is_older_than_a_fetch());
        assert!(!git.ref_reader(&folder).is_older_than_a_fetch());
    }

    #[tokio::test]
    async fn asks_git_once_until_it_is_told_to_forget() {
        const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let fake = fake_git();
        let git = fake.git.clone();
        let reading = tokio::spawn(async move {
            let reader = git.ref_reader("/repository");
            reader.read_commits(&["HEAD", "refs/heads/main"]).await;
            let before = [
                reader.peel("HEAD").await,
                reader.peel("refs/heads/main").await,
            ];
            reader.forget();
            (before, reader.peel("HEAD").await)
        });
        tokio::task::yield_now().await;
        let child = fake.processes.last();
        assert_eq!(
            child.asked(),
            [
                Asked::Write("HEAD^{commit}\nrefs/heads/main^{commit}\n".to_owned()),
                Asked::EndStdin
            ]
        );
        // The answer can come in pieces, and nobody waits for the end of git.
        child.prints(&format!("{ID} commit 2"));
        child.prints("00\nrefs/heads/main^{commit} missing\n");
        while fake.processes.lines().len() < 2 {
            tokio::task::yield_now().await;
        }
        let again = fake.processes.last();
        assert_eq!(
            again.asked()[0],
            Asked::Write("HEAD^{commit}\nrefs/heads/main^{commit}\n".to_owned())
        );
        again.exits(128);
        let (before, after) = reading.await.unwrap();
        assert_eq!(before, [Some(ID.to_owned()), None]);
        assert_eq!(after, None);
        assert_eq!(fake.processes.lines(), ["git cat-file --batch-check"; 2]);
    }

    /// A spare worktree switches its branch while origin is asked, and both read through one reader.
    #[tokio::test]
    async fn an_answer_from_before_it_forgot_is_not_kept() {
        const OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        const NEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let fake = fake_git();
        let reader = fake.git.ref_reader("/repository");
        let fetch = async {
            // The refs move a second time while git is asked again.
            for asked in [2, 3] {
                let asked_before = fake.processes.last();
                reader.forget();
                asked_before.prints(&format!("{OLD} commit 200\n"));
                while fake.processes.lines().len() < asked {
                    tokio::task::yield_now().await;
                }
                assert_eq!(
                    fake.processes.last().asked()[0],
                    Asked::Write("origin/main^{commit}\n".to_owned())
                );
            }
            let last = fake.processes.last();
            last.prints(&format!("{NEW} commit 200\n"));
        };
        let both = async { tokio::join!(biased; reader.peel("origin/main"), fetch).0 };
        let peeled = tokio::time::timeout(std::time::Duration::from_secs(5), both).await;
        assert_eq!(peeled.unwrap(), Some(NEW.to_owned()));
        assert_eq!(reader.peel("origin/main").await, Some(NEW.to_owned()));
        assert_eq!(fake.processes.lines().len(), 3);
    }

    #[tokio::test]
    async fn a_question_that_is_asked_again_takes_the_forgotten_names_along_again() {
        let id = "a".repeat(40);
        let fake = fake_git();
        let git = fake.git.clone();
        let (forget, told) = tokio::sync::oneshot::channel::<()>();
        let reading = tokio::spawn(async move {
            let reader = git.ref_reader("/repository");
            reader.id_of("main").await;
            reader.forget();
            let forgets = async {
                told.await.unwrap();
                reader.forget();
            };
            tokio::join!(reader.id_of("HEAD"), forgets).0
        });
        tokio::task::yield_now().await;
        fake.processes.last().prints(&format!("{id} commit 200\n"));
        let mut asked = Vec::new();
        let mut forget = Some(forget);
        for round in 2..4 {
            while fake.processes.lines().len() < round {
                tokio::task::yield_now().await;
            }
            let child = fake.processes.last();
            asked.push(child.asked()[0].clone());
            if let Some(forget) = forget.take() {
                forget.send(()).unwrap();
                tokio::task::yield_now().await;
            }
            child.prints(&format!("{id} commit 200\n{id} commit 200\n"));
        }
        assert_eq!(
            asked,
            ["HEAD\nmain\n"; 2].map(|names| Asked::Write(names.to_owned()))
        );
        assert_eq!(reading.await.unwrap(), Some(id));
    }
}
